"""Coordinate versioned, signed platform packages without modifying published releases."""
import argparse
import base64
from hashlib import sha256
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import tomllib
from urllib.error import HTTPError
from urllib.parse import quote
from urllib.request import Request, urlopen

VOLUME_MIB = 2000
ASSET_SIZE_LIMIT = 2 * 1024**3  # GitHub requires strictly less than 2 GiB.
SIGNING_POLICY = json.loads((Path(__file__).resolve().parents[1] / "signing/publisher.json").read_text(encoding="utf-8"))
PUBLISHER = SIGNING_POLICY["publisher"]
SOURCE_AUTHOR = "Murongxin"
CERTIFICATE_SHA256 = SIGNING_POLICY["certificate_sha256"]
SOURCES_MARKER = "<!-- clannad-release-sources:"
STAGED = "ci-pending-"
DOWNLOADS_START = "<!-- clannad-downloads -->"
DOWNLOADS_END = "<!-- /clannad-downloads -->"
# Keep this independent of the build matrix and the source pins in existing drafts.
DOWNLOAD_ORDER = {
    "linux-x86_64": "Linux x86_64",
    "windows-x64": "Windows x64",
    "android-arm64": "Android ARM64",
    "macos-arm64": "macOS Apple Silicon",
    "ios-arm64": "iPad",
}
RELEASE_PLATFORMS = ("linux-x86_64", "windows-x64", "android-arm64")
PLATFORMS = {
    "linux-x86_64": ("main", "ubuntu-24.04"),
    "windows-x64": ("windows_platform", "ubuntu-24.04"),
    "android-arm64": ("android_platform", "ubuntu-24.04"),
    "ios-arm64": ("ios_platform", "macos-15"),
    "macos-arm64": ("macos_platform", "macos-15"),
}


def run(*args, **kwargs):
    return subprocess.run([str(a) for a in args], check=True, **kwargs)


def tag_version(tag):
    match = re.fullmatch(r"(?:v|build-test-v)(\d+\.\d+\.\d+)(-\d+)?", tag)
    if not match or bool(match[2]) != tag.startswith("build-test-"):
        raise ValueError("Release tag must be vMAJOR.MINOR.PATCH")
    return match[1]


def repository():
    name = os.environ["GITHUB_REPOSITORY"]
    if not re.fullmatch(r"[\w.-]+/[\w.-]+", name):
        raise ValueError("Invalid repository")
    return name


def api(path, missing=False, data=None):
    request = Request("https://api.github.com/repos/" + repository() + "/" + path,
                      data=json.dumps(data).encode() if data is not None else None,
                      headers={"Authorization": "Bearer " + os.environ["GH_TOKEN"],
                               "Accept": "application/vnd.github+json",
                               "Content-Type": "application/json",
                               "User-Agent": "clannad-release"})
    try:
        with urlopen(request, timeout=60) as response:
            return json.load(response)
    except HTTPError as error:
        if missing and error.code == 404:
            return None
        raise RuntimeError(f"GitHub API {path}: HTTP {error.code}") from None


def gh(*args):
    return run("gh", "release", *args, "--repo", repository())


def source_metadata(commit):
    data = api("contents/Cargo.toml?ref=" + quote(commit, safe=""))
    return tomllib.loads(base64.b64decode(data["content"]).decode())["package"]


def make_sources(tag, test_build=False):
    version = tag_version(tag)
    # Resolve every branch once; all build jobs subsequently check out these SHAs.
    tag_commit = api("commits/" + ("main" if test_build else quote(tag, safe="")))["sha"]
    sources = []
    for platform in RELEASE_PLATFORMS:
        branch, runner = PLATFORMS[platform]
        commit = tag_commit if branch == "main" else api("commits/" + branch)["sha"]
        package = source_metadata(commit)
        if package["version"] != version or package["authors"][0] != SOURCE_AUTHOR:
            raise ValueError(f"{branch}: expected version {version} and source author {SOURCE_AUTHOR}; "
                             "synchronize platform versions before releasing")
        sources.append(dict(platform=platform, branch=branch, runner=runner, sha=commit))
    return sources


def signing_folder():
    return Path(os.environ["RUNNER_TEMP"]) / "clannad-release-signing"


