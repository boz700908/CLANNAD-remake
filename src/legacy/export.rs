//! Steam ZH writer. All edition-specific tables come from the player's own
//! installation. Never edit a template on disk or copy its previous bookmarks.
use crate::{cg, global, lzss, read_flags::ReadFlags, slot::Slot, tables, Source};
use anyhow::{ensure, Context, Result};
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
    path::Path,
};

fn word(bytes: &[u8], pos: usize) -> Result<usize> {
    Ok(u32::from_le_bytes(
        bytes
            .get(pos..pos + 4)
            .context("原版存档数据被截断")?
            .try_into()
            .unwrap(),
    ) as usize)
}
fn put(bytes: &mut [u8], pos: usize, n: i32) {
    bytes[pos..pos + 4].copy_from_slice(&n.to_le_bytes());
}
fn end_string(b: &[u8], pos: usize) -> Result<usize> {
    let n = word(b, pos)?;
    ensure!(
        n <= 65535 && pos + 4 + n * 2 <= b.len(),
        "原版字符串长度异常"
    );
    Ok(pos + 4 + n * 2)
}
fn string(text: &str) -> Vec<u8> {
    let mut data = (text.encode_utf16().count() as u32).to_le_bytes().to_vec();
    data.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
    data
}
fn template(path: &Path, size: usize, mask: &[u8; 256]) -> Result<(Vec<u8>, Vec<u8>)> {
    let bytes = lzss::read_file(path, 8 << 20)?;
    let raw = lzss::container(&bytes, size, mask, "原版存档")?;
    Ok((bytes[..size].to_vec(), raw))
}

#[derive(Default, Clone)]
pub struct Progress {
    pub flags: BTreeMap<String, i32>,
    pub achievements: BTreeSet<u8>,
    pub cg: BTreeSet<String>,
    pub music: BTreeSet<String>,
    pub read: BTreeSet<String>,
}

pub fn global_save(source: &Source, progress: &Progress) -> Result<Vec<u8>> {
    let (header, mut raw) = template(&source.global_sav(), 12, &source.mask)?;
    ensure!(word(&header, 0)? == 2, "不支持该版本的 global.sav");
    let mut data = global::Global::parse(&raw)?;
    data.g.fill(0);
    data.cg.fill(0);
    data.bgm.fill(0);
    for (name, idx) in tables::global_slots()? {
        if let Some(value) = progress.flags.get(&name) {
            data.g[idx as usize] = *value;
        }
    }
    for row in tables::achievements() {
        if progress.achievements.contains(&row.id) {
            data.g[100 + row.id as usize] = 1;
            data.g[123] += 1;
        }
    }
    if !progress.cg.is_empty() || !progress.music.is_empty() || data.g[123] != 0 {
        data.g[1007] = 1;
        data.g[1008] = 1;
    }
    if !progress.cg.is_empty() {
        for entry in cg::read(&source.cg_table(), &source.mask)? {
            if progress.cg.contains(&entry.name) {
                *data
                    .cg
                    .get_mut(entry.flag)
                    .context("原版 CG 索引超出范围")? = 1;
            }
        }
    }
    for item in tables::music() {
        if item
            .theme
            .as_ref()
            .is_some_and(|theme| progress.music.contains(theme))
        {
            data.bgm[item.index] = 1;
        }
    }
    global::encode_banks(&mut raw, &data)?;
    lzss::encode(header, &raw, &source.mask)
}

pub fn read_save(source: &Source, nodes: &BTreeSet<String>) -> Result<(Vec<u8>, usize)> {
    let (header, mut raw) = template(&source.read_sav(), 16, &source.mask)?;
    let index = ReadFlags::parse(&raw)?;
    ensure!(
        word(&header, 12)? == index.scene_count(),
        "已读记录表不完整"
    );
    let mut pos = 0;
    let mut ranges = BTreeMap::new();
    for _ in 0..index.scene_count() {
        let end = end_string(&raw, pos)?;
        let name = String::from_utf16(
            &raw[pos + 4..end]
                .chunks_exact(2)
                .map(|x| u16::from_le_bytes([x[0], x[1]]))
                .collect::<Vec<_>>(),
        )?
        .to_ascii_lowercase();
        let size = word(&raw, end)?;
        pos = end + 4 + size;
        raw.get_mut(end + 4..pos)
            .context("已读记录长度无效")?
            .fill(0);
        ranges.insert(name, end + 4..pos);
    }
    ensure!(pos == raw.len(), "不支持此版本的已读记录");
    let mut written = 0;
    for node in nodes {
        let Some(book) = tables::bookmark(node) else {
            continue;
        };
        if let Some(r) = ranges.get(book.scene) {
            if let Some(byte) = raw[r.clone()].get_mut(book.line as usize / 8) {
                *byte |= 1 << (book.line % 8);
                written += 1;
            }
        }
    }
    Ok((lzss::encode(header, &raw, &source.mask)?, written))
}

