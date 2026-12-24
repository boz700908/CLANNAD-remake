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
from verify_audio_policy import check_binary_marker, check_source, forbidden

TARGET = "aarch64-linux-android"
RUNTIME_TEXT = (
    "assets/story/opening.json",
    "assets/direction/opening.json",
)


def host_exec(args):
    """Use native executables or the SDK's Java entry points; never cmd.exe."""
    values = [str(arg) for arg in args]
    if not sys.platform.startswith("win") or not values:
        return values
    first = Path(values[0])
    if not (first.is_absolute() or first.parent != Path(".")):
        return values
    tool = exe_tool(first)
    if tool.suffix.lower() not in (".bat", ".cmd"):
        return [str(tool), *values[1:]]
    name = tool.stem.lower()
    if name not in ("d8", "apksigner"):
        raise SystemExit(f"Unsupported Windows batch tool: {tool}; use a native executable")
    jar = next((folder / (name + ".jar") for folder in
                (tool.parent, tool.parent / "lib", tool.parent.parent / "framework")
                if (folder / (name + ".jar")).is_file()), None)
    if jar is None:
        raise SystemExit(f"Missing SDK Java tool: {name}.jar near {tool}")
    params = [arg for arg in values[1:] if not arg.startswith("-J")]
    java_opts = ["-" + arg[2:] for arg in values[1:] if arg.startswith("-J")]
    for prefix, default in (("-Xmx", "-Xmx1024M"), ("-Xss", "-Xss1m")):
        if not any(option.startswith(prefix) for option in java_opts):
            java_opts.append(default)
    entry = ["-cp", str(jar), "com.android.tools.r8.D8"] if name == "d8" else ["-jar", str(jar)]
    return ["java", *java_opts, *entry, *params]


def exe_tool(path):
    """给只接受路径的下游模块（icons.compile_icons）返回带扩展名的可执行文件。"""
    path = Path(path)
    if sys.platform.startswith("win") and not path.suffix:
        for suffix in (".exe", ".bat", ".cmd"):
            if Path(str(path) + suffix).is_file():
                return Path(str(path) + suffix)
    return path


def run(*args, **kwargs):
    return subprocess.run(host_exec(args), check=True, **kwargs)


def host_tag():
    """NDK 只带当前主机的 prebuilt；上游写死 linux-x86_64，Windows 上会找不到 clang。"""
    if sys.platform.startswith("win"):
        return "windows-x86_64"
    if sys.platform == "darwin":
        return "darwin-x86_64"
    return "linux-x86_64"


def clang_exec(base):
    """NDK 的 `bin/<triple>-clang` 在 Windows 上是 sh 脚本，真正的入口是 `.cmd`。"""
    if sys.platform.startswith("win") and Path(str(base) + ".cmd").is_file():
        return str(base) + ".cmd"
    return str(base)


def ndk_directory(sdk):
    if os.environ.get("ANDROID_NDK_HOME"):
        return Path(os.environ["ANDROID_NDK_HOME"])
    folder = sdk / "ndk"
    installed = [path for path in folder.iterdir()
                 if path.is_dir() and all(part.isdecimal() for part in path.name.split("."))] if folder.is_dir() else []
    if not installed:
        raise SystemExit("Missing Android NDK: install it with SDK Manager or set ANDROID_NDK_HOME")
    return max(installed, key=lambda path: tuple(map(int, path.name.split("."))))


def native_library(sdk, accessibility=False, profile="android"):
    ndk = ndk_directory(sdk)
    tools = ndk / "toolchains/llvm/prebuilt" / host_tag() / "bin"
    raw_clang = tools / f"{TARGET}24-clang"
    if not raw_clang.is_file():
        raise SystemExit(f"Missing Android NDK compiler: {raw_clang}")
    # Windows 上 `++` 要加在 `.cmd` 之前，不能直接拼在末尾。
    clang = clang_exec(raw_clang)
    clangxx = clang_exec(raw_clang.with_name(raw_clang.name + "++"))
    llvm_ar = tools / "llvm-ar"
    if not llvm_ar.is_file() and Path(str(llvm_ar) + ".exe").is_file():
        llvm_ar = Path(str(llvm_ar) + ".exe")
    env = dict(os.environ, CC_aarch64_linux_android=clang,
               CXX_aarch64_linux_android=clangxx,
               AR_aarch64_linux_android=str(llvm_ar),
               CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER=clang)
    cmd = ["cargo", "rustc", "--lib", "--crate-type", "cdylib", "--profile", profile,
           "--locked", "--target", TARGET, "--message-format=json-render-diagnostics",
           "--", "-C", "link-arg=-Wl,-z,max-page-size=16384,-z,defs",
           "-C", "link-arg=-l:libc++.a"]
    if accessibility:cmd[cmd.index("--"):cmd.index("--")]=["--features","accessibility"]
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