def prepare_signing():
    encoded = os.environ.get("CLANNAD_RELEASE_P12_BASE64", "")
    password = os.environ.get("CLANNAD_RELEASE_PASSWORD", "")
    if not encoded or not password:
        raise ValueError("Configure repository Actions secrets CLANNAD_RELEASE_P12_BASE64 "
                         "and CLANNAD_RELEASE_PASSWORD using the pinned repository signing identity")
    if "\n" in password or "\r" in password:
        raise ValueError("Signing password must contain exactly one line")
    folder = signing_folder()
    folder.mkdir(mode=0o700, parents=True, exist_ok=True)
    folder.chmod(0o700)
    if os.name == "nt":
        sid = subprocess.check_output(["whoami", "/user", "/fo", "csv", "/nh"], text=True).strip().split(",")[-1].strip('"')
        subprocess.run(["icacls", str(folder), "/inheritance:r", "/grant:r", "*" + sid + ":(OI)(CI)F"],
                       check=True, capture_output=True)
    for name, data in [("publisher.p12", base64.b64decode(encoded, validate=True)),
                       ("password.txt", (password + "\n").encode())]:
        path = folder / name
        with path.open("wb") as stream:
            path.chmod(0o600)
            stream.write(data)
    # Keep the existing release certificate; never silently generate a new Android identity.
    certificate = run("openssl", "pkcs12", "-in", folder / "publisher.p12", "-passin",
                      "file:" + str(folder / "password.txt"), "-clcerts", "-nokeys",
                      stdout=subprocess.PIPE, stderr=subprocess.PIPE).stdout
    der = run("openssl", "x509", "-outform", "DER", input=certificate,
              stdout=subprocess.PIPE, stderr=subprocess.PIPE).stdout
    if sha256(der).hexdigest() != CERTIFICATE_SHA256:
        raise ValueError("Signing certificate differs from the pinned repository identity")
    config = folder / "signing.json"
    config.write_text(json.dumps(dict(keystore="publisher.p12", password_file="password.txt",
                                       alias=SIGNING_POLICY["alias"])), encoding="utf-8")
    config.chmod(0o600)
    return config


def read_sources():
    sources = json.loads(os.environ["RELEASE_SOURCES"])
    if not isinstance(sources, list) or not sources:
        raise ValueError("Missing pinned release sources")
    if len({row["platform"] for row in sources}) != len(sources):
        raise ValueError("Duplicate release platform")
    for row in sources:
        if row["platform"] not in PLATFORMS or not re.fullmatch(r"[a-f0-9]{40}", row["sha"]):
            raise ValueError("Invalid pinned release source")
    return sources


def release_body(tag, sources):
    platforms = {row["platform"] for row in sources}
    lines = []
    if tag.startswith("build-test-"):
        lines.extend(["**测试草稿，不用于正式发布。**", ""])
    if tag_version(tag) == "2.2.1":
        lines.extend([
            "### 更新内容", "",
            "- 在「环境设置 → 系统」点击「检查更新」，可查看游戏、美术补丁和高清素材包版本。启动时不会主动联网。",
            "- 在「游戏美术」中导入自定义图片或 ZIP，也可以在暂停菜单里导出和替换当前场景的重绘图片。",
            "- 新增纯净阅读模式，时间线支持搜索、收藏和防剧透，CG 鉴赏支持按人物筛选和收藏差分。",
            "- 在「特别收录」中管理存档，支持与原版官方中文版互相导入和导出存档。",
            "- 优化菜单、读档和配乐切换，修正片尾 CG 的解锁时机。",
            "",
        ])
    elif tag_version(tag) == "2.2.0":
        lines.extend([
            "### 更新内容", "",
            "- 修复解锁「长长的坡道」或「樱花再开时」后，打开「本地成就」可能导致游戏崩溃的问题。",
            "- 更新角色立绘和事件 CG，减少切换表情时发型、脸型的跳变。",
            "- 支持在设置中导入 [2×](https://github.com/MuRongxin/CLANNAD-remake/releases/tag/art-2x-20261214)"
            " 和 [4×](https://github.com/MuRongxin/CLANNAD-remake/releases/tag/art-4x-20261214) 高清美术包。",
            "- 支持导入原版存档、成就和鉴赏进度，桌面版新增手柄操作。",
            "- 改善 Windows 和 Android 影片播放稳定性，降低 Android 加载高清图时的内存占用。",
            "",
        ])
    lines.extend([
        "**remake 不包含《CLANNAD》原作游戏资源，需自备官方中文版。** "
        "旧版若只缓存了音频，升级后请重新指定完整的原版游戏目录。",
        "", "### 下载安装", "",
        DOWNLOADS_START, DOWNLOADS_END, "",
        "下载到 APK 可直接安装。下载到分卷时，将同一平台的全部分卷放在一起，用 7-Zip 从 `.7z.001` 解压。",
        "",
        "- **Linux / Windows**　再解压 `.tar.gz` 或 ZIP，启动后选择原版游戏目录。",
        "- **Android**　安装 APK，把整个原版游戏文件夹复制到手机，首次启动时选中它。",
    ])
    if "macos-arm64" in platforms:
        lines.append("- **macOS**　仅支持 Apple Silicon。解压后打开 `CLANNAD.app`，选择原版游戏目录。实验版未经 Apple 公证。")
    if "ios-arm64" in platforms:
        lines.append("- **iPad**　自行签名安装 IPA。将资源分卷解压出的 `standard.pak` 和原版游戏文件夹放进「我的 iPad / CLANNAD」。")
    # Keep the exact source revisions for safe retries without a visible commit table.
    lines.extend(["", SOURCES_MARKER + json.dumps(sources, separators=(",", ":")) + " -->", ""])
    return "\n".join(lines)