/// The original engine addresses each actor by identity, not drawing order.
/// Changing a pose later replaces that same object.
#[derive(Debug)]
pub struct Portrait {
    pub resource: String,
    pub x: i32,
    pub alpha: u8,
    layer: usize,
}

impl Portrait {
    pub fn new(resource: &str, x: i32, alpha: u8) -> Result<Self> {
        const CHARACTERS: [&str; 20] = [
            "ak", "bt", "fu", "ko", "kp", "kt", "ky", "me", "ms", "ng", "ny", "ry", "sh", "si",
            "sn", "tm", "ts", "us", "yk", "ys",
        ];
        let resource = resource.to_ascii_lowercase();
        let code = resource.strip_prefix("cg").and_then(|id| id.get(..2));
        let index = CHARACTERS
            .iter()
            .position(|&id| Some(id) == code)
            .context("无法确定原版角色图层")?;
        ensure!(x.unsigned_abs() <= 2560, "立绘位置异常");
        Ok(Self {
            resource,
            x,
            alpha,
            layer: 10 + index,
        })
    }

    pub fn validate_group(group: &[Self]) -> Result<()> {
        ensure!(group.len() <= 3, "原版最多同时记录三名角色");
        for (i, portrait) in group.iter().enumerate() {
            ensure!(
                !group[..i].iter().any(|other| other.layer == portrait.layer),
                "同一角色有多张立绘，无法确定原版图层"
            );
        }
        Ok(())
    }
}

pub struct Position {
    pub book: tables::Bookmark,
    pub stamp: [i32; 8],
    pub title: String,
    pub text: String,
    pub flags: BTreeMap<String, i32>,
    pub background: String,
    pub portraits: Vec<Portrait>,
    pub return_stack: Vec<usize>,
    pub music: String,
    pub calendar: Option<String>,
}

const SLOT_HEADER: usize = 0x122c;
const TITLE: usize = 710;
const BANK_SIZE: usize = 8008;
const OBJECT_SIZE: usize = 599;
const OBJECT_COUNT: usize = 101;
const FRAME: usize = 1958;
const CALL_FRAME: usize = 448;
const SYSTEM_DEPTH: usize = 4;

fn bookmark_bytes(scene: &str, line: u32, ip: u32) -> Vec<u8> {
    let mut bytes = string(scene);
    bytes.extend(line.to_le_bytes());
    bytes.extend(ip.to_le_bytes());
    bytes
}

fn append_calls(b: &mut Vec<u8>, stack: usize, save: &Position) -> Result<()> {
    let calls = tables::return_sites(&save.return_stack, save.book.scene)?;
    put(b, stack, (SYSTEM_DEPTH + calls.len()) as i32);
    for call in calls {
        // FARCALL expects an integer result. Two empty local banks hold
        // 50 integers and 50 strings. These sites take no local arguments.
        let start = b.len();
        put(b, start - 4, 10);
        b.extend(bookmark_bytes(&call.caller, call.line, call.ip));
        b.resize(start + CALL_FRAME, 0);
        for (offset, value) in [(28, 50), (232, 50), (440, 2)] {
            put(b, start + offset, value);
        }
    }
    Ok(())
}

