"""Exercise the production WinForms text dialog with an automatic user reply.

Run on Windows with ``python tools/check_native_input_windows.py``. The dialog
closes on its Shown event; no keyboard input or installed screen reader is used.
These checks cover the OS dialog protocol, not audible screen-reader output.
"""
import json
import pathlib
import subprocess
import sys
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[1]


class NativeTextDialogTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        if sys.platform != "win32":
            raise RuntimeError("Run the native Windows dialog checks on Windows")
        cls.source = (ROOT / "src/ui/native_input/windows.ps1").read_text(encoding="utf-8")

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
