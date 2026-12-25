"""Focused release safety checks; no full game build or GitHub writes."""
import base64
from fnmatch import fnmatch
from hashlib import sha256
import importlib.util
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest
from unittest.mock import patch

spec = importlib.util.spec_from_file_location("release", Path(__file__).with_name("release.py"))
release = importlib.util.module_from_spec(spec)
spec.loader.exec_module(release)


class Draft:
    """Model the GitHub CLI against in-memory attachments. Replacing a file assigns a new ID."""
    def __init__(self, body):
        self.record = {"id": 1, "draft": True, "body": body}
        self.files = {}
        self.uploads = []

    def put(self, name, data):
        self.uploads.append(name)
        self.files[name] = (len(self.uploads), data)

    def assets(self, path):
        assert path == "releases/1/assets?per_page=100"
        return [dict(id=i, name=n, size=len(data), digest="sha256:" + sha256(data).hexdigest())
                for n, (i, data) in sorted(self.files.items())]

    def gh(self, command, tag, *args):
        if command == "upload":
            for path in args:
                if isinstance(path, Path):
                    self.put(path.name, path.read_bytes())
        elif command == "download":
            for name, (_, data) in self.files.items():
                if any(fnmatch(name, pattern) for pattern in args[1:-2:2]):
                    (Path(args[-1]) / name).write_bytes(data)
        elif command == "delete-asset":
            del self.files[args[0]]
        elif command == "edit" and args[0] == "--notes-file":
            self.record["body"] = args[1].read_text(encoding="utf-8")
        elif command == "edit" and args == ("--draft=false",):
            self.record["draft"] = False
        else:
            raise AssertionError((command, args))


