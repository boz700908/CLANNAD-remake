"""SDK layout checks without building, downloading or signing a package."""
import importlib.util
import os
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

ANDROID = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ANDROID))
spec = importlib.util.spec_from_file_location("android_build_environment", ANDROID / "build.py")
build = importlib.util.module_from_spec(spec)
spec.loader.exec_module(build)


class NdkSelectionTests(unittest.TestCase):
    def test_official_versions_ignore_unrelated_entries_and_sort_numerically(self):
        with tempfile.TemporaryDirectory() as temp, patch.dict(os.environ, {"ANDROID_NDK_HOME": ""}):
            sdk = Path(temp)
            for version in ("9.0.1", "27.2.12479018", "android-ndk-r27d", "27..3"):
                (sdk / "ndk" / version).mkdir(parents=True)
            (sdk / "ndk" / "99.0.0").write_text("not an installation", encoding="utf-8")
            self.assertEqual(build.ndk_directory(sdk), sdk / "ndk/27.2.12479018")

    def test_explicit_manual_installation_has_priority(self):
        with patch.dict(os.environ, {"ANDROID_NDK_HOME": "manual/带空格 ndk"}):
            self.assertEqual(build.ndk_directory(Path("not-the-sdk")), Path("manual/带空格 ndk"))

    def test_missing_ndk_gives_an_actionable_error(self):
        with tempfile.TemporaryDirectory() as temp, patch.dict(os.environ, {"ANDROID_NDK_HOME": ""}):
            with self.assertRaisesRegex(SystemExit, "SDK Manager.*ANDROID_NDK_HOME"):
                build.ndk_directory(Path(temp))



class WindowsSdkCommandTests(unittest.TestCase):
    def test_sdk_batch_tools_keep_metacharacters_as_one_java_argument(self):
        with tempfile.TemporaryDirectory(prefix="clannad sdk & ") as temp:
            folder = Path(temp)
            (folder / "lib").mkdir()
            for name in ("d8", "apksigner"):
                (folder / (name + ".bat")).write_text("unused", encoding="ascii")
                (folder / "lib" / (name + ".jar")).write_bytes(b"fixture")
                with patch.object(build.sys, "platform", "win32"):
                    command = build.host_exec([folder / name, "-JXmx256M", "one&echo.UNEXPECTED_NATIVE_ACTION"])
                self.assertEqual(command[0], "java")
                self.assertEqual(command[-1], "one&echo.UNEXPECTED_NATIVE_ACTION")
                self.assertIn("-Xmx256M", command)
                self.assertNotIn("-Xmx1024M", command)
                self.assertIn(str(folder / "lib" / (name + ".jar")), command)
                self.assertNotIn("cmd", command)

    def test_missing_sdk_jar_does_not_fall_back_to_a_shell(self):
        with tempfile.TemporaryDirectory() as temp, patch.object(build.sys, "platform", "win32"):
            tool = Path(temp) / "d8.bat"
            tool.write_text("unused", encoding="ascii")
            with self.assertRaisesRegex(SystemExit, "Missing SDK Java tool"):
                build.host_exec([tool, "--version"])

    def test_unrecognized_batch_tool_is_not_executed(self):
        with tempfile.TemporaryDirectory() as temp, patch.object(build.sys, "platform", "win32"):
            tool = Path(temp) / "fixture.cmd"
            tool.write_text("unused", encoding="ascii")
            with self.assertRaisesRegex(SystemExit, "Unsupported Windows batch tool"):
                build.host_exec([tool, "one&echo.UNEXPECTED_NATIVE_ACTION"])

    def test_non_windows_tools_keep_their_original_argument_vector(self):
        with patch.object(build.sys, "platform", "linux"):
            self.assertEqual(build.host_exec(["/sdk/d8", "one&two"]), ["/sdk/d8", "one&two"])


if __name__ == "__main__":
    unittest.main()
