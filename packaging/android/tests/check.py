"""Run focused Android HD checks without linking the full embedded desktop game."""
import os
import shutil
from pathlib import Path
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[3]


def main():
    subprocess.run([sys.executable, "-B", ROOT / "packaging/android/test_build_policy.py"], check=True)
    sdk = Path(os.getenv("ANDROID_HOME") or os.getenv("ANDROID_SDK_ROOT") or Path.home() / "android-sdk")
    android = sdk / "platforms/android-35/android.jar"
    with tempfile.TemporaryDirectory(prefix="clannad-hd-java-") as temp:
        sources = sorted((ROOT / "packaging/android").glob("*.java"))
        sources += sorted((ROOT / "packaging/android/tests").glob("*.java"))
        subprocess.run(["javac", "--release", "8", "-classpath", str(android), "-d", temp, *map(str, sources)], check=True)
        subprocess.run(["java", "-cp", temp + os.pathsep + str(android), "org.springhill.clannadremake.HdArtworkTest"], check=True)
        subprocess.run(["java", "-cp", temp + os.pathsep + str(android), "org.springhill.clannadremake.SubscreenTest"], check=True)
    with tempfile.TemporaryDirectory(prefix="clannad-hd-unit-") as temp:
        crate = Path(temp)
        (crate / "src").mkdir()
        (crate / "Cargo.toml").write_text('''[package]
name="clannad-hd-unit"
version="0.1.0"
edition="2024"
[dependencies]
anyhow="1"
libwebp-sys={version="0.14.5",default-features=false}
image={version="0.25",default-features=false,features=["webp"]}
serde={version="1",features=["derive"]}
serde_json="1"
sha2="0.10"
flate2="1"
zip={version="=9.9.0",default-features=false,features=["deflate-flate2"]}
''')
        shutil.copyfile(ROOT / "Cargo.lock", crate / "Cargo.lock")
        # Keep the real loader and decoder. The separate patch installer depends on
        # the game's generated asset tables, which are absent from this fixture.
        render = ROOT / "src/render"
        hd = crate / "src/hd_art"
        hd.mkdir()
        shutil.copyfile(render / "hd_art.rs", crate / "src/hd_art.rs")
        for module in ("webp.rs", "downscale.rs"):
            shutil.copyfile(render / "hd_art" / module, hd / module)
        (hd / "patch.rs").write_text("""pub struct Layer;
pub fn active() -> Option<Layer> { None }
impl Layer {
    pub fn compatible(&self, _: &str, _: &str) -> bool { unreachable!() }
    pub fn hash(&self, _: &str) -> Option<&str> { unreachable!() }
}
""")
        source = '#![allow(dead_code)]\nmod hd_art;\n'
        for name, path in (("hd_request", "textures/hd_request.rs"), ("zip_reader", "hd_art/zip_reader.rs")):
            source += f'#[path="{(render / path).as_posix()}"]\nmod {name};\n'
        (crate / "src/lib.rs").write_text(source)
        # This isolated crate has no game build script or bundled portraits.
        (crate / "q98-hashes.rs").write_text("&[]")
        env = dict(os.environ, OUT_DIR=str(crate))
        env.setdefault("CARGO_TARGET_DIR", str(ROOT / "target/hd-loader-tests"))
        env.setdefault("CARGO_NET_OFFLINE", "true")
        subprocess.run(["cargo", "test", "--manifest-path", str(crate / "Cargo.toml")], env=env, check=True)


if __name__ == "__main__":
    main()
