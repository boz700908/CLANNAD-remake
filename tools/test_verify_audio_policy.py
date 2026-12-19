"""The native executable writes UTF-8 independently of the host locale."""
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
import subprocess

import verify_audio_policy as policy


class NativeOutputTests(unittest.TestCase):
    def test_chinese_missing_source_result_is_read_as_utf8(self):
        with tempfile.TemporaryDirectory() as directory:
            binary = Path(directory) / "game.exe"
            binary.write_bytes(b"test executable")
            calls = []

            def run(command, **kwargs):
                calls.append(kwargs)
                self.assertEqual(kwargs.get("encoding"), "utf-8")
                if "--audio-policy" in command:
                    value = json.dumps({"original_audio_embedded": False,
                                        "policy": policy.MARKER.decode(),
                                        "content_policy": policy.CONTENT_POLICY})
                    return subprocess.CompletedProcess(command, 0, value, "")
                return subprocess.CompletedProcess(command, 1, "", "请选择原版游戏安装目录")

            with patch.object(policy, "check_binary_marker"), patch.object(policy.subprocess, "run", side_effect=run):
                policy.check_binary(binary, missing_source=True)
            self.assertEqual(len(calls), 2)


if __name__ == "__main__":
    unittest.main()
