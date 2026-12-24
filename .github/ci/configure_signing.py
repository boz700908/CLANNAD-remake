"""Store the existing publisher identity in encrypted GitHub Actions secrets."""
import argparse
import base64
from hashlib import sha256
from pathlib import Path
import subprocess
import sys

from release import CERTIFICATE_SHA256, SIGNING_POLICY

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "tools"))
from release_metadata import signing_identity


def arguments(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repository", default=SIGNING_POLICY["repository"])
    parser.add_argument("--config", type=Path)
    return parser.parse_args(argv)


def main(argv=None):
    args = arguments(argv)
    identity = signing_identity(args.config)
    key, password_file = identity.keystore, identity.password_file
    if identity.alias != SIGNING_POLICY["alias"]:
        raise SystemExit("Signing alias differs from the pinned repository identity")
    certificate = subprocess.check_output([
        "openssl", "pkcs12", "-in", str(key), "-passin", "file:" + str(password_file),
        "-clcerts", "-nokeys"], stderr=subprocess.DEVNULL)
    der = subprocess.check_output(["openssl", "x509", "-outform", "DER"], input=certificate)
    if sha256(der).hexdigest() != CERTIFICATE_SHA256:
        raise SystemExit("Certificate differs from the published release identity")
    password = password_file.read_text().rstrip("\r\n")
    values = {"CLANNAD_RELEASE_P12_BASE64": base64.b64encode(key.read_bytes()).decode(),
              "CLANNAD_RELEASE_PASSWORD": password}
    for name, value in values.items():
        # gh encrypts with the repository's public key. Never put secret values in argv/logs.
        subprocess.run(["gh", "secret", "set", name, "--repo", args.repository],
                       input=value, text=True, check=True)
        print("Configured encrypted Actions secret:", name)


if __name__ == "__main__":
    main()
