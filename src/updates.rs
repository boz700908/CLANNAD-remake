//! Public release catalogue. Neither local paths nor player data leave the machine.
use anyhow::{Context, Result, ensure};
use chrono::{Local, NaiveDate};
use serde::Deserialize;
use std::{collections::BTreeMap, time::Duration};

pub(crate) const REPO: &str = "MuRongxin/CLANNAD-remake";
pub const PATCH_LIMIT: u64 = 512 * 1024 * 1024;
const FEED: &str =
    "https://raw.githubusercontent.com/MuRongxin/CLANNAD-remake/updates/updates.json";
const API_FEED: &str =
    "https://api.github.com/repos/MuRongxin/CLANNAD-remake/contents/updates.json?ref=updates";
const LIMIT: u64 = 64 * 1024;
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Copy, Clone, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
pub enum Kind {
    Game,
    Patch,
    Double,
    Quad,
}
impl Kind {
    pub const ALL: [Self; 4] = [Self::Game, Self::Patch, Self::Double, Self::Quad];
    pub fn label(self) -> &'static str {
        match self {
            Self::Game => "游戏程序",
            Self::Patch => "美术更新",
            Self::Double => "2× 高清素材包",
            Self::Quad => "4× 高清素材包",
        }
    }
}

pub fn date_number(date: &str) -> Option<u32> {
    if date.len() != 8 || !date.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    NaiveDate::parse_from_str(date, "%Y%m%d").ok()?;
    date.parse().ok()
}

pub(crate) fn version(text: &str) -> Option<[u32; 3]> {
    let mut parts = text.split('.');
    let mut numbers = [0; 3];
    for number in &mut numbers {
        let piece = parts.next()?;
        if piece.len() > 5
            || (piece.len() > 1 && piece.starts_with('0'))
            || !piece.bytes().all(|b| b.is_ascii_digit())
        {
            return None;
        }
        *number = piece.parse().ok()?;
    }
    parts.next().is_none().then_some(numbers)
}

#[derive(Debug, Clone, Deserialize)]
pub struct Release {
    pub tag: String,
    pub published_at: String,
    #[serde(default)]
    pub notes: Vec<String>,
    #[serde(default)]
    pub parts: u32,
    #[serde(default)]
    pub bytes: u64,
    #[serde(default)]
    pub sha256: String,
    #[serde(default)]
    pub paths: Vec<String>,
    #[serde(skip)]
    pub delta: bool,
    #[serde(skip)]
    pub pending: Vec<Release>,
}
impl Release {
    pub fn revision(&self) -> Option<u32> {
        let s = self.tag.strip_prefix(&format!("patch-v{VERSION}-"))?;
        let n: u32 = s.parse().ok()?;
        (n > 0 && n.to_string() == s).then_some(n)
    }
    // Always construct the destination from an allowlisted tag.
    pub fn link(&self) -> String {
        format!("https://github.com/{REPO}/releases/tag/{}", self.tag)
    }
    pub fn newer_game(&self, installed: &str) -> bool {
        version(installed)
            .zip(self.tag.strip_prefix('v').and_then(version))
            .is_some_and(|(a, b)| b > a)
    }
    pub fn pack_date(&self) -> Option<u32> {
        date_number(self.tag.rsplit('-').next()?)
    }
}

#[derive(Deserialize)]
struct Feed {
    schema: u32,
    repository: String,
    platforms: BTreeMap<String, String>,
    releases: BTreeMap<String, Release>,
    artwork: BTreeMap<String, Release>,
    #[serde(default)]
    patch_series: BTreeMap<String, Vec<Release>>,
}
pub type Catalogue = BTreeMap<Kind, Release>;

