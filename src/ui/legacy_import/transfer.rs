//! Read a consistent snapshot for preview. Background jobs own their input and
//! publish only a complete, independently readable Steam save directory.
use crate::{render::original_art::Pack, settings::read_json, ui::save_files};
use anyhow::{Context, Result, bail, ensure};
use chrono::{DateTime, Datelike, Local, Timelike};
use clannad_legacy::{
    Snapshot, Source, apply,
    export::{self, Portrait, Position, Progress, SlotTemplate},
    tables,
};
use clannad_remake::{direction::Director, legacy_cli, persistence, story::Engine};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    fs,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
};

const SCENE_HASH: &str = "65fe798ef89a8b019556b2cf87301355a97bb68aa9e1d9cfda42a8dd09b55e3a";
const CAPACITY: usize = 100;

pub struct Row {
    pub label: String,
    pub slot: usize,
    pub data: Result<Position, String>,
}

pub struct Export {
    pub rows: Vec<Row>,
    pub progress: Progress,
    pub selected: BTreeSet<usize>,
    pub read: bool,
    pub read_available: bool,
    pub scroll: usize,
    pub focus: Option<usize>,
    source: Source,
    profile: PathBuf,
    template: Option<SlotTemplate>,
    art: Pack,
}

// The opening has no date flags in some local saves. Use the same values
// when exporting and when recognizing a previously transferred slot.
pub(super) fn normalize_date(scene: &str, flags: &mut std::collections::BTreeMap<String, i32>) {
    if scene == "seen0414" {
        for (key, value) in [("@日付月", 4), ("@日付日", 14), ("@日付曜日", 1)] {
            flags.entry(key.to_string()).or_insert(value);
        }
    }
}

fn position(path: &Path, story: &str, director: &Director, art: &Pack) -> Result<Position> {
    let (saved, actual) = persistence::read_preview(path)?;
    ensure!(
        saved.story_id == story && saved.version == 1,
        "存档版本不匹配"
    );
    let book = tables::bookmark(&saved.node_id)
        .filter(|b| b.ip != 0)
        .context("原版无唯一位置")?;
    let playback = match saved.direction {
        Some(d) => director.upgrade_snapshot(d)?,
        None => {
            let mut replay = director.clone();
            replay.seek(&saved.node_id)?;
            replay.snapshot()
        }
    };
    director.validate_snapshot(&playback, &saved.node_id)?;
    let state = playback.state;
    tables::return_sites(&state.return_stack, book.scene)?;
    let placements = &state.effects.composition.portraits;
    let portraits = state
        .portraits
        .iter()
        .map(|id| {
            let layout = placements.iter().find(|p| p.resource == *id);
            ensure!(
                layout.is_some() || state.portraits.len() == 1,
                "缺少多人画面的角色位置"
            );
            Portrait::new(
                id,
                layout.map_or(0, |p| p.x),
                layout.map_or(255, |p| p.alpha),
            )
        })
        .collect::<Result<Vec<_>>>()?;
    Portrait::validate_group(&portraits)?;
    for id in std::iter::once(&state.resource).chain(&state.portraits) {
        ensure!(
            !id.is_empty()
                && id.len() <= 48
                && id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
                && art.key(id).is_some(),
            "原版缺少对应画面"
        );
    }
    let music = state
        .music
        .resource
        .unwrap_or_default()
        .to_ascii_lowercase();
    ensure!(
        music.is_empty()
            || tables::music()
                .iter()
                .any(|item| item.resource.eq_ignore_ascii_case(&music)),
        "原版音乐无法匹配"
    );
    let mut flags = state
        .flags
        .into_iter()
        .filter(|(k, _)| tables::local_slot(k).is_some())
        .collect::<std::collections::BTreeMap<_, _>>();
    ensure!(
        flags.values().all(|n| n.unsigned_abs() <= 1_000_000),
        "剧情变量异常"
    );
    book.validate_route(&flags)?;
    normalize_date(book.scene, &mut flags);
    let chapter = if flags.get("@編目") == Some(&1) {
        'b'
    } else {
        'a'
    };
    let calendar = flags
        .get("@日付月")
        .zip(flags.get("@日付日"))
        .filter(|_| flags.get("@日付表示") == Some(&1))
        .map(|(m, d)| format!("sdt{chapter}{m:02}{d:02}"))
        .filter(|id| art.key(id).is_some());
    // Console save data may lack usable file timestamps.
    let date: DateTime<Local> = match saved.saved_at {
        Some(seconds) => i64::try_from(seconds)
            .ok()
            .and_then(|s| DateTime::from_timestamp(s, 0))
            .context("无效的存档时间")?
            .with_timezone(&Local),
        None => actual.metadata()?.modified()?.into(),
    };
    Ok(Position {
        book,
        flags,
        calendar,
        music,
        background: state.resource.to_ascii_lowercase(),
        portraits,
        return_stack: state.return_stack,
        title: state.date.chars().take(100).collect(),
        text: String::new(),
        stamp: [
            date.year(),
            date.month() as i32,
            date.day() as i32,
            date.weekday().num_days_from_sunday() as i32,
            date.hour() as i32,
            date.minute() as i32,
            date.second() as i32,
            date.timestamp_subsec_millis() as i32,
        ],
    })
}

