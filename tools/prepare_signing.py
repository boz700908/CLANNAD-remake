"""Materialize the pinned fork identity from Actions Secrets; never print key data."""
import argparse
import base64
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

from release_metadata import certificate, signing_identity, signing_policy


def prepare():
    policy = signing_policy()
    if policy is None:
        raise ValueError("Public repository signing policy is missing")
    encoded = os.environ.get("CLANNAD_RELEASE_P12_BASE64")
    password = os.environ.get("CLANNAD_RELEASE_PASSWORD")
    if not encoded or not password or any(ch in password for ch in "\r\n"):
        raise ValueError("Configure CLANNAD_RELEASE_P12_BASE64 and CLANNAD_RELEASE_PASSWORD")
    parent = Path(os.environ.get("RUNNER_TEMP") or tempfile.gettempdir())
    folder = Path(tempfile.mkdtemp(prefix="clannad-fork-signing-", dir=parent))
    folder.chmod(0o700)
    if os.name == "nt":
        sid = subprocess.check_output(["whoami", "/user", "/fo", "csv", "/nh"], text=True).strip().split(",")[-1].strip('"')
        subprocess.run(["icacls", str(folder), "/inheritance:r", "/grant:r", "*" + sid + ":(OI)(CI)F"],
                       check=True, capture_output=True)
    try:
        for name, value in [("publisher.p12", base64.b64decode(encoded, validate=True)),
                            ("password.txt", (password + "\n").encode())]:
            path = folder / name
            with path.open("wb") as stream:
                path.chmod(0o600)
                stream.write(value)
        config = folder / "signing.json"
        config.write_text(json.dumps({"keystore": "publisher.p12", "password_file": "password.txt",
                                      "alias": policy["alias"]}), encoding="utf-8")
        config.chmod(0o600)
        certificate(signing_identity(config))
        return config
    except BaseException:
        shutil.rmtree(folder)
        raise


def cleanup(config):
    path = Path(config).resolve(strict=True)
    parent = Path(os.environ.get("RUNNER_TEMP") or tempfile.gettempdir()).resolve()
    if path.name != "signing.json" or path.parent.parent != parent or not path.parent.name.startswith("clannad-fork-signing-"):
        raise ValueError("Signing cleanup target is outside its temporary owner")
    shutil.rmtree(path.parent)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cleanup", type=Path)
    args = parser.parse_args()
    if args.cleanup:
        cleanup(args.cleanup)
    else:
        config = prepare()
        if output := os.environ.get("GITHUB_OUTPUT"):
            with open(output, "a", encoding="utf-8") as stream:
                stream.write(f"config={config}\n")
        print("Pinned signing identity prepared")
