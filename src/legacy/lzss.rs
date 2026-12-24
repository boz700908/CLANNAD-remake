//! Siglus LZSS container decoding.
//!
//! Every payload is masked with the engine's 256-byte table and then a header of
//! `(compressed_size, original_size)` precedes an LZSS stream whose flag byte is
//! read least-significant bit first.

use anyhow::{ensure, Context, Result};
use std::io::Read;
use std::path::Path;

/// Generous bounds for supported saves (observed slot payloads are below 1 MiB).
pub const MAX_DECODED_BYTES: usize = 64 * 1024 * 1024;
const MAX_ENCODED_BYTES: usize = MAX_DECODED_BYTES + MAX_DECODED_BYTES / 8 + 16;

pub(crate) fn read_file(path: &Path, maximum: usize) -> Result<Vec<u8>> {
    let file = std::fs::File::open(path).with_context(|| format!("无法读取 {}", path.display()))?;
    let mut bytes = Vec::new();
    file.take(maximum as u64 + 1)
        .read_to_end(&mut bytes)
        .with_context(|| format!("无法读取 {}", path.display()))?;
    ensure!(
        bytes.len() <= maximum,
        "{} 超出支持的文件大小上限",
        path.display()
    );
    Ok(bytes)
}

pub(crate) fn read(path: &Path, offset: usize, mask: &[u8; 256], name: &str) -> Result<Vec<u8>> {
    let maximum = offset
        .checked_add(MAX_ENCODED_BYTES)
        .context("存档偏移无效")?;
    let bytes = read_file(path, maximum)?;
    container(&bytes, offset, mask, name)
}

/// XOR `bytes` with the 256-byte table, wrapping every 256 bytes.
pub fn unmask(bytes: &[u8], mask: &[u8; 256]) -> Vec<u8> {
    bytes
        .iter()
        .enumerate()
        .map(|(i, &b)| b ^ mask[i % 256])
        .collect()
}

/// Decode a Siglus LZSS stream, returning at most `expected` bytes.
///
/// A zero back-reference distance terminates the stream after the declared output.
pub fn decompress(bytes: &[u8], expected: usize) -> Result<Vec<u8>> {
    ensure!(expected <= MAX_DECODED_BYTES, "解压大小超出支持的上限");
    let mut out = Vec::with_capacity(expected.min(1 << 20));
    let mut i = 0usize;
    while i < bytes.len() && out.len() < expected {
        let flags = bytes[i];
        i += 1;
        for bit in 0..8 {
            if i >= bytes.len() || out.len() >= expected {
                break;
            }
            if flags >> bit & 1 == 1 {
                out.push(bytes[i]);
                i += 1;
                continue;
            }
            ensure!(i + 1 < bytes.len(), "LZSS 回溯标记被截断");
            let word = u16::from_le_bytes([bytes[i], bytes[i + 1]]);
            i += 2;
            let distance = usize::from(word >> 4);
            let length = usize::from(word & 0xF) + 2;
            if distance == 0 {
                ensure!(out.len() == expected, "LZSS 数据提前结束");
                return Ok(out);
            }
            ensure!(
                distance <= out.len(),
                "LZSS 回溯距离越界（{distance} > {}）",
                out.len()
            );
            ensure!(
                length <= expected - out.len(),
                "LZSS 回溯超出声明的解压长度"
            );
            let start = out.len() - distance;
            for k in 0..length {
                let byte = out[start + k];
                out.push(byte);
            }
        }
    }
    ensure!(out.len() == expected, "LZSS 数据被截断，解压长度不足");
    Ok(out)
}

