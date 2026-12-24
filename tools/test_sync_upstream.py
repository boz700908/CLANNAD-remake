"""Real Git integration checks; all repositories and commits are synthetic."""
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest

import sync_upstream


def git(root, *args):
    return subprocess.check_output(
        ["git", *args], cwd=root, text=True, encoding="utf-8", stderr=subprocess.PIPE,
    ).strip()


class SyncUpstreamTests(unittest.TestCase):
    def test_clean_merges_conflicts_new_branches_and_dirty_workspace(self):
        with tempfile.TemporaryDirectory(prefix="clannad-upstream-sync-") as temporary:
            root = Path(temporary)
            upstream, fork, seed, checkout = [root / name for name in ("upstream.git", "fork.git", "seed", "checkout")]
            for bare in (upstream, fork):
                git(root, "init", "--bare", "--initial-branch=main", str(bare))
            git(root, "init", "--initial-branch=main", str(seed))
            git(seed, "config", "user.name", "Sync Test")
            git(seed, "config", "user.email", "sync@example.invalid")
            (seed / "shared.txt").write_text("base\n", encoding="utf-8")
            git(seed, "add", "shared.txt")
            git(seed, "commit", "-m", "Base")
            base = git(seed, "rev-parse", "HEAD")

            def commit(branch, remote, name, value):
                git(seed, "switch", "-C", branch, base)
                (seed / name).write_text(value, encoding="utf-8")
                git(seed, "add", name)
                git(seed, "commit", "-m", branch + " change")
                tip = git(seed, "rev-parse", "HEAD")
                git(seed, "push", str(remote), f"HEAD:refs/heads/{branch}")
                return tip

            git(seed, "push", str(fork), "main")
            commit("main", upstream, "official.txt", "new upstream\n")
            local_clean = commit("clean", fork, "accessibility.txt", "keep accessibility\n")
            source_clean = commit("clean", upstream, "artwork.txt", "new official data\n")
            local_conflict = commit("conflict", fork, "shared.txt", "fork\n")
            commit("conflict", upstream, "shared.txt", "official\n")
            new_tip = commit("new/platform", upstream, "new.txt", "new platform\n")
            git(seed, "push", str(upstream), f"{base}:refs/heads/current")
            current_tip = commit("current", fork, "local.txt", "already includes upstream\n")
            git(root, "clone", str(fork), str(checkout))
            git(checkout, "config", "user.name", "Sync Test")
            git(checkout, "config", "user.email", "sync@example.invalid")
            (checkout / "shared.txt").write_text("uncommitted player development\n", encoding="utf-8")
            head = git(checkout, "rev-parse", "HEAD")
            index = (checkout / ".git/index").read_bytes()
            before = git(root, "--git-dir", str(fork), "show-ref", "--heads")
            preview = {row["branch"]: row for row in sync_upstream.sync(checkout, str(upstream))}
            self.assertEqual(before, git(root, "--git-dir", str(fork), "show-ref", "--heads"))
            self.assertEqual(preview["main"]["status"], "fast-forward")
            self.assertEqual(preview["clean"]["status"], "merged")
            self.assertEqual(preview["new/platform"]["status"], "created")
            self.assertEqual(preview["conflict"]["status"], "conflict")
            self.assertEqual(preview["current"]["status"], "current")
            merged = preview["clean"]["after"]
            self.assertEqual(git(checkout, "show", merged + ":accessibility.txt"), "keep accessibility")
            self.assertEqual(git(checkout, "show", merged + ":artwork.txt"), "new official data")
            self.assertEqual(git(checkout, "show", "-s", "--format=%P", merged).split(), [local_clean, source_clean])

            published = {row["branch"]: row for row in sync_upstream.sync(checkout, str(upstream), publish=True)}
            self.assertTrue(published["clean"]["published"])
            self.assertEqual(git(root, "--git-dir", str(fork), "rev-parse", "conflict"), local_conflict)
            self.assertEqual(git(root, "--git-dir", str(fork), "rev-parse", "new/platform"), new_tip)
            self.assertEqual(git(root, "--git-dir", str(fork), "rev-parse", "current"), current_tip)
            self.assertEqual(git(checkout, "rev-parse", "HEAD"), head)
            self.assertEqual((checkout / ".git/index").read_bytes(), index)
            self.assertEqual((checkout / "shared.txt").read_text(encoding="utf-8"), "uncommitted player development\n")
            again = sync_upstream.sync(checkout, str(upstream), publish=True)
            self.assertTrue(all(row["status"] == "current" for row in again if row["branch"] != "conflict"))
            tool = checkout / "tools/sync_upstream.py"
            tool.parent.mkdir()
            shutil.copyfile(Path(sync_upstream.__file__), tool)
            report = checkout / "new-report-folder/sync.json"
            cli = subprocess.run(
                [sys.executable, str(tool), "--upstream", str(upstream), "--report", str(report)],
                cwd=checkout, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
            )
            self.assertEqual(cli.returncode, 1, cli.stderr.decode("utf-8", errors="replace"))
            self.assertTrue(any(row["status"] == "conflict" for row in json.loads(report.read_text(encoding="utf-8"))))


if __name__ == "__main__":
    unittest.main()
