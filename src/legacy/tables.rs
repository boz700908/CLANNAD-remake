//! Mapping tables derived from a local, read-only original installation.
//!
//! The JSON under `assets/legacy/` holds only indices, resource names and source
//! line numbers; it never contains script text. `tools/build_legacy_tables.py`
//! regenerates it from a `.legacy-ref/` copy on a developer machine.

use anyhow::{Context, Result};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::sync::LazyLock;

/// One remake variable and the original array slot that carries it.
#[derive(Debug, Clone, Deserialize)]
pub struct VariableRow {
    pub variable: String,
    pub array: Option<String>,
    pub index: Option<i32>,
    pub confidence: String,
}

#[derive(Debug, Deserialize)]
struct Variables {
    #[serde(default)]
    persistent_flags: Vec<String>,
    rows: Vec<VariableRow>,
}

/// One Steam achievement and where the original scripts award it.
#[derive(Debug, Clone, Deserialize)]
pub struct AchievementRow {
    pub id: u8,
    pub steam_name: String,
    #[serde(default)]
    pub sites: Vec<Site>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Site {
    pub scene: String,
    pub line: Option<u32>,
}

#[derive(Debug, Deserialize)]
struct Achievements {
    rows: Vec<AchievementRow>,
}

/// One `Gameexe.ini` BGM entry resolved against the remake music room.
#[derive(Debug, Clone, Deserialize)]
pub struct MusicRow {
    pub index: usize,
    pub resource: String,
    pub theme: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Music {
    rows: Vec<MusicRow>,
}

/// One original `namae()` address slot and the remake flag that mirrors it.
#[derive(Debug, Clone, Deserialize)]
pub struct NameSlotRow {
    pub slot: String,
    pub flag: String,
    #[serde(default)]
    pub default_values: Vec<String>,
    #[serde(default)]
    pub sites: Vec<Site>,
}

#[derive(Debug, Deserialize)]
struct NameSlots {
    rows: Vec<NameSlotRow>,
}

static VARIABLES: LazyLock<Variables> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../assets/legacy/variables.json"))
        .expect("legacy variable table")
});
static ACHIEVEMENTS: LazyLock<Achievements> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../assets/legacy/achievements.json"))
        .expect("legacy achievement table")
});
static MUSIC: LazyLock<Music> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../assets/legacy/music.json"))
        .expect("legacy music table")
});
static NAME_SLOTS: LazyLock<NameSlots> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../assets/legacy/name-slots.json"))
        .expect("legacy name-slot table")
});

/// `g[]` index for every remake permanent flag, derived from verified rows only.
///
/// `g[]` holds a handful of extra slots (title timing, a name latch) that the
/// remake does not treat as progress, so the authoritative list is
/// `persistent_flags` from the direction score.
pub fn global_slots() -> Result<BTreeMap<String, i32>> {
    let mut out = BTreeMap::new();
    for name in &VARIABLES.persistent_flags {
        let row = VARIABLES
            .rows
            .iter()
            .find(|row| &row.variable == name)
            .with_context(|| format!("{name} 在变量表中缺失"))?;
        if row.confidence != "verified" || row.array.as_deref() != Some("g") {
            continue;
        }
        let index = row.index.with_context(|| format!("{name} 缺少索引"))?;
        out.insert(name.clone(), index);
    }
    Ok(out)
}

/// Verified `f[]` index for a single remake variable.
pub fn local_slot(variable: &str) -> Option<i32> {
    VARIABLES
        .rows
        .iter()
        .find(|row| row.variable == variable && row.confidence == "verified")
        .and_then(|row| row.array.as_deref().filter(|a| *a == "f").and(row.index))
}

/// Include zero values: they must clear values introduced by the review replay.
pub fn local_flags(values: &[i32]) -> Result<BTreeMap<String, i32>> {
    VARIABLES
        .rows
        .iter()
        .filter(|row| row.confidence == "verified" && row.array.as_deref() == Some("f"))
        .map(|row| {
            let index = row
                .index
                .and_then(|index| usize::try_from(index).ok())
                .with_context(|| format!("{} 的局部变量索引无效", row.variable))?;
            let value = *values
                .get(index)
                .with_context(|| format!("存档缺少局部变量 {}", row.variable))?;
            anyhow::ensure!(
                value.unsigned_abs() <= 1_000_000,
                "局部变量 {} 的值超出范围",
                row.variable
            );
            Ok((row.variable.clone(), value))
        })
        .collect()
}