class ReleaseTests(unittest.TestCase):
    def test_standalone_macos_uses_the_pinned_source_version_without_release_tag(self):
        with tempfile.TemporaryDirectory() as temp:
            source = Path(temp)
            (source / "Cargo.toml").write_text(
                '[package]\nversion="2.2.1"\nauthors=["Murongxin"]\n', encoding="utf-8")
            (source / "dist").mkdir()
            archive = source / "dist" / release.expected_original("v2.2.1", "macos-arm64")
            archive.write_bytes(b"signed fixture archive")
            output = source / "github-output"
            env = {"RELEASE_PLATFORM": "macos-arm64", "GITHUB_OUTPUT": str(output),
                   "RELEASE_SOURCES": json.dumps([{"platform": "macos-arm64", "sha": "a" * 40}])}
            with patch.dict(os.environ, env, clear=True), \
                    patch.object(release, "prepare_signing", return_value="fixture-signing.json"), \
                    patch.object(release, "run", return_value=subprocess.CompletedProcess([], 0, "a" * 40)), \
                    patch.object(release, "package_archive") as package:
                release.build(source, source / "packages")
                package.assert_called_once_with(archive, source / "packages", "v2.2.1", "macos-arm64")
                self.assertEqual(output.read_text(encoding="utf-8"), "tag=v2.2.1\n")

    def test_release_notes_match_version_and_packaged_platforms(self):
        sources = [dict(platform=platform, branch=branch, sha="a" * 40)
                   for platform, (branch, _) in release.PLATFORMS.items()]
        body = release.release_body("v2.2.0", sources)
        visible = body.split(release.SOURCES_MARKER)[0]
        self.assertTrue(visible.startswith("### 更新内容"))
        for phrase in ("本地成就", "崩溃", "立绘", "原版存档", "手柄", "官方中文版", ".7z.001", "iPad", "macOS"):
            self.assertIn(phrase, visible)
        self.assertNotIn("测试草稿", visible)
        self.assertNotIn("a" * 12, visible)
        release.validate_draft("v2.2.0", sources, {"body": body, "draft": True})
        preview = release.release_body("build-test-v2.2.0-123", sources)
        self.assertIn("测试草稿", preview)
        self.assertIn("### 更新内容", preview)
        current = release.release_body("v2.2.1", sources[:3])
        for phrase in ("### 更新内容", "检查更新", "不会主动联网", "自定义图片"):
            self.assertIn(phrase, current)
        other = release.release_body("v2.2.2", sources[:3])
        for phrase in ("### 更新内容", "iPad", "macOS"):
            self.assertNotIn(phrase, other)

    def test_versions_must_match_before_building(self):
        def api(path):
            if path.startswith("commits/"):
                return {"sha": "a" * 40 if path.endswith("v2.0.1") else "b" * 40}
            version = "2.0.1" if path.endswith("a" * 40) else "2.0.0"
            text = f'[package]\nversion="{version}"\nauthors=["Murongxin"]\n'
            return {"content": base64.b64encode(text.encode()).decode()}
        with patch.object(release, "api", side_effect=api):
            with self.assertRaisesRegex(ValueError, "windows_platform"):
                release.make_sources("v2.0.1")

    def test_release_plan_never_resolves_apple_branches(self):
        expected = ["linux-x86_64", "windows-x64", "android-arm64"]
        for test in (False, True):
            refs = ["main" if test else "v2.2.2", "windows_platform", "android_platform"]
            commits = {f"commits/{ref}": {"sha": str(i) * 40} for i, ref in enumerate(refs)}
            with self.subTest(test=test), tempfile.TemporaryDirectory() as temp:
                output, summary = Path(temp) / "output", Path(temp) / "summary"
                env = {"RUNNER_TEMP": temp, "GITHUB_OUTPUT": str(output), "GITHUB_STEP_SUMMARY": str(summary),
                       "RELEASE_TAG": "v2.2.2", "VALIDATE_ONLY": "true", "INCLUDE_MACOS": "true",
                       "TEST_BUILD": str(test).lower(), "GITHUB_RUN_ID": "123"}
                with patch.dict(os.environ, env, clear=True), patch.object(release, "prepare_signing"), \
                        patch.object(release, "api", side_effect=commits.__getitem__) as api, \
                        patch.object(release, "source_metadata", return_value={"version": "2.2.2", "authors": ["Murongxin"]}):
                    release.plan()
                values = dict(line.split("=", 1) for line in output.read_text(encoding="utf-8").splitlines())
                matrix = json.loads(values["matrix"])["include"]
                self.assertEqual(matrix, json.loads(values["sources"]))
                self.assertEqual([row["platform"] for row in matrix], expected)
                self.assertEqual({row["runner"] for row in matrix}, {"ubuntu-24.04"})
                self.assertNotIn("ios_sha", values)
                self.assertEqual(api.call_count, 3)

    def test_rejects_unsafe_tag(self):
        with self.assertRaises(ValueError):
            release.tag_version("v2.0.0; echo unsafe")

    def test_published_release_is_never_modified(self):
        with patch.object(release, "api", return_value={"draft": False}):
            with self.assertRaisesRegex(ValueError, "already published"):
                release.require_draft("v2.0.0", [])

    @unittest.skipUnless(shutil.which("7z") or shutil.which("7zz"), "7-Zip is unavailable")
    def test_ipad_formal_and_test_packages_include_the_matching_app_and_pack(self):
        for tag in ("v2.1.1", "build-test-v2.1.1-123"):
            with self.subTest(tag=tag), tempfile.TemporaryDirectory() as temp:
                root = Path(temp)
                dist = root / "dist"
                dist.mkdir()
                (root / "Cargo.toml").write_text('[package]\nname = "game"\nversion = "2.1.0"\n', encoding="utf-8")
                dependency = '[[package]]\nname = "dep"\nversion = "2.1.0"\n'
                (root / "Cargo.lock").write_text('[[package]]\nname = "game"\nversion = "2.1.0"\n' + dependency, encoding="utf-8")
                (dist / release.ipad_app("v2.1.1")).write_bytes(b"app")
                pack = dist / "standard.pak"
                pack.write_bytes(b"matching-pack")
                (dist / "standard.pak.sha256").write_text(f"{release.digest(pack)}  standard.pak\n", encoding="utf-8")
                output = root / "packages"
                def run(*args, **kwargs):
                    if args[:2] == ("python3", "packaging/ios/build.py"):
                        self.assertIn('version = "2.1.1"', (root / "Cargo.toml").read_text(encoding="utf-8"))
                        self.assertIn('name = "game"\nversion = "2.1.1"', (root / "Cargo.lock").read_text(encoding="utf-8"))
                        self.assertIn(dependency, (root / "Cargo.lock").read_text(encoding="utf-8"))
                    else:
                        subprocess.run(args, check=True, stdout=subprocess.DEVNULL, **kwargs)
                with patch.object(release, "run", side_effect=run), patch.dict(os.environ, {"GITHUB_RUN_NUMBER": "11"}):
                    release.build_ipad(root, output, tag)
                sums = release.parse_checksums((output / "SHA256SUMS-ios-arm64.txt").read_text(encoding="utf-8"))
                self.assertEqual(set(sums), {release.ipad_app(tag), release.volume_stem(tag, "ios-arm64") + ".001"})
                for name, value in sums.items():
                    self.assertEqual(value, release.digest(output / name))
                self.assertEqual(release.parse_checksums((output / "ORIGINAL-SHA256SUMS-ios-arm64.txt").read_text(encoding="utf-8")),
                                 {pack.name: release.digest(pack)})

    def test_ipad_finalization_requires_the_app_and_checks_its_remote_digest(self):
        tag, platform = "v2.1.1", "ios-arm64"
        app = release.ipad_app(tag)
        part = release.volume_stem(tag, platform) + ".001"
        sources = [{"platform": platform, "sha": "a" * 40}]
        env = {"RELEASE_TAG": tag, "PUBLISH_RELEASE": "true", "GITHUB_REPOSITORY": "owner/repo",
               "RELEASE_SOURCES": json.dumps(sources)}
        value = sha256(b"data").hexdigest()
        for app_sum, app_data, failure in [(False, b"data", "Missing iPad IPA"),
                                           (True, b"bad", "checksum mismatch"), (True, b"data", None)]:
            draft = Draft(release.release_body(tag, sources))
            draft.put(app, app_data)
            draft.put(part, b"data")
            draft.put("SHA256SUMS.txt", (f"{value}  {part}\n" + (f"{value}  {app}\n" if app_sum else "")).encode())
            draft.put("ORIGINAL-SHA256SUMS.txt", f"{value}  standard.pak\n".encode())
            with self.subTest(failure=failure), patch.dict(os.environ, env), \
                    patch.object(release, "require_draft", return_value=draft.record), \
                    patch.object(release, "api", draft.assets), patch.object(release, "gh", draft.gh):
                if failure:
                    with self.assertRaisesRegex(ValueError, failure):
                        release.finish()
                else:
                    release.finish()
                self.assertEqual(draft.record["draft"], failure is not None)

    def test_test_tags_keep_the_game_version_and_cannot_accept_arbitrary_suffixes(self):
        self.assertEqual(release.tag_version("build-test-v2.0.0-123"), "2.0.0")
        self.assertEqual(release.expected_original("build-test-v2.0.0-123", "android-arm64"),
                         "clannad-remake-v2.0.0-android-arm64.apk")
        for value in ["v2.0.0-123", "build-test-v2.0.0", "build-test-v2.0.0-abc"]:
            with self.subTest(value=value), self.assertRaises(ValueError):
                release.tag_version(value)

    def test_test_build_pins_current_main_without_resolving_the_formal_tag(self):
        paths = []
        def api(path):
            paths.append(path)
            if path.startswith("commits/"):
                return {"sha": "a" * 40}
            return {"content": base64.b64encode(
                b'[package]\nversion="2.0.0"\nauthors=["Murongxin"]\n').decode()}
        with patch.object(release, "api", side_effect=api):
            release.make_sources("v2.0.0", test_build=True)
        self.assertIn("commits/main", paths)
        self.assertNotIn("commits/v2.0.0", paths)

    def test_mismatched_draft_is_not_reused(self):
        with patch.object(release, "api", return_value={"draft": True, "body": "old sources"}):
            with self.assertRaisesRegex(ValueError, "different sources"):
                release.require_draft("v2.0.0", [])

    def test_draft_lookup_falls_back_to_release_listing(self):
        draft = {"id": 12, "tag_name": "build-test-v2.0.0-123", "draft": True,
                 "body": release.SOURCES_MARKER + "[] -->"}
        with patch.object(release, "api", side_effect=[None, [draft]]) as api:
            self.assertEqual(release.require_draft(draft["tag_name"], []), draft)
        self.assertIn("releases?per_page=100", api.call_args_list[1].args[0])

    def test_uncreated_release_returns_none(self):
        with patch.object(release, "api", side_effect=[None, []]):
            self.assertIsNone(release.require_draft("v2.0.1", []))

    def test_release_id_avoids_draft_discovery_and_rejects_the_wrong_tag(self):
        record = {"id": 12, "tag_name": "build-test-v2.0.0-123", "draft": True,
                  "body": release.SOURCES_MARKER + "[] -->"}
        with patch.dict(os.environ, {"RELEASE_ID": "12"}), patch.object(release, "api", return_value=record) as api:
            self.assertEqual(release.require_draft(record["tag_name"], []), record)
            api.assert_called_once_with("releases/12")
            with self.assertRaisesRegex(ValueError, "different version"):
                release.require_draft("v2.0.1", [])

    def test_missing_identity_cannot_generate_a_replacement(self):
        with patch.dict(os.environ, {"CLANNAD_RELEASE_P12_BASE64": "",
                                     "CLANNAD_RELEASE_PASSWORD": ""}):
            with self.assertRaisesRegex(ValueError, "pinned repository signing identity"):
                release.prepare_signing()

    def test_wrong_certificate_is_rejected(self):
        with tempfile.TemporaryDirectory() as temp, patch.dict(os.environ, {
            "RUNNER_TEMP": temp, "CLANNAD_RELEASE_P12_BASE64": "dGVzdA==",
            "CLANNAD_RELEASE_PASSWORD": "test-password",
        }), patch.object(release, "run", return_value=subprocess.CompletedProcess([], 0, b"wrong")):
            with self.assertRaisesRegex(ValueError, "differs"):
                release.prepare_signing()
            if os.name == "nt":
                acl = subprocess.check_output(["icacls", str(release.signing_folder())], text=True)
                self.assertNotIn("(I)", acl, "Signing folder must not inherit access grants")
                self.assertNotIn("Everyone", acl)
            else:
                self.assertEqual((release.signing_folder() / "publisher.p12").stat().st_mode & 0o777, 0o600)

    def test_only_volumes_and_checksums_are_uploadable(self):
        with tempfile.TemporaryDirectory() as temp, patch.dict(os.environ, {
            "RELEASE_TAG": "v2.0.0", "RELEASE_PLATFORM": "linux-x86_64",
            "RELEASE_SOURCES": '[{"platform":"linux-x86_64","sha":"' + "a" * 40 + '"}]',
        }), patch.object(release, "require_draft", return_value={"draft": True}), patch.object(release, "gh") as gh:
            root = Path(temp)
            (root / "publisher.p12").write_bytes(b"private")
            with self.assertRaisesRegex(ValueError, "Unexpected release output"):
                release.stage(root)
            gh.assert_not_called()

    def test_checksum_parser_rejects_duplicates_and_paths(self):
        value = "a" * 64
        self.assertEqual(release.parse_checksums(f"{value}  game.zip\n"), {"game.zip": value})
        for text in [f"{value}  ../game.zip", f"{value}  game.zip\n{value}  game.zip", ""]:
            with self.subTest(text=text), self.assertRaises(ValueError):
                release.parse_checksums(text)

    def test_android_direct_apk_and_exact_size_limit(self):
        platform = "android-arm64"
        for tag in ("v2.2.0", "build-test-v2.2.0-49433289365"):
            with self.subTest(tag=tag), tempfile.TemporaryDirectory() as tmp:
                archive = Path(tmp) / release.expected_original(tag, platform)
                output = Path(tmp) / "packages"
                archive.write_bytes(b"signed apk")
                with patch.object(release, "split_archive") as split:
                    release.package_archive(archive, output, tag, platform)
                    split.assert_not_called()
                    app = output / release.android_app(tag)
                    self.assertEqual(app.read_bytes(), archive.read_bytes())
                    for prefix, name in [("SHA256SUMS", app.name), ("ORIGINAL-SHA256SUMS", archive.name)]:
                        text = (output / f"{prefix}-{platform}.txt").read_text(encoding="utf-8")
                        self.assertEqual(release.parse_checksums(text), {name: release.digest(archive)})
                    with patch.object(release, "ASSET_SIZE_LIMIT", archive.stat().st_size):
                        fallback = Path(tmp) / "split"
                        release.package_archive(archive, fallback, tag, platform)
                        split.assert_called_once_with(archive, fallback, tag, platform)

    def test_draft_lists_files_and_formal_release_links_the_apk(self):
        for tag in ("v2.2.0", "build-test-v2.2.0-123"):
            apk = release.android_app(tag)
            base = "https://github.com/owner/repo/releases/download/"
            draft_url = base + "untagged-abcdef/" + apk
            old = f"{release.DOWNLOADS_START}\n[下载 APK]({draft_url})\n{release.DOWNLOADS_END}"
            with patch.dict(os.environ, {"GITHUB_REPOSITORY": "owner/repo"}):
                notes = release.download_notes(old, tag, {"android-arm64": [apk]})
                self.assertEqual(release.download_notes(notes, tag, {"android-arm64": [apk]}), notes)
            self.assertNotIn("untagged-", notes)
            if tag.startswith("build-test-"):
                self.assertIn("Assets", notes)
                self.assertIn("`android-arm64.apk`", notes)
                self.assertNotIn("/download/", notes)
            else:
                self.assertIn(f"[下载 APK]({base}{tag}/{apk})", notes)

    def test_android_direct_finalization_requires_identical_signed_bytes(self):
        tag, platform = "build-test-v2.2.0-123", "android-arm64"
        sources = [{"platform": platform, "sha": "a" * 40}]
        env = {"RELEASE_TAG": tag, "RELEASE_PLATFORM": platform, "PUBLISH_RELEASE": "true",
               "GITHUB_REPOSITORY": "owner/repo", "RELEASE_SOURCES": json.dumps(sources)}
        draft = Draft(release.release_body(tag, sources))
        name = release.android_app(tag)
        with tempfile.TemporaryDirectory() as tmp, patch.dict(os.environ, env), \
                patch.object(release, "require_draft", return_value=draft.record), \
                patch.object(release, "api", draft.assets), patch.object(release, "gh", draft.gh):
            archive = Path(tmp) / release.expected_original(tag, platform)
            archive.write_bytes(b"signed APK")
            output = Path(tmp) / "packages"
            release.package_archive(archive, output, tag, platform)
            extra = output / (release.volume_stem(tag, platform) + ".001")
            extra.write_bytes(b"mixed format")
            with self.assertRaisesRegex(ValueError, "Unexpected release output"):
                release.stage(output)
            extra.unlink()
            release.stage(output)
            manifest = f"ORIGINAL-SHA256SUMS-{platform}.txt"
            original = draft.files[manifest]
            draft.put(manifest, f"{'f' * 64}  {archive.name}\n".encode())
            with self.assertRaisesRegex(ValueError, "APK checksum mismatch"):
                release.finish()
            self.assertNotIn(name, draft.files)
            draft.files[manifest] = original
            release.finish()
            self.assertTrue(draft.record["draft"])
            self.assertEqual(draft.files[name][1], archive.read_bytes())
            self.assertIn("| Android ARM64 | `android-arm64.apk` |", draft.record["body"])
            self.assertEqual(set(draft.files), {name, "SHA256SUMS.txt", "ORIGINAL-SHA256SUMS.txt"})
            release.finish()
            self.assertEqual(draft.uploads.count(name), 1)

    def test_download_names_keep_the_platform_and_volume_suffix(self):
        for tag in ("v2.2.2", "build-test-v2.2.2-123"):
            for platform in release.RELEASE_PLATFORMS:
                name = release.volume_stem(tag, platform) + ".001"
                self.assertEqual(name, f"clannad-remake-{tag}-{platform}.7z.001")
            self.assertEqual(release.android_app(tag), f"clannad-remake-{tag}-android-arm64.apk")

    def test_parallel_builds_finish_in_platform_order_and_resume_at_interrupted_volume(self):
        tag = "v2.2.0"
        # Simulate independent jobs finishing in an arbitrary order.
        counts = {"ios-arm64": 2, "linux-x86_64": 3, "android-arm64": 1, "macos-arm64": 2, "windows-x64": 2}
        sources = [{"platform": key, "sha": "a" * 40} for key in counts]
        env = {"RELEASE_TAG": tag, "PUBLISH_RELEASE": "true", "GITHUB_REPOSITORY": "owner/repo",
               "RELEASE_SOURCES": json.dumps(sources)}
        draft = Draft("维护者的补充说明\n\n" + release.release_body(tag, sources))
        packages = {}
        with patch.dict(os.environ, env), patch.object(release, "require_draft", return_value=draft.record), \
                patch.object(release, "api", draft.assets), patch.object(release, "gh", wraps=draft.gh) as calls:
            for platform, count in counts.items():
                names = [f"{release.volume_stem(tag, platform)}.{i:03}" for i in range(1, count + 1)]
                if platform == "ios-arm64":
                    names.insert(0, release.ipad_app(tag))
                packages[platform] = names
                with tempfile.TemporaryDirectory() as tmp:
                    root = Path(tmp)
                    for name in names:
                        (root / name).write_bytes(name.encode())
                    (root / f"SHA256SUMS-{platform}.txt").write_text(
                        "".join(f"{release.digest(root / name)}  {name}\n" for name in reversed(names)), encoding="utf-8")
                    original = release.expected_original(tag, platform)
                    (root / f"ORIGINAL-SHA256SUMS-{platform}.txt").write_text(f"{'b' * 64}  {original}\n", encoding="utf-8")
                    os.environ["RELEASE_PLATFORM"] = platform
                    release.stage(root)
            self.assertTrue(all(n.startswith(release.STAGED) or n.endswith(".txt") for n in draft.files))
            order = ("linux-x86_64", "windows-x64", "android-arm64", "macos-arm64", "ios-arm64")
            expected = [n for key in order for n in packages[key]]
            def interrupt(command, tag, *args):
                if command == "upload" and args[0].name == expected[1]:
                    raise RuntimeError("interrupted")
                draft.gh(command, tag, *args)
            calls.side_effect = interrupt
            with self.assertRaisesRegex(RuntimeError, "interrupted"):
                release.finish()
            self.assertTrue(draft.record["draft"])
            self.assertIn(expected[0], draft.files)
            self.assertNotIn(expected[1], draft.files)
            calls.side_effect = None
            release.finish()
            self.assertFalse(draft.record["draft"])
            self.assertEqual(list(draft.files), expected + ["SHA256SUMS.txt", "ORIGINAL-SHA256SUMS.txt"])
            self.assertEqual(draft.uploads.count(expected[0]), 1)
            for call in calls.call_args_list:
                if call.args[0] == "upload" and call.args[2].name in expected:
                    self.assertEqual(len([v for v in call.args if isinstance(v, Path)]), 1)
            body = draft.record["body"]
            self.assertIn("维护者的补充说明", body)
            self.assertEqual(body.count("| 平台 |"), 1)
            self.assertNotIn(release.STAGED, body)
            self.assertIn("资源卷 002", body)
            self.assertIn("分卷 003", body)
            links = [f"https://github.com/owner/repo/releases/download/{tag}/{n}" for n in expected]
            self.assertTrue(all(body.count(url) == 1 for url in links))
            self.assertEqual(sorted(links, key=body.index), links)
            self.assertIn(release.SOURCES_MARKER, body)
            self.assertEqual(list(release.parse_checksums(draft.files["SHA256SUMS.txt"][1].decode())), expected)
            originals = release.parse_checksums(draft.files["ORIGINAL-SHA256SUMS.txt"][1].decode())
            self.assertEqual(list(originals), [release.expected_original(tag, key) for key in order])

    def test_unexpected_or_corrupt_staging_data_cannot_reach_the_release(self):
        name = "clannad-remake-v2.2.0-windows-x64.7z.001"
        checksum = sha256(b"correct").hexdigest()
        staged = release.STAGED + name
        assets = {staged: {"size": 7, "digest": "sha256:" + checksum}}
        def corrupted(command, tag, *args):
            if command == "download":
                (Path(args[-1]) / staged).write_bytes(b"corrupt")
        with patch.object(release, "gh", side_effect=corrupted) as calls:
            with self.assertRaisesRegex(ValueError, "Staged download checksum mismatch"):
                release.upload_in_order("v2.2.0", {}, assets, {name: checksum})
            self.assertFalse(any(c.args[0] == "upload" for c in calls.call_args_list))

    def test_missing_uploaded_volume_prevents_publication(self):
        tag, platform = "v2.0.0", "linux-x86_64"
        name = f"clannad-remake-{tag}-{platform}.7z.001"
        value = "a" * 64
        def gh(*args):
            if args[0] == "download":
                root = Path(args[-1])
                (root / f"SHA256SUMS-{platform}.txt").write_text(f"{value}  {name}\n", encoding="utf-8")
                (root / f"ORIGINAL-SHA256SUMS-{platform}.txt").write_text(
                    f"{value}  {release.expected_original(tag, platform)}\n", encoding="utf-8")
        env = {"RELEASE_TAG": tag, "PUBLISH_RELEASE": "true", "RELEASE_SOURCES": json.dumps([
            {"platform": platform, "sha": "a" * 40}])}
        with patch.dict(os.environ, env), patch.object(release, "require_draft", return_value={"id": 1}), \
                patch.object(release, "api", return_value=[]), patch.object(release, "gh", side_effect=gh) as calls:
            with self.assertRaisesRegex(ValueError, "Missing or oversized"):
                release.finish()
            self.assertFalse(any(c.args[0] == "edit" for c in calls.call_args_list))

    def test_finalization_retries_with_combined_hashes_and_keeps_draft(self):
        for tag, publish in [("v2.0.0", "false"), ("build-test-v2.0.0-123", "true")]:
            with self.subTest(tag=tag, publish=publish):
                platform = "linux-x86_64"
                name = f"clannad-remake-{tag}-{platform}.7z.001"
                sources = [{"platform": platform, "sha": "a" * 40}]
                env = {"RELEASE_TAG": tag, "PUBLISH_RELEASE": publish, "GITHUB_REPOSITORY": "owner/repo",
                       "RELEASE_SOURCES": json.dumps(sources)}
                draft = Draft(release.release_body(tag, sources))
                value = sha256(b"volume").hexdigest()
                draft.put(name, b"volume")
                draft.put("SHA256SUMS.txt", f"{value}  {name}\n".encode())
                draft.put("ORIGINAL-SHA256SUMS.txt",
                          f"{value}  {release.expected_original(tag, platform)}\n".encode())
                with patch.dict(os.environ, env), patch.object(release, "require_draft", return_value=draft.record), \
                        patch.object(release, "api", draft.assets), patch.object(release, "gh", wraps=draft.gh) as calls:
                    release.finish()
                    self.assertTrue(draft.record["draft"])
                    expected = "`linux-x86_64.7z.001`" if tag.startswith("build-test-") else f"/download/{tag}/{name}"
                    self.assertIn(expected, draft.record["body"])
                    calls.reset_mock()
                    release.finish()
                    self.assertTrue(all(c.args[0] == "download" for c in calls.call_args_list))

    @unittest.skipUnless(shutil.which("7z") or shutil.which("7zz"), "7-Zip is unavailable")
    def test_volumes_reconstruct_the_original_and_both_hash_lists(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            original = root / "game.zip"
            original.write_bytes(os.urandom(2 * 1024**2 + 100))
            output = root / "parts"
            release.split_archive(original, output, "v2.0.0", "linux-x86_64", volume_mib=1)
            part_hashes = release.parse_checksums((output / "SHA256SUMS-linux-x86_64.txt").read_text(encoding="utf-8"))
            original_hashes = release.parse_checksums((output / "ORIGINAL-SHA256SUMS-linux-x86_64.txt").read_text(encoding="utf-8"))
            self.assertEqual(len(part_hashes), 3)
            self.assertEqual(original_hashes[original.name], release.digest(original))
            for name, value in part_hashes.items():
                self.assertEqual(release.digest(output / name), value)
            sevenzip = shutil.which("7z") or shutil.which("7zz")
            extracted = root / "extracted"
            subprocess.run([sevenzip, "x", str(output / sorted(part_hashes)[0]), "-o" + str(extracted)],
                           check=True, stdout=subprocess.DEVNULL)
            self.assertEqual(release.digest(extracted / original.name), release.digest(original))


if __name__ == "__main__":
    unittest.main()