fn parse(bytes: &[u8]) -> Result<Catalogue> {
    ensure!(bytes.len() as u64 <= LIMIT, "oversized update index");
    let mut feed: Feed = serde_json::from_slice(bytes)?;
    ensure!(
        feed.schema == 1 && feed.repository == REPO,
        "unexpected update index"
    );
    let tag = feed
        .platforms
        .get("android-arm64")
        .context("missing platform version")?;
    ensure!(
        tag.strip_prefix('v').and_then(version).is_some(),
        "invalid version"
    );
    let game = feed.releases.remove(tag).context("missing game release")?;
    ensure!(game.tag == *tag, "mismatched game release");
    let mut releases = BTreeMap::from([(Kind::Game, game)]);
    let base = format!("v{VERSION}");
    let mut pending = feed.patch_series.remove(&base).unwrap_or_default();
    for patch in &mut pending {
        patch.delta = true;
    }
    let mut last = None;
    for patch in &mut pending {
        let n = patch.revision().context("invalid art patch tag")?;
        ensure!(
            last.is_none_or(|previous| n < previous)
                && (1..=PATCH_LIMIT).contains(&patch.bytes)
                && patch.sha256.len() == 64
                && patch.sha256.bytes().all(|c| c.is_ascii_hexdigit())
                && patch.paths.len() <= 1024
                && patch.paths.iter().all(|p| p.starts_with("assets/art/")
                    && p.ends_with(".png")
                    && !p.contains("..")
                    && !p.contains('\\'))
                && patch
                    .paths
                    .iter()
                    .collect::<std::collections::HashSet<_>>()
                    .len()
                    == patch.paths.len(),
            "invalid art patch"
        );
        last = Some(n);
        prepare(patch)?;
    }
    for (key, kind) in [("2x", Kind::Double), ("4x", Kind::Quad)] {
        if let Some(pack) = feed.artwork.remove(key) {
            ensure!(
                pack.tag
                    .strip_prefix(&format!("art-{key}-"))
                    .and_then(date_number)
                    .is_some()
                    && pack.parts > 0
                    && pack.bytes > 0,
                "invalid pack"
            );
            releases.insert(kind, pack);
        }
    }
    for release in releases.values_mut() {
        prepare(release)?;
    }
    if let Some(latest) = pending.first() {
        let mut summary = latest.clone();
        summary.pending = pending;
        releases.insert(Kind::Patch, summary);
    }
    Ok(releases)
}

fn prepare(release: &mut Release) -> Result<()> {
    let published = chrono::DateTime::parse_from_rfc3339(&release.published_at)?;
    release.published_at = published
        .with_timezone(&Local)
        .format("%Y.%m.%d")
        .to_string();
    ensure!(
        release.notes.len() <= 8
            && release
                .notes
                .iter()
                .all(|note| note.chars().count() <= 180 && !note.chars().any(char::is_control)),
        "invalid release notes"
    );
    Ok(())
}

// The two authorities for file digests are both GitHub endpoints. Never let
// an asset proxy supply the expected hash for its own response.
fn fetch_index(mut read: impl FnMut(&str) -> Result<String>) -> Result<Catalogue> {
    let mut from = |url: &str| parse(read(url)?.as_bytes());
    from(FEED).or_else(|_| from(API_FEED))
}

// ureq's rustls-no-provider feature needs an explicit provider, even when
// rustls itself has ring enabled. Both the index and art downloads use it.
pub(crate) fn https_config() -> ureq::config::ConfigBuilder<ureq::typestate::AgentScope> {
    let tls = ureq::tls::TlsConfig::builder()
        .unversioned_rustls_crypto_provider(rustls::crypto::ring::default_provider().into())
        .build();
    ureq::Agent::config_builder()
        .https_only(true)
        .tls_config(tls)
}

