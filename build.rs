#[path = "src/render/original_art/picture_list.rs"]
mod picture_list;

use std::{
    collections::{BTreeMap, HashMap},
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

/// The two story indexes are read once at startup. iOS keeps them inside the
/// pack instead of linking them into the executable.
const IOS_RUNTIME_TEXT: [&str; 2] = ["assets/story/opening.json", "assets/direction/opening.json"];

/// iOS payload layout: a 64-byte header followed by the packed slots. The
/// offsets are frozen into the binary, so the pack builder only concatenates.
const IOS_PACK_HEADER: u64 = 64;

/// Keep native Linux asset bytes out of Rust/LLVM's constant evaluator.
/// They remain read-only data in the executable, with the same slice API.
struct EmbeddedBytes {
    native: bool,
    android: bool,
    ios: bool,
    base: PathBuf,
    assembly: String,
    files: Vec<PathBuf>,
    expressions: HashMap<PathBuf, String>,
    art_sources: BTreeMap<PathBuf, PathBuf>,
}
impl EmbeddedBytes {
    fn new() -> Self {
        Self {
            android: env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("android"),
            ios: env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("ios"),
            native: env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux")
                && env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("x86_64")
                && env::var("HOST") == env::var("TARGET"),
            base: PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()),
            assembly: String::new(),
            files: Vec::new(),
            expressions: HashMap::new(),
            art_sources: BTreeMap::new(),
        }
    }
    fn slice(&mut self, path: &Path) -> String {
        if path.starts_with(self.base.join("assets/audio")) {
            assert_eq!(
                path,
                self.base.join("assets/audio/menu-hover.wav"),
                "original-game audio must remain external"
            );
        }
        if !self.native && !self.android && !self.ios {
            return format!("include_bytes!({path:?})");
        }
        let requested = path.to_path_buf();
        let path = path.canonicalize().expect("asset path");
        if self.android && requested.extension().is_some_and(|e| e == "png") {
            self.art_sources.insert(requested, path.clone());
        }
        if let Some(expression) = self.expressions.get(&path) {
            return expression.clone();
        }
        if self.android || self.ios {
            let expression = format!(
                "clannad_remake::asset_data::AssetData::Packed({})",
                self.files.len()
            );
            self.files.push(path.clone());
            self.expressions.insert(path, expression.clone());
            return expression;
        }
        let symbol = format!("CLANNAD_BYTES_{}", self.files.len());
        let size = fs::metadata(&path).expect("asset metadata").len();
        // Keep the multi-gigabyte payload outside x86_64's small-data range.
        self.assembly.push_str(&format!(
            ".section .lrodata.{symbol},\"al\",@progbits\n.global {symbol}\n.hidden {symbol}\n.type {symbol},@object\n{symbol}:\n.incbin {path:?},0,{size}\n.size {symbol},.-{symbol}\n"
        ));
        let expression = format!(
            "{{ unsafe extern \"C\" {{ static {symbol}: [u8; {size}]; }} unsafe {{ &{symbol} }} }}"
        );
        self.files.push(path.clone());
        self.expressions.insert(path, expression.clone());
        expression
    }
    fn finish(mut self) {
        if self.ios {
            self.finish_ios();
            return;
        }
        if self.android {
            let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
            let paths: Vec<_> = self.files.iter().map(|p| p.to_str().unwrap()).collect();
            fs::write(out.join("android-assets.txt"), paths.join("\n")).unwrap();
            // APK banks carry Q98 WebP images. HD packs bind to
            // the original PNG hash, not to that transport encoding.
            use sha2::{Digest, Sha256};
            let root = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap())
                .canonicalize()
                .unwrap();
            // Opening/title artwork is embedded directly by the renderer rather
            // than the chapter bank, but participates in the same HD validation.
            let renderer = fs::read_to_string(root.join("src/render.rs")).unwrap();
            for call in renderer.split("artwork!(\"").skip(1) {
                let source = root.join(call.split('"').next().unwrap());
                self.art_sources
                    .insert(source.clone(), source.canonicalize().unwrap());
            }
            let mut hashes = String::from("&[\n");
            let mut digests = HashMap::new();
            for (source, path) in &self.art_sources {
                let name = source.strip_prefix(&root).unwrap().to_str().unwrap();
                let hash = digests
                    .entry(path)
                    .or_insert_with(|| format!("{:x}", Sha256::digest(fs::read(path).unwrap())));
                hashes.push_str(&format!("({name:?}, {hash:?}),\n"));
            }
            hashes.push_str("]");
            fs::write(out.join("android-art-hashes.rs"), hashes).unwrap();
            fs::write(out.join("android-count.rs"), self.files.len().to_string()).unwrap();
            return;
        }
        if !self.native {
            return;
        }
        self.assembly
            .push_str(".section .note.GNU-stack,\"\",@progbits\n");
        let out = PathBuf::from(env::var("OUT_DIR").unwrap());
        let source = out.join("clannad_bytes.s");
        let object = out.join("clannad_bytes.o");
        let archive = out.join("libclannad_bytes.a");
        let temporary = out.join("libclannad_bytes.a.tmp");
        let changed = fs::read_to_string(&source).ok().as_deref() != Some(&self.assembly);
        let timestamp = fs::metadata(&archive).and_then(|m| m.modified()).ok();
        let stale = changed
            || timestamp.is_none()
            || self.files.iter().any(|p| {
                fs::metadata(p)
                    .and_then(|m| m.modified())
                    .map_or(true, |mtime| Some(mtime) > timestamp)
            });
        if changed {
            fs::write(&source, &self.assembly).unwrap();
        }
        if stale {
            let status = Command::new("cc")
                .args(["-c", "-x", "assembler"])
                .arg(&source)
                .arg("-o")
                .arg(&object)
                .status()
                .expect("native Linux assembler (cc)");
            assert!(status.success(), "failed to embed native asset bytes");
            if temporary.exists() {
                fs::remove_file(&temporary).unwrap();
            }
            let status = Command::new("ar")
                .arg("crs")
                .arg(&temporary)
                .arg(&object)
                .status()
                .expect("native Linux archiver (ar)");
            assert!(status.success(), "failed to archive native asset bytes");
            fs::rename(&temporary, &archive).expect("publish complete embedded-byte archive");
        }
        if object.exists() {
            fs::remove_file(&object).expect("remove intermediate embedded-byte object");
        }
        println!("cargo:rustc-link-search=native={}", out.display());
        println!("cargo:rustc-link-lib=static=clannad_bytes");
    }
    /// Freeze the slot offsets into the binary and describe the payload layout
    /// for the packaging script. Slot order matches `AssetData::Packed(n)`.
    fn finish_ios(&mut self) {
        let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
        let mut slots = self.files.clone();
        let text_base = slots.len();
        for path in IOS_RUNTIME_TEXT {
            let file = self.base.join(path);
            assert!(file.is_file(), "the iOS pack needs {path}");
            println!("cargo:rerun-if-changed={path}");
            slots.push(file);
        }
        let lengths: Vec<u64> = slots
            .iter()
            .map(|path| fs::metadata(path).expect("asset metadata").len())
            .collect();
        // Identical payloads share one offset. Only slots whose size collides are
        // hashed, so a full build does not read every byte a second time.
        let mut by_size: HashMap<u64, Vec<usize>> = HashMap::new();
        for (index, length) in lengths.iter().enumerate() {
            by_size.entry(*length).or_default().push(index);
        }
        let mut by_digest: HashMap<[u8; 32], (u64, u64)> = HashMap::new();
        let mut offsets: Vec<(u64, u64)> = Vec::with_capacity(slots.len());
        let mut cursor = IOS_PACK_HEADER;
        for (index, path) in slots.iter().enumerate() {
            let length = lengths[index];
            let digest = (by_size[&length].len() > 1).then(|| sha256_file(path));
            if let Some(offset) = digest.and_then(|digest| by_digest.get(&digest).copied()) {
                offsets.push(offset);
                continue;
            }
            offsets.push((cursor, length));
            if let Some(digest) = digest {
                by_digest.insert(digest, (cursor, length));
            }
            cursor += length;
        }
        let mut table = String::from("&[\n");
        for (offset, length) in &offsets {
            table.push_str(&format!("({offset}u64,{length}u64),\n"));
        }
        table.push(']');
        fs::write(out.join("ios-offsets.rs"), table).unwrap();
        fs::write(out.join("ios-count.rs"), offsets.len().to_string()).unwrap();
        let mut texts = String::from("&[\n");
        for (index, path) in IOS_RUNTIME_TEXT.iter().enumerate() {
            texts.push_str(&format!("({path:?},{}usize),\n", text_base + index));
        }
        texts.push(']');
        fs::write(out.join("ios-texts.rs"), texts).unwrap();
        // Bind this executable to the exact downloaded bytes, including its slot order.
        use sha2::{Digest, Sha256};
        let payload = cursor - IOS_PACK_HEADER;
        let mut hash = Sha256::new();
        hash.update(b"CLNPKR1\n");
        hash.update(payload.to_le_bytes());
        hash.update((slots.len() as u64).to_le_bytes());
        hash.update([0u8; IOS_PACK_HEADER as usize - 24]);
        // One pass over the payload feeds both the whole-pack digest and the
        // per-slot digests the app checks each slot against when it is loaded.
        let mut next = IOS_PACK_HEADER;
        let mut window = vec![0u8; 1 << 20];
        let mut digests: Vec<[u8; 32]> = vec![[0u8; 32]; slots.len()];
        let mut shared: HashMap<u64, [u8; 32]> = HashMap::new();
        for (index, (path, &(offset, length))) in slots.iter().zip(&offsets).enumerate() {
            if offset != next {
                // A duplicate payload already hashed at the same offset.
                digests[index] = shared[&offset];
                continue;
            }
            let mut file = fs::File::open(path).expect("open iOS asset");
            let mut slot = Sha256::new();
            let mut left = length;
            while left > 0 {
                let count = window.len().min(left as usize);
                use std::io::Read;
                file.read_exact(&mut window[..count])
                    .expect("hash iOS asset");
                hash.update(&window[..count]);
                slot.update(&window[..count]);
                left -= count as u64;
            }
            digests[index] = slot.finalize().into();
            shared.insert(offset, digests[index]);
            next += length;
        }
        let digest = format!("{:x}", hash.finalize());
        println!("cargo:rustc-env=CLANNAD_IOS_PACK_SHA256={digest}");
        let mut table = String::from("&[\n");
        for slot in &digests {
            table.push_str(&format!("{slot:?},\n"));
        }
        table.push(']');
        fs::write(out.join("ios-digests.rs"), table).unwrap();
        let mut entries = Vec::with_capacity(slots.len());
        for (index, path) in slots.iter().enumerate() {
            let name = path.to_str().expect("asset path");
            assert!(!name.contains(['"', '\\']), "unexpected asset path");
            entries.push(format!(
                "{{\"path\":{name:?},\"offset\":{},\"length\":{}}}",
                offsets[index].0, offsets[index].1
            ));
        }
        let plan = format!(
            "{{\"sha256\":\"{digest}\",\"header\":{IOS_PACK_HEADER},\"payload\":{},\"count\":{},\"slots\":[\n{}\n]}}\n",
            cursor - IOS_PACK_HEADER,
            offsets.len(),
            entries.join(",\n")
        );
        fs::write(out.join("ios-pack-plan.json"), plan).unwrap();
        println!(
            "cargo:warning=iOS pack plan: {} slots, {} payload bytes",
            offsets.len(),
            cursor - IOS_PACK_HEADER
        );
    }
}
fn sha256_file(path: &Path) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut hash = Sha256::new();
    let mut file = fs::File::open(path).expect("asset payload");
    let mut buffer = vec![0u8; 1 << 20];
    loop {
        let read = file.read(&mut buffer).expect("read asset payload");
        if read == 0 {
            break;
        }
        hash.update(&buffer[..read]);
    }
    hash.finalize().into()
}
fn build_tone_texture(base: &Path) {
    println!("cargo:rerun-if-changed=src/tone_curves.wgsl");
    let source = fs::read_to_string(base.join("src/tone_curves.wgsl")).unwrap();
    let mut tables = BTreeMap::<u32, [Vec<u8>; 3]>::new();
    for line in source
        .lines()
        .filter(|line| line.starts_with("const TONE_"))
    {
        let name = line
            .split_once(':')
            .unwrap()
            .0
            .strip_prefix("const TONE_")
            .unwrap();
        let (id, channel) = name.rsplit_once('_').unwrap();
        let channel = match channel {
            "r" => 0,
            "g" => 1,
            "b" => 2,
            _ => panic!("Unknown tone curve channel"),
        };
        let values = line.split_once(">(").unwrap().1.trim_end_matches(");");
        let samples: Vec<u8> = values
            .split(',')
            .map(|value| value.trim_end_matches('u').parse().unwrap())
            .collect();
        assert_eq!(samples.len(), 256, "Tone curves need 256 samples");
        tables.entry(id.parse().unwrap()).or_default()[channel] = samples;
    }
    assert!(!tables.is_empty(), "Missing tone curve tables");
    let mut pixels = Vec::with_capacity(tables.len() * 256 * 4);
    for channels in tables.values() {
        assert!(channels.iter().all(|channel| channel.len() == 256));
        for sample in 0..256 {
            pixels.extend_from_slice(&[
                channels[0][sample],
                channels[1][sample],
                channels[2][sample],
                255,
            ]);
        }
    }
    let mut shader = String::from(
        "@group(1) @binding(0) var tone_tables: texture_2d<f32>;\n\
         fn tone_curve(rgb: vec3<f32>, index: u32) -> vec3<f32> {\n\
             let p = vec3<i32>(round(clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0)) * 255.0));\n\
             var row: i32;\n\
             switch index {\n",
    );
    for line in source.lines().filter(|line| line.starts_with("if(index==")) {
        let (index, expression) = line
            .strip_prefix("if(index==")
            .unwrap()
            .split_once("u)")
            .unwrap();
        let id: u32 = expression
            .split_once("TONE_")
            .unwrap()
            .1
            .split('_')
            .next()
            .unwrap()
            .parse()
            .unwrap();
        let row = tables.keys().position(|key| *key == id).unwrap();
        shader.push_str(&format!("case {index}u: {{ row = {row}; }}\n"));
    }
    shader.push_str(
        "default: { return rgb; }\n}\n\
         return vec3<f32>(textureLoad(tone_tables, vec2<i32>(p.r, row), 0).r,\n\
                          textureLoad(tone_tables, vec2<i32>(p.g, row), 0).g,\n\
                          textureLoad(tone_tables, vec2<i32>(p.b, row), 0).b);\n}\n",
    );
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    fs::write(out.join("tone-curves.rgba"), pixels).unwrap();
    fs::write(out.join("tone-curves.wgsl"), shader).unwrap();
}