/// Every remake variable that is known but not yet matched to one array slot.
pub fn unresolved_variables() -> Vec<&'static str> {
    VARIABLES
        .rows
        .iter()
        .filter(|row| row.confidence != "verified")
        .map(|row| row.variable.as_str())
        .collect()
}

pub fn achievements() -> &'static [AchievementRow] {
    &ACHIEVEMENTS.rows
}

pub fn music() -> &'static [MusicRow] {
    &MUSIC.rows
}

pub fn name_slots() -> &'static [NameSlotRow] {
    &NAME_SLOTS.rows
}

/// Tracks the remake wires to the title screen and the prologue.
///
/// Every save necessarily passes through both, so an imported profile always
/// has them even though the original `#BGM` table does not list them.
const IMPLIED_THEMES: [&str; 2] = ["title", "fantasy"];

/// Music-room themes the original could have unlocked, given its `bgm_table`.
pub fn heard_themes(bgm: &[i32]) -> Vec<String> {
    let mut out: Vec<String> = IMPLIED_THEMES.iter().map(|s| (*s).to_string()).collect();
    for row in music() {
        let unlocked = bgm.get(row.index).copied().unwrap_or(0) != 0;
        if unlocked {
            if let Some(theme) = &row.theme {
                out.push(theme.clone());
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy01_tables_load_and_cover_the_permanent_flags() {
        let slots = global_slots().expect("global slot map");
        // Spot checks confirmed against the real save and the bytecode.
        assert_eq!(slots.get("@光"), Some(&0));
        assert_eq!(slots.get("@渚シナリオをクリアした"), Some(&1));
        assert_eq!(slots.get("@スタッフロール見た"), Some(&41));
        assert_eq!(slots.get("@野球エンド見た"), Some(&42));
        assert_eq!(slots.get("@トゥルーエンドを見た"), Some(&45));
        assert_eq!(
            slots.len(),
            46,
            "every permanent flag must map to one g[] slot"
        );
        assert_eq!(local_slot("@日付表示"), Some(1112));
        assert_eq!(local_slot("@日付月"), Some(1109));
        assert_eq!(local_slot("@日付日"), Some(1110));
        assert_eq!(local_slot("@日付曜日"), Some(1111));
        assert_eq!(local_slot("@編目"), Some(1108));
    }

    #[test]
    fn legacy02_achievement_table_matches_the_steam_ids() {
        let rows = achievements();
        assert_eq!(rows.len(), 22);
        let ids: Vec<u8> = rows.iter().map(|row| row.id).collect();
        assert_eq!(ids, (1..=22).collect::<Vec<u8>>());
        assert!(rows.iter().all(|row| !row.sites.is_empty()));
        assert_eq!(
            rows.iter().find(|row| row.id == 1).unwrap().steam_name,
            "ACH_PROLOGUE"
        );
        assert_eq!(
            rows.iter().find(|row| row.id == 22).unwrap().steam_name,
            "ACH_SUNOHARA_BADEND"
        );
    }

    #[test]
    fn legacy03_music_rows_resolve_only_to_real_themes() {
        let themes: Vec<Option<&str>> = music().iter().map(|r| r.theme.as_deref()).collect();
        assert_eq!(themes.len(), 51);
        let resolved = themes.iter().flatten().count();
        assert!(resolved >= 40, "resolved {resolved} of 51");
        assert!(themes.iter().flatten().all(|theme| theme.is_ascii()));
    }

    #[test]
    fn legacy04_heard_themes_follow_the_bgm_table_and_ignore_unknown_indices() {
        let mut bgm = vec![0; 51];
        bgm[0] = 1; // BGM01 -> town
        bgm[1] = 1; // BGM02A -> nagisa
        let heard = heard_themes(&bgm);
        assert_eq!(
            heard,
            vec!["fantasy", "nagisa", "title", "town"]
                .into_iter()
                .map(str::to_string)
                .collect::<Vec<_>>()
        );
        // The title screen and prologue are implied even with no BGM unlocked.
        assert_eq!(heard_themes(&vec![0; 51]), vec!["fantasy", "title"]);
    }

    #[test]
    fn legacy05_name_slots_expose_defaults_but_never_guess() {
        let slots = name_slots();
        assert_eq!(slots.len(), 6);
        let nagisa = slots.iter().find(|s| s.slot == "％Ａ").unwrap();
        assert_eq!(nagisa.flag, "@名前＿渚＿渚");
        assert!(nagisa.default_values.contains(&"古河".to_string()));
        assert!(
            slots.iter().all(|s| !s.sites.is_empty()),
            "every address slot has a bytecode assignment site"
        );
    }

    #[test]
    fn legacy06_unresolved_variables_are_reported_not_silently_dropped() {
        let unresolved = unresolved_variables();
        assert!(unresolved.contains(&"@智代コンボ高さ限界"));
        assert!(unresolved.contains(&"@結果"));
    }
}

/// One `(scene, line)` to node id entry, indexed by scene.
static NODE_INDEX: LazyLock<NodeIndex> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../assets/legacy/node-index.json"))
        .expect("legacy node index")
});

#[derive(Debug, Deserialize)]
struct NodeIndex {
    /// Dense index: scene -> line -> node id.
    scenes: BTreeMap<String, BTreeMap<String, String>>,
}

/// Remake node id for an original `(scene, line)` bookmark.
pub fn node_id(scene: &str, line: u32) -> Option<&'static str> {
    NODE_INDEX
        .scenes
        .get(&scene.to_lowercase())?
        .get(&line.to_string())
        .map(String::as_str)
}

