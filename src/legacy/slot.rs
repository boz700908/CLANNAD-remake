//! One slot save (`0000.sav` … `0099.sav`).
//!
//! A slot begins with unencrypted UTF-16 title text, then the masked payload at a
//! fixed offset. The decoded buffer holds the current scene name, a line number,
//! and up to sixteen `2000`-element arrays. Older layout revisions ship only the
//! first eight arrays, so both shapes are accepted.

use super::lzss;
use anyhow::{ensure, Context, Result};
use std::path::Path;

/// Masked payload offset in this release.
const PAYLOAD_OFFSET: usize = 0x122c;
const ARRAY_LEN: usize = 2000;
const ARRAY_BYTES: usize = ARRAY_LEN * 4;
/// Distance between two consecutive block headers: a `count` word, the array, and
/// four bytes of padding. Measured on all 41 reference slots (1373 -> 9381).
const BLOCK_STRIDE: usize = ARRAY_BYTES + 8;

/// `F[]` carries the scene-local flags; the remake keeps them in the slot.
const LOCAL_ARRAY: usize = 5;
const MONTH_SLOT: usize = 1109;
const DAY_SLOT: usize = 1110;
const WEEKDAY_SLOT: usize = 1111;
const PATCH_SLOT: usize = 1119;

#[derive(Debug, Clone)]
pub struct Slot {
    /// `seenNNNN`, lower case.
    pub scene: String,
    /// Zero-based source line inside the scene.
    pub line: u32,
    /// `F[]` entry values.
    pub local: Vec<i32>,
    pub return_stack: Vec<usize>,
}

impl Slot {
    pub fn read(path: &Path, mask: &[u8; 256]) -> Result<Self> {
        let decoded = lzss::read(path, PAYLOAD_OFFSET, mask, &file_label(path))?;
        Self::parse(&decoded)
    }

    pub fn parse(decoded: &[u8]) -> Result<Self> {
        let arrays = array_positions(decoded)?;
        // The current bookmark precedes the live variable group. Later regions
        // contain scene tables, history and additional snapshot copies.
        let (scene, line) = locate_bookmark(&decoded[..arrays[0] - 4])?;
        let local = read_array(decoded, &arrays, LOCAL_ARRAY)?;
        let return_stack = super::export::saved_calls(decoded, &scene)?;
        Ok(Self {
            scene,
            line,
            local,
            return_stack,
        })
    }

    /// April/May day derived from the local flags, when the slot records one.
    pub fn day(&self) -> Option<i32> {
        let month = *self.local.get(MONTH_SLOT)?;
        let day = *self.local.get(DAY_SLOT)?;
        if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
            return None;
        }
        Some(month * 100 + day)
    }

    /// Remake review day ordinal: April stays 1..=30, May continues past 30.
    pub fn review_day(&self) -> Option<i32> {
        review_day(self.day()?)
    }

    pub fn weekday(&self) -> Option<i32> {
        self.local.get(WEEKDAY_SLOT).copied()
    }

    pub fn patch(&self) -> Option<i32> {
        self.local.get(PATCH_SLOT).copied()
    }
}

pub(crate) fn review_day(date: i32) -> Option<i32> {
    let day = date % 100;
    match (date / 100, day) {
        (4, 1..=30) => Some(day),
        (5, 1..=31) => Some(30 + day),
        _ => None,
    }
}

fn file_label(path: &Path) -> String {
    path.file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("槽位存档")
        .to_string()
}

/// Find the `(scene, line)` bookmark stored in the first non-array region.
pub(super) fn locate_bookmark(bytes: &[u8]) -> Result<(String, u32)> {
    let mut bookmark = None;
    for record in bytes.windows(24) {
        if record[..4] != 8u32.to_le_bytes() {
            continue;
        }
        let units: Vec<_> = record[4..20]
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        let Ok(name) = String::from_utf16(&units) else {
            continue;
        };
        if name.len() == 8
            && name.starts_with("seen")
            && name[4..].chars().all(|c| c.is_ascii_digit())
        {
            let line = u32::from_le_bytes(record[20..24].try_into().unwrap());
            ensure!(line < 100_000, "槽位存档的剧情行号超出范围");
            let candidate = (name, line);
            ensure!(
                bookmark
                    .as_ref()
                    .is_none_or(|previous| previous == &candidate),
                "槽位存档的当前区域包含多个不同书签，无法确认剧情位置"
            );
            bookmark = Some(candidate);
        }
    }
    bookmark.context("槽位存档的当前区域没有找到 seenNNNN 书签")
}

/// Read one `2000 × i32` array by its ordinal inside the payload.
fn read_array(bytes: &[u8], arrays: &[usize], ordinal: usize) -> Result<Vec<i32>> {
    ensure!(
        ordinal < arrays.len(),
        "槽位存档只包含 {} 个数组，缺少第 {ordinal} 个",
        arrays.len()
    );
    let start = arrays[ordinal];
    ensure!(start + ARRAY_BYTES <= bytes.len(), "数组越界");
    Ok((0..ARRAY_LEN)
        .map(|i| {
            let at = start + i * 4;
            i32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
        })
        .collect())
}

/// Data offsets of the array group.
///
/// Each block is `count: u32 = 2000` followed by 2000 `i32` values, and blocks
/// follow each other exactly [`BLOCK_STRIDE`] bytes apart. A file can hold two
/// copies of the group; the first group is live. Never choose a later copy by
/// its length or accept a truncated group merely because F[] is present.
fn array_positions(bytes: &[u8]) -> Result<Vec<usize>> {
    let marker = (ARRAY_LEN as u32).to_le_bytes();
    let mut live: Option<Vec<usize>> = None;
    let mut at = 0usize;
    while at + 4 + ARRAY_BYTES <= bytes.len() {
        if bytes[at..at + 4] != marker {
            at += 1;
            continue;
        }
        let mut chain = Vec::new();
        let mut next = at;
        while next + 4 <= bytes.len() && bytes[next..next + 4] == marker {
            ensure!(chain.len() < 16, "槽位存档的变量数组超过已支持的 16 组");
            ensure!(
                next + 4 + ARRAY_BYTES <= bytes.len(),
                "槽位存档的变量数组被截断"
            );
            chain.push(next + 4);
            next += BLOCK_STRIDE;
        }
        // A lone integer 2000 in other metadata is not a variable-group header.
        if chain.len() < 2 {
            at += 1;
            continue;
        }
        ensure!(
            matches!(chain.len(), 8 | 16),
            "槽位存档含 {} 组变量数组，仅支持完整的 8／16 组布局",
            chain.len()
        );
        if let Some(first) = &live {
            ensure!(
                first.len() == chain.len(),
                "槽位存档混用了不同的变量布局，无法确认数据副本"
            );
        } else {
            live = Some(chain);
        }
        // Skip values inside the group so a value of 2000 cannot become a header.
        at = next - 4;
    }
    live.context("槽位存档没有完整的 8／16 组变量数组")
}