fn export_rows(
    profile: &Path,
    mut load: impl FnMut(&Path) -> Result<Position>,
) -> Result<Vec<Row>> {
    let mut used = apply::occupied_slots(profile);
    let mut files = used
        .iter()
        .map(|&n| (n, format!("存档 {n:02}"), save_files::slot_path(profile, n)))
        .collect::<Vec<_>>();
    for (path, desc) in [
        (save_files::resume_path_in(profile), "继续上次"),
        (save_files::slot_path(profile, 0), "快速存档"),
    ] {
        if path.try_exists()? {
            files.push((0, desc.into(), path));
        }
    }
    for (i, path) in save_files::branch_paths_in(profile)?
        .into_iter()
        .enumerate()
    {
        files.push((0, format!("自动 {:02}", i + 1), path));
    }
    let mut rows = vec![];
    for (n, label, path) in files {
        let slot = if n != 0 {
            n
        } else {
            (1..=CAPACITY).find(|i| !used.contains(i)).unwrap_or(0)
        };
        let data = if !(1..=CAPACITY).contains(&slot) {
            Err("超出原版档位范围".into())
        } else {
            load(&path).map_err(|e| e.to_string())
        };
        if data.is_ok() {
            used.insert(slot);
        }
        rows.push(Row { label, slot, data });
    }
    Ok(rows)
}

#[cfg(target_os = "horizon")]
pub(super) fn sd_destination() -> PathBuf {
    Path::new(clannad_remake::switch::SD_ROOT).join("exports")
}

impl Export {
    pub fn prepare(
        root: &Path,
        installation: Option<&Path>,
        profile: PathBuf,
        story: &str,
        director: &Director,
    ) -> Result<Self> {
        let source = Source::open_with_installation(root, installation)
            .context("请选 Steam 中文版目录，或配合已关联的原版选择含 global.sav 的存档目录")?;
        let mut scene = fs::File::open(source.root.join("SceneZH.pck")).context(
            if cfg!(target_os = "horizon") {
                "请将原版 SceneZH.pck 复制到 SD 卡的 original 目录后再导出"
            } else {
                "缺少中文原版 SceneZH.pck"
            },
        )?;
        let mut hash = Sha256::new();
        std::io::copy(&mut scene, &mut hash)?;
        ensure!(
            format!("{:x}", hash.finalize()) == SCENE_HASH,
            "当前只支持已验证的 Steam 中文版，场景版本不同"
        );
        let art_dir = if cfg!(target_os = "horizon") {
            "art"
        } else {
            "g00"
        };
        let art = Pack::open(&source.root.join(art_dir))?;
        let template = source
            .slot_files()?
            .iter()
            .find_map(|(_, p)| SlotTemplate::read(p, &source.mask).ok());
        let rows = export_rows(&profile, |path| {
            ensure!(template.is_some(), "缺少模板，请选择含普通存档的目录");
            position(path, story, director, &art)
        })?;
        let global: apply::ProgressFile =
            read_json(&profile.join("story-progress.json"))?.unwrap_or_default();
        let ach: apply::AchievementFile =
            read_json(&profile.join("achievements.json"))?.unwrap_or_default();
        let read: apply::ReadProgressFile =
            read_json(&profile.join("read-progress.json"))?.unwrap_or_default();
        let mut progress = Progress {
            flags: global.flags,
            achievements: ach.unlocked.into_keys().collect(),
            cg: apply::cg_markers(&profile),
            music: read_json(&profile.join("heard-music.json"))?.unwrap_or_default(),
            read: read.nodes,
        };
        // Only show totals for records the Steam tables can actually carry.
        let globals = tables::global_slots()?;
        progress.flags.retain(|id, _| globals.contains_key(id));
        let cg = clannad_legacy::cg::read(&source.cg_table(), &source.mask)?;
        progress
            .cg
            .retain(|id| cg.iter().any(|entry| entry.name == *id));
        progress.music.retain(|id| {
            matches!(id.as_str(), "title" | "fantasy")
                || tables::music()
                    .iter()
                    .any(|item| item.theme.as_ref() == Some(id))
        });
        progress
            .achievements
            .retain(|id| tables::achievements().iter().any(|row| row.id == *id));
        let read_available = source.read_sav().is_file();
        Ok(Self {
            profile,
            art,
            template,
            rows,
            progress,
            read: read_available,
            read_available,
            source,
            selected: Default::default(),
            scroll: 0,
            focus: None,
        })
    }

