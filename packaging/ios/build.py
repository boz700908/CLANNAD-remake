"""Build the iPad app: a Rust static library, an external media pack, and an
unsigned .ipa that any sideloading tool can re-sign.

The matching standard.pak is written next to the IPA and installed in Documents.
"""
import argparse
import hashlib
import shutil
import json
import os
import plistlib
import re
import struct
import subprocess
import sys
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
PACKAGING = Path(__file__).resolve().parent
DEVICE = "aarch64-apple-ios"
SIMULATOR = "aarch64-apple-ios-sim"
BUNDLE = "CLANNAD.app"
EXECUTABLE = "CLANNAD"
MAGIC = b"CLNPKR1\n"
MINIMUM_OS = "15.0"

# Frameworks for the UIKit host's document picker and game controller input.
HOST_FRAMEWORKS = ("UniformTypeIdentifiers", "GameController", "CoreHaptics")


def run(*args, **kwargs):
    return subprocess.run(args, check=True, **kwargs)


def sdk_path(sdk):
    return run("xcrun", "--sdk", sdk, "--show-sdk-path",
               capture_output=True, text=True).stdout.strip()


def profile_version():
    for line in (ROOT / "Cargo.toml").read_text().splitlines():
        if line.startswith("version = "):
            return line.split('"')[1]
    raise SystemExit("Cargo.toml has no version")


def rust_library(target, profile, accessibility=False):
    """Build the static library and read back both the pack plan and the exact
    set of system libraries the archive links against."""
    command = ["cargo", "rustc", "--locked", "--lib", "--crate-type", "staticlib",
               "--profile", profile, "--target", target,
               "--", "--print", "native-static-libs"]
    if accessibility:
        command[command.index("--"):command.index("--")] = ["--features", "accessibility"]
    # `--print native-static-libs` writes a linker argument list to stderr.
    # Colour codes would end up inside the arguments, so ask cargo for plain
    # text even when the ambient environment wants colour in the CI log.
    environment = dict(os.environ, CARGO_TERM_COLOR="never")
    result = subprocess.run(command, cwd=ROOT, capture_output=True, text=True, env=environment)
    if result.returncode:
        sys.stderr.write(result.stderr)
        raise SystemExit(result.returncode)
    plain = re.sub(r"\x1b\[[0-9;]*m", "", result.stdout + result.stderr)
    native = None
    for line in plain.splitlines():
        if "native-static-libs:" in line:
            native = line.split("native-static-libs:", 1)[1].strip()
    if not native:
        sys.stderr.write(result.stderr)
        raise SystemExit("cargo did not report the archive's link dependencies")
    directory = ROOT / "target" / target / {"dev": "debug", "test": "debug"}.get(profile, profile)
    library = directory / "libclannad_remake.a"
    if not library.is_file():
        sys.stderr.write(result.stderr[-4000:])
        raise SystemExit(f"missing static library: {library}")
    # OUT_DIR sits under build/<crate>-<hash>/out on older cargo and under
    # build/<crate>/<hash>/out on newer ones, so match the tail only.
    plans = sorted(directory.rglob("out/ios-pack-plan.json"),
                   key=lambda path: path.stat().st_mtime)
    if not plans:
        sys.stderr.write("cargo stdout:\n" + result.stdout[-3000:] + "\n")
        sys.stderr.write("cargo stderr:\n" + result.stderr[-4000:] + "\n")
    return library, plans[-1] if plans else None, native


def link_flags(native):
    """rustc already prints linker flags ("-framework Foo -lSystem"), so pass
    them through and drop the repeats its dependency graph produces."""
    tokens = native.split()
    pairs = []
    index = 0
    while index < len(tokens):
        if tokens[index] == "-framework":
            pairs.append(tuple(tokens[index:index + 2]))
            index += 2
        else:
            pairs.append((tokens[index],))
            index += 1
    seen = set()
    flags = []
    for pair in pairs:
        if pair in seen:
            continue
        seen.add(pair)
        flags.extend(pair)
    return flags


