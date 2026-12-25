//! Timing and virtual texture slots only. Frames come from local media at playback.
pub const OPENING_COUNT: usize = 4566;
pub const MEMORY_COUNT: usize = 7200;
pub const SLOTS: usize = OPENING_COUNT + MEMORY_COUNT;
pub fn start() -> usize {
    17 + crate::assets::CHAPTER_ART.len()
}

pub fn duration_ms(resource: &str) -> Option<u64> {
    match resource {
        "OP00" => Some(152818),
        "SZZC" => Some(240000),
        _ => None,
    }
}
pub fn frame_index(resource: &str, elapsed_ms: u64) -> usize {
    match resource {
        "OP00" => {
            (elapsed_ms.saturating_mul(30000) / 1001000).min(OPENING_COUNT as u64 - 1) as usize
        }
        "SZZC" => (elapsed_ms.saturating_mul(30) / 1000).min(MEMORY_COUNT as u64 - 1) as usize,
        _ => 0,
    }
}
pub fn texture(resource: &str, index: usize) -> Option<usize> {
    match resource {
        "OP00" if index < OPENING_COUNT => Some(start() + index),
        "SZZC" if index < MEMORY_COUNT => Some(start() + OPENING_COUNT + index),
        _ => None,
    }
}
pub fn frame(texture: usize) -> Option<(&'static str, usize)> {
    let i = texture.checked_sub(start())?;
    if i < OPENING_COUNT {
        Some(("OP00", i))
    } else if i < SLOTS {
        Some(("SZZC", i - OPENING_COUNT))
    } else {
        None
    }
}
pub fn frame_file(resource: &str, _: usize) -> &'static str {
    match resource {
        "OP00" => "mov/OP00_HIGH.wmv",
        "SZZC" => "mov/SZZC.omv",
        _ => "",
    }
}

pub const TV_ENDING: &str = "TV_ENDING";

/// The original frame cadence is 24000/1001 Hz. Held frames share a texture.
/// Each little-endian size consumes one JPEG from the banks, or repeats the previous frame.
pub struct TvEnding {
    pub pictures: Vec<&'static [u8]>,
    timeline: Vec<usize>,
}

impl TvEnding {
    pub fn picture_at(&self, elapsed_ms: u64) -> usize {
        let frame = elapsed_ms.saturating_mul(24) / 1001;
        self.timeline
            .get(frame as usize)
            .or_else(|| self.timeline.last())
            .copied()
            .unwrap_or(0)
    }

    fn parse(sizes: &[u8], mut banks: impl Iterator<Item = &'static [u8]>) -> Option<Self> {
        // A damaged index must never poison the process-wide LazyLock.
        if sizes.is_empty() || sizes.len() % 4 != 0 {
            return None;
        }
        let mut pictures = Vec::new();
        let mut timeline = Vec::with_capacity(sizes.len() / 4);
        let mut bytes: &[u8] = &[];
        for size in sizes.chunks_exact(4) {
            let size = u32::from_le_bytes(size.try_into().ok()?) as usize;
            if size > 0 {
                if bytes.is_empty() {
                    bytes = banks.next()?;
                }
                let (picture, remaining) = bytes.split_at_checked(size)?;
                pictures.push(picture);
                bytes = remaining;
            }
            // A zero is a hold, valid only after a real frame.
            timeline.push(pictures.len().checked_sub(1)?);
        }
        (bytes.is_empty() && banks.next().is_none()).then_some(Self { pictures, timeline })
    }
}

/// Validate dimensions before allocating a full pixel buffer or GPU texture.
pub fn decode_tv_frame(bytes: &[u8]) -> anyhow::Result<image::RgbaImage> {
    use image::ImageDecoder;
    let decoder = image::codecs::jpeg::JpegDecoder::new(std::io::Cursor::new(bytes))?;
    anyhow::ensure!(decoder.dimensions() == (1280, 720), "TV 动画画面尺寸不匹配");
    Ok(image::DynamicImage::from_decoder(decoder)?.into_rgba8())
}

pub static TV_FILM: std::sync::LazyLock<TvEnding> = std::sync::LazyLock::new(|| {
    let sizes = crate::assets::TV_ENDING_SIZES.get();
    let banks = crate::assets::TV_ENDING_BANKS.iter().map(|bytes|bytes.get());
    TvEnding::parse(sizes, banks).unwrap_or_else(|| {
        eprintln!("TV ending frame index is invalid; preserving soundtrack and captions");
        TvEnding {
            pictures: Vec::new(),
            timeline: Vec::new(),
        }
    })
});

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tv_bank_boundary_and_hold_keep_the_script_clock() {
        let film = TvEnding::parse(
            &[2, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0],
            [b"ab".as_slice(), b"c"].into_iter(),
        )
        .unwrap();
        assert_eq!(film.picture_at(42), 0);
        assert_eq!(film.picture_at(84), 1);
        assert_eq!(film.picture_at(u64::MAX), 1);
        assert_eq!(film.pictures[1], b"c");
    }

    #[test]
    fn invalid_or_mis_sized_tv_frames_are_rejected() {
        assert!(decode_tv_frame(b"broken").is_err());
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut jpeg)
            .encode(&[0, 0, 0], 1, 1, image::ExtendedColorType::Rgb8)
            .unwrap();
        assert!(decode_tv_frame(&jpeg).is_err());
    }

    #[test]
    fn damaged_tv_index_is_recoverable() {
        for sizes in [
            &[][..],
            &[1, 0, 0],
            &[0; 4],
            &[3, 0, 0, 0],
            &[1, 0, 0, 0],
            &[2, 0, 0, 0, 1, 0, 0, 0],
        ] {
            assert!(TvEnding::parse(sizes, std::iter::once(b"ab".as_slice())).is_none());
        }
        assert!(TvEnding::parse(&[1, 0, 0, 0], [b"a".as_slice(), b"b"].into_iter()).is_none());
        assert_eq!(
            TvEnding {
                pictures: vec![],
                timeline: vec![]
            }
            .picture_at(0),
            0
        );
    }
}
