"""Check that public sources and native packages require player-supplied dialogue, audio and films."""
from pathlib import Path
import argparse
import fnmatch
import hashlib
import json
import mmap
import os
import re
import subprocess
import tempfile

MARKER = b"CLANNAD_AUDIO_POLICY_EXTERNAL_ORIGINAL_V1"
CONTENT_POLICY = "CLANNAD_EXTERNAL_CONTENT_V1"
# This standalone excerpt is separate from the original game's external movie files.
TV_SOURCES = {
    "assets/cinematics/tv-ending/After-Story-11m33s-16m17s-part1.mp4": "82da3435dadaec285eb5e22711dc53c05530ef3e2894b66fcc85079deb1d2b1a",
    "assets/cinematics/tv-ending/After-Story-11m33s-16m17s-part2.mp4": "7fe85f76114b2e5cf2c690185b02bc964472621077c9099731bc1525a24944f6",
    "assets/cinematics/tv-ending/source.json": "e768021b0f6f630b2c9d59cbed89acb2a7a2476e90e57bd6e887998050af9b2d"
}
PRIVATE = (
    "assets/cinematics/credits/*.png",
    "assets/cinematics/true-credits/*.png",
    "assets/cinematics/kotomi-letter/*.png",
    "assets/branding/clannad-copyright.png",
    "assets/branding/clannad-ruby.png",
    "assets/branding/clannad-wordmark.png",
    "assets/branding/key-presented.png",
    "assets/story/japanese.json", "assets/story/after*-captions.json",
    "assets/story/opening-*.json", "assets/direction/opening-*.json",
    "assets/story/timeline-*-v5.json", "assets/cinematics/tv-ending/*",
    "assets/cinematics/op00/*", "assets/cinematics/memories/*",
)
ACCESSIBILITY_AUDIO = {
    "assets/accessibility/enter.wav": "9236a27c1d663782f0e855dae3223bf1f69044ef3364ee1b558d3eb18e7094ba",
    "assets/accessibility/menu.wav": "7b6a99da11d5a32d6bab90ba0755c00f44513b62c87a16e078ea4ceb51faf5e8",
    "assets/accessibility/select.wav": "07e73410a530f16b8087d04bf63b8a75bcc3620d7d1402832037d0b5315c3897",
}
ALLOWED_AUDIO = {"assets/audio/menu-hover.wav", *ACCESSIBILITY_AUDIO}
MEDIA = {".g00", ".ogg", ".wav", ".mp3", ".flac", ".nwa", ".ovk", ".mp4", ".wmv", ".omv", ".dbs", ".mjpg", ".mjpeg", ".webm"}


def forbidden(name):
    name = name.lower()
    return (Path(name).suffix in MEDIA and name not in ALLOWED_AUDIO) or any(
        fnmatch.fnmatchcase(name, pattern) for pattern in PRIVATE
    )


