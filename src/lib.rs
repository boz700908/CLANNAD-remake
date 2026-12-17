pub mod accessibility;
pub mod asset_data;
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
pub mod resource_image;
pub mod story;
pub mod assets {
    include!(concat!(env!("OUT_DIR"), "/chapter_assets.rs"));

    #[cfg(test)]
    pub fn standard_path(art: &Art) -> std::path::PathBuf {
        if !art.resource.starts_with("CG") {
            return art.path.into();
        }
        let root = std::path::Path::new("assets/art-q98");
        let manifest: serde_json::Value =
            serde_json::from_slice(&std::fs::read(root.join("manifest.json")).unwrap()).unwrap();
        let id = manifest["source_map"][art.path.replace('\\', "/")]
            .as_str()
            .unwrap();
        root.join(manifest["results"][id]["path"].as_str().unwrap())
    }

    /// Decode one payload when it is needed. For external files, enforce
    /// strict dimension limits and the decoder's allocation budget.
    pub fn decode_image(data: crate::asset_data::AssetData) -> anyhow::Result<image::DynamicImage> {
        crate::resource_image::decode(data)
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
