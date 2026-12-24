"""Exercise the production WinForms text dialog with an automatic user reply.

Run on Windows with ``python tools/check_native_input_windows.py``. The dialog
closes on its Shown event; no keyboard input or installed screen reader is used.
These checks cover the OS dialog protocol, not audible screen-reader output.
"""
import json
import pathlib
import subprocess
import sys
import tempfile
import time
import tomllib
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[1]


class NativeTextDialogTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        if sys.platform != "win32":
            raise RuntimeError("Run the native Windows dialog checks on Windows")
        cls.source = (ROOT / "src/ui/native_input/windows.ps1").read_text(encoding="utf-8")

    def test_dialog_helper_exits_when_its_game_owner_exits(self):
        """Use the production helper owner and a real, hidden WinForms dialog."""
        import ctypes
        from ctypes import wintypes

        with tempfile.TemporaryDirectory(prefix="clannad-native-owner-") as temporary:
            folder = pathlib.Path(temporary)
            (folder / "src").mkdir()
            lock = tomllib.loads((ROOT / "Cargo.lock").read_text(encoding="utf-8"))
            version = next(p["version"] for p in lock["package"]
                           if p["name"] == "windows-sys" and p["version"].startswith("0.61."))
            (folder / "Cargo.toml").write_text(
                '[package]\nname="native-dialog-owner-check"\nversion="0.0.0"\nedition="2024"\n'
                '[workspace]\n[dependencies]\nwindows-sys={version="=' + version + '",features=['
                '"Win32_System_JobObjects","Win32_System_Threading","Win32_Security"]}\n', encoding="utf-8")
            module = (ROOT / "src/ui/native_input/desktop_process.rs").as_posix()
            (folder / "src/main.rs").write_text(
                '#[path="' + module + '"] mod desktop_process;\n'
                'fn main() { let a:Vec<_>=std::env::args().collect(); '
                'let script=std::fs::read_to_string(&a[1]).unwrap(); '
                'let input=std::fs::read(&a[2]).unwrap(); '
                'let mut command=std::process::Command::new("powershell.exe"); '
                'command.args(["-NoLogo","-NoProfile","-NonInteractive","-STA","-Command",&script]); '
                'let _=desktop_process::Owner::default().output(&mut command,Some(&input)); }', encoding="utf-8")
            build = subprocess.run(["cargo", "build", "--manifest-path", str(folder / "Cargo.toml"),
                                    "--target-dir", str(folder / "target")],
                                   cwd=ROOT, capture_output=True, timeout=180)
            self.assertEqual(build.returncode, 0, build.stderr.decode("utf-8", errors="replace"))
            ready = folder / "shown"
            marker = "$accepted = $form.ShowDialog()"
            self.assertEqual(self.source.count(marker), 1)
            source = self.source.replace(marker, """
$form.ShowInTaskbar = $false
$form.Opacity = 0
$form.Add_Shown({ [IO.File]::WriteAllText($request.ready_path, [string]$PID) })
""" + marker)
            script = folder / "dialog.ps1"
            script.write_text(source, encoding="utf-8")
            request = folder / "request.json"
            request.write_text(json.dumps(dict(title="Input lifetime check", prompt="Test", value="",
                                               confirm="OK", max_chars=80, numeric=False,
                                               ready_path=str(ready))), encoding="utf-8")
            host = subprocess.Popen([str(folder / "target/debug/native-dialog-owner-check.exe"),
                                     str(script), str(request)], stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                                    creationflags=subprocess.CREATE_NO_WINDOW)
            kernel = ctypes.WinDLL("kernel32", use_last_error=True)
            kernel.OpenProcess.argtypes = [wintypes.DWORD, wintypes.BOOL, wintypes.DWORD]
            kernel.OpenProcess.restype = wintypes.HANDLE
            kernel.WaitForSingleObject.argtypes = [wintypes.HANDLE, wintypes.DWORD]
            kernel.WaitForSingleObject.restype = wintypes.DWORD
            kernel.TerminateProcess.argtypes = [wintypes.HANDLE, wintypes.UINT]
            kernel.CloseHandle.argtypes = [wintypes.HANDLE]
            child = None
            try:
                deadline = time.monotonic() + 20
                while not ready.exists() and host.poll() is None and time.monotonic() < deadline:
                    time.sleep(0.05)
                self.assertTrue(ready.exists(), "the real dialog never reached its Shown event")
                child = kernel.OpenProcess(0x00100000 | 0x0001, False, int(ready.read_text(encoding="utf-8")))
                self.assertTrue(child, ctypes.get_last_error())
                host.kill()  # Kill only this test's owner, bypassing all Rust destructors.
                host.communicate(timeout=10)
                self.assertEqual(kernel.WaitForSingleObject(child, 5000), 0,
                                 "native text dialog survived its game owner")
            finally:
                if child:
                    if kernel.WaitForSingleObject(child, 0) == 258:
                        kernel.TerminateProcess(child, 0)
                        kernel.WaitForSingleObject(child, 5000)
                    kernel.CloseHandle(child)
                if host.poll() is None:
                    host.kill()
                host.communicate(timeout=10)

    def reply(self, value, accepted, *, numeric=False):
        request = {
            "title": "\u539f\u751f\u8f93\u5165\u6d4b\u8bd5",
            "prompt": "\u8f93\u5165\u5185\u5bb9",
            "value": value,
            "confirm": "\u786e\u5b9a",
            "max_chars": 80,
            "numeric": numeric,
        }
        marker = "$accepted = $form.ShowDialog()"
        self.assertEqual(self.source.count(marker), 1, "Update the native dialog test hook")
        result = "OK" if accepted else "Cancel"
        # Assert the live controls before showing the real dialog. Close only
        # this dialog, through its normal DialogResult, after it is shown.
        hook = """
if ($form.Text -cne $request.title -or $label.Text -cne $request.prompt -or
    $field.AccessibleName -cne $request.prompt -or $field.Text -cne $request.value) {
    throw 'Native input lost its title, prompt, accessible label or initial value'
}
if ($form.AcceptButton -ne $ok -or $form.CancelButton -ne $cancel -or
    $field.TabIndex -ge $ok.TabIndex -or $ok.TabIndex -ge $cancel.TabIndex) {
    throw 'Native input confirmation, cancellation or tab order is broken'
}
$form.ShowInTaskbar = $false
$form.Opacity = 0
$form.Add_Shown({ $form.DialogResult = [System.Windows.Forms.DialogResult]::RESULT; $form.Close() })
""".replace("::RESULT", "::" + result)
        source = self.source.replace(marker, hook + marker)
        process = subprocess.run(
            ["powershell.exe", "-NoLogo", "-NoProfile", "-NonInteractive", "-STA", "-Command", source],
            input=json.dumps(request, ensure_ascii=False).encode("utf-8"),
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            creationflags=subprocess.CREATE_NO_WINDOW,
            timeout=30,
            cwd=ROOT,
        )
        self.assertEqual(process.returncode, 0, process.stderr.decode("utf-8", errors="replace"))
        answer = json.loads(process.stdout.decode("utf-8-sig"))
        self.assertIs(answer["accepted"], accepted)
        self.assertEqual(answer["value"], value)

    def test_confirm_preserves_languages_spaces_and_json_characters(self):
        self.reply('  \u53e4\u6cb3 \u6e1a \u65e5\u672c\u8a9e " & \\  ', True)

    def test_cancel_returns_an_unaccepted_result(self):
        self.reply("\u4e0d\u5e94\u63d0\u4ea4", False)

    def test_empty_search_remains_empty(self):
        self.reply("", True)

    def test_numeric_input_and_reopening_have_independent_results(self):
        self.reply("32", True, numeric=True)
        self.reply("\u91cd\u65b0\u641c\u7d22", False)


if __name__ == "__main__":
    unittest.main()
