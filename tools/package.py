"""Bundle a native binary and its notices on the platform that built it."""
from pathlib import Path
import argparse,hashlib,json,os,platform,shutil,subprocess,plistlib,tarfile,zipfile
from release_metadata import metadata, signing_identity, sign_archive, sign_windows_executable
from verify_audio_policy import check_binary, check_binary_marker, check_package


base=Path(__file__).resolve().parents[1]
FONT_NOTICES = [
    ('assets/fonts/OFL.txt', 'licenses/FONT-LICENSE.txt'),
    ('assets/branding/staff/OFL-Allura.txt', 'licenses/ALLURA-LICENSE.txt'),
    ('packaging/licenses/Noto-CJK-NOTICE.txt', 'licenses/NOTO-CJK-NOTICE.txt'),
]
parser=argparse.ArgumentParser()
parser.add_argument('--accessibility', action='store_true')
parser.add_argument('--profile',choices=['release','debug'],default='release')
parser.add_argument('--target', choices=['x86_64-pc-windows-msvc', 'x86_64-pc-windows-gnu'],
                    help='build and package the specified Windows x64 target')
parser.add_argument('--signing-config', type=Path, help='local publisher signing.json (never packaged)')
args=parser.parse_args()
from verify_audio_policy import check_source
check_source(base)
if args.accessibility:
    FONT_NOTICES.extend([
        ('packaging/accessibility/README.zh-CN.txt', 'README-Accessibility.txt'),
        ('assets/accessibility/NOTICE.txt', 'licenses/CPyMO-FEEDBACK-NOTICE.txt'),
        ('assets/accessibility/LICENSE.txt', 'licenses/CPyMO-LICENSE.txt'),
    ])
release=metadata()
identity=signing_identity(args.signing_config) if args.profile=='release' else None
system=platform.system().lower()
if system == 'windows' or args.target:
    # Cargo identifies the matching binary and pack even with custom target dirs
    # or multiple profiles/toolchains in the same checkout.
    target = args.target or 'x86_64-pc-windows-msvc'
    command = ['cargo', 'build', '--locked', '--bin', 'clannad-remake',
               '--message-format=json-render-diagnostics']
    if args.target:
        command.extend(['--target', target])
    if args.profile == 'release':
        command.append('--release')
    if args.accessibility:
        command.extend(['--features', 'accessibility'])
    binary = package_id = None
    build_dirs = {}
    with subprocess.Popen(command, cwd=base, stdout=subprocess.PIPE, text=True,
                          encoding='utf-8') as build:
        for line in build.stdout:
            message = json.loads(line)
            if message['reason'] == 'build-script-executed' and 'out_dir' in message:
                build_dirs[message['package_id']] = Path(message['out_dir'])
            if message['reason'] == 'compiler-artifact' and message['target']['name'] == 'clannad-remake':
                if message.get('executable'):
                    binary = Path(message['executable'])
                    package_id = message['package_id']
        if build.wait():
            raise SystemExit(build.returncode)
    if binary is None or package_id not in build_dirs:
        raise SystemExit('Cargo did not produce the Windows binary and standard.pak')
    pack = build_dirs[package_id] / 'standard.pak'
    check_binary_marker(binary)
    helper = base / 'target/windows-audio-helper'
    recipe = base / 'packaging/windows/build-audio-helper.sh'
    if system == 'linux':
        subprocess.run(['bash', str(recipe), str(helper)], check=True)
    if (not (helper/'recipe.sha256').is_file() or
            (helper/'recipe.sha256').read_text().strip() != hashlib.sha256(recipe.read_bytes()).hexdigest()):
        raise SystemExit('Prepare the audio helper in MSYS2 MINGW64: bash packaging/windows/build-audio-helper.sh')
    # Include the exact upstream source and build recipe used for this standalone program.
    source_archive = helper / (helper/'source.name').read_text().strip()
    helper_files = [
        (helper / 'ffmpeg.exe', 'tools/ffmpeg.exe'),
        (helper / 'COPYING.LGPLv2.1', 'licenses/ffmpeg/COPYING.LGPLv2.1'),
        (source_archive, 'licenses/ffmpeg/' + source_archive.name),
        (recipe, 'licenses/ffmpeg/build-audio-helper.sh'),
    ]
    if args.accessibility:
        # DLLs remain embedded; editable reader files are ordinary ZIP entries.
        for config in ('byctrl.conf', 'ZDSRAPI.ini'):
            helper_files.append((base / 'vendor/tolk/x64' / config, 'tolk/' + config))
        for notice in ('LICENSE.txt', 'LICENSE-NVDA.txt', 'NOTICE.txt'):
            helper_files.append((base / 'vendor/tolk' / notice, 'licenses/tolk/' + notice))
    folder = 'clannad-remake-windows-x64'
    archive = base / 'dist' / f'clannad-remake-v{release.version}-windows-x64.zip'
    if args.accessibility:
        archive = archive.with_name(archive.stem + '-accessibility.zip')
    archive.parent.mkdir(exist_ok=True)
    from tempfile import NamedTemporaryFile
    with NamedTemporaryFile(dir=archive.parent, suffix='.tmp', delete=False) as temp:
        temporary = Path(temp.name)
    signed_binary = temporary.with_suffix('.exe')
    try:
        if identity is not None:
            sign_windows_executable(binary, signed_binary, identity)
            binary = signed_binary
        with zipfile.ZipFile(temporary, 'w', zipfile.ZIP_DEFLATED, compresslevel=1) as bundle:
            bundle.writestr(folder + '/assets/', b'', compress_type=zipfile.ZIP_STORED)
            for source, name in [
                (binary, 'clannad-remake.exe'), (pack, 'standard.pak'),
                (base/'docs/windows.md', 'Windows使用说明.txt'),
            ] + helper_files + [(base/source, name) for source, name in FONT_NOTICES]:
                bundle.write(source, folder + '/' + name)
        temporary.replace(archive)
    finally:
        temporary.unlink(missing_ok=True)
        signed_binary.unlink(missing_ok=True)
    if identity is not None:
        sign_archive(archive, identity)
    print('Archive:', archive)
    raise SystemExit(0)

