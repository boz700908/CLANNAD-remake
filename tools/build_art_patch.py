#!/usr/bin/env python3
"""Package just this revision's standard art, bound to the shipped game."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import struct
import subprocess
import tempfile
import tomllib
from zipfile import ZIP_STORED, ZipFile, ZipInfo

ROOT = Path(__file__).resolve().parents[1]
LAYOUT = "assets/art/chapter-layout.tsv"
MAX_FILE = 64 << 20
MAX_ARCHIVE = 512 << 20


def git(*args):
    return subprocess.check_output(["git", *args], cwd=ROOT)


def digest(data):
    return hashlib.sha256(data).hexdigest()


def layout(data):
    return {line.split(b"\t", 1)[0]: line for line in data.splitlines() if line}


def size(path, data):
    if (len(data) < 45 or len(data) > MAX_FILE or
            not data.startswith(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR") or
            not data.endswith(b"IEND\xaeB\x60\x82")):
        raise ValueError(f"{path} 需要提供完整 PNG 文件，单张上限 64 MiB")
    return struct.unpack(">II", data[16:24])


def resolve(ref):
    return git("rev-parse", "--verify", "--end-of-options", ref + "^{commit}").decode().strip()


def candidates(commit, since, selected):
    # Match the same chapter folders as the target build. Exclude reference
    # images, trial renders, metadata, and unrelated PNGs in assets/art.
    source = git("show", f"{commit}:build.rs").decode()
    folders = set(re.findall(r'^\s*"(assets/art/[^"/]+)",\s*$', source, re.M))
    if not folders:
        raise ValueError("无法识别基准版本的章节图片目录")
    if selected:
        changed = selected
    else:
        changed = git("diff", "--no-renames", "--name-only", "-z", "--diff-filter=M",
                      since, "--", "assets/art").decode().split("\0")
    paths = {Path(name) for name in changed if Path(name).parent.as_posix() in folders
             and re.fullmatch(r"(CG|BG|FG)[^/]*\.png", Path(name).name)}
    if selected and len(paths) != len(selected):
        raise ValueError("请逐项指定不重复的章节立绘、CG 或背景 PNG 路径")
    if not paths:
        raise ValueError("本次没有可替换的立绘、CG 或背景")
    if len(paths) > 1024:
        raise ValueError("单包超过 1024 张，请分批发布")
    return sorted(paths)


def build(base, revision, output, *, since=None, selected=None):
    if not 1 <= revision <= 0xffffffff:
        raise ValueError("修订号应在 1 到 4294967295 之间")
    commit = resolve(base)
    version = tomllib.loads(git("show", f"{commit}:Cargo.toml").decode())["package"]["version"]
    if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", version):
        raise ValueError("请选择正式发行的基础版本")
    if version != current_version():
        raise ValueError("当前工作区与基准游戏版本不同，请从对应发行版本制作补丁")
    if since and selected:
        raise ValueError("--since 与 --asset 不能同时使用")
    if revision > 1 and not (since or selected):
        raise ValueError("请用 --since 指定上次发布时的美术提交，或用 --asset 逐张指定本次图片")
    snapshot = resolve(since) if since else commit
    if since and tomllib.loads(git("show", f"{snapshot}:Cargo.toml").decode())["package"]["version"] != version:
        raise ValueError("上次美术提交与基础版本不同")
    paths = candidates(commit, snapshot, selected)
    original_layout = layout(git("show", f"{commit}:{LAYOUT}"))
    current_layout = layout((ROOT / LAYOUT).read_bytes())
    tag = f"patch-v{version}-{revision}"
    output = output or ROOT / "dist" / tag
    if output.exists():
        raise ValueError(f"输出目录已存在，请换一个位置或提高修订号：{output}")
    output.parent.mkdir(parents=True, exist_ok=True)
    records = []
    with tempfile.TemporaryDirectory(dir=output.parent) as staging:
        archive = Path(staging) / f"clannad-remake-{tag}.zip"
        total = 0
        with ZipFile(archive, "w", compression=ZIP_STORED) as target:
            for path in paths:
                src = ROOT / path
                if (src.resolve() != src or not src.is_file() or src.stat().st_size > MAX_FILE):
                    raise ValueError(f"不支持链接、非常规文件或超大图片：{path}")
                if path.name.startswith("CG"):
                    key = path.stem.encode()
                    if key not in original_layout or original_layout[key] != current_layout.get(key):
                        raise ValueError(f"{path} 立绘定位已更改，请随游戏版本发布")
                before = git("show", f"{commit}:{path.as_posix()}")
                after = src.read_bytes()
                # An intentional revert to the shipped image is also an update.
                previous = before if snapshot == commit else git("show", f"{snapshot}:{path.as_posix()}")
                if not selected and previous == after:
                    continue
                if size(path, before) != size(path, after):
                    raise ValueError(f"{path} 图片尺寸已更改，请随游戏版本发布")
                total += len(after)
                if total > MAX_ARCHIVE:
                    raise ValueError("单包超过 512 MiB，请分批发布")
                records.append(dict(path=path.as_posix(), base_sha256=digest(before), sha256=digest(after)))
                target.writestr(ZipInfo(path.as_posix()), after)
            if not records:
                raise ValueError("没有图片内容变化")
            manifest = dict(schema=2, game=version, revision=revision, images=records)
            metadata = json.dumps(manifest, ensure_ascii=False, separators=(",", ":")).encode()
            target.writestr(ZipInfo("patch.json"), metadata)
        (archive.parent / "patch.json").write_bytes(metadata)
        if archive.stat().st_size > MAX_ARCHIVE:
            raise ValueError("ZIP 超过 512 MiB，请分批发布")
        with archive.open("rb") as stream:
            checksum = hashlib.file_digest(stream, "sha256").hexdigest()
        (archive.parent / "SHA256SUMS.txt").write_text(
            f"{checksum}  {archive.name}\n{digest(metadata)}  patch.json\n", encoding="utf-8")
        archive.parent.rename(output)
    print(f"{tag} · {len(records)} 张 · {output / archive.name}")


def current_version():
    return tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))["package"]["version"]


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--base", default="v" + current_version(), help="原始发行版标签或提交")
    parser.add_argument("--revision", type=int, required=True, help="本游戏版本下递增的美术修订号")
    parser.add_argument("--output", type=Path, help="新建的发布文件夹，默认为 dist/加标签名")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--since", help="上一次发布时的美术提交或标签，用于筛选本次修改")
    mode.add_argument("--asset", action="append", help="仅收入指定图片，使用仓库相对路径，可多次指定")
    args = parser.parse_args()
    try:
        build(args.base, args.revision, args.output, since=args.since, selected=args.asset)
    except (ValueError, OSError, subprocess.CalledProcessError) as error:
        parser.error(str(error))