def require_draft(tag, sources):
    release_id = os.environ.get("RELEASE_ID")
    if release_id:
        if not release_id.isdigit():
            raise ValueError("Invalid release ID")
        release = api("releases/" + release_id)
    else:
        release = api("releases/tags/" + quote(tag, safe=""), missing=True)
    # The tag endpoint returns published releases. Find unpublished drafts by listing them.
    page = 1
    while release is None:
        entries = api(f"releases?per_page=100&page={page}")
        release = next((entry for entry in entries if entry["tag_name"] == tag), None)
        if release is not None or len(entries) < 100:
            break
        page += 1
    if release:
        validate_draft(tag, sources, release)
    return release


def validate_draft(tag, sources, release):
    if release.get("tag_name", tag) != tag:
        raise ValueError("Release ID points to a different version tag")
    if release:
        if not release["draft"]:
            raise ValueError(f"{tag} is already published; existing release files will not be replaced")
        expected = SOURCES_MARKER + json.dumps(sources, separators=(",", ":")) + " -->"
        if expected not in (release.get("body") or ""):
            raise ValueError("Existing draft uses different sources; inspect or remove it before retrying")


def plan():
    tag = os.environ["RELEASE_TAG"]
    test_build = os.environ.get("TEST_BUILD") == "true"
    sources = make_sources(tag, test_build=test_build)
    if test_build:
        if not re.fullmatch(r"v\d+\.\d+\.\d+", tag):
            raise ValueError("Specify the base version, such as v2.0.0, for a test build")
        tag = f"build-test-{tag}-{os.environ['GITHUB_RUN_ID']}"
        tag_version(tag)
    if os.environ.get("VALIDATE_ONLY") != "true":
        require_draft(tag, sources)
    try:
        prepare_signing()
    finally:
        shutil.rmtree(signing_folder(), ignore_errors=True)
    values = dict(tag=tag, matrix=json.dumps({"include": sources}), sources=json.dumps(sources))
    with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as stream:
        for key, value in values.items():
            print(f"{key}={value}", file=stream)
    with open(os.environ["GITHUB_STEP_SUMMARY"], "a", encoding="utf-8") as stream:
        stream.write(release_body(tag, sources))
    print("Version, pinned source commits and publisher signing identity verified")


