"""Bundle a native binary and its notices on the platform that built it."""
from pathlib import Path
import argparse,os,platform,shutil,subprocess,plistlib,tarfile,zipfile
from release_metadata import metadata, signing_identity, sign_archive
from verify_audio_policy import check_binary, check_package, check_source

base=Path(__file__).resolve().parents[1]
FONT_NOTICES = [
    ('assets/fonts/OFL.txt', 'licenses/FONT-LICENSE.txt'),
    ('assets/branding/staff/OFL-Allura.txt', 'licenses/ALLURA-LICENSE.txt'),
    ('packaging/licenses/Noto-CJK-NOTICE.txt', 'licenses/NOTO-CJK-NOTICE.txt'),
]
parser=argparse.ArgumentParser()
parser.add_argument('--profile',choices=['release','debug'],default='release')
parser.add_argument('--accessibility',action='store_true',help='package the accessibility feature build and its runtime notices')
parser.add_argument('--signing-config', type=Path, help='local publisher signing.json (never packaged)')
args=parser.parse_args()
check_source(base)
release=metadata()
identity=signing_identity(args.signing_config) if args.profile=='release' else None
system=platform.system().lower()
arch=platform.machine().lower()
name=f'clannad-remake-v{release.version}-{system}-{arch}'
if args.accessibility:name+='-accessibility'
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
if system=='windows':
    build=base/'target'/args.profile/'build'
    candidates=list(build.glob('clannad-remake-*/out/standard.pak'))
    if not candidates:raise SystemExit('Missing standard.pak; rebuild the Windows executable')
    # The packaged executable must refer to the matching build fingerprint.
    import mmap
    with source.open('rb') as stream,mmap.mmap(stream.fileno(),0,access=mmap.ACCESS_READ) as image:
        matching=[path for path in candidates if image.find(path.parent.parent.name.encode())>=0]
    if len(matching)!=1:raise SystemExit('Cannot identify the executable’s matching standard.pak')
    destination=output/'standard.pak'
    shutil.copy2(matching[0],destination)
    package_files.append(destination)
if args.accessibility:
    notices=[('packaging/accessibility/README.zh-CN.txt','无障碍使用说明.txt')]
    notices.extend([('assets/accessibility/NOTICE.txt','licenses/CPyMO-FEEDBACK-NOTICE.txt'),
                    ('assets/accessibility/LICENSE.txt','licenses/CPyMO-LICENSE.txt')])
    if system=='windows':
        notices.extend([('vendor/tolk/LICENSE.txt','licenses/TOLK-LICENSE.txt'),
                        ('vendor/tolk/LICENSE-NVDA.txt','licenses/NVDA-LICENSE.txt'),
                        ('vendor/tolk/NOTICE.txt','licenses/TOLK-NOTICE.txt')])
    for origin,relative in notices:
        destination=output/relative
        destination.parent.mkdir(parents=True,exist_ok=True)
        shutil.copy2(base/origin,destination)
        package_files.append(destination)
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
