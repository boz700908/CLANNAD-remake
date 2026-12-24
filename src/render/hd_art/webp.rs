//! Produce viewport-sized, straight-alpha textures. Lossless WebP
//! still needs its own working memory, so the source dimensions remain budgeted.
use anyhow::{Result, anyhow, bail, ensure};
use image::{ImageDecoder, RgbaImage, codecs::webp::WebPDecoder};
use libwebp_sys::{
    VP8StatusCode::{VP8_STATUS_OK, VP8_STATUS_SUSPENDED},
    WEBP_CSP_MODE::MODE_RGBA,
    WebPDecoderConfig, WebPGetFeatures, WebPIDecode, WebPIDecoder, WebPIDelete, WebPIUpdate,
    WebPRGBABuffer,
};
use std::io::{self, BufReader, Cursor, Read, Seek, SeekFrom};

const STEP: usize = 64 * 1024;

pub(super) fn dimensions([w, h]: [u32; 2], edge: u32) -> (u32, u32) {
    let largest = w.max(h);
    let scale = |v: u32| (v * edge.min(largest) / largest).max(1);
    (scale(w), scale(h))
}

pub(super) fn decode(
    bytes: Vec<u8>,
    expected: [u32; 2],
    edge: u32,
    cancelled: &impl Fn() -> bool,
) -> Result<Option<RgbaImage>> {
    if cancelled() {
        return Ok(None);
    }
    let mut config = WebPDecoderConfig::new().map_err(|_| anyhow!("WebP decoder unavailable"))?;
    // SAFETY: the slice and the initialized feature record live throughout the call.
    let status = unsafe { WebPGetFeatures(bytes.as_ptr(), bytes.len(), &mut config.input) };
    ensure!(
        status == VP8_STATUS_OK && config.input.has_animation == 0,
        "Invalid HD WebP"
    );
    let [w, h] = expected;
    ensure!(
        edge > 0
            && expected
                .iter()
                .all(|v| (1..=super::MAX_IMAGE_EDGE).contains(v))
            && config.input.width == w as i32
            && config.input.height == h as i32,
        "Wrong HD artwork dimensions"
    );
    let largest = w.max(h);
    let (width, height) = dimensions(expected, edge);
    // VP8L in libwebp needs a full 4-byte/pixel history in addition to its
    // output. image-webp can use the RGBA frame itself as history for sprites.
    // For RGB, its temporary 3-byte/pixel buffer is cheaper only near 1:1.
    if config.input.format == 2 && (config.input.has_alpha != 0 || width * height * 4 >= w * h * 3)
    {
        return decode_in_place(bytes, expected, width, height, cancelled);
    }
    config.options.use_scaling = i32::from(largest > edge);
    config.options.scaled_width = width as i32;
    config.options.scaled_height = height as i32;

    let len = (width * height * 4) as usize;
    let mut pixels = Vec::new();
    pixels.try_reserve_exact(len)?;
    pixels.resize(len, 0);
    config.output.colorspace = MODE_RGBA;
    config.output.is_external_memory = 1;
    config.output.u.RGBA = WebPRGBABuffer {
        rgba: pixels.as_mut_ptr(),
        stride: (width * 4) as i32,
        size: len,
    };

    struct Decoder(*mut WebPIDecoder);
    impl Drop for Decoder {
        fn drop(&mut self) {
            // SAFETY: this guard exclusively owns the decoder, never the external pixels.
            unsafe { WebPIDelete(self.0) };
        }
    }
    // SAFETY: config and the external buffer are kept in place and not accessed
    // until Decoder is dropped, including on cancellation and error paths.
    let ptr = unsafe { WebPIDecode(std::ptr::null(), 0, &mut config) };
    ensure!(!ptr.is_null(), "Cannot start WebP decoder");
    let decoder = Decoder(ptr);
    let mut end = 0;
    loop {
        if cancelled() {
            return Ok(None);
        }
        end = (end + STEP).min(bytes.len());
        // SAFETY: Update borrows successive prefixes of the same stable input
        // allocation. Unlike Append, it does not copy them into another buffer.
        match unsafe { WebPIUpdate(decoder.0, bytes.as_ptr(), end) } {
            VP8_STATUS_OK => break,
            VP8_STATUS_SUSPENDED if end < bytes.len() => {}
            status => bail!("WebP decode failed: {status:?}"),
        }
    }
    drop(decoder);
    if cancelled() {
        return Ok(None);
    }
    ensure!(
        config.output.width == width as i32 && config.output.height == height as i32,
        "Unexpected WebP output size"
    );
    Ok(Some(
        RgbaImage::from_raw(width, height, pixels).ok_or_else(|| anyhow!("Invalid WebP output"))?,
    ))
}