def draft():
    tag, sources = os.environ["RELEASE_TAG"], read_sources()
    release = require_draft(tag, sources)
    if release:
        print("Reusing matching unpublished release draft")
    else:
        reference = api("git/ref/tags/" + quote(tag, safe=""), missing=True)
        if tag.startswith("build-test-"):
            commit = next(row["sha"] for row in sources if row["platform"] == "linux-x86_64")
            if reference and reference["object"]["sha"] != commit:
                raise ValueError("Existing test tag points to different source")
            if not reference:
                run("gh", "api", f"repos/{repository()}/git/refs", "--method", "POST", "-f",
                    "ref=refs/tags/" + tag, "-f", "sha=" + commit, stdout=subprocess.DEVNULL)
        elif not reference:
            raise ValueError("The version tag must already exist")
        release = api("releases", data={"tag_name": tag, "draft": True,
                                       "name": "CLANNAD Remake " + tag, "body": release_body(tag, sources)})
    validate_draft(tag, sources, release)
    # Carry the POST response's ID across jobs; avoid draft indexing and tag lookup delays.
    with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as stream:
        print("id=" + str(release["id"]), file=stream)
    print("Release draft ID:", release["id"])


def check_draft():
    tag, sources = os.environ["RELEASE_TAG"], read_sources()
    if not require_draft(tag, sources):
        raise ValueError("Cannot access the release draft")
    platform = os.environ["RELEASE_PLATFORM"]
    if platform not in PLATFORMS:
        raise ValueError("Invalid release platform")
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        probe = root / f"ci-access-{platform}.txt"
        probe.write_text("CLANNAD draft upload/download check\n", encoding="utf-8")
        gh("upload", tag, probe, "--clobber")
        try:
            downloaded = root / "downloaded"
            gh("download", tag, "--pattern", probe.name, "--dir", downloaded)
            if digest(downloaded / probe.name) != digest(probe):
                raise ValueError("Draft upload/download checksum mismatch")
        finally:
            gh("delete-asset", tag, probe.name, "--yes")
    print("Draft read, upload and download permissions verified")


def digest(path):
    value = sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(4 * 1024 * 1024), b""):
            value.update(chunk)
    return value.hexdigest()


def volume_stem(tag, platform):
    suffix = "-resources" if platform == "ios-arm64" else ""
    return f"clannad-remake-{tag}-{platform}{suffix}.7z"


def ipad_app(tag):
    return f"clannad-remake-{tag}-ios-arm64-unsigned.ipa"


def android_app(tag):
    return f"clannad-remake-{tag}-android-arm64.apk"


def package_archive(archive, output, tag, platform):
    if platform != "android-arm64" or archive.stat().st_size >= ASSET_SIZE_LIMIT:
        split_archive(archive, output, tag, platform)
        return
    if archive.name != expected_original(tag, platform) or not archive.stat().st_size:
        raise ValueError("Missing or unexpected signed Android APK")
    if output.exists() and any(output.iterdir()):
        raise ValueError("Package output directory must be empty")
    output.mkdir(parents=True, exist_ok=True)
    # Preserve the signed bytes. Only test drafts use a distinct download name.
    app = output / android_app(tag)
    app.hardlink_to(archive)
    checksum = digest(archive)
    for prefix, name in [("SHA256SUMS", app.name), ("ORIGINAL-SHA256SUMS", archive.name)]:
        (output / f"{prefix}-{platform}.txt").write_text(f"{checksum}  {name}\n", encoding="utf-8")


def split_archive(archive, output, tag, platform, volume_mib=VOLUME_MIB):
    if output.exists() and any(output.iterdir()):
        raise ValueError("Package output directory must be empty")
    output.mkdir(parents=True, exist_ok=True)
    sevenzip = shutil.which("7zz") or shutil.which("7z")
    if not sevenzip:
        raise ValueError("7-Zip is required")
    stem = volume_stem(tag, platform)
    run(sevenzip, "a", "-t7z", "-mx=0", f"-v{volume_mib}m", output / stem,
        archive.name, cwd=archive.parent)
    parts = sorted(output.glob(stem + ".*"))
    if not parts:
        raise ValueError("7-Zip did not produce release volumes")
    run(sevenzip, "t", parts[0])
    (output / f"SHA256SUMS-{platform}.txt").write_text(
        "".join(f"{digest(p)}  {p.name}\n" for p in parts), encoding="utf-8")
    (output / f"ORIGINAL-SHA256SUMS-{platform}.txt").write_text(
        f"{digest(archive)}  {archive.name}\n", encoding="utf-8")