def build_pack(plan_path, destination, prune=False):
    """Concatenate the payload exactly where the frozen offsets expect it.

    `prune` releases each source once its bytes are in the pack. The pack is a
    copy of the repository's own media, so `git checkout -- assets` restores it;
    this exists for machines where the media and the pack cannot both fit.
    """
    plan = json.loads(plan_path.read_text())
    header = plan["header"]
    slots = plan["slots"]
    if len(slots) != plan["count"]:
        raise SystemExit("pack plan slot count mismatch")
    position = header
    total = 0
    with open(destination, "wb") as out:
        out.write(MAGIC)
        out.write(struct.pack("<QQ", plan["payload"], plan["count"]))
        out.write(b"\0" * (header - 24))
        for slot in slots:
            offset = slot["offset"]
            if offset != position:
                # A duplicate payload already written earlier in the pack.
                if offset > position:
                    raise SystemExit(f"unexpected gap before {slot['path']}")
                continue
            with open(slot["path"], "rb") as source:
                copied = 0
                while chunk := source.read(1 << 22):
                    out.write(chunk)
                    copied += len(chunk)
            if copied != slot["length"]:
                raise SystemExit(f"{slot['path']} changed since the build: "
                                 f"{copied} != {slot['length']}")
            position += copied
            total = position
            if prune:
                # Truncate rather than unlink: the space comes back at once, and
                # the checkout keeps its file list for `git checkout -- assets`.
                with open(slot["path"], "r+b") as consumed:
                    consumed.truncate(0)
        expected = header + plan["payload"]
        if total != expected:
            raise SystemExit(f"pack ended at {total}, expected {expected}")
    return total


