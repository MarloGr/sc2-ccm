import fcntl
import contextlib
import io
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
import zipfile

from sc2ccm.core import Error, Manager
from sc2ccm.__main__ import main
from sc2ccm import locations


class CampaignTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name) / 'StarCraft II'
        self.root.mkdir()
        (self.root / 'StarCraft II.exe').touch()
        self.m = Manager(self.root)

    def archive(self, campaign='wol', extra=None, name='mod.zip', wrapper='bundle/'):
        path = Path(self.tmp.name) / name
        files = {'metadata.txt': f'title=Test {campaign}\ncampaign={campaign}\nversion=1.2\nauthor=Test\ndesc=A=B\n',
                 'mission.SC2Map': 'new mission'}
        files.update(extra or {})
        with zipfile.ZipFile(path, 'w') as z:
            for n, data in files.items():
                z.writestr(wrapper + n, data)
        return path

    def test_lifecycle_all_campaigns_and_isolation(self):
        for campaign in ('wol', 'hots', 'lotv', 'nco'):
            self.m.apply(self.archive(campaign, name=f'{campaign}.zip'), campaign)
        self.assertTrue(all('Test ' in info['title'] for _, info in self.m.list()))
        for campaign in ('wol', 'hots', 'lotv', 'nco'):
            self.m.reset(campaign)
            self.assertEqual(dict(self.m.list())[campaign]['title'], 'Default')
            self.assertFalse((self.m.target(campaign) / 'mission.SC2Map').exists())
        self.assertTrue((self.root / 'StarCraft II.exe').exists())

    def test_switch_removes_stale_files(self):
        self.m.apply(self.archive(extra={'old.SC2Map': 'old'}), 'wol')
        self.m.apply(self.archive(name='second.zip'), 'wol')
        self.assertFalse((self.m.base / 'old.SC2Map').exists())

    def test_hots_evolution_and_lotv_prologue_reset(self):
        self.m.apply(self.archive('hots', {'evolution/evolve.SC2Map': 'evolution'}), 'hots')
        self.m.apply(self.archive('lotv', {'voidprologue/prologue.SC2Map': 'prologue'}), 'lotv')
        self.assertTrue((self.m.base / 'voidprologue/prologue.SC2Map').is_file())
        self.assertTrue((self.m.base / 'swarm/evolution/evolve.SC2Map').is_file())
        self.m.reset('wol')
        self.assertTrue((self.m.base / 'voidprologue/prologue.SC2Map').is_file())
        self.m.reset('lotv')
        self.m.reset('hots')
        self.assertFalse((self.m.base / 'voidprologue/prologue.SC2Map').exists())
        self.assertFalse((self.m.base / 'swarm/evolution/evolve.SC2Map').exists())

    def test_dependencies_and_shared_reset(self):
        self.m.apply(self.archive(extra={'deps/shared.SC2Mod': 'one', 'other.SC2Mod/data': 'two'}), 'wol')
        self.assertEqual((self.m.mods / 'shared.SC2Mod').read_text(), 'one')
        self.assertFalse((self.m.base / 'deps/shared.SC2Mod').exists())
        self.m.reset('wol')
        self.assertTrue((self.m.mods / 'shared.SC2Mod').exists())
        self.assertEqual((self.m.mods / 'other.SC2Mod/data').read_text(), 'two')

    def test_dependency_switch_file_to_directory(self):
        self.m.apply(self.archive(extra={'same.SC2Mod': 'file'}), 'wol')
        self.m.apply(self.archive(extra={'same.SC2Mod/data': 'dir'}, name='second.zip'), 'wol')
        self.assertEqual((self.m.mods / 'same.SC2Mod/data').read_text(), 'dir')

    def test_zip_rejections_preserve_existing_campaign(self):
        self.m.apply(self.archive(), 'wol')
        for bad in ('../escape', '/absolute', 'C:\\escape', 'Foo/a', 'swarm/mission.SC2Map'):
            extra = {bad: 'bad'}
            if bad == 'Foo/a':
                extra['foo/b'] = 'collision'
            with self.subTest(path=bad), self.assertRaises(Error):
                self.m.apply(self.archive(extra=extra, name='bad.zip', wrapper=''), 'wol')
            self.assertEqual((self.m.base / 'mission.SC2Map').read_text(), 'new mission')
        self.assertFalse((Path(self.tmp.name) / 'escape').exists())

    def test_zip_symlink_rejected(self):
        zpath = self.archive()
        with zipfile.ZipFile(zpath, 'a') as z:
            member = zipfile.ZipInfo('link')
            member.create_system = 3
            member.external_attr = 0o120777 << 16
            z.writestr(member, '/tmp')
        with self.assertRaisesRegex(Error, 'link'):
            self.m.apply(zpath, 'wol')

    def test_wrong_campaign_and_missing_metadata(self):
        with self.assertRaisesRegex(Error, 'metadata'):
            self.m.apply(self.archive('wol'), 'nco')
        path = Path(self.tmp.name) / 'empty.zip'
        with zipfile.ZipFile(path, 'w') as z:
            z.writestr('map.SC2Map', 'map')
        with self.assertRaisesRegex(Error, 'metadata'):
            self.m.apply(path, 'wol')

    def test_metadata_existing_ccm_and_unknown_overrides(self):
        target = self.m.base / 'void'
        target.mkdir(parents=True)
        (target / 'metadata.txt').write_text('title=Existing CCM\ncampaign=LotV\n')
        (self.m.base / 'loose.SC2Map').write_text('unknown')
        rows = dict(self.m.list())
        self.assertEqual(rows['wol']['title'], 'Unknown loose overrides')
        self.assertEqual(rows['lotv']['title'], 'Existing CCM')
        self.m.reset('wol')
        self.assertTrue((target / 'metadata.txt').is_file())

    def test_failure_rolls_back_maps_and_dependencies(self):
        self.m.apply(self.archive(extra={'dep.SC2Mod': 'old'}), 'wol')
        original = Path.replace
        fired = False

        def fail_dependency(path, dst):
            nonlocal fired
            if path.name == 'dep.SC2Mod' and dst.parent == self.m.mods and not fired:
                fired = True
                raise OSError('injected failure')
            return original(path, dst)

        with patch.object(Path, 'replace', fail_dependency), self.assertRaisesRegex(OSError, 'injected'):
            self.m.apply(self.archive(extra={'dep.SC2Mod': 'new', 'new.SC2Map': 'new'}, name='second.zip'), 'wol')
        self.assertEqual((self.m.mods / 'dep.SC2Mod').read_text(), 'old')
        self.assertFalse((self.m.base / 'new.SC2Map').exists())
        self.assertEqual(dict(self.m.list())['wol']['title'], 'Test wol')

    def test_lock_prevents_concurrent_changes(self):
        self.m.apply(self.archive(), 'wol')
        with (self.m.state / 'lock').open('a') as lock:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            with self.assertRaisesRegex(Error, 'Another sc2ccm'):
                self.m.reset('wol')
        self.assertEqual(dict(self.m.list())['wol']['title'], 'Test wol')

    def test_destination_symlink_rejected(self):
        self.m.base.mkdir(parents=True)
        outside = Path(self.tmp.name) / 'outside'
        outside.mkdir()
        (outside / 'keep').write_text('important')
        (self.m.base / 'nova').symlink_to(outside)
        with self.assertRaisesRegex(Error, 'link'):
            self.m.reset('nco')
        self.assertEqual((outside / 'keep').read_text(), 'important')

    def test_case_insensitive_game_directories(self):
        (self.root / 'maps/campaign/SWARM').mkdir(parents=True)
        m = Manager(self.root)
        m.apply(self.archive('hots'), 'hots')
        self.assertTrue((self.root / 'maps/campaign/SWARM/mission.SC2Map').is_file())
        self.assertFalse((self.root / 'Maps').exists())

    def test_cli_and_persisted_location(self):
        with patch.dict(os.environ, {'XDG_CONFIG_HOME': self.tmp.name}):
            with contextlib.redirect_stdout(io.StringIO()) as out:
                self.assertEqual(main(['dir', str(self.root)]), 0)
                self.assertEqual(main(['apply', 'wol', str(self.archive())]), 0)
                self.assertEqual(main(['list']), 0)
                self.assertIn('title=Test wol', out.getvalue())
                self.assertEqual(locations.resolve(), self.root)
                self.assertEqual(main(['dir']), 0)
                self.assertEqual(main(['reset', 'wol']), 0)
            self.assertEqual(dict(self.m.list())['wol']['title'], 'Default')
            with contextlib.redirect_stdout(io.StringIO()) as out, self.assertRaises(SystemExit) as exit:
                main(['-h'])
            self.assertEqual(exit.exception.code, 0)
            self.assertIn('{list,apply,reset,dir}', out.getvalue())

    def test_list_displays_all_metadata_fields(self):
        text = ('title=My campaign\ncampaign=WoL\nversion=1.2\n'
                'author=Alice & Bob\ndesc=A=B\ntemplate=custom\nwebsite=\n')
        self.m.apply(self.archive(extra={'metadata.txt': text}), 'wol')
        with patch('sc2ccm.locations.resolve', return_value=self.root):
            with contextlib.redirect_stdout(io.StringIO()) as out:
                self.assertEqual(main(['list']), 0)
        self.assertEqual(out.getvalue(),
                         'wol:\n' + ''.join(f'  {line}\n' for line in text.splitlines())
                         + 'hots:\n  title=Default\nlotv:\n  title=Default\nnco:\n  title=Default\n')

    def test_discovery_and_ambiguous_installations(self):
        home = Path(self.tmp.name) / 'home'
        for prefix in ('battlenet', 'other'):
            install = home / 'Games' / prefix / 'drive_c/Program Files (x86)/StarCraft II'
            install.mkdir(parents=True)
            (install / 'StarCraft II.exe').touch()
        self.assertEqual(len(locations.discover(home)), 2)
        with patch('sc2ccm.locations.discover', return_value=locations.discover(home)), patch.dict(os.environ, {'XDG_CONFIG_HOME': str(home)}):
            with self.assertRaisesRegex(Error, 'Multiple'):
                locations.resolve()


if __name__ == '__main__':
    unittest.main()
