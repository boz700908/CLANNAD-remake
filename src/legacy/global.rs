//! `global.sav`: account-wide progress shared by every slot.

use super::lzss;
use anyhow::{ensure, Context, Result};
use std::collections::BTreeMap;
use std::path::Path;

/// Masked payload starts after a 12-byte header in the Chinese Steam release.
const PAYLOAD_OFFSET: usize = 12;
const STRING_COUNT: usize = 702;
const CG_COUNT: usize = 1000;
const BGM_COUNT: usize = 51;

/// Offset of the first (end offset, entry count) pair.
const FIRST_TABLE: usize = 8;

/// Size of the `g[]` story-flag array.
const GLOBAL_SLOT_CAPACITY: usize = 2000;

#[derive(Debug, Clone, Default)]
pub struct Global {
    /// `g[0..2000]` story flags.
    pub g: Vec<i32>,
    /// `cg_table[0..1000]` indexed by `mode.cgm` flag numbers.
    pub cg: Vec<i32>,
    /// `bgm_table[0..51]` indexed by `Gameexe.ini` `#BGM.NNN` order.
    pub bgm: Vec<i32>,
    /// The non-empty character-name strings (family name, given name).
    pub names: Vec<String>,
}

impl Global {
    pub fn read(path: &Path, mask: &[u8; 256]) -> Result<Self> {
        let decoded = lzss::read(path, PAYLOAD_OFFSET, mask, "global.sav")?;
        Self::parse(&decoded)
    }

    pub fn parse(decoded: &[u8]) -> Result<Self> {
        let tables = Tables::parse(decoded)?;
        let g = read_ints(tables.g);
        let cg = read_ints(tables.cg);
        let bgm = read_ints(tables.bgm);
        let names = read_strings(tables.names, STRING_COUNT)?;
        Ok(Self {
            g,
            cg,
            bgm,
            names: names.into_iter().filter(|name| !name.is_empty()).collect(),
        })
    }

    /// Values for the indices the remake exposes as permanent story flags.
    pub fn flags(&self, mapping: &BTreeMap<String, i32>) -> BTreeMap<String, i32> {
        let mut out = BTreeMap::new();
        for (name, &index) in mapping {
            let Ok(index) = usize::try_from(index) else {
                continue;
            };
            if let Some(&value) = self.g.get(index) {
                if value != 0 {
                    out.insert(name.clone(), value);
                }
            }
        }
        out
    }
}

/// Tables are length-delimited. The third variable bank and the UTF-16 names
/// have variable byte lengths, so the later tables need not be word-aligned.
struct Tables<'a> {
    g: &'a [u8],
    names: &'a [u8],
    cg: &'a [u8],
    bgm: &'a [u8],
}

impl<'a> Tables<'a> {
    fn parse(decoded: &'a [u8]) -> Result<Self> {
        fn take<'b>(decoded: &'b [u8], at: &mut usize, count: usize) -> Result<&'b [u8]> {
            let cursor = *at;
            let header = decoded
                .get(cursor..)
                .and_then(|tail| tail.get(..8))
                .context("global.sav 缺少表头")?;
            let end = u32::from_le_bytes(header[..4].try_into().unwrap()) as usize;
            let entries = u32::from_le_bytes(header[4..].try_into().unwrap()) as usize;
            ensure!(
                entries == count,
                "global.sav 表项数异常，期望 {count}，实际 {entries}"
            );
            let body = decoded
                .get(cursor + 8..end)
                .context("global.sav 表范围无效")?;
            ensure!(body.len() >= count * 4, "global.sav 表数据被截断");
            *at = end;
            Ok(body)
        }

        let mut cursor = FIRST_TABLE;
        let bank_bytes = GLOBAL_SLOT_CAPACITY * 4;
        let g = take(decoded, &mut cursor, GLOBAL_SLOT_CAPACITY)?;
        take(decoded, &mut cursor, GLOBAL_SLOT_CAPACITY)?;
        take(decoded, &mut cursor, GLOBAL_SLOT_CAPACITY)?;
        let names = take(decoded, &mut cursor, STRING_COUNT)?;
        // A single reserved word separates the names and the CG header.
        cursor = cursor.checked_add(4).context("global.sav 表偏移溢出")?;
        let cg = take(decoded, &mut cursor, CG_COUNT)?;
        let bgm = take(decoded, &mut cursor, BGM_COUNT)?;
        ensure!(
            g.len() == bank_bytes && cg.len() == CG_COUNT * 4 && bgm.len() == BGM_COUNT * 4,
            "global.sav 整数表大小异常"
        );
        Ok(Self { g, names, cg, bgm })
    }
}

fn read_ints(bytes: &[u8]) -> Vec<i32> {
    bytes
        .chunks_exact(4)
        .map(|word| i32::from_le_bytes(word.try_into().unwrap()))
        .collect()
}

fn read_strings(bytes: &[u8], count: usize) -> Result<Vec<String>> {
    let mut cursor = 0;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        ensure!(cursor + 4 <= bytes.len(), "字符串表被截断");
        let length = u32::from_le_bytes(bytes[cursor..cursor + 4].try_into().unwrap()) as usize;
        cursor += 4;
        let end = length
            .checked_mul(2)
            .and_then(|len| cursor.checked_add(len))
            .context("字符串长度溢出")?;
        ensure!(end <= bytes.len(), "字符串表越界");
        let units: Vec<u16> = bytes[cursor..end]
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        out.push(String::from_utf16(&units).context("字符串表含无效 UTF-16")?);
        cursor = end;
    }
    ensure!(cursor == bytes.len(), "字符串表长度不符");
    Ok(out)
}

/// Achievement ids carried by `g[100..=121]`, plus the counter stored at `g[122]`.
pub fn achievement_bits(global: &Global) -> Result<(Vec<u8>, usize)> {
    let slice = global.g.get(100..123).context("g[] 长度不足以容纳成就位")?;
    // `g[100]` is not an achievement slot: achievement `N` lives in `g[100 + N]`,
    // so the id equals the offset from `g[100]`. Reading one slot late dropped
    // the prologue achievement and invented a 23rd one.
    let unlocked: Vec<u8> = slice
        .iter()
        .enumerate()
        .skip(1)
        .filter(|(_, value)| **value != 0)
        .map(|(offset, _)| offset as u8)
        .collect();
    let count = unlocked.len();
    Ok((unlocked, count))
}

/// Reject archives whose decoded size cannot hold the documented layout.
pub fn validate(decoded: &[u8]) -> Result<()> {
    Tables::parse(decoded).map(|_| ())
}

/// Replace the three fixed-size banks without changing the offsets of the
/// edition-dependent name tables.
pub(crate) fn encode_banks(decoded: &mut [u8], values: &Global) -> Result<()> {
    let tables = Tables::parse(decoded)?;
    let offsets = [tables.g, tables.cg, tables.bgm].map(|bank| {
        (
            bank.as_ptr() as usize - decoded.as_ptr() as usize,
            bank.len(),
        )
    });
    for ((offset, size), bank) in offsets
        .into_iter()
        .zip([&values.g, &values.cg, &values.bgm])
    {
        ensure!(size == bank.len() * 4, "全局进度表大小不匹配");
        for (bytes, value) in decoded[offset..offset + size].chunks_exact_mut(4).zip(bank) {
            bytes.copy_from_slice(&value.to_le_bytes());
        }
    }
    Ok(())
}
