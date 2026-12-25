"""Build the public, per-platform update index from verified GitHub Releases."""
import argparse
from datetime import datetime
from hashlib import sha256
import json
from pathlib import Path
import re
import subprocess

import release
from mirror_updates import MAX_BYTES, validate, check_paths

REPO = "MuRongxin/CLANNAD-remake"
GAME = re.compile(r"v(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)", re.ASCII)
ART = re.compile(r"art-([24]x)-(\d{8})", re.ASCII)
PATCH = re.compile(r"patch-(v[0-9]+\.[0-9]+\.[0-9]+)-([1-9][0-9]{0,9})")


def api(path, *args):
    return subprocess.check_output(["gh", "api", "repos/" + REPO + "/" + path, *args])


def summaries(body):
    """Only plain-text bullets from the changelog, never the generated download table."""
    lines = []
    inside = False
    for line in body.splitlines():
        if re.match(r"^#{1,6}\s", line):
            if inside:
                break
            inside = line.lstrip("# ").strip() in ("更新内容", "更新日志", "本次更新")
        elif inside and line.startswith(("- ", "* ")):
            item = re.sub(r"\[([^\]]+)\]\([^)]+\)", r"\1", line[2:])
            item = " ".join(item.replace("**", "").replace("`", "").split())
            if item:
                lines.append(item[:180])
    return lines[:8]


def packages(row, checksum_file):
    tag = row["tag_name"]
    assets = {a["name"]: a for a in row["assets"]}
    if len(assets) != len(row["assets"]) or any(
        a["state"] != "uploaded" or a["size"] <= 0 or name.startswith(release.STAGED)
        for name, a in assets.items()
    ):
        raise ValueError(f"{tag}: incomplete release")
    sums = assets.get(checksum_file)
    if not sums or sums["size"] > 128 * 1024:
        raise ValueError(f"{tag}: missing or oversized checksum list")
    data = api(f"releases/assets/{int(sums['id'])}", "-H", "Accept: application/octet-stream")
    if sums["digest"] != "sha256:" + sha256(data).hexdigest():
        raise ValueError(f"{tag}: checksum list changed during refresh")
    hashes = release.parse_checksums(data.decode("utf-8"))
    for name in assets.keys() - hashes.keys():
        if name.startswith(f"clannad-remake-{tag}-"):
            raise ValueError(f"{tag}: missing checksum for {name}")
    for name, digest in hashes.items():
        if name not in assets or assets[name]["digest"] != "sha256:" + digest:
            raise ValueError(f"{tag}: missing or mismatched {name}")
    return {name: assets[name]["size"] for name in hashes}


def game_files(files, tag, platform):
    stem = release.volume_stem(tag, platform) + "."
    parts = sorted(n for n in files if n.startswith(stem))
    if platform == "android-arm64" and release.android_app(tag) in files:
        if parts:
            raise ValueError("Mixed Android release formats")
        return [release.android_app(tag)]
    if parts != [stem + f"{i:03d}" for i in range(1, len(parts) + 1)]:
        raise ValueError(f"{tag}: incomplete {platform} volumes")
    if platform == "ios-arm64":
        ipa = release.ipad_app(tag)
        if (ipa in files) != bool(parts):
            raise ValueError(f"{tag}: iPad needs IPA and resources")
        if parts:
            return [ipa, *parts]
    return parts


def entry(row):
    tag = row["tag_name"]
    return dict(tag=tag, published_at=row["published_at"],
                url=f"https://github.com/{REPO}/releases/tag/{tag}")


def delta_paths(row, game, number):
    asset = next(a for a in row["assets"] if a["name"] == "patch.json")
    if asset["size"] > 1 << 20:
        raise ValueError("oversized patch manifest")
    blob = api(f"releases/assets/{int(asset['id'])}", "-H", "Accept: application/octet-stream")
    if len(blob) != asset["size"] or asset["digest"] != "sha256:" + sha256(blob).hexdigest():
        raise ValueError("patch manifest changed during refresh")
    meta = json.loads(blob)
    if meta["schema"] != 2 or meta["game"] != game[1:] or meta["revision"] != number:
        raise ValueError("wrong patch manifest version")
    paths = [item["path"] for item in meta["images"]]
    check_paths(paths)
    for item in meta["images"]:
        if any(not re.fullmatch("[0-9a-f]{64}", item[k]) for k in ("sha256", "base_sha256")):
            raise ValueError("invalid patch image digest")
    return paths


