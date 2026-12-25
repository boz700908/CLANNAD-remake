"""Sign a macOS app with the pinned self-signed fork identity in a temporary keychain."""
import os
from pathlib import Path
import secrets
import subprocess
import tempfile

from release_metadata import certificate


def sign_application(app, identity):
    public = certificate(identity)
    fingerprint = subprocess.check_output(["openssl", "x509", "-fingerprint", "-sha1", "-noout"],
                                          input=public).decode().strip().split("=", 1)[1].replace(":", "")
    password = identity.password_file.read_text(encoding="utf-8").rstrip("\r\n")
    temporary_password = secrets.token_urlsafe(40)

    def run(*args):
        result = subprocess.run([str(arg) for arg in args], capture_output=True)
        if result.returncode:
            raise RuntimeError(f"{args[0]} failed while signing the macOS application")

    with tempfile.TemporaryDirectory(prefix="clannad-codesign-") as temporary:
        keychain = Path(temporary) / "publisher.keychain-db"
        run("security", "create-keychain", "-p", temporary_password, keychain)
        try:
            run("security", "unlock-keychain", "-p", temporary_password, keychain)
            run("security", "import", identity.keystore, "-k", keychain, "-P", password,
                "-T", "/usr/bin/codesign")
            run("security", "set-key-partition-list", "-S", "apple-tool:,apple:,codesign:",
                "-s", "-k", temporary_password, keychain)
            run("codesign", "--force", "--deep", "--timestamp=none", "--keychain", keychain,
                "--sign", fingerprint, Path(app))
            run("codesign", "--verify", "--deep", "--strict", Path(app))
        finally:
            run("security", "delete-keychain", keychain)