/// A masked Siglus container: read the header, then the LZSS payload.
///
/// `offset` is where the masked payload starts inside the file.
pub fn container(bytes: &[u8], offset: usize, mask: &[u8; 256], name: &str) -> Result<Vec<u8>> {
    let payload = bytes
        .get(offset..)
        .context(format!("{name} 的载荷偏移超出文件长度"))?;
    ensure!(payload.len() >= 8, "{name} 的载荷过短");
    ensure!(
        payload.len() <= MAX_ENCODED_BYTES,
        "{name} 的压缩载荷超出上限"
    );
    let header = unmask(&payload[..8], mask);
    let compressed = u32::from_le_bytes(header[0..4].try_into().unwrap()) as usize;
    let original = u32::from_le_bytes(header[4..8].try_into().unwrap()) as usize;
    ensure!(compressed > 8 && original > 0, "{name} 的压缩头无效");
    ensure!(
        compressed == payload.len(),
        "{name} 的压缩长度不符：声明 {compressed}，实际 {}",
        payload.len()
    );
    ensure!(original <= MAX_DECODED_BYTES, "{name} 的解压大小超出上限");
    let masked = unmask(payload, mask);
    let decoded = decompress(&masked[8..], original)?;
    ensure!(
        decoded.len() == original,
        "{name} 解压长度不符：期望 {original}，实际 {}",
        decoded.len()
    );
    Ok(decoded)
}

#[cfg(test)]
mod tests {
    #[test]
    fn oversized_files_are_rejected_by_the_bounded_reader() {
        let path = std::env::temp_dir().join(format!(
            "clannad-bounded-read-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::write(&path, [0; 32]).unwrap();
        assert!(super::read_file(&path, 16).is_err());
        assert_eq!(super::read_file(&path, 32).unwrap().len(), 32);
        std::fs::remove_file(path).unwrap();
    }
}

/// Encode short matches in a 4095-byte sliding window. Positions are relative
/// to the decoded output, so overlapping runs (including zero fills) are legal.
pub(crate) fn encode(mut header: Vec<u8>, raw: &[u8], mask: &[u8; 256]) -> Result<Vec<u8>> {
    ensure!(
        !raw.is_empty() && raw.len() <= MAX_DECODED_BYTES,
        "存档大小不受支持"
    );
    let mut packed = vec![0; 8];
    let mut last = vec![usize::MAX; 65536];
    let mut i = 0;
    while i < raw.len() {
        let flag = packed.len();
        packed.push(0);
        for bit in 0..8 {
            if i >= raw.len() {
                break;
            }
            let mut len = 1;
            if i + 1 < raw.len() {
                let hash = u16::from_le_bytes([raw[i], raw[i + 1]]) as usize;
                let prev = std::mem::replace(&mut last[hash], i);
                if prev < i && i - prev <= 4095 {
                    len = 2;
                    while len < 17 && i + len < raw.len() && raw[i + len] == raw[prev + len] {
                        len += 1;
                    }
                    let token = (((i - prev) << 4) | (len - 2)) as u16;
                    packed.extend(token.to_le_bytes());
                }
            }
            if len == 1 {
                packed[flag] |= 1 << bit;
                packed.push(raw[i]);
            }
            i += len;
        }
    }
    let size = (packed.len() as u32).to_le_bytes();
    packed[..4].copy_from_slice(&size);
    packed[4..8].copy_from_slice(&(raw.len() as u32).to_le_bytes());
    let offset = if header.len() == 16 {
        8
    } else {
        header.len() - 4
    };
    header[offset..offset + 4].copy_from_slice(&size);
    header.extend(unmask(&packed, mask));
    Ok(header)
}

#[test]
fn save_writer_round_trips_overlaps_and_partial_groups() {
    let mask = std::array::from_fn(|i| i as u8);
    for size in [1, 7, 8, 9, 17, 32, 255, 256, 512, 4096, 65536] {
        let mut bytes: Vec<_> = (0..size).map(|i| (i * 17 % 251) as u8).collect();
        bytes.resize(size * 3, 0);
        for n in [12, 16, 0x122c] {
            let encoded = encode(vec![0; n], &bytes, &mask).unwrap();
            assert_eq!(container(&encoded, n, &mask, "test").unwrap(), bytes);
        }
    }
}