def check_asset_paths(paths):
    for path in paths:
        if (ROOT / "assets/audio") in path.resolve().parents:
            raise RuntimeError(f"Original audio entered an APK asset bank: {path}")
        if path.suffix.lower() == ".g00" or (
            path.suffix.lower() == ".png" and path.is_relative_to(ROOT)
            and forbidden(path.relative_to(ROOT).as_posix())
        ):
            raise RuntimeError(f"Original image entered an APK asset bank: {path}")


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
    parser.add_argument("--accessibility",action="store_true",help="build separate accessibility edition")
    parser.add_argument("--profile",choices=["android","dev"],default="android")
    args = parser.parse_args()
    check_source(ROOT)
    release = metadata()
    identity = signing_identity(args.signing_config) if args.release_key else None
    sdk = Path(os.getenv("ANDROID_HOME") or os.getenv("ANDROID_SDK_ROOT") or Path.home() / "android-sdk")
    tools = sdk / "build-tools/35.0.0"
    work = ROOT / "target/android-packaging"
    work.mkdir(parents=True, exist_ok=True)
    signing = signing_key(args.release_key, work, identity)
    library, paths, ndk = native_library(sdk,args.accessibility,args.profile)
    check_binary_marker(library)
    check_asset_paths(paths)
    helper = ROOT / "target/android-audio-helper"
    # 交叉编译 ffmpeg 需要 POSIX make，Windows 上默认没有。若设置了
    # `CLANNAD_PREBUILT_AUDIO_HELPER`，就直接复用已编译好的 arm64 helper，
    # 目录里必须同时有三件 LGPL 合规产物（官方 APK 的 lib/arm64-v8a 与
    # assets/licenses/ffmpeg 下都能原样取出）。默认行为不变。
    prebuilt = os.environ.get("CLANNAD_PREBUILT_AUDIO_HELPER")
    if prebuilt:
        helper = Path(prebuilt)
        required = ("libclannad_op_audio.so", "COPYING.LGPLv2.1", "ffmpeg-8.1.4.tar.xz")
        missing = [name for name in required if not (helper / name).is_file()]
        if missing:
            raise SystemExit(f"预编译音频 helper 缺少 {missing[0]}：{helper}")
    else:
        run("bash", ROOT / "packaging/android/build-audio-helper.sh", helper, ndk)

    dist = ROOT / "dist"
    dist.mkdir(exist_ok=True)
    kind=("-accessibility" if args.accessibility else "")+("" if args.release_key else "-debug")
    output = dist / f"clannad-remake-v{release.version}-android-arm64{kind}.apk"
    # The APK ZIP32 fields are unsigned. Python's conservative ZIP64 switch is 2 GiB.
    zipfile.ZIP64_LIMIT = (1 << 32) - 1
    with tempfile.TemporaryDirectory(dir=work) as temporary:
        stage = Path(temporary)
        payloads = build_banks(paths, stage, ROOT / "target/android-art-cache")
        unsigned, aligned, signed = [stage / (name + ".apk") for name in ("unsigned", "aligned", "signed")]
        android_jar = sdk / "platforms/android-35/android.jar"
        run("javac", "--release", "8", "-encoding", "UTF-8", "-classpath", android_jar, "-d", stage,
            *sorted(Path(__file__).parent.glob("*.java")))
        run(tools / "d8", "--min-api", "24", "--lib", android_jar, "--output", stage,
            *sorted(stage.rglob("*.class")))
        resources = compile_icons(ROOT / "assets/branding/app-icon.png", stage, exe_tool(tools / "aapt2"))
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
            apk.write(library, "lib/arm64-v8a/libclannad_remake.so", zipfile.ZIP_DEFLATED, compresslevel=6)
            apk.write(helper / "libclannad_op_audio.so", "lib/arm64-v8a/libclannad_op_audio.so", zipfile.ZIP_DEFLATED)
            for item in ("COPYING.LGPLv2.1", "ffmpeg-8.1.4.tar.xz"):
                apk.write(helper / item, "assets/licenses/ffmpeg/" + item)
            apk.write(ROOT / "packaging/android/build-audio-helper.sh", "assets/licenses/ffmpeg/build-audio-helper.sh")
            apk.write(ROOT / "assets/fonts/OFL.txt", "assets/licenses/OFL.txt", zipfile.ZIP_DEFLATED)
            apk.write(ROOT / "vendor/glyphon/LICENSE-MIT", "assets/licenses/glyphon-MIT.txt", zipfile.ZIP_DEFLATED)
            if args.accessibility:
                apk.write(ROOT/"packaging/accessibility/README.zh-CN.txt","assets/accessibility-readme.txt")
                apk.write(ROOT/"assets/accessibility/NOTICE.txt","assets/licenses/CPyMO-FEEDBACK-NOTICE.txt")
                apk.write(ROOT/"assets/accessibility/LICENSE.txt","assets/licenses/CPyMO-LICENSE.txt")
            apk.write(ROOT / "packaging/android/libwebp-COPYING.txt", "assets/licenses/libwebp-COPYING.txt", zipfile.ZIP_DEFLATED)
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
