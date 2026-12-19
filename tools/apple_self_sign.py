"""Sign a macOS app with the pinned self-signed fork identity in a temporary keychain."""
import os
from pathlib import Path
import secrets
import shlex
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
        print(f"Apple signing: {args[0]} {args[1]}", flush=True)
        try:
            result = subprocess.run([str(arg) for arg in args], capture_output=True, timeout=90)
        except subprocess.TimeoutExpired:
            raise RuntimeError(f"{args[0]} {args[1]} timed out while signing the macOS application") from None
        if result.returncode:
            detail = result.stderr.decode("utf-8", errors="replace").strip()
            for secret in (password, temporary_password):
                detail = detail.replace(secret, "[redacted]")
            raise RuntimeError(f"{args[0]} failed while signing the macOS application: {detail}")
        return result.stdout.decode("utf-8", errors="replace")

    with tempfile.TemporaryDirectory(prefix="clannad-codesign-") as temporary:
        keychain = Path(temporary) / "publisher.keychain-db"
        search_list = shlex.split(run("security", "list-keychains", "-d", "user"))
        public_path = Path(temporary) / "publisher.pem"
        public_path.write_bytes(public)
        trusted = False
        isolated_runner = os.environ.get("GITHUB_ACTIONS") == "true"
        trust_command = ("sudo", "-n", "security") if isolated_runner else ("security",)
        trust_domain = ("-d",) if len(trust_command) > 1 else ()
        run("security", "create-keychain", "-p", temporary_password, keychain)
        try:
            run("security", "list-keychains", "-d", "user", "-s", keychain, *search_list)
            run("security", "unlock-keychain", "-p", temporary_password, keychain)
            # Security.framework does not accept all modern PKCS#12 encodings.
            # Import the same key and certificate through its PEM interface;
            # retain the encrypted publisher store and pinned public identity.
            private = Path(temporary) / "private.pem"
            native_private = Path(temporary) / "native-private.pem"
            private.touch(mode=0o600)
            native_private.touch(mode=0o600)
            public_path.write_bytes(public)
            env = dict(os.environ, CLANNAD_PKCS12_PASSWORD=password)
            result = subprocess.run(["openssl", "pkcs12", "-in", str(identity.keystore),
                "-passin", "env:CLANNAD_PKCS12_PASSWORD", "-nocerts", "-noenc",
                "-out", str(private)], env=env, capture_output=True)
            if result.returncode:
                raise RuntimeError("Could not prepare the private key for the temporary macOS keychain")
            try:
                # The native 'openssl' importer expects the RSA PEM envelope,
                # rather than a PKCS#8 envelope or PKCS#12 bag attributes.
                run("openssl", "pkey", "-in", private, "-traditional", "-out", native_private)
                run("security", "import", public_path, "-k", keychain, "-t", "cert")
                run("security", "import", native_private, "-k", keychain, "-t", "priv",
                    "-f", "openssl", "-T", "/usr/bin/codesign")
            finally:
                private.unlink(missing_ok=True)
                native_private.unlink(missing_ok=True)
            run("security", "set-key-partition-list", "-S", "apple-tool:,apple:,codesign:",
                "-s", "-k", temporary_password, keychain)
            run(*trust_command, "add-trusted-cert", *trust_domain, "-r", "trustRoot", "-p", "codeSign", "-k", keychain, public_path)
            trusted = True
            identities = run("security", "find-identity", "-v", "-p", "codesigning", keychain)
            if fingerprint.lower() not in identities.lower():
                raise RuntimeError("Pinned publisher is unavailable for native code signing: " + identities.strip())
            run("codesign", "--force", "--deep", "--timestamp=none", "--keychain", keychain,
                "--sign", fingerprint, Path(app))
            run("codesign", "--verify", "--deep", "--strict", Path(app))
        finally:
            try:
                # Hosted runner admin trust is scoped to its disposable VM;
                # removing it interactively can block headless SecurityAgent.
                # Always remove the private identity and restore search paths.
                if trusted and not isolated_runner:
                    run(*trust_command, "remove-trusted-cert", *trust_domain, public_path)
            finally:
                try:
                    run("security", "list-keychains", "-d", "user", "-s", *search_list)
                finally:
                    run("security", "delete-keychain", keychain)
