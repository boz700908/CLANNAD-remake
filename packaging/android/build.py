"""Build and sign the offline arm64 APK using Rust and the Linux Android SDK."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import zipfile
import xml.etree.ElementTree as ET

from assets import build_banks
from icons import compile_icons

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))
from release_metadata import metadata, signing_identity, certificate, sign_archive

TARGET = "aarch64-linux-android"
RUNTIME_TEXT = (
    "assets/story/opening.json",
    "assets/story/japanese.json",
    "assets/direction/opening.json",
)
# prism ships as an AAR: a Java bridge plus the arm64 native library that the
# game loads by name at run time.
PRISM_AAR = "release/prism-release.aar"
PRISM_CLASSES = "classes.jar"
PRISM_NATIVE = "jni/arm64-v8a/libprism.so"
# The AAR's Java is dexed at the game's own floor, not at the 8.0 that prism's
# backends need. d8 stamps the dex file with the version it was built for, and
# the runtime opens every classesN.dex of the APK when the process starts, so a
# file stamped 8.0 would keep the game from launching on 7.0 even though nothing
# there ever calls into it. The 8.0 test lives in the game's own code.
PRISM_DEX_MIN_API = "24"


def run(*args, **kwargs):
    return subprocess.run(args, check=True, **kwargs)


def native_library(sdk):
    if os.environ.get("ANDROID_NDK_HOME"):
        ndk = Path(os.environ["ANDROID_NDK_HOME"])
    else:
        ndk = max((sdk / "ndk").iterdir(), key=lambda p: tuple(map(int, p.name.split("."))))
    tools = ndk / "toolchains/llvm/prebuilt/linux-x86_64/bin"
    clang = tools / f"{TARGET}24-clang"
    if not clang.is_file():
        raise SystemExit(f"Missing Android NDK compiler: {clang}")
    env = dict(os.environ, CC_aarch64_linux_android=str(clang),
               CXX_aarch64_linux_android=str(clang) + "++",
               AR_aarch64_linux_android=str(tools / "llvm-ar"),
               CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER=str(clang))
    cmd = ["cargo", "rustc", "--lib", "--crate-type", "cdylib", "--profile", "android",
           "--locked", "--target", TARGET, "--message-format=json-render-diagnostics",
           "--", "-C", "link-arg=-Wl,-z,max-page-size=16384,-z,defs",
           "-C", "link-arg=-l:libc++.a"]
    result = run(*cmd, cwd=ROOT, env=env, stdout=subprocess.PIPE, text=True)
    manifest = library = None
    for line in result.stdout.splitlines():
        message = json.loads(line)
        if message["reason"] == "build-script-executed":
            path = Path(message["out_dir"]) / "android-assets.txt"
            if path.is_file():
                manifest = path
        if message["reason"] == "compiler-artifact" and message["target"]["name"] == "clannad_remake":
            library = next((Path(p) for p in message["filenames"] if p.endswith(".so")), None)
    if not library or not manifest:
        raise RuntimeError("Cargo did not produce the Android library and asset manifest")
    return library, [Path(p) for p in manifest.read_text().splitlines()], ndk


def unpack_prism(stage):
    """Extract prism's Java bridge and native library from its AAR.

    The Java half is dexed on its own, as a second dex file, because the game's
    own classes are compiled from source here instead. It reaches for APIs that
    only exist from Android 8.0 on, which is why the game never uses prism below
    that level; those classes are simply never resolved on older devices.
    """
    aar = Path(os.environ.get("PRISM_ANDROID_AAR") or ROOT / ".build-deps/prism" / PRISM_AAR)
    if not aar.is_file():
        raise SystemExit(
            f"Missing prism AAR: {aar}. "
            "Run tools/fetch_prism.py --platform android-aarch64 to download it."
        )
    root = aar.parents[1]
    if not (root / "NOTICE").is_file() or not (root / "LICENSES").is_dir():
        raise SystemExit(f"{root} is missing prism's NOTICE or LICENSES; fetch prism again")
    extracted = stage / "prism"
    with zipfile.ZipFile(aar) as bundle:
        bundle.extract(PRISM_CLASSES, extracted)
        bundle.extract(PRISM_NATIVE, extracted)
    return root, extracted / PRISM_CLASSES, extracted / PRISM_NATIVE


def signing_key(release, work, identity=None):
    if release:
        identity = identity or signing_identity()
        certificate(identity)
        # PKCS12 reuses its store password for the key. apksigner reads repeated
        # file: password sources sequentially, so specify this one-line file once.
        return ["--ks", identity.keystore, "--ks-key-alias", identity.alias,
                "--ks-pass", "file:" + str(identity.password_file)]
    key = Path.home() / ".android/debug.keystore"
    if not key.is_file():
        key = work / "debug.keystore"
        if not key.is_file():
            run("keytool", "-genkeypair", "-keystore", key, "-alias", "androiddebugkey",
                "-storepass", "android", "-keypass", "android", "-keyalg", "RSA",
                "-validity", "10000", "-dname", "CN=Android Debug")
    return ["--ks", key, "--ks-key-alias", "androiddebugkey", "--ks-pass", "pass:android"]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--release-key", dest="release_key", action="store_true",
                      help="use the configured publisher key (default)")
    mode.add_argument("--debug-key", dest="release_key", action="store_false",
                      help="explicitly build a development APK with the debug key")
    parser.set_defaults(release_key=True)
    parser.add_argument("--signing-config", type=Path, help="local publisher signing.json (never packaged)")
    args = parser.parse_args()
    release = metadata()
    identity = signing_identity(args.signing_config) if args.release_key else None
    sdk = Path(os.getenv("ANDROID_HOME") or os.getenv("ANDROID_SDK_ROOT") or Path.home() / "android-sdk")
    tools = sdk / "build-tools/35.0.0"
    work = ROOT / "target/android-packaging"
    work.mkdir(parents=True, exist_ok=True)
    signing = signing_key(args.release_key, work, identity)
    from verify_audio_policy import check_source, check_binary_marker
    check_source(ROOT)
    library, paths, ndk = native_library(sdk)
    check_binary_marker(library)
    forbidden = [p for p in paths if (ROOT / "assets/audio") in p.resolve().parents]
    if forbidden:
        raise RuntimeError(f"Original audio entered an APK asset bank: {forbidden[0]}")
    helper = ROOT / "target/android-audio-helper"
    run("bash", ROOT / "packaging/android/build-audio-helper.sh", helper, ndk)

    dist = ROOT / "dist"
    dist.mkdir(exist_ok=True)
    kind = "" if args.release_key else "-debug"
    output = dist / f"clannad-remake-v{release.version}-android-arm64{kind}.apk"
    # The APK ZIP32 fields are unsigned. Python's conservative ZIP64 switch is 2 GiB.
    zipfile.ZIP64_LIMIT = (1 << 32) - 1
    with tempfile.TemporaryDirectory(dir=work) as temporary:
        stage = Path(temporary)
        payloads = build_banks(paths, stage, ROOT / "target/android-art-cache")
        unsigned, aligned, signed = [stage / (name + ".apk") for name in ("unsigned", "aligned", "signed")]
        android_jar = sdk / "platforms/android-35/android.jar"
        prism_root, prism_classes, prism_native = unpack_prism(stage)
        run("javac", "--release", "8", "-classpath", android_jar, "-d", stage / "game",
            *sorted(Path(__file__).parent.glob("*.java")))
        run(tools / "d8", "--min-api", "24", "--lib", android_jar, "--output", stage,
            *sorted((stage / "game").rglob("*.class")))
        prism_dex = stage / "prism-dex"
        prism_dex.mkdir()
        run(tools / "d8", "--min-api", PRISM_DEX_MIN_API, "--lib", android_jar,
            "--output", prism_dex, prism_classes)
        (prism_dex / "classes.dex").replace(stage / "classes2.dex")
        resources = compile_icons(ROOT / "assets/branding/app-icon.png", stage, tools / "aapt2")
        namespace = "http://schemas.android.com/apk/res/android"
        ET.register_namespace("android", namespace)
        manifest = ET.parse(Path(__file__).with_name("AndroidManifest.xml"))
        manifest.getroot().set("{" + namespace + "}versionName", release.version)
        manifest.getroot().set("{" + namespace + "}versionCode", str(release.build))
        manifest_path = stage / "AndroidManifest.xml"
        manifest.write(manifest_path, encoding="utf-8", xml_declaration=True)
        run(tools / "aapt2", "link", "-I", android_jar,
            "--manifest", manifest_path, "-o", unsigned, resources)
        with zipfile.ZipFile(unsigned, "a", allowZip64=False) as apk:
            apk.write(stage / "classes.dex", "classes.dex")
            apk.write(stage / "classes2.dex", "classes2.dex")
            apk.write(library, "lib/arm64-v8a/libclannad_remake.so", zipfile.ZIP_DEFLATED, compresslevel=6)
            apk.write(prism_native, "lib/arm64-v8a/libprism.so", zipfile.ZIP_DEFLATED, compresslevel=6)
            apk.write(helper / "libclannad_op_audio.so", "lib/arm64-v8a/libclannad_op_audio.so", zipfile.ZIP_DEFLATED)
            for item in ("COPYING.LGPLv2.1", "ffmpeg-8.1.4.tar.xz"):
                apk.write(helper / item, "assets/licenses/ffmpeg/" + item)
            apk.write(ROOT / "packaging/android/build-audio-helper.sh", "assets/licenses/ffmpeg/build-audio-helper.sh")
            apk.write(ROOT / "assets/fonts/OFL.txt", "assets/licenses/OFL.txt", zipfile.ZIP_DEFLATED)
            apk.write(ROOT / "vendor/glyphon/LICENSE-MIT", "assets/licenses/glyphon-MIT.txt", zipfile.ZIP_DEFLATED)
            apk.write(prism_root / "NOTICE", "assets/licenses/prism/NOTICE.txt",
                      zipfile.ZIP_DEFLATED, compresslevel=6)
            for licence in sorted((prism_root / "LICENSES").rglob("*")):
                if licence.is_file():
                    apk.write(licence,
                              "assets/licenses/prism/" + licence.relative_to(prism_root).as_posix(),
                              zipfile.ZIP_DEFLATED, compresslevel=6)
            for path in RUNTIME_TEXT:
                apk.write(ROOT / path, path, zipfile.ZIP_DEFLATED, compresslevel=6)
            for path in payloads:
                apk.write(path, "assets/" + path.name, zipfile.ZIP_STORED)
                path.unlink()
        run(tools / "zipalign", "-P", "16", "4", unsigned, aligned)
        unsigned.unlink()
        run(tools / "apksigner", "sign", *signing, "--v4-signing-enabled", "true", "--out", signed, aligned)
        aligned.unlink()
        run(tools / "apksigner", "verify", "--verbose", "--print-certs", signed)
        run(tools / "zipalign", "-c", "-P", "16", "4", signed)
        # Android 11+ can use this optional sidecar for ADB incremental delivery.
        # The APK retains v2/v3 signatures for ordinary installation on API 24+.
        signature = Path(str(signed) + ".idsig")
        if not signature.is_file():
            raise RuntimeError("Signing did not produce the v4 incremental signature")
        signed.replace(output)
        signature.replace(Path(str(output) + ".idsig"))
    print(f"{output} ({output.stat().st_size:,} bytes)")
    if identity is not None:
        sign_archive(output, identity)


if __name__ == "__main__":
    main()
