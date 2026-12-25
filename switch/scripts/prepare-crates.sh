#!/usr/bin/env bash
# Downloads the exact crates.io versions in Cargo.lock that need Horizon support and applies
# switch/patches/<crate>.patch to each, into switch/build/crates/<crate>. The patches come from
# MakrSas/horizon-switch (libc, getrandom, winit's platform_impl/nx, wgpu/wgpu-core/wgpu-hal
# GLES on switch-mesa EGL; MIT, crates themselves MIT/Apache-2.0), the android_platform branch
# (glyphon's GLES shader fix) and this port (memmap2 stub on Horizon).
set -euo pipefail
. "$(dirname "$0")/env.sh"
ROOT=$(cd "$SWITCH_DIR/.." && pwd)
DEST=$SWITCH_BUILD/crates
STAMP=$DEST/.prepared
# Cargo replaces registry entries with local patch paths during a native build.
# Versions, rather than those source/checksum fields, invalidate the source cache.
WANT=$( { sed -n '/^name = /p;/^version = /p' "$ROOT/Cargo.lock"; cat "$SWITCH_DIR"/patches/*.patch "$0"; } | sha256sum | cut -c1-16)
if [ -f "$STAMP" ] && [ "$(cat "$STAMP")" = "$WANT" ]; then
    exit 0
fi
rm -rf "$DEST"
mkdir -p "$DEST"
# name version checksum, read from Cargo.lock so the patched copy is the locked one.
locked() {
    python3 - "$ROOT/Cargo.lock" "$1" "$2" <<'PY'
import pathlib, re, subprocess, sys
lock, name, prefix = sys.argv[1:]
def entries(text):
    for block in text.split("[[package]]"):
        n = re.search(r'^name = "([^"]+)"', block, re.M)
        v = re.search(r'^version = "([^"]+)"', block, re.M)
        c = re.search(r'^checksum = "([^"]+)"', block, re.M)
        if n and v and n.group(1) == name and v.group(1).startswith(prefix):
            yield v.group(1), c.group(1) if c else None
version, checksum = next(entries(pathlib.Path(lock).read_text()), (None, None))
if version is None:
    sys.exit(f"{name} {prefix} is not in Cargo.lock")
if checksum is None:
    # A previous native build may have rewritten the locked registry package to
    # a path patch. Recover only the checksum of that exact committed version.
    committed = subprocess.check_output(
        ["git", "-C", str(pathlib.Path(lock).parent), "show", "HEAD:Cargo.lock"], text=True
    )
    checksum = next((value for v, value in entries(committed) if v == version and value), None)
if checksum is None:
    sys.exit(f"{name} {version} has no registry checksum in the current or committed Cargo.lock")
print(version, checksum)
PY
}
fetch() { # crate version-prefix
    local name=$1 prefix=$2 slot=${3:-$1} version sum archive
    read -r version sum < <(locked "$name" "$prefix")
    archive=$DEST/$name-$version.crate
    curl -sSfL --retry 3 "https://static.crates.io/crates/$name/$name-$version.crate" -o "$archive"
    echo "$sum  $archive" | sha256sum -c --quiet -
    tar xzf "$archive" -C "$DEST"
    rm "$archive"
    mv "$DEST/$name-$version" "$DEST/$slot"
    (cd "$DEST/$slot" && GIT_CEILING_DIRECTORIES="$DEST" git apply -p1 "$SWITCH_DIR/patches/$slot.patch")
    echo "patched $name $version"
}
fetch libc 0.2.
fetch getrandom 0.3.
fetch getrandom 0.4. getrandom-04
fetch memmap2 0.9.
fetch zip 9.9.
fetch winit 0.30.
fetch wgpu 30.
fetch wgpu-core 30.
fetch wgpu-core-deps-windows-linux-android 30.
fetch wgpu-hal 30.
fetch glyphon 0.12.
echo "$WANT" > "$STAMP"