arch=platform.machine().lower()
name=f'clannad-remake-v{release.version}-{system}-{arch}'
if args.accessibility: name += '-accessibility'
archive_root = name.replace('-accessibility', '', 1) if args.accessibility else name
output=base/'dist'/name
output.mkdir(parents=True,exist_ok=True)
package_files=[]
source=base/'target'/args.profile/('clannad-remake.exe' if system=='windows' else 'clannad-remake')
if not source.exists():raise SystemExit(f'Build the executable first: {source}')
check_binary(source)
if system=='darwin':
    app=output/'CLANNAD.app/Contents'
    (app/'MacOS').mkdir(parents=True,exist_ok=True)
    binary=app/'MacOS/clannad-remake'
    with (app/'Info.plist').open('wb') as f:
        plistlib.dump(dict(CFBundleName='CLANNAD',CFBundleDisplayName='CLANNAD 春日坂道',CFBundleExecutable='clannad-remake',CFBundleIdentifier='org.springhill.clannad-remake',CFBundlePackageType='APPL',CFBundleShortVersionString=release.version,CFBundleVersion=str(release.build),NSHumanReadableCopyright=release.publisher,NSHighResolutionCapable=True),f)
    package_files.append(app/'Info.plist')
else:binary=output/source.name
shutil.copy2(source,binary)
package_files.append(binary)
if system!='windows':binary.chmod(0o755)
if system=='linux':
    for relative in ['tools/install_linux_desktop.py',
                     'packaging/linux/org.springhill.clannad-remake.desktop.in',
                     'assets/branding/app-icon.png']:
        destination=output/relative
        destination.parent.mkdir(parents=True,exist_ok=True)
        shutil.copy2(base/relative,destination)
        package_files.append(destination)
    shutil.copy2(base/'packaging/linux/README.txt',output/'README-Linux.txt')
    package_files.append(output/'README-Linux.txt')
if args.profile=='debug' and system=='linux' and shutil.which('strip'):
    subprocess.run(['strip',str(binary)],check=True)
# Ship player-facing runtime files and notices; development records stay in Git.
for relative, name_ in FONT_NOTICES:
    destination=output/name_
    destination.parent.mkdir(parents=True,exist_ok=True)
    shutil.copy2(base/relative,destination)
    package_files.append(destination)
if system=='linux':
    check_package(output)
    archive=output.with_name(output.name+'.tar.gz')
    # Most of the embedded PNG/OGG data is already compressed.
    with tarfile.open(archive,'w:gz',compresslevel=1) as f:
        for p in package_files:
            f.add(p,arcname=Path(archive_root)/p.relative_to(output),recursive=False)
else:
    check_package(output)
    archive=output.with_name(output.name+'.zip')
    with zipfile.ZipFile(archive,'w',zipfile.ZIP_DEFLATED) as f:
        for p in package_files:
            f.write(p,Path(archive_root)/p.relative_to(output))
print('Native package:',output)
print('Archive:',archive)

if identity is not None:
    sign_archive(archive, identity)
