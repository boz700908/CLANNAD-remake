"""Offline tests for the public release feed and its static mirror."""
from hashlib import sha256
from io import BytesIO
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import mirror_updates as mirror
import update_feed as feed


class FeedTests(unittest.TestCase):
    def setUp(self):
        self.files = {}
        self.mock = patch.object(feed, "api", side_effect=lambda path, *_: self.files[path])
        self.mock.start()
        self.addCleanup(self.mock.stop)

    def row(self, tag, *names, **extra):
        def asset(name, content):
            return dict(id=len(self.files) + 1, state="uploaded", size=len(content),
                        name=name, digest="sha256:" + sha256(content).hexdigest())

        files = [asset("clannad-remake-" + tag + ("" if name == ".zip" else "-") + name, name.encode()) for name in names]
        text = "".join(a["digest"][7:] + "  " + a["name"] + "\n" for a in files).encode()
        checksum = "SHA256SUMS" + ("-" + tag.split("-")[1] if tag.startswith("art-") else "") + ".txt"
        sums = asset(checksum, text)
        self.files[f"releases/assets/{sums['id']}"] = text
        return dict(dict(tag_name=tag, published_at="2026-12-14T10:13:14Z",
                         draft=False, prerelease=False, assets=files + [sums]), **extra)

    def test_public_per_platform_versions_and_changelog(self):
        rows = [
            self.row("v2.9.0", "windows-x64.7z.001", "macos-arm64.7z.001"),
            self.row("v3.0.0", "android-arm64.apk", draft=True),
            self.row("v3.1.0", "android-arm64.apk", prerelease=True),
            self.row("build-test-v3.2.0-39", "linux-x86_64.7z.001"),
            self.row("v2.10.0", "windows-x64.7z.001", "android-arm64.apk",
                     "ios-arm64-unsigned.ipa", "ios-arm64-resources.7z.001",
                     body="### 更新内容\r\n- 支持 [备份](https://example.org)\n\n### 下载\n- 隐藏"),
            self.row("art-4x-20261210", "01-of-01.zip"),
            self.row("art-2x-20261214", "01-of-02.zip", "02-of-02.zip"),
        ]
        index = feed.generate(rows)
        self.assertEqual(index, feed.generate(reversed(rows)))
        self.assertEqual(index["platforms"], {
            "macos-arm64": "v2.9.0", "windows-x64": "v2.10.0",
            "ios-arm64": "v2.10.0", "android-arm64": "v2.10.0",
        })
        self.assertEqual(index["releases"]["v2.10.0"]["notes"], ["支持 备份"])
        self.assertEqual(index["artwork"]["4x"]["version"], "20261210")
        self.assertEqual(index["artwork"]["2x"]["parts"], 2)
        mirror.validate(json.dumps(index).encode())

    def test_three_platform_release_keeps_last_apple_versions(self):
        old = self.row("v2.2.1", "linux-x86_64.7z.001", "windows-x64.7z.001", "android-arm64.apk",
                       "macos-arm64.7z.001", "ios-arm64-unsigned.ipa", "ios-arm64-resources.7z.001")
        for android in [("android-arm64.apk",), ("android-arm64.7z.001", "android-arm64.7z.002")]:
            new = self.row("v2.2.2", "linux-x86_64.7z.001", "linux-x86_64.7z.002",
                           "windows-x64.7z.001", *android)
            index = feed.generate([old, new])
            self.assertEqual(index["platforms"], {
                "linux-x86_64": "v2.2.2", "windows-x64": "v2.2.2", "android-arm64": "v2.2.2",
                "macos-arm64": "v2.2.1", "ios-arm64": "v2.2.1",
            })
            self.assertEqual(set(index["releases"]), {"v2.2.1", "v2.2.2"})
            mirror.validate(json.dumps(index).encode())

    def delta(self, revision, *names):
        row = self.row(f"patch-v2.2.0-{revision}", ".zip")
        data = json.dumps(dict(schema=2, game="2.2.0", revision=revision, images=[
            dict(path=f"assets/art/test/{name}.png", base_sha256="1"*64, sha256="2"*64)
            for name in names])).encode()
        digest = sha256(data).hexdigest()
        manifest = dict(id=len(self.files)+1, state="uploaded", size=len(data),
                        name="patch.json", digest="sha256:" + digest)
        self.files[f"releases/assets/{manifest['id']}"] = data
        sums = row["assets"][-1]
        key = f"releases/assets/{sums['id']}"
        self.files[key] += f"{digest}  patch.json\n".encode()
        sums.update(size=len(self.files[key]), digest="sha256:" + sha256(self.files[key]).hexdigest())
        row["assets"].append(manifest)
        return row

    def test_keep_only_deltas_with_at_least_one_needed_image(self):
        game = self.row("v2.2.0", "windows-x64.7z.001")
        rows = [game, self.delta(2, "BGA", "BGB"), self.delta(3, "BGB"),
                self.delta(4, "BGB", "BGC"), self.delta(5, "BGD")]
        index = feed.generate(reversed(rows))
        mirror.validate(feed.encode(index))
        self.assertNotIn("patches", index)
        items = index["patch_series"]["v2.2.0"]
        self.assertEqual([p["tag"] for p in items], [f"patch-v2.2.0-{n}" for n in (5, 4, 2)])
        self.assertEqual(len(items[2]["paths"]), 2)
        items.append(items[0])
        with self.assertRaises(ValueError):
            mirror.validate(feed.encode(index))
        with self.assertRaises(ValueError):
            feed.generate([game, self.delta(8, "BGA", "BGA")])
        bad = self.delta(9, "BGC")
        self.files[f"releases/assets/{bad['assets'][-1]['id']}"] = b"tampered"
        with self.assertRaises(ValueError):
            feed.generate([game, bad])

    def test_large_directory_falls_back_to_zip_metadata_without_losing_any_part(self):
        rows = [self.row("v2.2.0", "windows-x64.7z.001")]
        for n in (1, 2, 3):
            rows.append(self.delta(n, *(f"BG{n}_{i:04}" for i in range(1024))))
        data = feed.encode(feed.generate(rows))
        mirror.validate(data)
        parts = json.loads(data)["patch_series"]["v2.2.0"]
        self.assertEqual(len(parts), 3)
        self.assertTrue(any("paths" not in part for part in parts))

    def test_publish_only_complete_incremental_patches(self):
        game = self.row("v2.2.0", "linux-x86_64.7z.001")
        draft = self.delta(11, "BGD")
        draft["draft"] = True
        result = feed.generate([game, self.delta(10, "BGA"), self.delta(9, "BGB"), draft])
        mirror.validate(feed.encode(result))
        items = result["patch_series"]["v2.2.0"]
        self.assertEqual([p["tag"] for p in items], ["patch-v2.2.0-10", "patch-v2.2.0-9"])
        items[0]["sha256"] = "invalid"
        with self.assertRaises(ValueError):
            mirror.validate(feed.encode(result))
        with self.assertRaises(ValueError):
            feed.generate([game, self.row("patch-v2.2.0-7", ".zip")])

    def test_reject_partial_and_mixed_downloads(self):
        valid = self.row("v2.1.0", "android-arm64.7z.001", "android-arm64.7z.002")
        self.assertEqual(feed.generate([valid])["platforms"]["android-arm64"], "v2.1.0")
        for row in [
            self.row("v3.0.0", "android-arm64.apk", "android-arm64.7z.001"),
            self.row("v3.0.0", "ios-arm64-resources.7z.001"),
            self.row("v3.0.0", "ios-arm64-unsigned.ipa"),
            self.row("v3.0.0", "linux-x86_64.7z.001", "linux-x86_64.7z.003"),
            self.row("art-2x-20261214", "01-of-02.zip"),
        ]:
            with self.subTest(row=row["tag_name"]), self.assertRaises(ValueError):
                feed.generate([valid, row])
        with self.assertRaises(ValueError):
            feed.generate([])

    def test_missing_or_changed_download_never_published(self):
        for field, value in [("state", "starter"), ("digest", "sha256:wrong"), ("size", 0)]:
            row = self.row("v2.1.0", "android-arm64.apk")
            row["assets"][0][field] = value
            with self.assertRaises(ValueError):
                feed.generate([row])
        row = self.row("v2.1.0", "android-arm64.apk")
        row["assets"].pop(0)
        with self.assertRaises(ValueError):
            feed.generate([row])
        row = self.row("v2.1.0", "android-arm64.apk")
        row["assets"][-1]["digest"] = "sha256:wrong"
        with self.assertRaises(ValueError):
            feed.generate([row])
        row = self.row("v2.1.0", "linux-x86_64.7z.001")
        row["assets"].append(dict(row["assets"][0], name="clannad-remake-v2.1.0-linux-x86_64.7z.002"))
        with self.assertRaises(ValueError):
            feed.generate([row])

    def test_mirror_retains_last_good_index(self):
        feed_data = feed.generate([self.row("v2.2.0", "linux-x86_64.7z.001")])
        data = json.dumps(feed_data).encode()
        with tempfile.TemporaryDirectory() as root:
            out = Path(root) / "share" / "updates.json"
            out.parent.mkdir()

            def refresh(data, url=mirror.ORIGIN):
                response = BytesIO(data)
                response.status = 200
                response.geturl = lambda: url
                with patch.object(mirror, "urlopen", return_value=response):
                    return mirror.refresh(out)

            self.assertTrue(refresh(data))
            self.assertFalse(refresh(data))
            for invalid in [b"<html>", b"x" * 65537, data.replace(b"github.com", b"elsewhere.com"),
                            data.replace(b'"schema": 1', b'"schema": 2')]:
                with self.assertRaises(ValueError):
                    refresh(invalid)
            with self.assertRaises(ValueError):
                refresh(data, "https://example.org/")
            with patch.object(mirror, "urlopen", side_effect=TimeoutError), self.assertRaises(TimeoutError):
                mirror.refresh(out)
            self.assertEqual(out.read_bytes(), data)


if __name__ == "__main__":
    unittest.main()
