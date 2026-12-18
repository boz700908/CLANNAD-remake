"""Run host game checks against one current player installation."""
import argparse
import os
from pathlib import Path
import subprocess

ROOT = Path(__file__).resolve().parents[1]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--original", type=Path, required=True)
    parser.add_argument("--filter", help="Rust test name filter, such as ui::")
    parser.add_argument("--nwa-reference-decoder", type=Path)
    parser.add_argument("--tv-ending-cache", type=Path)
    args = parser.parse_args()
    original = args.original.resolve(strict=True)
    if not original.is_dir():
        parser.error("--original must be the current original game directory")
    env = dict(os.environ)
    for name in ("CLANNAD_ORIGINAL_GAME_DIR", "CLANNAD_TEST_ORIGINAL", "CLANNAD_ORIGINAL"):
        env[name] = str(original)
    if args.nwa_reference_decoder:
        env["CLANNAD_NWA_REFERENCE_DECODER"] = str(args.nwa_reference_decoder.resolve(strict=True))
    if not args.filter and not env.get("CLANNAD_NWA_REFERENCE_DECODER"):
        parser.error("Full checks require --nwa-reference-decoder or CLANNAD_NWA_REFERENCE_DECODER")
    if args.tv_ending_cache:
        env["CLANNAD_TV_ENDING_CACHE"] = str(args.tv_ending_cache.resolve(strict=True))
    command = ["cargo", "test", "--locked", "--lib", "--bin", "clannad-remake",
               "--features", "accessibility"]
    if args.filter:
        command.append(args.filter)
    command.extend(["--", "--include-ignored", "--test-threads=1"])
    subprocess.run(command, cwd=ROOT, env=env, check=True)


if __name__ == "__main__":
    main()
