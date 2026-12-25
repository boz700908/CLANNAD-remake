"""Exercise actual release staging/finalization with tiny fixtures; never GitHub writes or Cargo."""
from hashlib import sha256
import json, os, pathlib, runpy, subprocess, sys, tempfile, types, unittest, zipfile
from unittest.mock import patch
from test_release import Draft, release

class PaginatedDraft(Draft):
    def __init__(self, body):
        super().__init__(body)
        self.pages=[]
    def assets(self,path):
        assert path.startswith('releases/1/assets?per_page=100'), path
        page=int(path.rsplit('&page=',1)[-1]) if '&page=' in path else 1
        self.pages.append(page)
        entries=[dict(id=i,name=n,size=len(data),digest='sha256:'+sha256(data).hexdigest())
                 for n,(i,data) in sorted(self.files.items())]
        return entries[(page-1)*100:page*100]

class DualReleaseTests(unittest.TestCase):
    def rows(self, platforms=None):
        return [dict(platform=platform,sha='a'*40,edition=edition)
                for platform in (platforms or release.RELEASE_PLATFORMS) for edition in release.EDITIONS]

    def fixture(self,root,tag,row,parts=3):
        platform,edition=row['platform'],row['edition'];key=release.package_key(platform,edition)
        if platform=='android-arm64': payloads=[release.android_app(tag,edition)]
        else:
            payloads=[release.volume_stem(tag,platform,edition)+f'.{i:03}' for i in range(1,parts+1)]
            if platform=='ios-arm64':payloads.insert(0,release.ipad_app(tag,edition))
        entries={}
        for name in payloads:
            for suffix in ('','.sig','.sha256'):
                path=root/(name+suffix);path.write_bytes(('fixture:'+key+':'+name+suffix).encode())
                entries[path.name]=release.digest(path)
        cert=root/f'publisher-certificate-{key}.pem';cert.write_bytes(b'public fixture certificate')
        entries[cert.name]=release.digest(cert)
        original=entries[payloads[0]] if platform=='android-arm64' else sha256(('original:'+key).encode()).hexdigest()
        (root/f'SHA256SUMS-{key}.txt').write_text(''.join(f'{value}  {name}\n' for name,value in entries.items()),encoding='utf-8')
        (root/f'ORIGINAL-SHA256SUMS-{key}.txt').write_text(f'{original}  {release.expected_original(tag,platform,edition)}\n',encoding='utf-8')
        return payloads

    def test_a_plan_cannot_split_source_revisions_or_drop_an_edition(self):
        for rows in ([self.rows(['ios-arm64'])[0]],
                     [self.rows(['ios-arm64'])[0],dict(self.rows(['ios-arm64'])[1],sha='b'*40)]):
            with self.subTest(rows=rows),patch.dict(os.environ,{'RELEASE_SOURCES':json.dumps(rows)}):
                with self.assertRaises(ValueError): release.read_sources()
        rows=self.rows()
        with patch.dict(os.environ,{'RELEASE_SOURCES':json.dumps(rows)}):
            self.assertEqual(release.read_sources(),rows)

    def test_all_twelve_packages_and_signed_sidecars_finish_resume_and_keep_original_pack_names(self):
        tag='v2.2.2';rows=self.rows();draft=PaginatedDraft(release.release_body(tag,rows))
        env={'RELEASE_TAG':tag,'RELEASE_SOURCES':json.dumps(rows),'GITHUB_REPOSITORY':'owner/repo','PUBLISH_RELEASE':'true'}
        expected=[]
        with patch.dict(os.environ,env,clear=True),patch.object(release,'require_draft',return_value=draft.record),patch.object(release,'api',draft.assets),patch.object(release,'gh',wraps=draft.gh) as calls:
            # Finish independent builds in the reverse of the download order.
            for row in reversed(rows):
                with tempfile.TemporaryDirectory() as temp:
                    root=pathlib.Path(temp);self.fixture(root,tag,row)
                    os.environ['RELEASE_PLATFORM']=row['platform'];os.environ['RELEASE_EDITION']=row['edition']
                    release.stage(root)
            self.assertTrue(draft.record['draft'])
            self.assertGreater(len(draft.files),100)
            # No missing native/edition payload can be accepted just because all jobs were green.
            missing=release.STAGED+release.ipad_app(tag,'accessibility');saved=draft.files.pop(missing)
            with self.assertRaisesRegex(ValueError,'Missing or oversized'):release.finish()
            self.assertTrue(draft.record['draft']);draft.files[missing]=saved
            first=release.volume_stem(tag,'linux-x86_64')+'.001'
            second=release.volume_stem(tag,'linux-x86_64')+'.002'
            def interrupt(command,tag,*args):
                if command=='upload' and args[0].name==second:raise RuntimeError('interrupted transfer')
                return draft.gh(command,tag,*args)
            calls.side_effect=interrupt
            with self.assertRaisesRegex(RuntimeError,'interrupted transfer'):release.finish()
            self.assertTrue(draft.record['draft']);self.assertIn(first,draft.files)
            calls.side_effect=None
            release.finish()
            self.assertFalse(draft.record['draft'])
            self.assertIn(2,draft.pages)
            self.assertEqual(draft.uploads.count(first),1)
            self.assertTrue(all(not name.startswith(release.STAGED) for name in draft.files))
            for row in rows:
                key=release.package_key(row['platform'],row['edition'])
                original=f'ORIGINAL-SHA256SUMS-{key}.txt'
                entries=release.parse_checksums(draft.files[original][1].decode())
                self.assertEqual(list(entries),[release.expected_original(tag,row['platform'],row['edition'])])
            # Both IPA resource packs still install as standard.pak; they never collide in the release manifest.
            a=release.parse_checksums(draft.files['ORIGINAL-SHA256SUMS-ios-arm64.txt'][1].decode())
            b=release.parse_checksums(draft.files['ORIGINAL-SHA256SUMS-ios-arm64-accessibility.txt'][1].decode())
            self.assertEqual(list(a),['standard.pak']);self.assertEqual(list(b),['standard.pak']);self.assertNotEqual(a,b)
            combined=release.parse_checksums(draft.files['SHA256SUMS.txt'][1].decode())
            self.assertEqual(set(combined),set(draft.files)-{'SHA256SUMS.txt'})
            # Reruns are read-only when the same plan/bytes already finished.
            calls.reset_mock();release.finish()
            self.assertTrue(all(call.args[0] in {'download','edit'} for call in calls.call_args_list))
            self.assertFalse(any(call.args[0]=='upload' for call in calls.call_args_list))

    def test_unsigned_or_wrong_edition_output_is_rejected_before_any_upload(self):
        tag='v2.2.2';row=self.rows(['android-arm64'])[1]
        env={'RELEASE_TAG':tag,'RELEASE_PLATFORM':row['platform'],'RELEASE_EDITION':row['edition'],'RELEASE_SOURCES':json.dumps(self.rows(['android-arm64']))}
        with tempfile.TemporaryDirectory() as temp,patch.dict(os.environ,env),patch.object(release,'require_draft',return_value={'draft':True}),patch.object(release,'gh') as gh:
            root=pathlib.Path(temp);names=self.fixture(root,tag,row)
            signature=root/(names[0]+'.sig');signature.unlink()
            with self.assertRaises(ValueError):release.stage(root)
            gh.assert_not_called()
            signature.write_bytes(b'restored wrong signature bytes')
            with self.assertRaisesRegex(ValueError,'checksum mismatch'):release.stage(root)
            gh.assert_not_called()

    def test_native_dispatchers_keep_feature_flags_and_pinned_source(self):
        tag='v2.2.2'
        for platform in release.RELEASE_PLATFORMS:
            for edition in release.EDITIONS:
                with self.subTest(platform=platform,edition=edition),tempfile.TemporaryDirectory() as temp:
                    root=pathlib.Path(temp);dist=root/'dist';dist.mkdir();(root/'packages').mkdir()
                    (root/'Cargo.toml').write_text('[package]\nname="game"\nversion="2.2.2"\nauthors=["Murongxin"]\n')
                    (root/'Cargo.lock').write_text('[[package]]\nname="game"\nversion="2.2.2"\n')
                    (dist/release.expected_original(tag,platform,edition)).write_bytes(b'native archive')
                    if platform=='ios-arm64':
                        pack=dist/'standard.pak';(dist/'standard.pak.sha256').write_text(f'{release.digest(pack)}  standard.pak\n')
                        (dist/release.ipad_app('v2.2.2',edition)).write_bytes(b'ipa')
                    native=root/'switch/build'
                    for name in ['clannad-remake.nro','assets.txt','files.txt','nsp-kit/make-data.sh']:
                        p=native/name;p.parent.mkdir(parents=True,exist_ok=True);p.write_bytes(b'native file')
                    rows=self.rows([platform]);env={'RELEASE_PLATFORM':platform,'RELEASE_EDITION':edition,'RELEASE_SOURCES':json.dumps(rows),'RELEASE_TAG':tag,'GITHUB_RUN_NUMBER':'1','GITHUB_REPOSITORY':'owner/repo'}
                    commands=[]
                    def run(*args,**kwargs):commands.append(tuple(map(str,args)));return subprocess.CompletedProcess([],0,'a'*40)
                    with patch.dict(os.environ,env,clear=True),patch.object(release,'run',side_effect=run),patch.object(release,'prepare_signing',return_value='fixture-signing'),patch.object(release,'package_archive'),patch.object(release,'split_archive',side_effect=lambda archive,output,*args,**kwargs:(output/f'SHA256SUMS-{release.package_key("ios-arm64",edition)}.txt').touch()) as split,patch.object(release,'sign_output') as signed:
                        release.build(root,root/'packages')
                        signed.assert_called_once()
                    if platform=='switch-arm64':
                        command=next(cmd for cmd in commands if cmd[0]=='docker')
                        self.assertIn('ASSET_COMMIT='+'a'*40,command)
                        self.assertIn('CLANNAD_BUILD_COMMIT='+'a'*40,command)
                        self.assertIn('CLANNAD_ACCESSIBILITY='+('1' if edition=='accessibility' else '0'),command)
                    else:
                        script='packaging/android/build.py' if platform=='android-arm64' else 'packaging/ios/build.py' if platform=='ios-arm64' else 'tools/package.py'
                        command=next(cmd for cmd in commands if script in cmd)
                        self.assertEqual('--accessibility' in command,edition=='accessibility')
                    # A different SHA must fail before invoking any build or package command.
                    with patch.dict(os.environ,env,clear=True),patch.object(release,'run',return_value=subprocess.CompletedProcess([],0,'b'*40)) as run,patch.object(release,'prepare_signing') as signing:
                        with self.assertRaisesRegex(ValueError,'source does not match'):release.build(root,root/'packages')
                        self.assertEqual(run.call_count,1);signing.assert_not_called()

    def test_windows_real_zip_members_share_a_root_for_both_editions(self):
        source=pathlib.Path(__file__).resolve().parents[2]/'tools/package.py'
        metadata=types.ModuleType('release_metadata');metadata.metadata=lambda:types.SimpleNamespace(version='2.2.2',build=1,publisher='fixture');metadata.signing_identity=lambda config:None;metadata.sign_archive=lambda *args:None
        policy=types.ModuleType('verify_audio_policy')
        policy.check_source=policy.check_binary=policy.check_package=lambda *args:None
        with tempfile.TemporaryDirectory() as temp,patch.dict(sys.modules,{'release_metadata':metadata,'verify_audio_policy':policy}),patch('platform.system',return_value='Windows'),patch('platform.machine',return_value='x64'):
            root=pathlib.Path(temp);script=root/'tools/package.py';script.parent.mkdir();script.write_bytes(source.read_bytes())
            fixture=['assets/fonts/OFL.txt','assets/branding/staff/OFL-Allura.txt','packaging/licenses/Noto-CJK-NOTICE.txt','packaging/accessibility/README.zh-CN.txt','assets/accessibility/NOTICE.txt','assets/accessibility/LICENSE.txt','vendor/tolk/LICENSE.txt','vendor/tolk/LICENSE-NVDA.txt','vendor/tolk/NOTICE.txt','target/release/build/clannad-remake-fixture/out/standard.pak','target/release/clannad-remake.exe']
            for name in fixture:
                p=root/name;p.parent.mkdir(parents=True,exist_ok=True);p.write_bytes(b'fixture clannad-remake-fixture')
            sets=[]
            for edition in release.EDITIONS:
                with patch.object(sys,'argv',[str(script)]+release.edition_flags(edition)):runpy.run_path(str(script),run_name='__main__')
                archive=root/'dist'/release.expected_original('v2.2.2','windows-x64',edition)
                with zipfile.ZipFile(archive) as z:sets.append(set(z.namelist()))
            for names in sets:
                self.assertEqual({name.split('/')[0] for name in names},{'clannad-remake-v2.2.2-windows-x64'})
            self.assertIn('clannad-remake-v2.2.2-windows-x64/clannad-remake.exe',sets[0]&sets[1])
            self.assertIn('clannad-remake-v2.2.2-windows-x64/standard.pak',sets[0]&sets[1])


    def test_native_signing_sidecars_are_hashed_with_the_actual_attachment_names(self):
        tag='v2.2.2';platform='android-arm64';edition='accessibility';key=release.package_key(platform,edition)
        with tempfile.TemporaryDirectory() as temp:
            root=pathlib.Path(temp);app=root/release.android_app(tag,edition);app.write_bytes(b'signed APK fixture')
            sums=root/f'SHA256SUMS-{key}.txt';sums.write_text(f'{release.digest(app)}  {app.name}\n')
            def signer(*args,**kwargs):
                self.assertEqual(args[:2],('python3',root/'tools/sign_platform_artifacts.py'))
                for artifact in args[4:]:
                    pathlib.Path(str(artifact)+'.sig').write_bytes(b'fixture CMS')
                    pathlib.Path(str(artifact)+'.sha256').write_text(f'{release.digest(artifact)}  {artifact.name}\n')
                (root/'publisher-certificate.pem').write_bytes(b'fixture public certificate')
            with patch.object(release,'run',side_effect=signer):release.sign_output(root,root,tag,platform,edition,'config')
            entries=release.parse_checksums(sums.read_text())
            payloads,extras=release.package_entries(entries,tag,platform,edition,signed=True)
            self.assertEqual(payloads,[app.name]);self.assertFalse((root/'publisher-certificate.pem').exists())
            for name,checksum in entries.items():self.assertEqual(checksum,release.digest(root/name))


    def test_old_launchers_and_missing_matrix_edition_fail_before_building(self):
        with patch.dict(os.environ,{'RELEASE_TAG':'v2.2.2'},clear=True),patch.object(release,'api') as api,patch.object(release,'prepare_signing') as signing:
            with self.assertRaisesRegex(ValueError,'current main release workflow'):release.plan()
            api.assert_not_called();signing.assert_not_called()
        env={'RELEASE_TAG':'v2.2.2','RELEASE_PLATFORM':'android-arm64','RELEASE_SOURCES':json.dumps(self.rows(['android-arm64']))}
        with tempfile.TemporaryDirectory() as temp,patch.dict(os.environ,env,clear=True),patch.object(release,'run') as run,patch.object(release,'gh') as gh,patch.object(release,'require_draft',return_value={'draft':True}):
            for action in [lambda:release.build(pathlib.Path(temp),pathlib.Path(temp)),lambda:release.stage(pathlib.Path(temp))]:
                with self.assertRaisesRegex(ValueError,'explicit RELEASE_EDITION'):action()
            run.assert_not_called();gh.assert_not_called()

if __name__=='__main__':unittest.main()
