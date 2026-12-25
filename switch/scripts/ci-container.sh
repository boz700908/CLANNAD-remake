#!/usr/bin/env bash
# Runs inside devkitpro/devkita64 (GitHub Actions, .github/workflows/switch.yml): installs what the
# image lacks, then switch/scripts/build.sh. The Rust toolchain and Cargo registry live in
# .ci-cache/ so the workflow can cache them between runs.
set -euo pipefail
cd "$(dirname "$0")/../.."
export DEBIAN_FRONTEND=noninteractive
apt-get update -qq
apt-get install -y -qq --no-install-recommends \
    ca-certificates curl git make gcc libc6-dev python3 nodejs ffmpeg xz-utils >/dev/null
# The image already ships these; only reach pkg.devkitpro.org (which may refuse CI runners)
# when one is missing.
if ! dkp-pacman -Q switch-mesa switch-libdrm_nouveau >/dev/null 2>&1; then
    dkp-pacman -Sy --noconfirm --needed switch-mesa switch-libdrm_nouveau >/dev/null
fi
dkp-pacman -Q switch-mesa switch-libdrm_nouveau
node --version
ffmpeg -version | head -n1
export CARGO_HOME=$PWD/.ci-cache/cargo RUSTUP_HOME=$PWD/.ci-cache/rustup
export PATH=$CARGO_HOME/bin:$PATH
if ! command -v rustup >/dev/null; then
    curl -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain none --no-modify-path
fi
. switch/scripts/env.sh
rustup toolchain install "$RUST_TOOLCHAIN" --profile minimal --component rust-src
rustc +"$RUST_TOOLCHAIN" -V
case "${CLANNAD_ACCESSIBILITY:-1}" in
    1) switch/scripts/build.sh --features accessibility ;;
    0) switch/scripts/build.sh ;;
    *) echo "CLANNAD_ACCESSIBILITY must be 0 or 1" >&2; exit 2 ;;
esac
switch/scripts/make-nsp-kit.sh