def stamp_ipad_version(source, version):
    # Keep dependency versions frozen while giving Cargo and Info.plist the same release version.
    manifest = source / "Cargo.toml"
    lock = source / "Cargo.lock"
    package = tomllib.loads(manifest.read_text(encoding="utf-8"))["package"]
    local = [p for p in tomllib.loads(lock.read_text(encoding="utf-8"))["package"]
             if p["name"] == package["name"] and "source" not in p]
    if len(local) != 1 or local[0]["version"] != package["version"]:
        raise ValueError("iPad package and lockfile disagree before version stamping")
    if version == package["version"]:
        return
    old = re.escape(package["version"])
    name = re.escape(package["name"])
    for file, section in [(manifest, r'^\[package\]\n(?:[^\[\n][^\n]*\n)*?'),
                          (lock, rf'^\[\[package\]\]\nname = "{name}"\n')]:
        contents, count = re.subn(rf'({section}version = "){old}"$', rf'\g<1>{version}"',
                                  file.read_text(encoding="utf-8"), flags=re.MULTILINE)
        if count != 1:
            raise ValueError(f"Could not stamp the local package in {file.name}")
        file.write_text(contents, encoding="utf-8")


def build_ipad(source, output, tag):
    stamp_ipad_version(source, tag_version(tag))
    run("python3", "packaging/ios/build.py", "--prune-sources", "--build-number",
        os.environ["GITHUB_RUN_NUMBER"], cwd=source)
    dist = source / "dist"
    pack = dist / "standard.pak"
    if parse_checksums((dist / "standard.pak.sha256").read_text(encoding="utf-8")) != {pack.name: digest(pack)}:
        raise ValueError("iPad resource pack differs from the app's build")
    split_archive(pack, output, tag, "ios-arm64", volume_mib=1800)
    app = output / ipad_app(tag)
    shutil.copyfile(dist / ipad_app("v" + tag_version(tag)), app)
    with (output / "SHA256SUMS-ios-arm64.txt").open("a", encoding="utf-8") as sums:
        sums.write(f"{digest(app)}  {app.name}\n")


def build(source, output):
    platform = os.environ["RELEASE_PLATFORM"]
    row = next(row for row in read_sources() if row["platform"] == platform)
    commit = run("git", "rev-parse", "HEAD", cwd=source, stdout=subprocess.PIPE,
                 text=True).stdout.strip()
    package = tomllib.loads((source / "Cargo.toml").read_text(encoding="utf-8"))["package"]
    if platform == "macos-arm64":
        if package.get("authors", [None])[0] != SOURCE_AUTHOR:
            raise ValueError("Unexpected macOS source author")
        tag = os.environ.get("RELEASE_TAG", "v" + package["version"])
    else:
        tag = os.environ["RELEASE_TAG"]
    if commit != row["sha"] or (platform != "ios-arm64" and package["version"] != tag_version(tag)):
        raise ValueError("Checked-out source does not match the release plan")
    # Refuse older platform sources that still distribute embedded originals.
    checker = Path(__file__).resolve().parents[2] / "tools/verify_audio_policy.py"
    run("python3", checker, "--source", source)
    if platform == "ios-arm64":
        build_ipad(source, output, tag)
        return
    config = prepare_signing()
    run("python3", "tools/export_timeline.py", "--check", cwd=source)
    if platform == "windows-x64":
        run("python3", "-m", "unittest", "discover", "-s", "tools", "-p",
            "test_sign_windows_release.py", cwd=source)
        run("python3", "tools/package.py", "--target", "x86_64-pc-windows-gnu",
            "--signing-config", config, cwd=source)
    elif platform == "android-arm64":
        run("python3", "packaging/android/tests/check.py", cwd=source)
        run("python3", "packaging/android/build.py", "--release-key", "--signing-config",
            config, cwd=source)
    else:
        if platform == "linux-x86_64":
            run("bash", "tools/build.sh", "build", "--release", "--locked", cwd=source)
            binary = source / "target/release/clannad-remake"
            run(binary, "--version", cwd=source)
            run("python3", checker, "--binary", binary, "--expect-missing-source")
        else:
            run("cargo", "build", "--release", "--locked", cwd=source)
            binary = source / "target/release/clannad-remake"
            run("codesign", "--force", "--sign", "-", binary)
            run("codesign", "--verify", "--strict", binary)
        run("python3", "tools/package.py", "--profile", "release", "--signing-config",
            config, cwd=source)
    archive = source / "dist" / expected_original(tag, platform)
    if not archive.is_file():
        raise ValueError("Missing expected release package: " + archive.name)
    package_archive(archive, output, tag, platform)
    if os.environ.get("GITHUB_OUTPUT"):
        with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as stream:
            stream.write(f"tag={tag}\n")