// Buffer reads so the bit reader can stop between chunks without checking a
// shared atomic for every pixel. Treat a cancelled read separately from bad data.
struct Source<'a, F> {
    bytes: Cursor<Vec<u8>>,
    cancelled: &'a F,
    stopped: bool,
}

impl<F: Fn() -> bool> Read for Source<'_, F> {
    fn read(&mut self, dst: &mut [u8]) -> io::Result<usize> {
        if (self.cancelled)() {
            self.stopped = true;
            return Err(io::Error::other("HD request cancelled"));
        }
        self.bytes.read(dst)
    }
}

impl<F> Seek for Source<'_, F> {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.bytes.seek(pos)
    }
}

fn decode_in_place(
    bytes: Vec<u8>,
    [w, h]: [u32; 2],
    width: u32,
    height: u32,
    cancelled: &impl Fn() -> bool,
) -> Result<Option<RgbaImage>> {
    let mut src = Source {
        bytes: Cursor::new(bytes),
        cancelled,
        stopped: false,
    };
    let result = (|| -> Result<_> {
        let decoder = WebPDecoder::new(BufReader::with_capacity(STEP, &mut src))?;
        ensure!(
            decoder.dimensions() == (w, h) && !decoder.has_animation(),
            "Wrong HD artwork dimensions"
        );
        Ok(image::DynamicImage::from_decoder(decoder)?)
    })();
    if src.stopped || cancelled() {
        return Ok(None);
    }
    drop(src);
    let image = result?.into_rgba8();
    if (w, h) == (width, height) {
        Ok(Some(image))
    } else {
        Ok(super::downscale::triangle(image, width, height, cancelled))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ExtendedColorType, Rgba, codecs::webp::WebPEncoder};

    fn encode(picture: &RgbaImage) -> Vec<u8> {
        let mut bytes = Vec::new();
        WebPEncoder::new_lossless(&mut bytes)
            .encode(
                picture,
                picture.width(),
                picture.height(),
                ExtendedColorType::Rgba8,
            )
            .unwrap();
        bytes
    }

    #[test]
    fn scaled_portrait_preserves_straight_alpha_and_aspect() {
        let pixel = Rgba([180, 90, 32, 128]);
        let bytes = encode(&RgbaImage::from_pixel(120, 200, pixel));
        for (edge, expected) in [(400, (120, 200)), (60, (36, 60)), (1, (1, 1))] {
            let out = decode(bytes.clone(), [120, 200], edge, &|| false)
                .unwrap()
                .unwrap();
            assert_eq!(out.dimensions(), expected);
            for p in out.pixels() {
                assert!(
                    p.0.iter().zip(pixel.0).all(|(a, b)| a.abs_diff(b) <= 2),
                    "{p:?}"
                );
            }
        }
        assert!(decode(bytes.clone(), [200, 120], 60, &|| false).is_err());
        assert!(decode(bytes[..bytes.len() / 2].to_vec(), [120, 200], 60, &|| false).is_err());
    }

    #[test]
    fn incremental_decode_can_stop_and_restart_without_partial_output() {
        for transparent in [false, true] {
            check_restart(transparent);
        }
    }

    fn check_restart(transparent: bool) {
        let mut seed = 42u32;
        let picture = RgbaImage::from_fn(384, 256, |_, _| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            Rgba((seed | if transparent { 0x80000000 } else { 0xff000000 }).to_le_bytes())
        });
        let bytes = if transparent {
            encode(&picture)
        } else {
            let mut bytes = vec![];
            WebPEncoder::new_lossless(&mut bytes)
                .encode(
                    &image::DynamicImage::ImageRgba8(picture.clone()).into_rgb8(),
                    384,
                    256,
                    ExtendedColorType::Rgb8,
                )
                .unwrap();
            bytes
        };
        assert!(bytes.len() > 3 * STEP);
        let calls = std::cell::Cell::new(0);
        assert!(
            decode(bytes.clone(), [384, 256], 192, &|| {
                calls.set(calls.get() + 1);
                calls.get() == 4
            })
            .unwrap()
            .is_none()
        );
        assert_eq!(
            decode(bytes.clone(), [384, 256], 384, &|| false)
                .unwrap()
                .unwrap(),
            picture
        );
        let scaled = decode(bytes.clone(), [384, 256], 192, &|| false)
            .unwrap()
            .unwrap();
        assert_eq!(scaled.dimensions(), (192, 128));
        assert!(scaled.pixels().all(|p| p[3] >= 127));
    }
}
