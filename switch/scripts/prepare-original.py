"""Prepare player-owned CLANNAD resources on a PC for the Switch SD card."""
import argparse
import json
import shutil
import struct
import subprocess
import tempfile
from pathlib import Path


def required_files():
    here = Path(__file__).resolve().parent
    manifest = here / "original-files.txt"
    if manifest.exists():
        return manifest.read_text(encoding="utf-8").splitlines()
    entries = json.loads((here.parents[1] / "assets/audio/provenance.json").read_text(encoding="utf-8"))
    return sorted({e["source_audio"] for e in entries
                   if e["source_audio"].lower().endswith((".nwa", ".ovk", ".wmv"))})


def frames(movie, output, count, size, fps, skip=0):
    # Off-device conversion for the player's own SD card. Never part of RomFS.
    with tempfile.TemporaryDirectory(dir=output.parent) as folder:
        cmd = ["ffmpeg", "-nostdin", "-v", "error", "-threads", "2"]
        if skip:
            cmd.extend(["-skip_initial_bytes", str(skip), "-f", "ogg"])
        subprocess.run([*cmd, "-i", str(movie), "-map", "0:v:0", "-an", "-vf",
                        f"scale={size},fps={fps},tpad=stop_mode=clone:stop_duration=1",
                        "-frames:v", str(count), "-q:v", "3", "-threads", "2",
                        str(Path(folder) / "%05d.jpg")], check=True)
        with output.open("xb") as out:
            out.write(b"CLMF" + struct.pack("<I", count))
            out.seek(8 + count * 4)
            lengths = []
            for i in range(1, count + 1):
                data = (Path(folder) / f"{i:05d}.jpg").read_bytes()
                if not 0 < len(data) <= 4 << 20:
                    raise ValueError(f"影片帧无效 {movie.name} #{i}")
                lengths.append(len(data))
                out.write(data)
            out.seek(8)
            out.write(struct.pack(f"<{count}I", *lengths))


def prepare(game, dest, required):
    game = game.resolve(strict=True)
    dest = dest.resolve()
    if not game.is_dir() or dest == game or game in dest.parents:
        raise ValueError("请选择原版安装目录，并在该目录之外指定输出位置")
    if dest.exists():
        raise ValueError(f"输出位置已经存在，请指定新的文件夹：{dest}")
    required = [*required, "mov/SZZC.omv", *(f"dat/text{i:02}.dbs" for i in range(21))]
    names = {Path(name).name.casefold(): Path(name) for name in required}
    found = {}
    art = []
    for path in game.rglob("*"):
        key = path.name.casefold()
        if path.is_symlink() or not path.is_file():
            continue
        if key in names:
            if key in found:
                raise ValueError(f"找到多份 {path.name}，请选择单份原版游戏目录")
            found[key] = path
        elif path.suffix.lower() == ".g00":
            art.append(path)
    missing = names.keys() - found.keys()
    if missing:
        raise ValueError(f"缺少 {len(missing)} 个原版文件，例如 {min(missing)}")
    dest.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=dest.parent) as tmp:
        staging = Path(tmp) / "original"
        for key, relative in names.items():
            target = staging / relative
            target.parent.mkdir(parents=True, exist_ok=True)
            if key == "szzc.omv":
                with found[key].open("rb") as src:
                    offset = src.read(1 << 20).find(b"OggS\0\x02")
                if offset < 0:
                    raise ValueError("回忆影片格式不支持")
                frames(found[key], target.with_suffix(".clmf"), 7200, "640:480", "30", offset)
            elif relative.suffix.lower() == ".wmv":
                frames(found[key], target.with_suffix(".clmf"), 4566, "960:720", "30000/1001")
                subprocess.run(["ffmpeg", "-nostdin", "-v", "error", "-i", str(found[key]),
                                "-map", "0:a:0", "-vn", "-ac", "2", "-ar", "48000",
                                "-c:a", "pcm_s16le", str(target.with_suffix(".wav"))], check=True)
            else:
                shutil.copyfile(found[key], target)
        for path in art:
            target = staging / "art" / path.relative_to(game)
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(path, target)
        exe = game / "SiglusEngine_Steam.exe"
        save_dirs = [game / name for name in ("savedata_zh", "SAVEDATA")]
        # A savedata_zh folder from a different device can be added later.
        if exe.is_file():
            shutil.copyfile(exe, staging / exe.name)
            # Only the player's local export needs the scene version check.
            scene = game / "SceneZH.pck"
            if scene.is_file():
                shutil.copyfile(scene, staging / scene.name)
            for folder in save_dirs:
                if not (folder / "global.sav").is_file():
                    continue
                output = staging / folder.name
                output.mkdir(exist_ok=True)
                for save in folder.iterdir():
                    if save.is_file() and (save.name in ("global.sav", "read.sav")
                            or (save.suffix == ".sav" and len(save.stem) == 4
                                and save.stem.isascii() and save.stem.isdecimal())):
                        shutil.copyfile(save, output / save.name)
            cg = game / "dat" / "mode.cgm"
            if cg.is_file():
                (staging / "dat").mkdir(exist_ok=True)
                shutil.copyfile(cg, staging / "dat" / cg.name)
        staging.rename(dest)
    print(f"原版资源已准备好：{dest}（{len(found)} 个原版源文件，{len(art)} 张原版美术）")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("game", type=Path, nargs="?")
    parser.add_argument("destination", type=Path, nargs="?")
    parser.add_argument("--write-list", type=Path, help=argparse.SUPPRESS)
    args = parser.parse_args()
    required = required_files()
    if args.write_list:
        args.write_list.write_text("\n".join(required) + "\n", encoding="utf-8")
    elif args.game and args.destination:
        try:
            prepare(args.game, args.destination, required)
        except (OSError, ValueError, subprocess.CalledProcessError) as error:
            parser.exit(1, f"{error}\n")
    else:
        parser.error("需要原版游戏安装目录和输出目录")


if __name__ == "__main__":
    main()
