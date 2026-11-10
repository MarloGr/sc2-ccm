import contextlib
import io
import json
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
import zipfile

from sc2_campaigns.core import Error, Manager, atomic_json
from sc2_campaigns.__main__ import main
from sc2_campaigns import locations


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
        self.assertEqual([r['status'] for r in self.m.status()], ['modded'] * 4)
        for campaign in ('wol', 'hots', 'lotv', 'nco'):
            self.m.reset(campaign)
            rows = {r['campaign']: r for r in self.m.status()}
            self.assertEqual(rows[campaign]['status'], 'default')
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

    def test_dependencies_file_directory_and_shared_conflict(self):
        self.m.apply(self.archive(extra={'deps/shared.SC2Mod': 'one', 'other.SC2Mod/data': 'two'}), 'wol')
        self.assertEqual((self.m.mods / 'shared.SC2Mod').read_text(), 'one')
        self.assertFalse((self.m.base / 'deps/shared.SC2Mod').exists())
        with self.assertRaisesRegex(Error, 'conflicts'):
            self.m.apply(self.archive('hots', {'shared.SC2Mod': 'different'}), 'hots')
        self.assertEqual(self.m.status()[1]['status'], 'default')
        self.m.apply(self.archive('hots', {'shared.SC2Mod': 'one'}), 'hots')
        self.m.reset('wol')
        self.assertTrue((self.m.mods / 'shared.SC2Mod').exists())
        self.assertEqual(self.m.status()[1]['status'], 'modded')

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
        rows = self.m.status()
        self.assertEqual(rows[0]['status'], 'unknown')
        self.assertEqual(rows[2]['title'], 'Existing CCM')
        self.m.reset('wol')
        self.assertTrue((target / 'metadata.txt').is_file())

    def test_failure_rolls_back_maps_and_dependencies(self):
        self.m.apply(self.archive(extra={'dep.SC2Mod': 'old'}), 'wol')
        original = Path.replace
        fired = False

        def fail_manifest(path, dst):
            nonlocal fired
            if path.name == 'manifest.json' and not fired:
                fired = True
                raise OSError('injected failure')
            return original(path, dst)

        with patch.object(Path, 'replace', fail_manifest), self.assertRaisesRegex(OSError, 'injected'):
            self.m.apply(self.archive(extra={'dep.SC2Mod': 'new', 'new.SC2Map': 'new'}, name='second.zip'), 'wol')
        self.assertEqual((self.m.mods / 'dep.SC2Mod').read_text(), 'old')
        self.assertFalse((self.m.base / 'new.SC2Map').exists())
        self.assertEqual(self.m.status()[0]['status'], 'modded')

    def test_recover_interrupted_transaction(self):
        self.m.apply(self.archive(), 'wol')
        backup = self.m.state / 'backup'
        backup.mkdir()
        path = self.m.base / 'mission.SC2Map'
        path.replace(backup / '0')
        path.write_text('partial replacement')
        atomic_json(self.m.state / 'journal.json', [{'path': 'Maps/Campaign/mission.SC2Map', 'index': 0, 'existed': True}])
        with self.assertRaisesRegex(Error, 'Interrupted'):
            self.m.status()
        with self.m.locked():
            self.assertEqual(path.read_text(), 'new mission')
        self.assertFalse((self.m.state / 'journal.json').exists())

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
        with patch.dict(os.environ, {'XDG_CONFIG_HOME': self.tmp.name, 'SC2_DIR': ''}):
            with contextlib.redirect_stdout(io.StringIO()) as out:
                self.assertEqual(main(['config', '--sc2-dir', str(self.root)]), 0)
                self.assertEqual(main(['apply', str(self.archive()), 'wol']), 0)
            with contextlib.redirect_stdout(io.StringIO()) as out:
                self.assertEqual(main(['status', '--json']), 0)
                self.assertEqual(json.loads(out.getvalue())['campaigns'][0]['status'], 'modded')
            self.assertEqual(locations.saved_location(), self.root)
            with contextlib.redirect_stdout(io.StringIO()):
                self.assertEqual(main(['--sc2-dir', str(self.root), 'reset', 'wol']), 0)

    def test_discovery_and_ambiguous_installations(self):
        home = Path(self.tmp.name) / 'home'
        for prefix in ('battlenet', 'other'):
            install = home / 'Games' / prefix / 'drive_c/Program Files (x86)/StarCraft II'
            install.mkdir(parents=True)
            (install / 'StarCraft II.exe').touch()
        self.assertEqual(len(locations.discover(home)), 2)
        with patch('sc2_campaigns.locations.discover', return_value=locations.discover(home)), patch('sc2_campaigns.locations.saved_location', return_value=None), patch.dict(os.environ, {'SC2_DIR': ''}):
            with self.assertRaisesRegex(Error, 'Multiple'):
                locations.resolve()


if __name__ == '__main__':
    unittest.main()