def generate(rows):
    games, art, candidates = [], {}, {}
    for row in rows:
        if row["draft"] or row["prerelease"] or not row["published_at"]:
            continue
        tag = row["tag_name"]
        if match := GAME.fullmatch(tag):
            games.append((tuple(map(int, match.groups())), row))
        elif match := PATCH.fullmatch(tag):
            game, number = match.groups()
            if GAME.fullmatch(game):
                candidates.setdefault(game, []).append((int(number), row))
        elif match := ART.fullmatch(tag):
            scale, stamp = match.groups()
            datetime.strptime(stamp, "%Y%m%d")
            if scale not in art or tag > art[scale]["tag_name"]:
                art[scale] = row

    # Older releases still supply the last public packages for iPad and macOS.
    platforms, releases = {}, {}
    for _, row in sorted(games, key=lambda r: r[0], reverse=True):
        tag = row["tag_name"]
        files = packages(row, "SHA256SUMS.txt")
        covered = set()
        for platform in release.DOWNLOAD_ORDER:
            names = game_files(files, tag, platform)
            covered.update(names)
            if names and platform not in platforms:
                platforms[platform] = tag
                releases.setdefault(tag, dict(**entry(row), notes=summaries(row.get("body") or "")))
        if covered != files.keys():
            raise ValueError(f"{tag}: unknown game package")
        if len(platforms) == len(release.DOWNLOAD_ORDER):
            break
    if not platforms:
        raise ValueError("No stable game releases")

    artwork = {}
    for scale, row in art.items():
        tag = row["tag_name"]
        stamp = tag.rsplit("-", 1)[1]
        files = packages(row, f"SHA256SUMS-{scale}.txt")
        count = len(files)
        expected = {f"clannad-remake-{tag}-{i:02d}-of-{count:02d}.zip" for i in range(1, count + 1)}
        if files.keys() != expected:
            raise ValueError(f"{tag}: incomplete artwork package")
        artwork[scale] = dict(**entry(row), version=stamp, parts=count, bytes=sum(files.values()))
    series = {}
    for game in sorted(candidates, key=lambda v: tuple(map(int, v[1:].split("."))), reverse=True)[:8]:
        covered = set()
        for number, row in sorted(candidates[game], key=lambda r: r[0], reverse=True):
            tag = row["tag_name"]
            name = f"clannad-remake-{tag}.zip"
            files = packages(row, "SHA256SUMS.txt")
            if files.keys() != {name, "patch.json"} or len(row["assets"]) != 3:
                raise ValueError(f"{tag}: invalid art patch files")
            asset = next(a for a in row["assets"] if a["name"] == name)
            patch = dict(**entry(row), bytes=files[name], sha256=asset["digest"][7:],
                         notes=summaries(row.get("body") or "")[:4])
            paths = delta_paths(row, game, number)
            if not covered.issuperset(paths):
                series.setdefault(game, []).append(dict(**patch, paths=paths))
                covered.update(paths)
    return dict(schema=1, repository=REPO, platforms=platforms, releases=releases,
                artwork=artwork, patch_series=series)


def encode(index):
    # Keep the index under 64 KiB. A missing path list can be read from
    # the ZIP directory with range requests, without fetching any images.
    def dump():
        return (json.dumps(index, ensure_ascii=False, sort_keys=True, separators=(",", ":")) + "\n").encode()
    data = dump()
    if len(data) > MAX_BYTES:
        items = [p for group in index["patch_series"].values() for p in group]
        for key in ("paths", "notes"):
            for item in sorted(items, key=lambda p: len(json.dumps(p[key])), reverse=True):
                if key == "paths":
                    del item[key]
                else:
                    item[key] = []
                data = dump()
                if len(data) <= MAX_BYTES:
                    return data
    return data


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    pages = json.loads(api("releases?per_page=100", "--paginate", "--slurp"))
    index = generate(row for page in pages for row in page)
    data = encode(index)
    validate(data)
    args.output.write_bytes(data)
    print("Game:", index["platforms"], "Artwork:", list(index["artwork"]), "Patches:", sorted(index["patch_series"]))


if __name__ == "__main__":
    main()