/// Original saves can point one line before the speaking node.
pub fn node_id_on_next_line(scene: &str, line: u32) -> Option<&'static str> {
    node_id(scene, line.checked_add(1)?)
}

/// Inverse of the import index. Repeated or unmapped addresses are read-only.
#[derive(Clone, Copy, Debug)]
pub struct Bookmark {
    pub scene: &'static str,
    pub line: u32,
    pub ip: u32,
}

impl Bookmark {
    /// Both variants replay the first two speakers from the same instruction.
    /// The original scene reads F[136] before printing the third speaker.
    pub fn validate_route(&self, flags: &BTreeMap<String, i32>) -> Result<()> {
        if self.scene == "seen1518" && matches!(self.line, 1001 | 1007) {
            let dating = flags.get("@渚と付き合っている").copied().unwrap_or(0);
            anyhow::ensure!(
                dating == i32::from(self.line == 1001),
                "多人对白与存档中的剧情分支不一致"
            );
        }
        Ok(())
    }
}

static BOOKMARKS: LazyLock<std::collections::HashMap<&'static str, Bookmark>> =
    LazyLock::new(|| {
        let mut records = include_bytes!("../../assets/legacy/bookmarks.bin").chunks_exact(8);
        let mut index = std::collections::HashMap::new();
        for (scene, lines) in &NODE_INDEX.scenes {
            for (line, id) in lines {
                let Some(row) = records.next() else {
                    return Default::default();
                };
                let scene_no = u16::from_le_bytes(row[..2].try_into().unwrap());
                let number = u16::from_le_bytes(row[2..4].try_into().unwrap()) as u32;
                let ip = u32::from_le_bytes(row[4..].try_into().unwrap());
                if scene[4..].parse::<u16>() != Ok(scene_no) || line.parse::<u32>() != Ok(number) {
                    return Default::default();
                }
                index
                    .entry(id.as_str())
                    .and_modify(|old: &mut Bookmark| old.ip = 0)
                    .or_insert(Bookmark {
                        scene,
                        line: number,
                        ip,
                    });
            }
        }
        if records.next().is_some() {
            return Default::default();
        }
        index
    });

pub fn bookmark(node: &str) -> Option<Bookmark> {
    BOOKMARKS.get(node).copied()
}

/// A FARCALL instruction in this edition. The key is the director cursor
/// immediately after the call, as stored by a playback snapshot.
#[derive(Debug, Deserialize)]
pub struct CallSite {
    pub caller: String,
    pub line: u32,
    pub ip: u32,
    pub callee: String,
}

static RETURNS: LazyLock<BTreeMap<usize, CallSite>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../assets/legacy/returns.json"))
        .expect("invalid return address index")
});

pub(crate) fn return_cursor(scene: &str, line: u32, ip: u32) -> Option<usize> {
    RETURNS.iter().find_map(|(&key, site)| {
        (site.caller == scene && site.line == line && site.ip == ip).then_some(key)
    })
}

pub fn return_sites(stack: &[usize], current: &str) -> Result<Vec<&'static CallSite>> {
    anyhow::ensure!(stack.len() <= 8, "嵌套剧情层数超出限制");
    let mut scene = current;
    let mut sites = Vec::new();
    for cursor in stack.iter().rev() {
        let site = RETURNS
            .get(cursor)
            .filter(|site| site.callee == scene)
            .context("无法核对嵌套剧情返回点")?;
        sites.push(site);
        scene = &site.caller;
    }
    sites.reverse();
    Ok(sites)
}
