"""Build and run headless reader-contract tests, without launching an Activity."""
import argparse
import hashlib
import os
from pathlib import Path
import re
import subprocess
import zipfile

ROOT = Path(__file__).resolve().parents[1]
PACKAGE = "org.springhill.clannadremake.a11ytests"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--serial", required=True)
    parser.add_argument("--sdk", type=Path, default=Path(os.environ.get("ANDROID_HOME") or os.environ.get("ANDROID_SDK_ROOT") or Path.home()/"Android/Sdk"))
    args = parser.parse_args()
    work = ROOT / "target/android-a11y-contract-tests"
    work.mkdir(parents=True, exist_ok=True)
    tools = args.sdk / "build-tools/35.0.0"
    android = args.sdk / "platforms/android-35/android.jar"

    def run(command, **kwargs):
        first = Path(str(command[0]))
        if os.name == "nt":
            if Path(str(first) + ".exe").is_file():
                command = [str(first) + ".exe", *command[1:]]
            elif Path(str(first) + ".bat").is_file():
                command = ["cmd", "/c", str(first) + ".bat", *command[1:]]
        return subprocess.run([str(arg) for arg in command], check=True, **kwargs)

    def adb(*command):
        return run(["adb", "-s", args.serial, *command], capture_output=True, text=True, encoding="utf-8", errors="replace").stdout

    def foreground():
        state = adb("shell", "dumpsys", "activity", "activities")
        return "\n".join(line.strip() for line in state.splitlines() if re.search(r"(?:topResumedActivity|mResumedActivity)[=:]", line))

    before = foreground()
    readers = hashlib.sha256(adb("shell", "settings", "get", "secure", "enabled_accessibility_services").encode()).hexdigest()
    manifest = work / "AndroidManifest.xml"
    manifest.write_text(f'''<manifest xmlns:android="http://schemas.android.com/apk/res/android" package="{PACKAGE}">
<uses-sdk android:minSdkVersion="24" android:targetSdkVersion="35"/>
<queries><intent><action android:name="android.intent.action.TTS_SERVICE"/></intent>
<intent><action android:name="com.dianming.phoneapp.SpeakServiceForApp"/></intent></queries>
<application android:label="CLANNAD accessibility contract tests" android:allowBackup="false" android:debuggable="true"/>
<instrumentation android:name="org.springhill.clannadremake.AccessibilityContractTests" android:targetPackage="{PACKAGE}"/>
</manifest>''', encoding="utf-8")
    classes = work / "classes"
    classes.mkdir(exist_ok=True)
    run(["javac", "--release", "8", "-encoding", "UTF-8", "-Xlint:-options", "-classpath", android, "-d", classes,
         ROOT / "packaging/android/AccessibilityBridge.java", ROOT / "packaging/android/tests/AccessibilityContractTests.java"])
    run([tools / "d8", "--min-api", "24", "--lib", android, "--output", work, *sorted(classes.rglob("*.class"))])
    unsigned, aligned, signed = [work / name for name in ("unsigned.apk", "aligned.apk", "accessibility-contract-tests.apk")]
    run([tools / "aapt2", "link", "--manifest", manifest, "-I", android, "-o", unsigned])
    with zipfile.ZipFile(unsigned, "a") as apk:
        apk.write(work / "classes.dex", "classes.dex")
    run([tools / "zipalign", "-f", "4", unsigned, aligned])
    key = work / "debug.keystore"
    if not key.is_file():
        run(["keytool", "-genkeypair", "-keystore", key, "-alias", "androiddebugkey", "-storepass", "android",
             "-keypass", "android", "-keyalg", "RSA", "-validity", "3650", "-dname", "CN=CLANNAD Headless Tests"])
    run([tools / "apksigner", "sign", "--ks", key, "--ks-key-alias", "androiddebugkey", "--ks-pass", "pass:android",
         "--out", signed, aligned])
    print(adb("install", "-r", signed).strip(), flush=True)
    result = adb("shell", "am", "instrument", "-w", "-r", PACKAGE + "/org.springhill.clannadremake.AccessibilityContractTests")
    print(result, flush=True)
    (work / "result.txt").write_text(result, encoding="utf-8")
    after = foreground()
    same_readers = readers == hashlib.sha256(adb("shell", "settings", "get", "secure", "enabled_accessibility_services").encode()).hexdigest()
    print(f"Foreground unchanged: {before == after}; enabled readers unchanged: {same_readers}", flush=True)
    if "PASS vendor contracts" not in result or not before == after or not same_readers:
        raise SystemExit("Headless accessibility validation failed")


if __name__ == "__main__":
    main()
