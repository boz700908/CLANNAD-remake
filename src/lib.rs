extern crate self as clannad_remake;
pub mod accessibility;
pub mod asset_data;
#[cfg(any(target_os = "android", target_os = "ios"))]
include!("game_modules.rs");
pub mod captions;
pub mod credits;
pub mod direction;
pub mod gamepad;
pub mod legacy;
pub mod legacy_cli;
pub mod local_content;
pub mod movies;
pub mod persistence;
pub mod profile;
pub mod story;
pub mod assets {
    include!(concat!(env!("OUT_DIR"), "/chapter_assets.rs"));

    #[cfg(test)]
    pub(crate) fn assert_standard_payload(art: &Art) {
        #[cfg(target_os = "ios")]
        crate::asset_data::mount().expect("mount standard.pak for artwork comparison");
        let actual = crate::asset_data::load(art.bytes.unwrap()).unwrap();
        let expected = std::fs::read(standard_path(art)).unwrap();
        assert_eq!(actual.as_ref(), expected.as_slice(), "{}", art.resource);
    }

    #[cfg(test)]
    pub fn standard_path(art: &Art) -> std::path::PathBuf {
        let root = std::path::Path::new("assets/art-q98");
        let manifest: serde_json::Value =
            serde_json::from_slice(&std::fs::read(root.join("manifest.json")).unwrap()).unwrap();
        let path = art.path.replace('\\', "/");
        let Some(id) = manifest["source_map"][&path].as_str() else {
            return art.path.into();
        };
        let entry = &manifest["results"][id];
        use sha2::{Digest, Sha256};
        let hash = format!("{:x}", Sha256::digest(std::fs::read(art.path).unwrap()));
        if entry["input_sha256"] != hash {
            return art.path.into();
        }
        root.join(entry["path"].as_str().unwrap())
    }

    /// Baked lighting belongs to its setting; the script keeps its original sprite ID.
    pub fn portrait_art(resource: &str, background: &str) -> Option<&'static Art> {
        const RIGHT_WINDOW: [(&str, &str); 6] = [
            ("CGNG13Z", "CGNG13Z_WINDOW_RIGHT"),
            ("CGNG16", "CGNG16_WINDOW_RIGHT"),
            ("CGNG16Z", "CGNG16Z_WINDOW_RIGHT"),
            ("CGNG17Z", "CGNG17Z_WINDOW_RIGHT"),
            ("CGNG31", "CGNG31_WINDOW_RIGHT"),
            ("CGNG33", "CGNG33_WINDOW_RIGHT"),
        ];
        let resource = if background.eq_ignore_ascii_case("BG018") {
            RIGHT_WINDOW
                .iter()
                .find(|(original, _)| original.eq_ignore_ascii_case(resource))
                .map_or(resource, |(_, variant)| *variant)
        } else {
            resource
        };
        art(resource)
    }
}
