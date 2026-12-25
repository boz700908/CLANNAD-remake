"""Host-independent orchestration checks. No Cargo, Xcode, signing or game material."""
import importlib.util
from pathlib import Path
import plistlib
import sys
import tempfile
import types
import unittest
from unittest.mock import patch
import zipfile

spec = importlib.util.spec_from_file_location("ios_build", Path(__file__).with_name("build.py"))
build = importlib.util.module_from_spec(spec)
spec.loader.exec_module(build)


class NativeBuildTests(unittest.TestCase):
    def test_no_pack_compiles_the_actual_host_and_preserves_ipa_identity_for_both_editions(self):
        identifiers = []
        for accessibility in (False, True):
            with self.subTest(accessibility=accessibility), tempfile.TemporaryDirectory() as temp:
                root = Path(temp)
                audio = root / "target/ios-audio/iphoneos"
                for name in ("ffmpeg-8.1.4.tar.xz", "ffmpeg-8.1.4/COPYING.LGPLv2.1"):
                    path = audio / name
                    path.parent.mkdir(parents=True, exist_ok=True)
                    path.write_text("synthetic build dependency fixture", encoding="utf-8")
                for name in ("packaging/accessibility/README.zh-CN.txt", "assets/accessibility/NOTICE.txt", "assets/accessibility/LICENSE.txt"):
                    path = root / name
                    path.parent.mkdir(parents=True, exist_ok=True)
                    path.write_text("synthetic notice", encoding="utf-8")
                policy = types.ModuleType("verify_audio_policy")
                policy.check_source = lambda root: None
                commands = []
                def run(*args, **kwargs):
                    commands.append(tuple(map(str, args)))
                    if args[0] == "xcrun":
                        Path(args[args.index("-o") + 1]).write_bytes(b"synthetic executable fixture")
                argv = ["build.py", "--no-pack"] + (["--accessibility"] if accessibility else [])
                with patch.object(build, "ROOT", root), patch.object(build, "profile_version", return_value="2.2.2"), \
                        patch.object(build, "sdk_path", return_value="/synthetic/iphoneos.sdk"), \
                        patch.object(build, "run", side_effect=run), \
                        patch.object(build, "rust_library", return_value=(root / "libgame.a", None, "-framework UIKit -lSystem")) as rust, \
                        patch.object(build, "build_pack") as pack, \
                        patch.dict(sys.modules, {"verify_audio_policy": policy}), \
                        patch.object(sys, "argv", argv), patch.object(sys, "path", list(sys.path)):
                    build.main()
                    rust.assert_called_once_with(build.DEVICE, "ios", accessibility)
                    pack.assert_not_called()
                clang = next(command for command in commands if command[0] == "xcrun")
                for bridge in ("main.m", "setup.m", "native_input.m", "opening.c", "movie.c"):
                    self.assertIn(str(build.PACKAGING / bridge), clang)
                for framework in ("UIKit", "GameController", "CoreHaptics", "UniformTypeIdentifiers"):
                    self.assertIn(framework, clang)
                self.assertEqual("-DCLANNAD_ACCESSIBILITY=1" in clang, accessibility)
                self.assertFalse(any("codesign" in command for command in commands))
                self.assertFalse((root / "dist/standard.pak").exists())
                suffix = "-accessibility" if accessibility else ""
                ipa = root / f"dist/clannad-remake-v2.2.2-ios-arm64{suffix}-unsigned.ipa"
                with zipfile.ZipFile(ipa) as archive:
                    self.assertIsNone(archive.testzip())
                    self.assertIn("Payload/CLANNAD.app/CLANNAD", archive.namelist())
                    self.assertTrue(all(name.startswith("Payload/CLANNAD.app/") for name in archive.namelist()))
                    info = plistlib.loads(archive.read("Payload/CLANNAD.app/Info.plist"))
                    self.assertEqual(info["CFBundleShortVersionString"], "2.2.2")
                    identifiers.append(info["CFBundleIdentifier"])
        self.assertEqual(identifiers[0], identifiers[1])


    def test_builtin_cargo_profiles_resolve_the_actual_debug_output_directory(self):
        for profile, directory in (("dev", "debug"), ("test", "debug"), ("ios", "ios"), ("release", "release")):
            with self.subTest(profile=profile), tempfile.TemporaryDirectory() as temp:
                root = Path(temp)
                target = root / "target" / build.DEVICE / directory
                target.mkdir(parents=True)
                library = target / "libclannad_remake.a"
                library.write_bytes(b"synthetic static library fixture")
                plan = target / "build/fixture/out/ios-pack-plan.json"
                plan.parent.mkdir(parents=True)
                plan.write_text("{}", encoding="utf-8")
                result = types.SimpleNamespace(returncode=0, stdout="note: native-static-libs: -framework UIKit -lSystem", stderr="")
                with patch.object(build, "ROOT", root), patch.object(build.subprocess, "run", return_value=result) as cargo:
                    actual_library, actual_plan, native = build.rust_library(build.DEVICE, profile, accessibility=True)
                self.assertEqual(actual_library, library)
                self.assertEqual(actual_plan, plan)
                self.assertEqual(native, "-framework UIKit -lSystem")
                command = cargo.call_args.args[0]
                self.assertEqual(command[command.index("--profile") + 1], profile)
                self.assertIn("accessibility", command)


if __name__ == "__main__":
    unittest.main()
