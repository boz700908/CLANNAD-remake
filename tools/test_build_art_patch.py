"""Exercise the incremental release builder in an isolated, tiny Git repo."""
import base64
from hashlib import sha256
import json
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch
from zipfile import ZipFile

import build_art_patch as builder


class ArtPatchTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        override = patch.object(builder, "ROOT", self.root)
        override.start()
        self.addCleanup(override.stop)
        self.a, self.b = "assets/art/test/BGA.png", "assets/art/test/BGB.png"
        (self.root / "assets/art/test").mkdir(parents=True)
        (self.root / builder.LAYOUT).write_text("")
        (self.root / "build.rs").write_text('"assets/art/test",\n')
        (self.root / "Cargo.toml").write_text('[package]\nversion="2.2.1"\n')
        self.original = base64.b64decode(
            "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=")
        self.changed = base64.b64decode(
            "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNgYAAAAAMAASsJTYQAAAAASUVORK5CYII=")
        for path in (self.a, self.b):
            (self.root / path).write_bytes(self.original)
        self.git("init", "-q")
        self.snapshot("game")
        (self.root / self.a).write_bytes(self.changed)
        self.snapshot("first")

    def git(self, *args):
        subprocess.run(["git", "-c", "user.name=Test", "-c", "user.email=test@example.org",
                        "-c", "commit.gpgSign=false", "-c", "tag.gpgSign=false", *args],
                       cwd=self.root, check=True)

    def snapshot(self, tag):
        self.git("add", ".")
        self.git("commit", "-qm", tag)
        self.git("tag", tag)

    def verify(self, number, expected, **kwargs):
        dest = self.root / f"out-{number}"
        builder.build("game", number, dest, **kwargs)
        data = (dest / "patch.json").read_bytes()
        for line in (dest / "SHA256SUMS.txt").read_text().splitlines():
            digest, name = line.split("  ")
            self.assertEqual(digest, sha256((dest / name).read_bytes()).hexdigest())
        with ZipFile(next(dest.glob("*.zip"))) as archive:
            self.assertEqual(archive.read("patch.json"), data)
            self.assertEqual(set(archive.namelist()), {"patch.json", *expected})
            meta = json.loads(data)
            self.assertEqual((meta["schema"], meta["revision"]), (2, number))
            self.assertEqual([item["path"] for item in meta["images"]], expected)
            for item in meta["images"]:
                self.assertEqual(item["base_sha256"], sha256(self.original).hexdigest())
                self.assertEqual(archive.read(item["path"]), (self.root / item["path"]).read_bytes())

    def test_new_work_only_and_explicit_selection(self):
        self.verify(1, [self.a])
        (self.root / self.b).write_bytes(self.changed)
        self.verify(2, [self.b], since="first")
        self.verify(3, [self.a], selected=[self.a])

    def test_revert_is_a_change_and_later_revisions_require_a_scope(self):
        (self.root / self.a).write_bytes(self.original)
        self.verify(2, [self.a], since="first")
        with self.assertRaisesRegex(ValueError, "since"):
            builder.build("game", 3, self.root / "bad")
        with self.assertRaisesRegex(ValueError, "路径"):
            builder.build("game", 3, self.root / "bad", selected=["../BGA.png"])


if __name__ == "__main__":
    unittest.main()
