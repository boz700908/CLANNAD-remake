"""Bundle a native binary and its notices on the platform that built it."""
from pathlib import Path
import argparse,os,platform,shutil,subprocess,plistlib,tarfile,zipfile
from release_metadata import metadata, signing_identity, sign_archive
from verify_audio_policy import check_binary, check_package

base=Path(__file__).resolve().parents[1]
FONT_NOTICES = [
    ('assets/fonts/OFL.txt', 'licenses/FONT-LICENSE.txt'),
    ('assets/branding/staff/OFL-Allura.txt', 'licenses/ALLURA-LICENSE.txt'),
    ('packaging/licenses/Noto-CJK-NOTICE.txt', 'licenses/NOTO-CJK-NOTICE.txt'),
]
# prism stays a shared library so its optional speech backends remain available;
# the executable looks for it in its own directory (see link_prism in build.rs).
PRISM_LIBRARIES={
    'linux':('libprism.so',),
    'darwin':('libprism.dylib',),
    'windows':('prism.dll','SpeechCore.dll','SRAL.dll','tolk.dll','UniversalSpeech.dll'),
}
parser=argparse.ArgumentParser()
parser.add_argument('--profile',choices=['release','debug'],default='release')
parser.add_argument('--signing-config', type=Path, help='local publisher signing.json (never packaged)')
args=parser.parse_args()
release=metadata()
identity=signing_identity(args.signing_config) if args.profile=='release' else None
system=platform.system().lower()
arch=platform.machine().lower()
name=f'clannad-remake-v{release.version}-{system}-{arch}'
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
    recipe = base / 'packaging/linux/build-audio-helper.sh'
    helper = base / 'target/linux-audio-helper'
    subprocess.run(['bash', str(recipe), str(helper)], check=True)
    archive_name = (helper / 'source.name').read_text().strip()
    linux_files = [
        (helper / 'ffmpeg', 'tools/ffmpeg'),
        (helper / 'COPYING.LGPLv2.1', 'licenses/ffmpeg/COPYING.LGPLv2.1'),
        (helper / archive_name, 'licenses/ffmpeg/' + archive_name),
        (recipe, 'licenses/ffmpeg/build-audio-helper.sh'),
        (base / 'packaging/linux/README.txt', 'README-Linux.txt'),
    ]
    for relative in ('tools/install_linux_desktop.py',
                     'packaging/linux/org.springhill.clannad-remake.desktop.in',
                     'assets/branding/app-icon.png'):
        linux_files.append((base / relative, relative))
    for origin, relative in linux_files:
        destination = output / relative
        destination.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(origin, destination)
        package_files.append(destination)
if args.profile=='debug' and system=='linux' and shutil.which('strip'):
    subprocess.run(['strip',str(binary)],check=True)
# Ship player-facing runtime files and notices; development records stay in Git.
for relative, name_ in FONT_NOTICES:
    destination=output/name_
    destination.parent.mkdir(parents=True,exist_ok=True)
    shutil.copy2(base/relative,destination)
    package_files.append(destination)
# Ship the speech runtime beside the executable, with the notices it requires.
runtime=os.environ.get('PRISM_RUNTIME_LIB_DIR')
if not runtime and os.environ.get('PRISM_LIB_DIR'):
    raise SystemExit('PRISM_LIB_DIR is set but PRISM_RUNTIME_LIB_DIR is not; both come from tools/fetch_prism.py --env-file.')
if runtime:
    for library in PRISM_LIBRARIES.get(system,()):
        origin=Path(runtime)/library
        if not origin.is_file():
            raise SystemExit(f'Missing prism runtime library: {origin}')
        destination=binary.parent/library
        shutil.copy2(origin,destination)
        package_files.append(destination)
    root=os.environ.get('PRISM_ROOT')
    if not root or not (Path(root)/'NOTICE').is_file():
        raise SystemExit('Set PRISM_ROOT to the extracted prism release so its notices ship with the package.')
    root=Path(root)
    notices=[(root/'NOTICE','licenses/prism/NOTICE.txt')]
    for item in sorted((root/'LICENSES').rglob('*')):
        if item.is_file():
            notices.append((item,'licenses/prism/'+item.relative_to(root/'LICENSES').as_posix()))
    for origin,relative in notices:
        destination=output/relative
        destination.parent.mkdir(parents=True,exist_ok=True)
        shutil.copy2(origin,destination)
        package_files.append(destination)
if system=='linux':
    check_package(output)
    archive=output.with_name(output.name+'.tar.gz')
    # Most of the embedded PNG/OGG data is already compressed.
    with tarfile.open(archive,'w:gz',compresslevel=1) as f:
        for p in package_files:
            f.add(p,arcname=p.relative_to(output.parent),recursive=False)
else:
    check_package(output)
    archive=output.with_name(output.name+'.zip')
    with zipfile.ZipFile(archive,'w',zipfile.ZIP_DEFLATED) as f:
        for p in package_files:
            f.write(p,p.relative_to(output.parent))
print('Native package:',output)
print('Archive:',archive)
if identity is not None:
    sign_archive(archive, identity)