def stage(output):
    tag, sources = os.environ["RELEASE_TAG"], read_sources()
    release = require_draft(tag, sources)
    if not release:
        raise ValueError("Release draft disappeared")
    platform = os.environ["RELEASE_PLATFORM"]
    if platform not in {row["platform"] for row in sources}:
        raise ValueError("Platform not in release plan")
    prefix = volume_stem(tag, platform) + "."
    files = sorted(output.iterdir())
    if not files:
        raise ValueError("No release package files to upload")
    direct_apk = platform == "android-arm64" and (output / android_app(tag)).is_file()
    for path in files:
        package = path.name == android_app(tag) if direct_apk else re.fullmatch(re.escape(prefix) + r"\d{3}", path.name)
        if path.is_symlink() or not path.is_file() or not (package
                or (platform == "ios-arm64" and path.name == ipad_app(tag)) or path.name in
                (f"SHA256SUMS-{platform}.txt", f"ORIGINAL-SHA256SUMS-{platform}.txt")):
            raise ValueError("Unexpected release output: " + path.name)
        if not 0 < path.stat().st_size < ASSET_SIZE_LIMIT:
            raise ValueError("Empty or oversized release asset")
    if not direct_apk and not any(p.name.startswith(prefix) for p in files):
        raise ValueError("Missing release volumes for " + platform)
    # Builders run in parallel. Only the final job creates player-facing assets.
    # Hard links avoid another copy of a multi-GiB package on the build runner.
    with tempfile.TemporaryDirectory(dir=output) as temp:
        staged = []
        for path in files:
            if path.suffix != ".txt":
                link = Path(temp) / (STAGED + path.name)
                link.hardlink_to(path)
                path = link
            staged.append(path)
        gh("upload", tag, *staged, "--clobber")


def parse_checksums(text):
    values = {}
    for line in text.splitlines():
        match = re.fullmatch(r"([a-f0-9]{64})  ([\w.-]+)", line)
        if not match or match[2] in values:
            raise ValueError("Invalid or duplicate checksum entry")
        values[match[2]] = match[1]
    if not values:
        raise ValueError("Empty checksum list")
    return values


def expected_original(tag, platform):
    if platform == "ios-arm64":
        return "standard.pak"
    suffix = {"linux-x86_64": "linux-x86_64.tar.gz", "windows-x64": "windows-x64.zip",
              "android-arm64": "android-arm64.apk", "macos-arm64": "darwin-arm64.zip"}[platform]
    return f"clannad-remake-v{tag_version(tag)}-{suffix}"


def download_notes(body, tag, groups):
    """Replace just the generated section, preserving edits and pinned commits."""
    base = f"https://github.com/{repository()}/releases/download/{tag}/"
    # Editing a draft rotates GitHub's untagged-... URLs. Test builds stay
    # unpublished, so point to their files in Assets without embedding stale links.
    test_build = tag.startswith("build-test-")
    heading = "从下方 Assets 下载（按文件名末尾识别，需下载整行）" if test_build else "请下载对应行的全部文件"
    lines = [DOWNLOADS_START, "", f"| 平台 | {heading} |", "| --- | --- |"]
    for platform, names in groups.items():
        entries = []
        for name in names:
            if test_build:
                suffix = name.removeprefix(f"clannad-remake-{tag}-")
                entries.append(f"`{suffix}`")
                continue
            if name == android_app(tag):
                label = "下载 APK"
            elif name == ipad_app(tag):
                label = "未签名 IPA"
            else:
                prefix = "资源卷" if platform == "ios-arm64" else "分卷"
                label = f"{prefix} {name.rsplit('.', 1)[1]}"
            entries.append(f"[{label}]({base}{name})")
        lines.append(f"| {DOWNLOAD_ORDER[platform]} | {' · '.join(entries)} |")
    lines.extend(["", DOWNLOADS_END])
    table = "\n".join(lines)
    if DOWNLOADS_START not in body and DOWNLOADS_END not in body:
        # A draft created before the table was introduced.
        heading = "### 下载安装"
        if heading not in body:
            return table + "\n\n" + body
        return body.replace(heading, heading + "\n\n" + table, 1)
    if body.count(DOWNLOADS_START) != 1 or body.count(DOWNLOADS_END) != 1:
        raise ValueError("Malformed download table markers in draft")
    before, _, rest = body.partition(DOWNLOADS_START)
    _, end, after = rest.partition(DOWNLOADS_END)
    if not end:
        raise ValueError("Malformed download table markers in draft")
    return before + table + after