def check_source(source):
    source = Path(source).resolve()
    for name, expected in ACCESSIBILITY_AUDIO.items():
        path = source / name
        if path.exists() and (path.is_symlink() or hashlib.sha256(path.read_bytes()).hexdigest() != expected):
            raise ValueError(f"Unexpected CPyMO accessibility feedback sound: {name}")
    policy = json.loads((source / "packaging/audio-policy.json").read_text())
    if policy.get("schema") != 1 or policy.get("original_audio_embedded") is not False or policy.get("original_audio_distributed") is not False:
        raise ValueError("Source branch has not adopted the external-original-audio policy; synchronize it before releasing")
    if policy.get("content_policy") != CONTENT_POLICY or any(
        policy.get(flag) is not False for flag in (
            "original_dialogue_embedded", "original_movies_embedded"
        )
    ):
        raise ValueError("Source has not adopted external dialogue and film loading. Synchronize this branch before release.")

    if policy.get("tv_excerpt_embedded") is not True:
        raise ValueError("The standalone TV ending must be included")
    for name, expected in TV_SOURCES.items():
        path = source / name
        if path.is_symlink() or not path.is_file():
            raise ValueError(f"Missing TV ending source: {name}")
        with path.open("rb") as stream:
            if hashlib.file_digest(stream, "sha256").hexdigest() != expected:
                raise ValueError(f"Unexpected TV ending source: {name}")

    def paths(*args):
        files = subprocess.check_output(["git", "-C", str(source), "ls-files", "-z", *args])
        return set(filter(None, files.decode().split("\0")))

    # Include sparse paths in CI, but allow pending local removals to be verified.
    tracked = paths() - paths("--deleted")
    for name in sorted(tracked - TV_SOURCES.keys()):
        if forbidden(name):
            raise ValueError(f"Private game data still tracked: {name}")
    for filename in ("opening.json", "prologue.json"):
        story = json.loads((source / "assets/story" / filename).read_bytes())
        for node in story["nodes"]:
            if not re.fullmatch(r"@db:\d+(?:,\d+)*", node["text"]) or node.get("parallel") or node.get("japanese_text"):
                raise ValueError(f"Embedded dialogue in {filename} node {node['id']}")
        del story
    score = json.loads((source / "assets/direction/opening.json").read_bytes())
    steps = score["steps"]
    starts = [i for i, step in enumerate(steps) if step["kind"] == "true_credits" and step.get("show")]
    music = [i for i, step in enumerate(steps) if step["kind"] == "music" and step.get("resource") == "TV_ENDING"]
    if len(starts) != 1 or music != [starts[0] - 1]:
        raise ValueError("Expected the TV ending with its synchronized soundtrack")
    for i, step in enumerate(steps):
        if not step.get("system_dialog"):
            for opt in step.get("options", []):
                if opt.get("text") != f"@db:{opt.get('text_id')}":
                    raise ValueError(f"Embedded choice text at step {i}")
    del score
    # Catch literal Rust includes even in tests: clean checkouts must compile without these files.
    for file in [source / "build.rs", *(source / "src").rglob("*.rs")]:
        for value in re.findall(r'include_(?:bytes|str)!\s*\(\s*"[^"]*?(assets/[^"]+)"', file.read_text(encoding="utf-8")):
            if value not in TV_SOURCES and forbidden(value):
                raise ValueError(f"Private include remains in {file.relative_to(source)}: {value}")


def check_binary_marker(binary):
    """Validate foreign executables and Android libraries without running them."""
    binary = Path(binary).resolve()
    with binary.open("rb") as stream:
        if not os.fstat(stream.fileno()).st_size:
            raise ValueError(f"Empty native binary: {binary.name}")
        with mmap.mmap(stream.fileno(), 0, access=mmap.ACCESS_READ) as data:
            if data.find(MARKER) < 0 or data.find(CONTENT_POLICY.encode()) < 0:
                raise ValueError(f"Missing external audio/content markers in {binary.name}. Rebuild before packaging.")


def check_binary(binary, missing_source=False):
    binary = Path(binary).resolve()
    check_binary_marker(binary)
    result = subprocess.run([str(binary), "--audio-policy"], check=True, capture_output=True, text=True, encoding="utf-8", timeout=10)
    policy = json.loads(result.stdout)
    if policy.get("original_audio_embedded") is not False or policy.get("policy", "").encode() != MARKER:
        raise ValueError("Executable is not an external-original-audio build")
    if policy.get("content_policy") != CONTENT_POLICY:
        raise ValueError("Executable predates external dialogue and film loading. Rebuild before packaging.")
    if missing_source:
        with tempfile.TemporaryDirectory(prefix="clannad-no-audio-", dir=binary.parent) as directory:
            isolated = Path(directory) / binary.name
            os.link(binary, isolated)
            result = subprocess.run([str(isolated), "--check-audio-setup"], cwd=directory,
                                    capture_output=True, text=True, encoding="utf-8", timeout=30)
        if result.returncode == 0 or "请选择原版游戏安装目录" not in result.stdout + result.stderr:
            raise ValueError("Executable bypassed original-audio setup without local audio")


def check_package(folder):
    folder = Path(folder)
    for file in folder.rglob("*"):
        name = file.relative_to(folder).as_posix()
        if file.is_file() and forbidden(name):
            raise ValueError(f"Public package contains private game data: {name}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--source", type=Path)
    parser.add_argument("--binary", type=Path)
    parser.add_argument("--package", type=Path)
    parser.add_argument("--expect-missing-source", action="store_true")
    args = parser.parse_args()
    if not any([args.source, args.binary, args.package]): parser.error("Choose --source, --binary or --package")
    try:
        if args.source: check_source(args.source)
        if args.binary: check_binary(args.binary, args.expect_missing_source)
        if args.package: check_package(args.package)
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        raise SystemExit(f"Distribution policy failed: {error}")
    print("External dialogue, audio and film checks passed")
