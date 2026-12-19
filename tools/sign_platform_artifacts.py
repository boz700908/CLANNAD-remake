"""Attach pinned publisher signatures to explicitly named native platform artifacts."""
import argparse
from pathlib import Path

from release_metadata import sign_archive, signing_identity


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--signing-config", type=Path, required=True)
    parser.add_argument("artifacts", type=Path, nargs="+")
    args = parser.parse_args()
    identity = signing_identity(args.signing_config)
    for artifact in args.artifacts:
        if artifact.suffix.lower() in {".p12", ".pfx", ".key", ".pem"} or not artifact.is_file():
            parser.error("Only existing public package artifacts may be signed")
        sign_archive(artifact, identity)