    pub fn bind(&mut self, engine: &Engine) {
        for (i, row) in self.rows.iter_mut().enumerate() {
            if let Ok(pos) = &mut row.data {
                let Some(node) = tables::node_id(pos.book.scene, pos.book.line)
                    .and_then(|id| engine.node_by_id(id))
                else {
                    row.data = Err("找不到剧情节点".into());
                    continue;
                };
                pos.text = if node.text.starts_with("@db:") {
                    pos.title.clone()
                } else {
                    format!("{}{}", node.speaker, node.text)
                        .chars()
                        .filter(|ch| !ch.is_control())
                        .take(125)
                        .collect()
                };
                self.selected.insert(i);
            }
        }
    }

    pub fn toggle(&mut self, i: usize) {
        if self.rows.get(i).is_some_and(|r| r.data.is_ok()) && !self.selected.remove(&i) {
            self.selected.insert(i);
        }
    }

    pub fn needs_template(&self) -> bool {
        self.template.is_none() && !self.rows.is_empty()
    }

    pub fn can_write(&self) -> bool {
        let p = &self.progress;
        !self.selected.is_empty()
            || !p.cg.is_empty()
            || !p.music.is_empty()
            || !p.achievements.is_empty()
            || p.flags.values().any(|&v| v != 0)
            || (self.read && !p.read.is_empty())
    }

    pub fn write(&self, parent: &Path) -> Result<PathBuf> {
        ensure!(self.can_write(), "没有可导出的存档或进度");
        #[cfg(target_os = "horizon")]
        let parent = {
            // libnx uses device paths and cannot canonicalize them as POSIX paths.
            ensure!(parent == sd_destination(), "请选择 SD 卡的导出目录");
            fs::create_dir_all(parent).context("无法创建 SD 卡导出目录")?;
            parent.to_owned()
        };
        #[cfg(not(target_os = "horizon"))]
        let parent = parent.canonicalize().context("请选择已存在的目标文件夹")?;
        ensure!(parent.is_dir(), "导出位置必须是文件夹");
        legacy_cli::protect_source(&self.source, &parent)
            .context("请在原版游戏目录以外选择导出位置")?;
        #[cfg(target_os = "horizon")]
        ensure!(
            !parent.starts_with(&self.profile),
            "导出位置不能位于当前存档目录"
        );
        #[cfg(not(target_os = "horizon"))]
        if let Ok(profile) = self.profile.canonicalize() {
            ensure!(
                !parent.starts_with(profile),
                "请在当前存档目录之外选择导出位置"
            );
        }
        let name = format!("CLANNAD-{}", Local::now().format("%Y%m%d-%H%M%S"));
        for n in 0..1000 {
            let dir = parent.join(if n == 0 {
                name.clone()
            } else {
                format!("{name}-{n}")
            });
            match fs::create_dir(&dir) {
                Ok(()) => {}
                Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e).context("无法创建导出目录"),
            }
            let staging = dir.join(".pending");
            let dest = dir.join("savedata_zh");
            let result = self
                .publish(&staging)
                .and_then(|_| Ok(fs::rename(&staging, &dest)?));
            if let Err(e) = result {
                let _ = fs::remove_dir_all(&staging);
                let _ = fs::remove_dir(&dir);
                return Err(e);
            }
            return Ok(dest);
        }
        bail!("无法分配新的导出目录")
    }

    fn publish(&self, dir: &Path) -> Result<()> {
        fs::create_dir(dir)?;
        let write = |name: &str, data: &[u8]| -> Result<()> {
            let mut f = fs::File::create_new(dir.join(name))?;
            f.write_all(data)?;
            f.sync_all()?;
            Ok(())
        };
        write(
            "global.sav",
            &export::global_save(&self.source, &self.progress)?,
        )?;
        if self.read && !self.progress.read.is_empty() {
            let (data, count) = export::read_save(&self.source, &self.progress.read)
                .context("无法生成已读记录，请检查原版 read.sav")?;
            ensure!(
                count == self.progress.read.len(),
                "存在未能对应的已读位置，请取消已读记录后重试"
            );
            write("read.sav", &data)?;
        }
        for &i in &self.selected {
            let row = &self.rows[i];
            let pos = row.data.as_ref().map_err(|s| anyhow::anyhow!(s.clone()))?;
            let name = format!("{:04}", row.slot - 1);
            let data = self
                .template
                .as_ref()
                .context("缺少原版存档模板")?
                .encode(pos, &self.source.mask)?;
            write(&format!("{name}.sav"), &data)?;
            write(&format!("{name}.bmp"), &thumbnail(&self.art, pos)?)?;
        }
        let source = Source::open_with_installation(dir, Some(&self.source.root))?;
        let check = Snapshot::from_source(source, None)?;
        ensure!(
            check.slots.len() == self.selected.len() && check.unreadable_slots.is_empty(),
            "存档回读校验失败"
        );
        Ok(())
    }
}