def bundle(app, library, native, simulator, version, build, audio, accessibility=False):
    if app.exists():
        subprocess.run(["chmod", "-R", "u+w", str(app)], check=False)
        subprocess.run(["rm", "-rf", str(app)], check=True)
    app.mkdir(parents=True)
    sdk = "iphonesimulator" if simulator else "iphoneos"
    sysroot = sdk_path(sdk)
    flags = ["-arch", "arm64", "-isysroot", sysroot, "-fobjc-arc", "-O2",
             f"-mios{'-simulator' if simulator else ''}-version-min={MINIMUM_OS}"]
    if accessibility:
        flags.append("-DCLANNAD_ACCESSIBILITY=1")
    av = audio / "install"
    host = [flag for name in HOST_FRAMEWORKS for flag in ("-framework", name)]
    run("xcrun", "--sdk", sdk, "clang", *flags,
        str(PACKAGING / "main.m"), str(PACKAGING / "setup.m"), str(PACKAGING / "native_input.m"), str(PACKAGING / "opening.c"), str(PACKAGING / "movie.c"),
        "-I" + str(av / "include"), str(library),
        *[str(av / "lib" / f"lib{name}.a") for name in ("avformat", "avcodec", "swscale", "avutil")],
        "-o", str(app / EXECUTABLE), *link_flags(native), *host, "-Wl,-dead_strip")
    license_dir = app / "Licenses" / "FFmpeg"
    license_dir.mkdir(parents=True)
    shutil.copy2(audio / "ffmpeg-8.1.4.tar.xz", license_dir)
    shutil.copy2(audio / "ffmpeg-8.1.4" / "COPYING.LGPLv2.1", license_dir)
    shutil.copy2(PACKAGING / "build-audio.sh", license_dir)
    info = plistlib.loads((PACKAGING / "Info.plist").read_bytes())
    info["CFBundleShortVersionString"] = version
    info["CFBundleVersion"] = str(build)
    (app / "Info.plist").write_bytes(plistlib.dumps(info))
    icon = ROOT / "assets/branding/app-icon.png"
    if icon.is_file():
        for name, size in (("icon-152", 152), ("icon-167", 167), ("icon-1024", 1024)):
            run("sips", "-z", str(size), str(size), str(icon), "--out", str(app / f"{name}.png"),
                stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        icons = plistlib.loads((app / "Info.plist").read_bytes())
        icons["CFBundleIcons"] = {"CFBundlePrimaryIcon": {"CFBundleIconFiles": ["icon-152", "icon-167"]}}
        icons["CFBundleIcons~ipad"] = {"CFBundlePrimaryIcon": {"CFBundleIconFiles": ["icon-152", "icon-167"]}}
        (app / "Info.plist").write_bytes(plistlib.dumps(icons))
    # The app switcher snapshots a Metal layer as black, so the host fades this
    # still in when the scene resigns active.
    cover = ROOT / "assets/art/hill.png"
    if cover.is_file():
        run("sips", "-Z", "1400", str(cover), "--out", str(app / "cover.png"),
            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    return app


def package_ipa(app, destination):
    with zipfile.ZipFile(destination, "w", zipfile.ZIP_DEFLATED, compresslevel=6) as ipa:
        for path in sorted(app.rglob("*")):
            if path.is_dir():
                continue
            relative = Path("Payload") / app.name / path.relative_to(app)
            stored = path.name == EXECUTABLE
            ipa.write(path, str(relative),
                      zipfile.ZIP_STORED if stored else zipfile.ZIP_DEFLATED)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--accessibility", action="store_true")
    parser.add_argument("--simulator", action="store_true",
                        help="build for the iPad simulator instead of a device")
    parser.add_argument("--profile", default="ios", help="cargo profile (default: ios)")
    parser.add_argument("--release", action="store_true", help="use the release profile")
    parser.add_argument("--skip-pack", action="store_true",
                        help="reuse an existing standard.pak")
    parser.add_argument("--no-pack", action="store_true",
                        help="skip the media pack entirely; the .ipa never "
                             "contains it, so a code-only change does not need "
                             "another copy")
    parser.add_argument("--plan", type=Path,
                        help="pack plan to use instead of the one cargo just wrote")
    parser.add_argument("--prune-sources", action="store_true",
                        help="delete each source file once it is inside the pack "
                             "(restore later with git checkout -- assets)")
    parser.add_argument("--build-number", type=int, default=1)
    parser.add_argument("--sign", metavar="IDENTITY",
                        help="codesign the .app with this identity (default: unsigned)")
    args = parser.parse_args()
    sys.path.insert(0, str(ROOT / "tools"))
    from verify_audio_policy import check_source
    check_source(ROOT)
    if args.release:
        args.profile = "release"
    target = SIMULATOR if args.simulator else DEVICE
    version = profile_version()

    sdk = "iphonesimulator" if args.simulator else "iphoneos"
    audio = ROOT / "target" / "ios-audio" / sdk
    run("bash", str(PACKAGING / "build-audio.sh"), sdk, str(audio))
    library, plan, native = rust_library(target, args.profile, args.accessibility)
    if args.plan:
        if plan is None or json.loads(plan.read_text())["sha256"] != json.loads(args.plan.read_text())["sha256"]:
            raise SystemExit("requested plan does not match this executable")
        plan = args.plan
    dist = ROOT / "dist"
    if not dist.is_dir():
        dist.mkdir(parents=True)
    suffix = "-simulator" if args.simulator else ""
    if args.accessibility: suffix += "-accessibility"
    work = ROOT / "target/ios-packaging"
    if not work.is_dir():
        work.mkdir(parents=True)
    pack = dist / "standard.pak"
    app = bundle(work / BUNDLE, library, native, args.simulator, version, args.build_number, audio, args.accessibility)
    if args.accessibility:
        for source, destination in [
            ("packaging/accessibility/README.zh-CN.txt", "README-Accessibility.txt"),
            ("assets/accessibility/NOTICE.txt", "CPyMO-FEEDBACK-NOTICE.txt"),
            ("assets/accessibility/LICENSE.txt", "CPyMO-LICENSE.txt"),
        ]:
            shutil.copy2(ROOT / source, app / destination)
    if args.no_pack:
        print(f"{pack} (skipped)")
    else:
        if plan is None:
            raise SystemExit("build script did not write ios-pack-plan.json")
        if not args.skip_pack or not pack.is_file():
            size = build_pack(plan, pack, args.prune_sources)
            print(f"{pack} ({size:,} bytes)")
        else:
            print(f"{pack} (reused)")

    if not args.no_pack:
        with pack.open("rb") as handle:
            digest = hashlib.file_digest(handle, "sha256").hexdigest()
        if digest != json.loads(plan.read_text())["sha256"]:
            raise SystemExit("standard.pak does not match the executable's build plan")
        (dist / "standard.pak.sha256").write_text(f"{digest}  standard.pak\n")
    if args.sign:
        run("codesign", "--force", "--sign", args.sign, "--timestamp=none", str(app))
    output = dist / f"clannad-remake-v{version}-ios-arm64{suffix}-unsigned.ipa"
    package_ipa(app, output)
    print(f"{output} ({output.stat().st_size:,} bytes)")
    if not args.simulator:
        print("Standard.pak goes into the iPad's CLANNAD/Documents folder; the .ipa "
              "contains no media.")


if __name__ == "__main__":
    main()
