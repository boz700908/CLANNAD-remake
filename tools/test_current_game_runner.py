"""Verify full runs cannot accidentally omit the workspace or real-save inputs."""
import contextlib
import io
import os
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

import test_current_game as runner


class CurrentGameRunnerTests(unittest.TestCase):
    def test_full_run_includes_registered_workspace_targets_and_explicit_inputs(self):
        # These are argument-validation placeholders; no decoder/game is run.
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            decoder = root / "decoder.exe"
            decoder.touch()
            saves = root / "current-saves"
            profile = root / "current-profile"
            saves.mkdir()
            profile.mkdir()
            argv = ["test_current_game.py", "--original", str(root),
                    "--nwa-reference-decoder", str(decoder),
                    "--legacy-saves", str(saves), "--transfer-profile", str(profile)]
            with patch.object(sys, "argv", argv), patch.dict(os.environ, {}, clear=True), \
                    patch.object(runner.subprocess, "run") as execute:
                runner.main()
            command = execute.call_args.args[0]
            for option in ("--workspace", "--lib", "--bins", "--tests", "--include-ignored"):
                self.assertIn(option, command)
            env = execute.call_args.kwargs["env"]
            self.assertEqual(env["CLANNAD_LEGACY_SAVES"], str(saves.resolve()))
            self.assertEqual(env["CLANNAD_TRANSFER_PROFILE"], str(profile.resolve()))
            self.assertEqual(env["CLANNAD_LEGACY_INSTALL"], str(root.resolve()))
            self.assertEqual(env["CLANNAD_TRANSFER_INSTALL"], str(root.resolve()))

    def test_full_run_with_missing_saves_fails_before_cargo(self):
        with tempfile.TemporaryDirectory() as temporary:
            argv = ["test_current_game.py", "--original", temporary]
            error = io.StringIO()
            with patch.object(sys, "argv", argv), \
                    patch.dict(os.environ, {"CLANNAD_NWA_REFERENCE_DECODER": "decoder"}, clear=True), \
                    patch.object(runner.subprocess, "run") as execute, \
                    contextlib.redirect_stderr(error), self.assertRaises(SystemExit) as raised:
                runner.main()
            self.assertEqual(raised.exception.code, 2)
            self.assertIn("CLANNAD_LEGACY_SAVES", error.getvalue())
            execute.assert_not_called()

    def test_filtered_run_keeps_its_filter_and_does_not_claim_full_coverage(self):
        with tempfile.TemporaryDirectory() as temporary:
            argv = ["test_current_game.py", "--original", temporary, "--filter", "native_input"]
            with patch.object(sys, "argv", argv), patch.dict(os.environ, {}, clear=True), \
                    patch.object(runner.subprocess, "run") as execute:
                runner.main()
            self.assertIn("native_input", execute.call_args.args[0])
            self.assertNotIn("CLANNAD_LEGACY_SAVES", execute.call_args.kwargs["env"])


if __name__ == "__main__":
    unittest.main()