/// Older editions still use the importer's normal route replay. Restore exact
/// return sites only for a complete chain of recognized Steam Chinese frames.
pub(crate) fn saved_calls(raw: &[u8], scene: &str) -> Result<Vec<usize>> {
    // Some older import-only layouts don't have Steam's frame table.
    // Once recognized, however, never silently replace an unknown caller
    // with the one the review route happens to take.
    let Ok((body, _)) = slot_body(raw) else {
        return Ok(Vec::new());
    };
    let Ok(layout) = Layout::parse(body) else {
        return Ok(Vec::new());
    };
    let depth = word(body, layout.stack)? - SYSTEM_DEPTH;
    let mut calls = Vec::with_capacity(depth);
    for n in 0..depth {
        let at = layout.stack + FRAME + n * CALL_FRAME;
        let (caller, line) = crate::slot::locate_bookmark(&body[at..at + 24])?;
        let ip = word(body, at + 24)? as u32;
        let cursor = tables::return_cursor(&caller, line, ip).context("无法确定返回点")?;
        calls.push(cursor);
    }
    tables::return_sites(&calls, scene)?;
    Ok(calls)
}

fn slot_body(raw: &[u8]) -> Result<(&[u8], usize)> {
    let mut pos = 14;
    for _ in 0..5 {
        pos = end_string(raw, pos)?;
    }
    let end = pos + 4 + word(raw, pos)?;
    Ok((raw.get(pos + 4..end).context("原版存档缺失剧情数据")?, end))
}

/// Absolute offsets are relative to the inner stream. Walk the declared
/// tables, including the nested window records, before changing any lengths.
struct Layout {
    ends: Vec<usize>,
    banks: usize,
    strings: Range<usize>,
    objects: Range<usize>,
    empty: Range<usize>,
    music: Range<usize>,
    stack: usize,
    scenes: Vec<String>,
}
fn table(b: &[u8], ends: &mut Vec<usize>, at: usize, count: usize) -> Result<usize> {
    let end = word(b, at)?;
    ensure!(
        word(b, at + 4)? == count && end >= at + 8 && end <= b.len(),
        "不支持的存档表结构 ({count})"
    );
    ends.push(at);
    Ok(end)
}

impl Layout {
    fn parse(b: &[u8]) -> Result<Self> {
        ensure!(word(b, 0)? == 8, "无效的剧情位置");
        let mut ends = vec![];
        let banks = end_string(b, TITLE)? + 553;
        let mut pos = banks;
        for _ in 0..7 {
            let end = table(b, &mut ends, pos, 2000)?;
            ensure!(end - pos == BANK_SIZE, "原版变量表长度不符");
            pos = end;
        }
        let strings = pos + 8..table(b, &mut ends, pos, 2000)?;
        pos = table(b, &mut ends, strings.end + 12, 702)?;
        pos = table(b, &mut ends, pos, 9)?;
        ensure!(word(b, pos)? == 228, "版本不兼容，场景数量不符");
        pos += 4;
        let mut scenes = Vec::new();
        for _ in 0..228 {
            let end = end_string(b, pos)?;
            scenes.push(
                String::from_utf16(
                    &b[pos + 4..end]
                        .chunks_exact(2)
                        .map(|p| u16::from_le_bytes([p[0], p[1]]))
                        .collect::<Vec<_>>(),
                )?
                .to_ascii_lowercase(),
            );
            pos = end;
            pos = table(b, &mut ends, pos, word(b, pos + 4)?)?;
        }
        pos = table(b, &mut ends, pos, 16)? + 106;
        for _ in 0..4 {
            pos = table(b, &mut ends, pos, 16)?;
        }
        let empty = pos + 8..pos + 8 + OBJECT_SIZE;
        let mut objects = 0..0;
        for layer in 0..2 {
            objects = pos + 8..table(b, &mut ends, pos, OBJECT_COUNT)?;
            ensure!(
                objects.len() >= OBJECT_SIZE * OBJECT_COUNT,
                "图层记录不完整"
            );
            if layer == 0 {
                ensure!(
                    objects.len() == OBJECT_SIZE * OBJECT_COUNT
                        && word(b, empty.start)? == 0
                        && word(b, empty.start + 516)? == 0
                        && word(b, empty.start + 36)? == 12,
                    "请在原版普通对白处保存，暂不支持特效画面模板"
                );
            }
            let win = objects.end;
            let end = table(b, &mut ends, win, 11)?;
            let before = ends.len();
            for at in win + 8..end.saturating_sub(606) {
                if word(b, at)? == at + 607 && word(b, at + 4)? == 1 {
                    ends.push(at);
                }
            }
            ensure!(ends.len() - before == 44, "原版窗口记录不匹配");
            pos = end + 134;
            for n in [10, 4, 16, if layer == 0 { 16 } else { 4 }] {
                pos = table(b, &mut ends, pos, n)?;
            }
        }
        pos = table(b, &mut ends, pos + 16, 16)?;
        let music = pos..end_string(b, pos)?;
        pos = table(b, &mut ends, music.end + 18, 16)? + 8;
        pos = table(b, &mut ends, pos, 16)?;
        let stack = table(b, &mut ends, pos, 4)?;
        let depth = word(b, stack)?;
        ensure!(
            (SYSTEM_DEPTH..=SYSTEM_DEPTH + 8).contains(&depth),
            "不支持的原版调用层数"
        );
        let current = stack + FRAME + (depth - SYSTEM_DEPTH) * CALL_FRAME;
        ensure!(
            word(b, 578)? == SYSTEM_DEPTH
                && current + 28 <= b.len()
                && word(b, current)? == 8
                && b[..20] == b[current..current + 20],
            "原版剧情调用记录不匹配"
        );
        for at in (stack + FRAME..current).step_by(CALL_FRAME) {
            ensure!(
                word(b, at)? == 8
                    && word(b, at + 28)? == 50
                    && word(b, at + 232)? == 50
                    && word(b, at + 440)? == 2,
                "不支持的原版返回记录"
            );
        }
        Ok(Self {
            ends,
            banks,
            strings,
            objects,
            empty,
            music,
            stack,
            scenes,
        })
    }