#[path = "build_support/q98.rs"]
mod q98;

fn main() {
    let base = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    build_tone_texture(&base);
    for input in [
        "src/render.rs",
        "assets/ui/timeline",
        "assets/story/timeline.json",
        "assets/story/opening.json",
        "assets/direction/opening.json",
        "tools/build_timeline_layout.mjs",
    ] {
        println!("cargo:rerun-if-changed={input}");
    }
    let layout = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("timeline-layout.json");
    let status = Command::new("node")
        .arg("tools/build_timeline_layout.mjs")
        .arg(layout)
        .current_dir(&base)
        .status()
        .expect("Node.js 18+ is required to build the timeline layout");
    assert!(status.success(), "timeline layout generation failed");
    let mut embedded = EmbeddedBytes::new();
    // Public builds embed resource identifiers only, never original-game audio bytes.
    println!("cargo:rerun-if-changed=assets/audio/provenance.json");
    let entries: Vec<serde_json::Value> = serde_json::from_str(
        &fs::read_to_string(base.join("assets/audio/provenance.json")).unwrap(),
    )
    .unwrap();
    let mut voices = std::collections::BTreeSet::new();
    let mut effects = std::collections::BTreeSet::new();
    for entry in &entries {
        let Some(name) = entry["output"]
            .as_str()
            .and_then(|p| p.strip_prefix("assets/audio/"))
        else {
            continue;
        };
        if let Some(id) = name
            .strip_prefix("voice-")
            .and_then(|p| p.strip_suffix(".ogg"))
        {
            voices.insert(id);
        }
        if let Some(id) = name
            .strip_prefix("effect-")
            .and_then(|p| p.strip_suffix(".wav"))
        {
            effects.insert(id);
        }
    }
    assert!(
        !voices.is_empty() && !effects.is_empty(),
        "missing audio binding metadata"
    );
    let mut source = String::from("pub static VOICE_IDS: &[&str] = &[\n");
    for id in voices {
        source.push_str(&format!("{id:?},\n"));
    }
    source.push_str("];\npub static EFFECT_IDS: &[&str] = &[\n");
    for id in effects {
        source.push_str(&format!("{id:?},\n"));
    }
    source.push_str(
        "];\npub fn voice_bound(id: &str) -> bool { VOICE_IDS.binary_search(&id).is_ok() }\n",
    );
    fs::write(
        PathBuf::from(env::var("OUT_DIR").unwrap()).join("voice_assets.rs"),
        source,
    )
    .unwrap();
    let mut arts = Vec::new();
    for folder in [
        "assets/art/chapter-one",
        "assets/art/chapter-two",
        "assets/art/calendar-v1",
        "assets/art/april16-18",
        "assets/art/april19-21",
        "assets/art/april22",
        "assets/art/april23-25",
        "assets/art/april26",
        "assets/art/april27",
        "assets/art/april28",
        "assets/art/april29",
        "assets/art/april30",
        "assets/art/may01-02",
        "assets/art/may03",
        "assets/art/may04-06",
        "assets/art/may07",
        "assets/art/may08",
        "assets/art/may10",
        "assets/art/may11",
        "assets/art/may12",
        "assets/art/may13",
        "assets/art/may14",
        "assets/art/may15",
        "assets/art/may16",
        "assets/art/may17",
        "assets/art/may18",
        "assets/art/school-routes",
        "assets/art/after01",
        "assets/art/after02",
        "assets/art/after03",
        "assets/art/after04",
        "assets/art/after05",
        "assets/art/after06",
        "assets/art/after11",
        "assets/art/after13",
        "assets/art/after14",
        "assets/art/after15",
        "assets/art/after17",
        "assets/art/after19",
        "assets/art/after20",
        "assets/art/after21",
        "assets/art/after22",
        "assets/art/after24",
        "assets/art/after30",
        "assets/art/after33",
        "assets/art/after34",
        "assets/art/after35",
        "assets/art/after36",
        "assets/art/after37",
        "assets/art/after38",
        "assets/art/after39",
        "assets/art/after40",
        "assets/art/after41",
        "assets/art/after42",
        "assets/art/after43",
        "assets/art/after44",
        "assets/art/after45",
        "assets/art/after46",
        "assets/art/after47",
        "assets/art/after48",
        "assets/art/after51",
        "assets/art/after52",
        "assets/art/after53",
        "assets/art/after54",
        "assets/art/after56",
        "assets/art/after57",
        "assets/art/after58",
        "assets/art/after59",
        "assets/art/after60",
        "assets/art/after61",
        "assets/art/after62",
        "assets/art/after63",
        "assets/art/after68",
        "assets/art/after69",
        "assets/art/after70",
        "assets/art/after71",
        "assets/art/after72",
        "assets/art/after73",
        "assets/art/after74",
        "assets/art/after75",
        "assets/art/after76",
        "assets/art/after77",
        "assets/art/after78",
        "assets/art/after79",
        "assets/art/after81",
        "assets/art/after82",
        "assets/art/after84",
        "assets/art/after85",
        "assets/art/after86",
        "assets/art/after88",
        "assets/art/after89",
        "assets/art/after90",
        "assets/art/after67",
        "assets/art/after66",
        "assets/art/after65",
        "assets/art/scene-lighting",
    ] {
        println!("cargo:rerun-if-changed={folder}");
        arts.extend(
            fs::read_dir(base.join(folder))
                .unwrap()
                .map(|e| e.unwrap().path())
                .filter(|p| p.extension().is_some_and(|s| s == "png")),
        );
    }
    arts.push(base.join("assets/art/title-v1/STT_BG10.png"));
    arts.sort();
    println!("cargo:rerun-if-changed=assets/art/chapter-layout.tsv");
    let layouts = fs::read_to_string(base.join("assets/art/chapter-layout.tsv")).unwrap();
    let mut source = String::from(
        "use clannad_remake::asset_data::AssetData;\npub struct Art { pub resource: &'static str, pub texture: usize, pub path: &'static str, pub bytes: Option<AssetData>, pub size: [f32;2], pub sprite_rect: [f32;4] }\npub static CHAPTER_ART: &[Art] = &[\n",
    );
    let q98 = q98::Artwork::load(&base);
    let mut hd = String::from("pub static HD_SOURCES: &[(&str, &str, [u32; 2])] = &[\n");
    q98.write_source_hashes(&PathBuf::from(env::var_os("OUT_DIR").unwrap()));
    for (i, file) in arts.iter().enumerate() {
        println!("cargo:rerun-if-changed={}", file.display());
        let source_file = media_path(file);
        let bytes = fs::read(&source_file).unwrap();
        assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
        let width = u32::from_be_bytes(bytes[16..20].try_into().unwrap());
        let height = u32::from_be_bytes(bytes[20..24].try_into().unwrap());
        let resource = file.file_stem().unwrap().to_str().unwrap();
        let path = file.strip_prefix(&base).unwrap().to_str().unwrap();
        // Bind patches to source PNGs, independently of packaged WebP encoding.
        use sha2::{Digest, Sha256};
        let hash = format!("{:x}", Sha256::digest(&bytes));
        hd.push_str(&format!("({path:?}, {hash:?}, [{width}, {height}]),\n"));
        let q98_file = q98.payload(path, [width, height], &hash);
        let rect = if resource.starts_with("CG") {
            let line = layouts
                .lines()
                .find(|line| line.split('\t').next() == Some(resource))
                .expect("sprite layout missing");
            let n: Vec<f32> = line
                .split('\t')
                .skip(1)
                .map(|n| n.parse().unwrap())
                .collect();
            let scale = (n.get(5).copied().unwrap_or(720.) - n[4]) / (n[3] - n[1]);
            [
                640. - (n[0] + n[2]) * 0.5 * scale,
                n[4] - n[1] * scale,
                width as f32 * scale,
                height as f32 * scale,
            ]
        } else {
            [0., 0., 1280., 720.]
        };
        // Android HD imports verify the original PNG even when the bank contains Q98.
        if embedded.android && q98_file.is_some() {
            embedded
                .art_sources
                .insert(file.clone(), file.canonicalize().unwrap());
        }
        let embedded_bytes = embedded.slice(q98_file.as_deref().unwrap_or(&source_file));
        source.push_str(&format!("Art {{resource:{resource:?},texture:{},path:{path:?},bytes:Some({embedded_bytes}),size:[{width}.,{height}.],sprite_rect:{rect:?}}},\n", i+17));
    }
    q98.base_art(&base, &mut hd, |file| {
        format!("include_bytes!({file:?}).as_slice()")
    });
    hd.push_str("];\n");
    fs::write(PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("hd_sources.rs"), hd).unwrap();
    println!("cargo:rerun-if-changed=src/render/original_art/picture_list.rs");
    for (i, picture) in picture_list::OVERLAYS.iter().enumerate() {
        let picture_list::Picture {
            id,
            path,
            size: [width, height],
            layer,
        } = *picture;
        assert!(layer < 3, "unexpected credit layer for {id}");
        source.push_str(&format!(
            "Art {{resource:{id:?},texture:{},path:{path:?},bytes:None,size:[{width}.,{height}.],sprite_rect:[0.,0.,1280.,720.]}},\n",
            17 + arts.len() + i
        ));
    }
    source.push_str(
        r#"];
pub fn art(resource:&str)->Option<&'static Art>{
    let resource=if ["FGCD02_ZH","FGCD03_ZH","FGCD04_ZH","FGCD05_ZH","FGCD06_ZH"]
        .iter().any(|alias|alias.eq_ignore_ascii_case(resource)){"FGCD01_ZH"}else{resource};
    let resource=if resource.eq_ignore_ascii_case("BG107N"){"BG007N1"}else if resource.eq_ignore_ascii_case("BG110"){"BG010"}else if resource.eq_ignore_ascii_case("BG044BN1H"){"BG044BN1"}else{resource};
    CHAPTER_ART.iter().find(|a|a.resource.eq_ignore_ascii_case(resource))
}
"#,
    );
    println!("cargo:rerun-if-changed=assets/cinematics/tv-ending");
    println!("cargo:rerun-if-changed=tools/import_tv_ending.py");
    let tv_folder = base.join(".build-deps").join("tv-ending");
    let python = if cfg!(windows) { "python" } else { "python3" };
    let status = Command::new(python)
        .arg("tools/import_tv_ending.py")
        .arg(&tv_folder)
        .current_dir(&base)
        .status()
        .expect("Python is required to prepare the ending movie");
    assert!(
        status.success(),
        "could not prepare the two ending clips with FFmpeg"
    );
    let mut banks: Vec<_> = fs::read_dir(&tv_folder)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|ext| ext == "mjpg"))
        .collect();
    banks.sort();
    assert!(!banks.is_empty(), "missing TV ending frames");
    source.push_str("pub static TV_ENDING_BANKS: &[AssetData] = &[\n");
    for bank in banks {
        source.push_str(&embedded.slice(&bank));
        source.push_str(",\n");
    }
    source.push_str("];\n");
    let sizes = embedded.slice(&tv_folder.join("sizes.le32"));
    source.push_str(&format!(
        "pub static TV_ENDING_SIZES: AssetData = {sizes};\n"
    ));
    let soundtrack = embedded.slice(&tv_folder.join("soundtrack.ogg"));
    source.push_str(&format!(
        "pub static TV_ENDING_AUDIO: AssetData = {soundtrack};\n"
    ));
    let catalog: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(base.join("assets/audio/music-loops.json")).unwrap(),
    )
    .unwrap();
    println!("cargo:rerun-if-changed=assets/audio/music-loops.json");
    let ids: std::collections::BTreeSet<_> = catalog["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["resource"].as_str().unwrap())
        .collect();
    source.push_str("pub static MUSIC_IDS: &[&str] = &[\n");
    for id in ids {
        source.push_str(&format!("{id:?},\n"));
    }
    source.push_str("];\npub fn has_music(resource: &str) -> bool { resource == \"TV_ENDING\" || MUSIC_IDS.contains(&resource) }\npub fn music_bytes(resource: &str) -> Option<AssetData> { (resource == \"TV_ENDING\").then_some(TV_ENDING_AUDIO) }\n");
    fs::write(
        PathBuf::from(env::var("OUT_DIR").unwrap()).join("chapter_assets.rs"),
        source,
    )
    .unwrap();
    embedded.finish();
}

fn media_path(path: &std::path::Path) -> std::path::PathBuf {
    if fs::metadata(path).is_ok_and(|m| m.len() < 260)
        && let Ok(name) = fs::read_to_string(path)
        && !name.is_empty()
        && !name.contains(['\0', '\n', '\r'])
        && std::path::Path::new(&name).is_relative()
        && std::path::Path::new(&name).extension() == path.extension()
    {
        let resolved = path.with_file_name(name);
        println!("cargo:rerun-if-changed={}", resolved.display());
        return resolved;
    }
    path.to_owned()
}