fn thumbnail(art: &Pack, pos: &Position) -> Result<Vec<u8>> {
    use image::imageops::{FilterType, overlay, resize};
    let load = |name: &str| art.decode(art.key(name).context("原版缩略图缺少素材")?);
    let mut bg = load(&pos.background)?;
    for portrait in &pos.portraits {
        let mut fg = load(&portrait.resource)?;
        if portrait.alpha != 255 {
            for p in fg.pixels_mut() {
                p[3] = ((u16::from(p[3]) * u16::from(portrait.alpha) + 127) / 255) as u8;
            }
        }
        let x = (bg.width() as i64 - fg.width() as i64) / 2 + i64::from(portrait.x);
        let y = bg.height() as i64 - fg.height() as i64;
        overlay(&mut bg, &fg, x, y);
    }
    let preview = resize(&bg, 240, 180, FilterType::Triangle);
    let mut out = b"BM".to_vec();
    for n in [172854i32, 0, 54, 40, 240, -180, 0x200001, 0, 0, 0, 0, 0, 0] {
        out.extend(n.to_le_bytes());
    }
    for pixel in preview.pixels() {
        let [r, g, b, _] = pixel.0;
        out.extend([b, g, r, 255]);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quick_resume_and_branches_reserve_distinct_gaps() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("transfer-input-{}", std::process::id()));
        fs::create_dir(&dir)?;
        let quick = dir.join("quick.json");
        let backup = dir.join("quick.json.bak");
        let original = br#"{"story_id":"story","version":1,"node_id":"hill.girl","history":[]}"#;
        fs::write(dir.join("slot-0.json"), original)?;
        fs::write(&backup, original)?;
        let load = |path: &Path| -> Result<Position> {
            let (preview, actual) = persistence::read_preview(path)?;
            Ok(Position {
                book: tables::bookmark(&preview.node_id).unwrap(),
                stamp: [0; 8],
                title: actual.file_name().unwrap().to_string_lossy().into_owned(),
                text: String::new(),
                flags: Default::default(),
                background: "kuro".into(),
                portraits: vec![],
                return_stack: vec![],
                music: String::new(),
                calendar: None,
            })
        };
        assert!(export_rows(&dir, load)?.is_empty());
        fs::create_dir(dir.join("auto"))?;
        for path in [
            "slot-2.json",
            "resume.json",
            "quick.json",
            "auto/auto-00000000000000000001-6-0000000000000001.json",
        ] {
            fs::write(dir.join(path), original)?;
        }
        let rows = export_rows(&dir, load)?;
        assert_eq!(
            rows.iter()
                .map(|r| (r.label.as_str(), r.slot))
                .collect::<Vec<_>>(),
            [
                ("存档 02", 2),
                ("继续上次", 1),
                ("快速存档", 3),
                ("自动 01", 4)
            ]
        );
        assert_eq!(rows[2].data.as_ref().unwrap().title, "quick.json");
        fs::write(&quick, b"bad")?;
        assert_eq!(
            export_rows(&dir, load)?[2].data.as_ref().unwrap().title,
            "quick.json.bak"
        );
        fs::remove_file(backup)?;
        let rows = export_rows(&dir, load)?;
        assert!(rows[2].data.is_err());
        assert_eq!(rows[3].slot, 3);
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    #[ignore = "requires CLANNAD_TRANSFER_INSTALL with original saves and CLANNAD_TRANSFER_PROFILE"]
    fn portable_directory_round_trip() -> Result<()> {
        let root = PathBuf::from(std::env::var_os("CLANNAD_TRANSFER_INSTALL")
            .context("set CLANNAD_TRANSFER_INSTALL to the matching original installation/save source")?);
        let profile = PathBuf::from(std::env::var_os("CLANNAD_TRANSFER_PROFILE")
            .context("set CLANNAD_TRANSFER_PROFILE to a current remake story save directory")?);
        let source = std::env::var_os("CLANNAD_LEGACY_SAVES").map(PathBuf::from)
            .unwrap_or_else(|| root.clone());
        let mut engine = Engine::embedded()?;
        engine.bind_text(&clannad_legacy::local_text::Catalogue::load(&root, || {
            false
        })?)?;
        let mut director = Director::embedded()?;
        let mut data = Export::prepare(&source, Some(&root), profile, &engine.story.id, &director)?;
        data.bind(&engine);
        for row in &data.rows {
            eprintln!(
                "{} => {} {:?}",
                row.label,
                row.slot,
                row.data.as_ref().map(|x| x.book)
            );
        }
        let wanted = data
            .selected
            .iter()
            .map(|&i| {
                let row = &data.rows[i];
                let p = row.data.as_ref().unwrap();
                (
                    (row.slot - 1) as u32,
                    p.book,
                    p.flags.clone(),
                    p.return_stack.clone(),
                )
            })
            .collect::<Vec<_>>();
        ensure!(!wanted.is_empty(), "没有可用的测试存档");
        let read = data.progress.read.clone();
        let occupied = apply::occupied_slots(&data.profile);
        let parent =
            std::env::temp_dir().join(format!("clannad-transfer-test-{}", std::process::id()));
        fs::create_dir(&parent)?;
        let dest = data.write(&parent)?;
        // The linked installation can use a portable folder as the source
        // of the layout, even if the local device has never saved a slot.
        let empty = parent.join("empty");
        fs::create_dir(&empty)?;
        fs::copy(dest.join("global.sav"), empty.join("global.sav"))?;
        let sample = parent.join("profile");
        fs::create_dir(&sample)?;
        fs::write(sample.join("quick.json"), b"bad")?;
        let unavailable = Export::prepare(
            &empty,
            Some(&root),
            sample.clone(),
            &engine.story.id,
            &director,
        )?;
        assert!(unavailable.needs_template());
        assert!(!unavailable.can_write());
        assert!(unavailable.write(&parent).is_err());
        let linked = Export::prepare(&dest, Some(&root), sample, &engine.story.id, &director)?;
        assert!(!linked.needs_template());
        let source = Source::open_with_installation(dest.parent().unwrap(), Some(&root))?;
        let check = Snapshot::from_source(source, None)?;
        let plan = clannad_legacy::plan::build(
            &check,
            &Default::default(),
            Default::default(),
            &Default::default(),
        )?;
        assert_eq!(plan.slots.len(), wanted.len());
        assert_eq!(plan.progress.read_nodes, read);
        let mut dedup = plan.clone();
        super::super::management::skip_duplicates(&mut dedup, &data.profile, &occupied);
        for row in &dedup.slots {
            if occupied.contains(&(row.source_index as usize + 1)) {
                assert_eq!(row.blocked.as_deref(), Some("已有相同存档"));
            }
        }
        for (n, book, flags, calls) in wanted {
            let slot = plan.slots.iter().find(|s| s.source_index == n).unwrap();
            assert_eq!(
                slot.node_id.as_deref(),
                tables::node_id(book.scene, book.line)
            );
            assert!(slot.importable());
            for (key, v) in flags {
                assert_eq!(slot.local_flags.get(&key), Some(&v));
            }
            assert_eq!(
                fs::metadata(dest.join(format!("{n:04}.bmp")))?.len(),
                172854
            );
            let snapshot =
                clannad_remake::legacy::slots::slot_snapshot(&engine, &mut director, slot)?;
            assert_eq!(Some(snapshot.node_id), slot.node_id);
            assert_eq!(snapshot.direction.unwrap().state.return_stack, calls);
        }
        eprintln!(
            "Verified {} bookmarks and {} read lines",
            plan.slots.len(),
            read.len()
        );
        if std::env::var_os("CLANNAD_KEEP_TRANSFER_TEST").is_none() {
            fs::remove_dir_all(parent)?;
        } else {
            eprintln!("Export {}", dest.display());
        }
        Ok(())
    }
}