    fn rebuild(&self, mut b: Vec<u8>, save: &Position) -> Result<Vec<u8>> {
        let book = save.book;
        ensure!(
            book.ip != 0 && book.scene.len() == 8 && book.scene.is_ascii(),
            "未找到唯一的原版剧情位置"
        );
        book.validate_route(&save.flags)?;
        Portrait::validate_group(&save.portraits)?;
        let bookmark = bookmark_bytes(book.scene, book.line, book.ip);
        b[..28].copy_from_slice(&bookmark);
        // The opaque engine block before TITLE includes the active stack depth.
        // Reset only the typed variable banks.
        for bank in 0..7 {
            let base = self.banks + bank * BANK_SIZE + 8;
            b[base..base + 8000].fill(0);
        }
        let a = self.banks + 8;
        for (i, v) in [
            (8, 1),
            (606, -1),
            (607, 1600),
            (608, book.line.saturating_sub(1) as i32),
        ] {
            put(&mut b, a + i * 4, v);
        }
        let f = a + 5 * BANK_SIZE;
        put(&mut b, f + 1014 * 4, 1);
        put(&mut b, f + 1015 * 4, 300);
        for (name, v) in &save.flags {
            if let Some(i @ 0..=1999) = tables::local_slot(name) {
                put(&mut b, f + i as usize * 4, *v);
            }
        }
        let date = format!(
            "{}{:02}{:02}",
            if save.flags.get("@編目") == Some(&1) {
                'b'
            } else {
                'a'
            },
            save.flags.get("@日付月").unwrap_or(&4),
            save.flags.get("@日付日").unwrap_or(&14)
        );
        let label = format!("SCL{date}");
        let mut strings = vec![];
        for i in 0..2000 {
            strings.extend(string(match i {
                0 => &label,
                1 => &date,
                110 => book.scene,
                1000 => &save.background,
                1001..=1003 => save
                    .portraits
                    .get(i - 1001)
                    .map(|p| p.resource.as_str())
                    .unwrap_or("none"),
                1004 => save.calendar.as_deref().unwrap_or(""),
                _ => "",
            }));
        }
        let mut objects = vec![];
        for i in 0..OBJECT_COUNT {
            let mut obj = b[self.empty.clone()].to_vec();
            let name = match i {
                0 => {
                    put(&mut obj, 160, -10);
                    Some(&save.background)
                }
                100 => save.calendar.as_ref(),
                _ => save.portraits.iter().find(|p| p.layer == i).map(|p| {
                    put(&mut obj, 8, 1);
                    put(&mut obj, 176, p.x);
                    put(&mut obj, 368, p.alpha.into());
                    put(&mut obj, 464, 10);
                    &p.resource
                }),
            };
            if let Some(name) = name {
                put(&mut obj, 0, 2);
                put(&mut obj, 4, i32::from(i != 100));
                put(&mut obj, 108, 1);
                if i == 100 {
                    put(&mut obj, 176, -36);
                    put(&mut obj, 184, -36);
                }
                obj.splice(516..520, string(name));
            }
            objects.extend(obj);
        }
        // Standard three system frames followed by the target scene. Never
        // inherit the template's dialogue log, rollback chain or previous date.
        b.truncate(self.stack + FRAME);
        put(&mut b, self.stack + FRAME - 4, 0);
        append_calls(&mut b, self.stack, save)?;
        b.extend(bookmark);
        // The original reader requires at least one history item, even on
        // the first line. Use a neutral date marker, never the template's log.
        let scene_index = self
            .scenes
            .iter()
            .position(|name| name == book.scene)
            .context("原版场景表缺失")?;
        b.extend(1u32.to_le_bytes());
        b.push(0);
        b.extend(string(&save.title));
        b.extend([0; 28]);
        b.extend(string(&save.title));
        b.extend((scene_index as u32).to_le_bytes());
        b.extend(book.line.to_le_bytes());
        for (i, &v) in save.stamp.iter().enumerate() {
            if i != 3 {
                b.extend((v as u16).to_le_bytes());
            }
        }
        b.push(1);
        for n in [0i32, 1, 1, 0, 6, 0, 0, 0, 0, 0, 0, 0] {
            b.extend(n.to_le_bytes());
        }
        // An empty resource with the template's play flag still set opens
        // an original-engine missing BGM dialog on every silent load.
        b[self.music.end + 8] = u8::from(!save.music.is_empty());
        let edits = [
            (self.music.clone(), string(&save.music)),
            (self.objects.clone(), objects),
            (self.strings.clone(), strings),
            (TITLE..end_string(&b, TITLE)?, string(&save.title)),
        ];
        for &at in &self.ends {
            let old = word(&b, at)?;
            let mut new = old as i32;
            for (range, bytes) in &edits {
                if range.end <= old {
                    new += bytes.len() as i32 - range.len() as i32;
                }
            }
            put(&mut b, at, new);
        }
        for (range, bytes) in edits {
            b.splice(range, bytes);
        }
        Self::parse(&b)?;
        Ok(b)
    }
}