def draft_assets(release):
    assets = api(f"releases/{release['id']}/assets?per_page=100")
    return {asset["name"]: asset for asset in assets}


def check_asset(asset, name, checksum):
    if not asset or not 0 < asset["size"] < ASSET_SIZE_LIMIT:
        raise ValueError("Missing or oversized uploaded part: " + name)
    if asset.get("digest") != "sha256:" + checksum:
        raise ValueError("Uploaded part checksum mismatch: " + name)


def upload_in_order(tag, release, assets, parts):
    # Validate the entire batch before creating any final attachments. A retry
    # can keep a matching prefix, including after staging files were cleaned up.
    pending = []
    previous_id = 0
    for name, value in parts.items():
        staged, final = assets.get(STAGED + name), assets.get(name)
        check_asset(staged or final, name, value)
        if (not pending and final and final["id"] > previous_id
                and final.get("digest") == "sha256:" + value):
            previous_id = final["id"]
            continue
        if not staged:
            raise ValueError("Retry the platform build to stage " + name)
        pending.append(name)

    for name in pending:
        # gh uploads multiple arguments concurrently. One call per file keeps
        # volumes adjacent even if a later volume is much smaller than the first.
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp) / name
            gh("download", tag, "--pattern", STAGED + name, "--dir", temp)
            (path.parent / (STAGED + name)).rename(path)
            if digest(path) != parts[name]:
                raise ValueError("Staged download checksum mismatch: " + name)
            gh("upload", tag, path, "--clobber")
        # Keep the staged copy until the new one has been verified, then free it
        # before transferring another large volume.
        assets = draft_assets(release)
        check_asset(assets.get(name), name, parts[name])
        gh("delete-asset", tag, STAGED + name, "--yes")
    return draft_assets(release) if pending else assets