pub fn check() -> Result<Catalogue> {
    let config = https_config()
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(5)))
        .build();
    let agent = ureq::Agent::new_with_config(config);
    fetch_index(|url| {
        let request = agent.get(url).header(
            "User-Agent",
            concat!("clannad-remake/", env!("CARGO_PKG_VERSION")),
        );
        let mut response = if url == API_FEED {
            request.header("Accept", "application/vnd.github.raw+json")
        } else {
            request
        }
        .call()?;
        ensure!(response.status() == 200, "unexpected feed response");
        Ok(String::from_utf8(
            response
                .body_mut()
                .with_config()
                .limit(LIMIT)
                .read_to_vec()?,
        )?)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn updates_https_has_an_explicit_provider() {
        let config = https_config().build();
        assert!(config.https_only());
        assert!(
            config
                .tls_config()
                .unversioned_rustls_crypto_provider()
                .is_some()
        );
    }

    fn index() -> String {
        json!({
            "schema": 1, "repository": REPO,
            "platforms": {"android-arm64":"v2.10.0", "different-platform":"v3.0.0"},
            "releases": {"v2.10.0":{"tag":"v2.10.0","published_at":"2026-12-14T10:13:14Z",
                "url":"https://example.invalid/other","notes":["调整设置"]}},
            "artwork": {"2x":{"tag":"art-2x-20261214", "version":"20261214",
                "published_at":"2026-12-14T02:52:48Z","parts":3,"bytes":5682413368u64}}
        })
        .to_string()
    }

    #[test]
    fn updates_platform_version_is_numeric_and_links_are_local_to_the_repository() {
        let catalogue = parse(index().as_bytes()).unwrap();
        let game = &catalogue[&Kind::Game];
        assert!(game.newer_game("2.9.9"));
        assert!(!game.newer_game("2.10.0"));
        assert!(!game.newer_game("3.0.0"));
        assert_eq!(
            game.link(),
            format!("https://github.com/{REPO}/releases/tag/v2.10.0")
        );
        assert_eq!(catalogue[&Kind::Double].pack_date(), Some(20261214));
        assert!(!catalogue.contains_key(&Kind::Quad));
    }

    #[test]
    fn updates_reject_invalid_or_unrelated_catalogues() {
        for (from, to) in [
            ("v2.10.0", "v2.10.0-rc1"),
            ("v2.10.0", "v2.10.0/../../other"),
            ("20261214", "20260229"),
            ("art-2x-", "art-4x-"),
            (REPO, "test/other"),
            ("android-arm64", "absent"),
            ("调整设置", "第一行\\n第二行"),
        ] {
            assert!(parse(index().replace(from, to).as_bytes()).is_err(), "{to}");
        }
        assert!(parse(format!("{}{}", index(), " ".repeat(LIMIT as usize)).as_bytes()).is_err());
    }

    #[test]
    fn updates_ignore_old_cumulative_feed_and_validate_every_delta() {
        let mut feed: serde_json::Value = serde_json::from_str(&index()).unwrap();
        let key = format!("v{VERSION}");
        let part = |n| {
            json!({"tag":format!("patch-{key}-{n}"),"bytes":123,
            "sha256":"a".repeat(64),"published_at":"2026-12-20T10:20:30Z"})
        };
        feed["patches"][&key] = part(1);
        feed["patch_series"][&key] = json!([part(4), part(2)]);
        feed["patch_series"][&key][0]["paths"] = json!(["assets/art/chapter-one/BG001.png"]);
        let read = |v: &serde_json::Value| parse(v.to_string().as_bytes());
        let catalogue = read(&feed).unwrap();
        let parts = &catalogue[&Kind::Patch].pending;
        assert_eq!(
            parts
                .iter()
                .map(|p| (p.revision().unwrap(), p.delta))
                .collect::<Vec<_>>(),
            [(4, true), (2, true)]
        );
        for invalid in [part(4), part(0), part(9), json!({"tag":"bad"})] {
            feed["patch_series"][&key][1] = invalid;
            assert!(read(&feed).is_err());
        }
        feed["patch_series"][&key][1] = part(2);
        feed["patch_series"][&key][1]["paths"] = json!(["../saves/slot.png"]);
        assert!(read(&feed).is_err());
    }

    #[test]
    fn updates_art_revisions_are_scoped_to_the_running_build() {
        let mut feed: serde_json::Value = serde_json::from_str(&index()).unwrap();
        let key = format!("v{VERSION}");
        let read = |v: &serde_json::Value| parse(v.to_string().as_bytes());
        assert!(!read(&feed).unwrap().contains_key(&Kind::Patch));
        let patch = json!({"tag":format!("patch-{key}-12"),"bytes":1234,
            "sha256":"a".repeat(64),"published_at":"2026-12-20T10:20:30Z"});
        feed["patch_series"] = json!({"v0.0.0":[patch]});
        assert!(!read(&feed).unwrap().contains_key(&Kind::Patch));
        feed["patch_series"][&key] = json!([patch]);
        assert_eq!(read(&feed).unwrap()[&Kind::Patch].revision(), Some(12));
        feed["patch_series"][&key][0]["sha256"] = json!("short");
        assert!(read(&feed).is_err());
        feed["patch_series"][&key][0]["sha256"] = json!("b".repeat(64));
        feed["patch_series"][&key][0]["tag"] = json!("patch-v0.0.0-12");
        assert!(read(&feed).is_err());
    }

    #[test]
    fn updates_use_only_github_for_the_index_and_fall_back_on_invalid_data() {
        let mut requests = vec![];
        let data = fetch_index(|url| {
            requests.push(url.to_owned());
            Ok(if url == FEED {
                "<html>".to_owned()
            } else {
                index()
            })
        })
        .unwrap();
        assert_eq!(requests, [FEED, API_FEED]);
        assert_eq!(data[&Kind::Game].tag, "v2.10.0");
        assert!(fetch_index(|_| anyhow::bail!("offline")).is_err());
    }
}