pub struct SlotTemplate {
    body: Vec<u8>,
    layout: Layout,
    control: Vec<u8>,
}

impl SlotTemplate {
    pub fn read(path: &Path, mask: &[u8; 256]) -> Result<Self> {
        let (header, raw) = template(path, SLOT_HEADER, mask)?;
        ensure!(word(&header, 0)? == 1, "原版存档版本不匹配");
        let (body, end) = slot_body(&raw)?;
        ensure!(word(&raw, end)? == 44, "原版存档控制表不匹配");
        let control = raw
            .get(end..end + 48)
            .context("原版存档控制表不完整")?
            .to_vec();
        Ok(Self {
            layout: Layout::parse(body)?,
            body: body.to_vec(),
            control,
        })
    }

    pub fn encode(&self, save: &Position, mask: &[u8; 256]) -> Result<Vec<u8>> {
        let body = self.layout.rebuild(self.body.clone(), save)?;
        let mut header = vec![0; SLOT_HEADER];
        let mut raw = vec![];
        put(&mut header, 0, 1);
        for (i, &v) in save.stamp.iter().enumerate() {
            put(&mut header, 8 + 4 * i, v);
            if i != 3 {
                raw.extend((v as u16).to_le_bytes());
            }
        }
        for (i, text) in ["", "", &save.title, &save.text, &save.text]
            .into_iter()
            .enumerate()
        {
            let data = string(text);
            ensure!(data.len() <= 514, "原版存档预览过长");
            header[40 + 512 * i..40 + 512 * i + data.len() - 4].copy_from_slice(&data[4..]);
            raw.extend(data);
        }
        raw.extend((body.len() as u32).to_le_bytes());
        raw.extend(body);
        raw.extend(&self.control);
        raw.extend(0u32.to_le_bytes());
        let encoded = lzss::encode(header, &raw, mask)?;
        let decoded = lzss::container(&encoded, SLOT_HEADER, mask, "导出存档")?;
        let check = Slot::parse(&decoded)?;
        let (body, _) = slot_body(&decoded)?;
        ensure!(
            check.scene == save.book.scene
                && check.line == save.book.line
                && word(body, 24)? == save.book.ip as usize
                && check.return_stack == save.return_stack,
            "导出存档回读失败"
        );
        Ok(encoded)
    }
}