def finish():
    tag, sources = os.environ["RELEASE_TAG"], read_sources()
    release = require_draft(tag, sources)
    if not release:
        raise ValueError("Missing release draft")
    by_name = draft_assets(release)
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        gh("download", tag, "--pattern", "SHA256SUMS*.txt", "--pattern",
           "ORIGINAL-SHA256SUMS*.txt", "--dir", root)
        parts, originals, groups, temporary = {}, {}, {}, []
        combined = {}
        for prefix in ["SHA256SUMS", "ORIGINAL-SHA256SUMS"]:
            file = root / f"{prefix}.txt"
            combined[prefix] = parse_checksums(file.read_text(encoding="utf-8")) if file.exists() else {}
        for row in sources:
            platform = row["platform"]
            volume_prefix = volume_stem(tag, platform) + "."
            app = {"ios-arm64": ipad_app(tag), "android-arm64": android_app(tag)}.get(platform)
            for prefix, target in [("SHA256SUMS", parts), ("ORIGINAL-SHA256SUMS", originals)]:
                file = root / f"{prefix}-{platform}.txt"
                # Finalization may be retried after some temporary hash lists were removed.
                entries = parse_checksums(file.read_text(encoding="utf-8")) if file.exists() else {
                    name: value for name, value in combined[prefix].items() if
                    ((name.startswith(volume_prefix) or name == app) if prefix == "SHA256SUMS"
                     else name == expected_original(tag, platform))}
                if not entries:
                    raise ValueError("Missing package checksums for " + platform)
                if prefix == "ORIGINAL-SHA256SUMS" and set(entries) != {expected_original(tag, platform)}:
                    raise ValueError("Unexpected original package for " + platform)
                if prefix == "SHA256SUMS" and platform == "ios-arm64" and app not in entries:
                    raise ValueError("Missing iPad IPA checksum")
                if prefix == "SHA256SUMS" and any(name != app and not re.fullmatch(
                        re.escape(volume_prefix) + r"\d{3}", name) for name in entries):
                    raise ValueError("Unexpected package volume for " + platform)
                if set(entries) & set(target):
                    raise ValueError("Duplicate package across platforms")
                target.update(entries)
                if file.name in by_name:
                    temporary.append(file.name)
            platform_parts = sorted(name for name in parts if
                                    name.startswith(volume_prefix))
            if platform == "android-arm64" and app in parts:
                if platform_parts or parts[app] != originals[expected_original(tag, platform)]:
                    raise ValueError("Mixed Android formats or APK checksum mismatch")
                groups[platform] = [app]
                continue
            if not platform_parts or [int(name.rsplit(".", 1)[1]) for name in platform_parts] != list(range(1, len(platform_parts) + 1)):
                raise ValueError("Missing or non-contiguous package volumes for " + platform)
            groups[platform] = ([app] if platform == "ios-arm64" else []) + platform_parts
        groups = {key: groups[key] for key in DOWNLOAD_ORDER if key in groups}
        ordered = {name: parts[name] for names in groups.values() for name in names}
        if ordered != parts:
            raise ValueError("Unrecognized platform in release packages")
        staged = {STAGED + name for name in ordered}
        manifests = {"SHA256SUMS.txt", "ORIGINAL-SHA256SUMS.txt"}
        extra = set(by_name) - set(parts) - set(temporary) - staged - manifests
        if extra:
            raise ValueError(f"Unexpected draft assets: {sorted(extra)}")
        by_name = upload_in_order(tag, release, by_name, ordered)
        # A prior run may have stopped after upload, before deleting its staged copy.
        temporary.extend(staged.intersection(by_name))
        last_id = max(by_name[name]["id"] for name in ordered)
        checksums = {}
        original_names = [expected_original(tag, platform) for platform in groups]
        for name, entries, names in [("SHA256SUMS.txt", parts, ordered),
                                     ("ORIGINAL-SHA256SUMS.txt", originals, original_names)]:
            path = root / name
            path.write_text("".join(f"{entries[file]}  {file}\n" for file in names), encoding="utf-8")
            checksums[name] = digest(path)
            existing = by_name.get(name, {})
            if existing.get("digest") != "sha256:" + checksums[name] or existing["id"] < last_id:
                gh("upload", tag, path, "--clobber")
                by_name = draft_assets(release)
            last_id = by_name[name]["id"]
        uploaded = draft_assets(release)
        for name, value in checksums.items():
            check_asset(uploaded.get(name), name, value)
        for name in temporary:
            gh("delete-asset", tag, name, "--yes")
        current = require_draft(tag, sources)
        if not current or current["id"] != release["id"]:
            raise ValueError("Draft changed during finalization")
        final = draft_assets(current)
        if set(final) != set(parts) | manifests:
            raise ValueError("Attachment list changed during finalization")
        for name, value in {**parts, **checksums}.items():
            check_asset(final[name], name, value)
        notes = download_notes(current["body"], tag, groups)
        if notes != current["body"]:
            note_file = root / "release.md"
            note_file.write_text(notes, encoding="utf-8")
            gh("edit", tag, "--notes-file", note_file)
    if os.environ.get("PUBLISH_RELEASE") == "true" and not tag.startswith("build-test-"):
        gh("edit", tag, "--draft=false")
        print("Published all verified platform packages")
    else:
        print("All packages are ready in the unpublished draft")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", choices=["plan", "draft", "check-draft", "build", "stage", "upload", "finish", "clean-signing"])
    parser.add_argument("--source", type=Path, default=Path("."))
    parser.add_argument("--output", type=Path, default=Path("packages"))
    args = parser.parse_args()
    if args.command == "build":
        build(args.source.resolve(), args.output.resolve())
    elif args.command in ("stage", "upload"):  # Older tag workflows call this step "upload".
        stage(args.output.resolve())
    elif args.command == "clean-signing":
        shutil.rmtree(signing_folder(), ignore_errors=True)
    elif args.command == "check-draft":
        check_draft()
    else:
        globals()[args.command]()


if __name__ == "__main__":
    try:
        main()
    except (ValueError, RuntimeError, subprocess.CalledProcessError) as error:
        raise SystemExit(str(error)) from None
