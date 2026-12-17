//! Timing and virtual texture slots only. Frames come from local media at playback.
use crate::asset_data::{self, AssetSlice};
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
/// Frames stay as file slices rather than mapped bytes so a low-memory device
/// only reads the frame it is about to decode.
pub struct TvEnding {
    pub pictures: Vec<AssetSlice>,
    timeline: Vec<usize>,
}

impl TvEnding {
    pub fn picture_at(&self, elapsed_ms: u64) -> usize {
        let frame = elapsed_ms.saturating_mul(24) / 1001;
        self.timeline.get(frame as usize).or_else(|| self.timeline.last()).copied().unwrap_or(0)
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
    load_tv_film().unwrap_or_else(|| {
        eprintln!("TV ending frame index is invalid; preserving soundtrack and captions");
        TvEnding {
            pictures: Vec::new(),
            timeline: Vec::new(),
        }
    })
});

fn load_tv_film() -> Option<TvEnding> {
    #[cfg(target_os = "ios")]
    let sizes = asset_data::tv_frame_sizes();
    #[cfg(not(target_os = "ios"))]
    let sizes = asset_data::load(crate::assets::TV_ENDING_SIZES).ok()?;
    if sizes.is_empty() || sizes.len() % 4 != 0 { return None; }
    let mut pictures = Vec::new();
    let mut timeline = Vec::with_capacity(sizes.len()/4);
    let mut banks = crate::assets::TV_ENDING_BANKS.iter().copied();
    let mut bank: Option<(crate::asset_data::AssetData, usize, usize)> = None;
    for size in sizes.chunks_exact(4) {
        let size = u32::from_le_bytes(size.try_into().ok()?) as usize;
        if size > 0 {
            let (data, offset, length) = match bank {
                Some((data, offset, length)) if offset < length => (data, offset, length),
                _ => {
                    let data = banks.next()?;
                    (data, 0, asset_data::size(data))
                }
            };
            let end = offset.checked_add(size)?;
            if end > length { return None; }
            pictures.push(AssetSlice::new(data, offset, size).ok()?);
            bank = Some((data, end, length));
        }
        timeline.push(pictures.len().checked_sub(1)?);
    }
    (bank.is_some_and(|(_,offset,length)| offset == length) && banks.next().is_none())
        .then_some(TvEnding {pictures,timeline})
}
