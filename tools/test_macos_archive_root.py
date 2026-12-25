"""ZIP path/mode fixture test; does not invoke codesign or claim native validation."""
import pathlib,runpy,sys,tempfile,types,unittest,zipfile
from unittest.mock import patch

class MacArchiveRootTests(unittest.TestCase):
    def test_macos_zip_root_alias_preserves_app_paths_and_rejects_escaping_aliases(self):
        import stat
        candidate=pathlib.Path(__file__).with_name('macos_bundle.py')
        resources=types.ModuleType('bundle_resources')
        resources.file_digest=resources.read_resource_plan=resources.stage_resources=lambda *args:None
        with patch.dict(sys.modules,{'bundle_resources':resources}):module=runpy.run_path(str(candidate))
        with tempfile.TemporaryDirectory() as temp:
            root=pathlib.Path(temp);output=root/'game-accessibility';binary=output/'CLANNAD.app/Contents/MacOS/game'
            binary.parent.mkdir(parents=True);binary.write_bytes(b'synthetic binary fixture')
            original=zipfile.ZipInfo.from_file
            def unix_entry(*args,**kwargs):
                value=original(*args,**kwargs);value.create_system=3;value.external_attr=(stat.S_IFREG|0o755)<<16;return value
            with patch.object(zipfile.ZipInfo,'from_file',side_effect=unix_entry):
                module['write_zip'](root/'game-accessibility.zip',output,[binary],binary,archive_root='game')
            with zipfile.ZipFile(root/'game-accessibility.zip') as archive:
                self.assertEqual(archive.namelist(),['game/CLANNAD.app/Contents/MacOS/game'])
                self.assertEqual(archive.read(archive.namelist()[0]),binary.read_bytes())
            for alias in ['..','../game','/game',r'bad\path','C:game']:
                with self.assertRaisesRegex(ValueError,'archive root'):
                    module['write_zip'](root/'bad.zip',output,[binary],binary,archive_root=alias)




    def test_public_packager_forwards_the_alias_through_staging_and_archive(self):
        import stat
        candidate=pathlib.Path(__file__).with_name('macos_bundle.py')
        resources=types.ModuleType('bundle_resources')
        resources.file_digest=resources.read_resource_plan=resources.stage_resources=lambda *args:None
        fcntl=types.ModuleType('fcntl');fcntl.LOCK_EX=1;fcntl.flock=lambda *args:None
        with patch.dict(sys.modules,{'bundle_resources':resources}):module=runpy.run_path(str(candidate))
        namespace=module['package_macos'].__globals__
        expected=types.SimpleNamespace(arch='arm64',minimum='15.0')
        def build(app,source,*args):
            binary=app/'Contents/MacOS/game';binary.parent.mkdir(parents=True);binary.write_bytes(b'fixture executable')
            return binary,[binary]
        original=zipfile.ZipInfo.from_file
        def unix_entry(*args,**kwargs):
            value=original(*args,**kwargs);value.create_system=3;value.external_attr=(stat.S_IFREG|0o755)<<16;return value
        native_replace=namespace['os'].replace
        def posix_replace(source,destination):
            # The native module targets macOS. Windows cannot replace an empty
            # reserved directory; emulate that one POSIX primitive in this host fixture.
            if namespace['os'].name=='nt' and pathlib.Path(source).is_dir() and pathlib.Path(destination).is_dir():
                pathlib.Path(destination).rmdir()
            return native_replace(source,destination)
        for edition in ('standard','accessibility'):
            with self.subTest(edition=edition),tempfile.TemporaryDirectory() as temp:
                root=pathlib.Path(temp);output=root/('game-accessibility' if edition=='accessibility' else 'game')
                with patch.object(namespace['os'],'replace',side_effect=posix_replace),patch.dict(sys.modules,{'fcntl':fcntl}),patch.dict(namespace,{'build_app':build,'inspect_macho':lambda *args:expected}),patch.object(zipfile.ZipInfo,'from_file',side_effect=unix_entry),patch.dict(namespace,{'verify_extracted_app':unittest.mock.Mock()}) as patched:
                    verify=namespace['verify_extracted_app']
                    archive=module['package_macos'](output,root/'source','CLANNAD.app',{},[],expected,'15.0',lambda *args:None,archive_root='game')
                    self.assertEqual(verify.call_args.kwargs['archive_root'],'game')
                self.assertEqual(archive,output.with_name(output.name+'.zip'))
                self.assertTrue((output/'CLANNAD.app/Contents/MacOS/game').is_file())
                with zipfile.ZipFile(archive) as bundle:
                    self.assertEqual(bundle.namelist(),['game/CLANNAD.app/Contents/MacOS/game'])

if __name__=='__main__':unittest.main()
