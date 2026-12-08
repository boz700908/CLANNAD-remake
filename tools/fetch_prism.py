"""Fetch the pinned prism runtime that the desktop speech layer links against.

The Rust bindings in `prism-sys` can build prism from their vendored sources, but
that needs a C++23 toolchain and, more importantly, drops prism's legacy
backends, which the accessibility settings rely on for some Windows readers.
The official release archives keep every backend, so the build downloads the
archive for the host platform, extracts the shared library and points
`PRISM_LIB_DIR` at it; `prism-sys/build.rs` then skips its own build and only
links what is already there.

The extracted tree keeps the release layout, so `PRISM_RUNTIME_LIB_DIR` also
gives `tools/package.py` the runtime libraries that must ship next to the
binary: `libprism.so` on Linux, `libprism.dylib` on macOS and prism plus its
Win32 speech dependencies on Windows.

Android has no plain library to link: prism ships a single archive with an AAR
inside, so `PRISM_ANDROID_AAR` points at that AAR and
`packaging/android/build.py` unpacks both the Java classes and the native
library from it.
"""

from __future__ import annotations

import argparse
import platform
import shutil
import sys
import urllib.request
import zipfile
from pathlib import Path

BASE = Path(__file__).resolve().parents[1]
DEFAULT_DEST = BASE / '.build-deps' / 'prism'
DEFAULT_VERSION = 'v0.18.4'
RELEASES = 'https://github.com/ethindp/prism/releases/download'

# Only the release build of the shared library and the documentation around it
# are useful here; the archives also carry debug builds and a large static one.
KEEP = ('dynamic/release/', 'include/', 'NOTICE', 'LICENSES/')

# The Android archive carries the same documentation plus one AAR holding both
# the Java bridge and the arm64/x86_64 native libraries.
ANDROID_AAR = 'release/prism-release.aar'
ANDROID_KEEP = ('include/', 'NOTICE', 'LICENSES/', ANDROID_AAR)

ARCHIVES = {
    ('linux', 'x86_64'): 'prism-linux-x64.zip',
    ('linux', 'aarch64'): 'prism-linux-arm64.zip',
    ('linux', 'arm64'): 'prism-linux-arm64.zip',
    ('darwin', 'x86_64'): 'prism-macos-universal.zip',
    ('darwin', 'arm64'): 'prism-macos-universal.zip',
    ('windows', 'amd64'): 'prism-windows-x64.zip',
    ('windows', 'x64'): 'prism-windows-x64.zip',
    ('windows', 'arm64'): 'prism-windows-arm64.zip',
    ('android', 'aarch64'): 'prism-android.zip',
    ('android', 'arm64'): 'prism-android.zip',
    ('android', 'x86_64'): 'prism-android.zip',
}

LIBRARY = {'linux': 'libprism.so', 'darwin': 'libprism.dylib', 'windows': 'prism.lib'}

# Android links nothing at build time: the speech layer loads the library by
# name at run time and resolves its symbols itself.
ANDROID = 'android'


def host() -> tuple[str, str]:
    system = platform.system().lower()
    machine = platform.machine().lower()
    return system, machine


def archive_for(system: str, machine: str) -> str:
    name = ARCHIVES.get((system, machine))
    if name is None:
        raise SystemExit(
            f'prism has no release archive for {system}-{machine}: '
            'the desktop speech layer needs one of '
            + ', '.join(f'{s}-{m}' for s, m in ARCHIVES)
        )
    return name


def download(url: str, target: Path) -> None:
    target.parent.mkdir(parents=True, exist_ok=True)
    partial = target.with_suffix(target.suffix + '.part')
    print(f'downloading {url}')
    with urllib.request.urlopen(url) as response, open(partial, 'wb') as handle:
        shutil.copyfileobj(response, handle)
    partial.replace(target)
    print(f'downloaded {target} ({target.stat().st_size} bytes)')


def extract(archive: Path, dest: Path, keep: tuple[str, ...] = KEEP) -> None:
    """Extract only the release library, headers and licenses, skipping debug builds."""
    with zipfile.ZipFile(archive) as bundle:
        members = [n for n in bundle.namelist() if n.startswith(keep) and not n.endswith('/')]
        if not members:
            raise SystemExit(f'{archive} has no release library to extract')
        for name in members:
            resolved = (dest / name).resolve()
            if dest.resolve() not in resolved.parents:
                raise SystemExit(f'refusing to extract {name} outside {dest}')
        bundle.extractall(dest, members=members)
    print(f'extracted {len(members)} files into {dest}')


def discovered(dest: Path, system: str) -> tuple[Path, Path]:
    """Return the link directory and the directory holding the runtime libraries."""
    if system == ANDROID:
        aar = dest / ANDROID_AAR
        if not aar.is_file():
            raise SystemExit(f'{ANDROID_AAR} is missing from {dest}')
        return aar.parent, aar.parent
    lib_dir = dest / 'dynamic' / 'release' / 'lib'
    bin_dir = dest / 'dynamic' / 'release' / 'bin'
    expected = LIBRARY[system]
    if not (lib_dir / expected).is_file():
        found = sorted(p.name for p in lib_dir.glob('*') if p.is_file()) if lib_dir.is_dir() else []
        raise SystemExit(
            f'{expected} is missing from {lib_dir}; the archive holds: '
            + (', '.join(found) if found else 'nothing')
        )
    return lib_dir, bin_dir if bin_dir.is_dir() else lib_dir


def main() -> int:
    parser = argparse.ArgumentParser(description='Extract the pinned prism runtime.')
    parser.add_argument('--version', default=DEFAULT_VERSION, help='release tag to fetch')
    parser.add_argument('--dest', default=str(DEFAULT_DEST), help='extraction directory')
    parser.add_argument(
        '--platform',
        default='',
        help='override the host as <system>-<machine>, for example linux-x86_64',
    )
    parser.add_argument(
        '--env-file',
        default='',
        help='append the resulting variables to this file, as $GITHUB_ENV expects',
    )
    args = parser.parse_args()

    system, machine = host()
    if args.platform:
        system, _, machine = args.platform.partition('-')
        system, machine = system.lower(), machine.lower()

    dest = Path(args.dest).resolve()
    archive = archive_for(system, machine)
    marker = dest / 'VERSION'
    if marker.is_file() and marker.read_text(encoding='utf-8').strip() == args.version:
        lib_dir, runtime_dir = discovered(dest, system)
        print(f'prism {args.version} is already extracted in {dest}')
    else:
        if dest.exists():
            shutil.rmtree(dest)
        download(f'{RELEASES}/{args.version}/{archive}', dest / archive)
        extract(dest / archive, dest, ANDROID_KEEP if system == ANDROID else KEEP)
        (dest / archive).unlink()
        marker.write_text(args.version + '\n', encoding='utf-8')
        lib_dir, runtime_dir = discovered(dest, system)

    variables = {
        'PRISM_LIB_DIR': str(lib_dir),
        'PRISM_RUNTIME_LIB_DIR': str(runtime_dir),
        'PRISM_ROOT': str(dest),
    }
    if system == ANDROID:
        variables['PRISM_ANDROID_AAR'] = str(dest / ANDROID_AAR)
    for name, value in variables.items():
        print(f'{name}={value}')
    if args.env_file:
        with open(args.env_file, 'a', encoding='utf-8') as handle:
            for name, value in variables.items():
                handle.write(f'{name}={value}\n')
    return 0


if __name__ == '__main__':
    sys.exit(main())
