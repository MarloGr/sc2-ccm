"""CCM-compatible placement and recoverable filesystem transactions."""
from contextlib import contextmanager
import fcntl
import hashlib
import json
import os
from pathlib import Path, PurePosixPath
import shutil
import stat
import tempfile
import zipfile

CAMPAIGNS = ('wol', 'hots', 'lotv', 'nco')
RESERVED = {'swarm', 'void', 'voidprologue', 'nova'}
STATE = '.sc2-campaigns'


class Error(Exception):
    """An actionable user-facing error."""


def child(parent, name):
    """Resolve Windows-style case insensitivity without ambiguous writes."""
    matches = [p for p in parent.iterdir() if p.name.casefold() == name.casefold()] if parent.is_dir() else []
    if len(matches) > 1:
        raise Error(f'Case-conflicting paths in {parent}: {name}')
    return matches[0] if matches else parent / name


def safe_tree(path):
    if path.is_symlink():
        raise Error(f'Refusing symbolic link: {path}')
    if path.is_dir():
        for base, dirs, files in os.walk(path, followlinks=False):
            for name in dirs + files:
                p = Path(base) / name
                if p.is_symlink() or not (p.is_dir() or p.is_file()):
                    raise Error(f'Refusing link or special file: {p}')


def remove(path):
    if path.is_dir() and not path.is_symlink():
        shutil.rmtree(path)
    else:
        path.unlink(missing_ok=True)


def atomic_json(path, value):
    temp = path.with_suffix('.tmp')
    with temp.open('w') as f:
        json.dump(value, f, indent=2)
        f.flush()
        os.fsync(f.fileno())
    temp.replace(path)


def metadata(path):
    values = {}
    for line in path.read_text(encoding='utf-8-sig').splitlines():
        key, sep, value = line.partition('=')
        if sep:
            values[key.strip().lower()] = value.strip()
    return values


def campaign_name(value):
    text = value.lower()
    for name, terms in [('wol', ('wings', 'liberty', 'wol')), ('hots', ('heart', 'swarm', 'hots')),
                        ('lotv', ('legacy', 'void', 'lotv')), ('nco', ('nova', 'covert', 'ops', 'nco'))]:
        if any(term in text for term in terms):
            return name
    return None


def extract(archive, dest):
    """Validate the complete ZIP before extracting any member."""
    with zipfile.ZipFile(archive) as z:
        members = z.infolist()
        if len(members) > 150000 or sum(i.file_size for i in members) > 32 * 1024**3:
            raise Error('ZIP exceeds 150,000 entries or 32 GiB expanded size.')
        seen = {}
        checked = []
        for info in members:
            name = info.filename.replace('\\', '/')
            parts = name.rstrip('/').split('/')
            if name.startswith('/') or any(p in ('', '.', '..') or ':' in p or '\x00' in p for p in parts):
                raise Error(f'Unsafe ZIP path: {info.filename!r}')
            mode = info.external_attr >> 16
            if stat.S_IFMT(mode) not in (0, stat.S_IFREG, stat.S_IFDIR):
                raise Error(f'ZIP contains a link or special file: {name}')
            is_dir = name.endswith('/')
            # Include implicit parents to catch Foo/a + foo/b on Linux.
            for end in range(1, len(parts) + 1):
                actual = '/'.join(parts[:end])
                key = actual.casefold()
                kind = 'dir' if end < len(parts) or is_dir else 'file'
                previous = seen.get(key)
                if previous and (previous != (actual, 'dir') or kind != 'dir'):
                    raise Error(f'Duplicate or case-conflicting ZIP path: {name}')
                seen[key] = (actual, kind)
            checked.append((info, parts, is_dir))
        for info, parts, is_dir in checked:
            target = dest.joinpath(*parts)
            if is_dir:
                target.mkdir(parents=True, exist_ok=True)
            else:
                target.parent.mkdir(parents=True, exist_ok=True)
                with z.open(info) as src, target.open('wb') as out:
                    shutil.copyfileobj(src, out)


def package(root, campaign):
    candidates = []
    for p in root.rglob('*'):
        if p.name.lower() == 'metadata.txt' and p.is_file():
            if any(x.lower().endswith(('.sc2map', '.sc2mod')) for x in p.relative_to(root).parts[:-1]):
                continue
            info = metadata(p)
            if campaign_name(info.get('campaign', '')) == campaign:
                candidates.append((p.parent, info))
    if len(candidates) != 1:
        raise Error(f'Expected one metadata.txt for {campaign}; found {len(candidates)}. ZIP must be a CCM campaign package.')
    source, info = candidates[0]
    if not info.get('title'):
        raise Error('metadata.txt must contain a nonempty title.')
    return source, info


def fingerprint(path):
    h = hashlib.sha256()
    if path.is_file():
        h.update(b'file\0')
        with path.open('rb') as f:
            for chunk in iter(lambda: f.read(1024 * 1024), b''):
                h.update(chunk)
    else:
        h.update(b'dir\0')
        for p in sorted(path.rglob('*')):
            h.update(p.relative_to(path).as_posix().encode())
            h.update(b'\0')
            if p.is_file():
                h.update(fingerprint(p).encode())
    return h.hexdigest()


class Manager:
    def __init__(self, root):
        self.root = Path(root).expanduser().resolve()
        if not self.root.is_dir() or not child(self.root, 'StarCraft II.exe').is_file():
            raise Error(f'Not a StarCraft II installation: {self.root} (expected StarCraft II.exe)')
        self.maps = child(self.root, 'Maps')
        self.base = child(self.maps, 'Campaign')
        self.mods = child(self.root, 'Mods')
        self.state = self.root / STATE
        for p in (self.maps, self.base, self.mods, self.state):
            if p.is_symlink() or (p.exists() and not p.is_dir()):
                raise Error(f'Expected a real directory: {p}')

    def target(self, campaign):
        return self.base if campaign == 'wol' else child(self.base, {'hots': 'swarm', 'lotv': 'void', 'nco': 'nova'}[campaign])

    def owned(self, campaign):
        if campaign == 'wol':
            return [p for p in self.base.iterdir() if p.name.lower() not in RESERVED] if self.base.exists() else []
        paths = [self.target(campaign)]
        if campaign == 'lotv':
            paths.append(child(self.base, 'voidprologue'))
        return [p for p in paths if p.exists() or p.is_symlink()]

    def status(self):
        if (self.state / 'journal.json').exists():
            raise Error('Interrupted operation detected. Run apply or reset to recover it first.')
        result = []
        for campaign in CAMPAIGNS:
            paths = self.owned(campaign)
            for p in paths:
                safe_tree(p)
            meta = child(self.target(campaign), 'metadata.txt')
            info = metadata(meta) if meta.is_file() else {}
            has_files = any(p.is_file() or (p.is_dir() and any(f.is_file() for f in p.rglob('*'))) for p in paths)
            result.append({'campaign': campaign, 'status': 'modded' if info else ('unknown' if has_files else 'default'),
                           'title': info.get('title', 'Unknown loose overrides' if has_files else 'Default Campaign'),
                           'version': info.get('version', ''), 'author': info.get('author', '')})
        return result

    @contextmanager
    def locked(self):
        self.state.mkdir(exist_ok=True)
        lock = self.state / 'lock'
        if lock.is_symlink():
            raise Error(f'Refusing symbolic link: {lock}')
        with lock.open('a') as f:
            try:
                fcntl.flock(f, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except BlockingIOError:
                raise Error('Another sc2-campaigns command is using this installation.') from None
            self.recover()
            yield

    def recover(self):
        journal = self.state / 'journal.json'
        if not journal.exists():
            return
        data = json.loads(journal.read_text())
        # Only our generated relative paths may be recovered.
        for item in reversed(data):
            relative = PurePosixPath(item['path'])
            if relative.is_absolute() or '..' in relative.parts or relative.parts[0] not in ('Maps', 'Mods', STATE, self.maps.name, self.mods.name):
                raise Error('Invalid recovery journal; manual inspection required.')
            dst = self.root / relative
            backup = self.state / 'backup' / str(item['index'])
            if backup.exists():
                remove(dst)
                dst.parent.mkdir(parents=True, exist_ok=True)
                backup.replace(dst)
            elif not item['existed']:
                remove(dst)
        journal.unlink()
        shutil.rmtree(self.state / 'backup', ignore_errors=True)

    def transaction(self, replacements):
        """Move originals aside, journal intent, then rename staged replacements."""
        if not replacements:
            return
        backup = self.state / 'backup'
        if backup.exists():
            shutil.rmtree(backup)
        backup.mkdir()
        journal = self.state / 'journal.json'
        records = []
        try:
            for index, (dst, src) in enumerate(replacements):
                safe_tree(dst)
                for ancestor in dst.parents:
                    if ancestor == self.root:
                        break
                    if ancestor.is_symlink():
                        raise Error(f'Refusing symbolic link: {ancestor}')
                existed = dst.exists()
                records.append({'path': dst.relative_to(self.root).as_posix(), 'index': index, 'existed': existed})
                atomic_json(journal, records)
                if existed:
                    dst.replace(backup / str(index))
                if src is not None:
                    dst.parent.mkdir(parents=True, exist_ok=True)
                    src.replace(dst)
            journal.unlink()  # Commit point: originals are no longer needed.
        except BaseException:
            self.recover()
            raise
        finally:
            if not journal.exists():
                shutil.rmtree(backup, ignore_errors=True)

    def reset(self, campaign):
        with self.locked():
            replacements = [(p, None) for p in self.owned(campaign)]
            manifest = self.state / f'{campaign}.json'
            if manifest.exists():
                replacements.append((manifest, None))
            self.transaction(replacements)

    def apply(self, archive, campaign):
        with self.locked():
            with tempfile.TemporaryDirectory(prefix='stage-', dir=self.state) as tmp:
                stage = Path(tmp)
                unpacked = stage / 'unpacked'
                extract(archive, unpacked)
                source, info = package(unpacked, campaign)
                # CCM flattens all .SC2Mod files and directories into Mods.
                dependencies = {}
                for p in sorted(unpacked.rglob('*')):
                    if not p.name.lower().endswith('.sc2mod'):
                        continue
                    if any(x.lower().endswith('.sc2mod') for x in p.relative_to(unpacked).parts[:-1]):
                        continue
                    key = p.name.casefold()
                    if key in dependencies:
                        raise Error(f'Duplicate dependency name: {p.name}')
                    dependencies[key] = p
                depstage = stage / 'deps'
                depstage.mkdir()
                for p in dependencies.values():
                    p.replace(depstage / p.name)
                payload = stage / 'payload'
                shutil.copytree(source, payload)
                if campaign == 'wol' and any(p.name.lower() in RESERVED for p in payload.iterdir()):
                    raise Error('WoL package contains reserved folders belonging to another campaign.')
                # Only the selected campaign and its special subfolders are replaced.
                replacements = [(p, None) for p in self.owned(campaign)]
                if campaign == 'wol':
                    old = {p.name.casefold(): p for p, _ in replacements}
                    replacements = [(p, None) for p, _ in replacements if not any(s.name.casefold() == p.name.casefold() for s in payload.iterdir())]
                    replacements += [(old.get(p.name.casefold(), self.base / p.name), p) for p in payload.iterdir()]
                else:
                    replacements = [(self.target(campaign), payload)]
                    if campaign == 'lotv':
                        prologues = [p for p in payload.rglob('*') if p.is_dir() and p.name.lower() == 'voidprologue'
                                     and not any(x.lower().endswith('.sc2map') for x in p.relative_to(payload).parts[:-1])]
                        if len(prologues) > 1:
                            raise Error('Multiple voidprologue folders are ambiguous.')
                        prologue = stage / 'prologue'
                        if prologues:
                            shutil.copytree(prologues[0], prologue)
                        else:
                            prologue.mkdir()
                        replacements.append((child(self.base, 'voidprologue'), prologue))
                hashes = {}
                for p in depstage.iterdir():
                    digest = fingerprint(p)
                    for other in CAMPAIGNS:
                        manifest = self.state / f'{other}.json'
                        if other != campaign and manifest.exists():
                            used = json.loads(manifest.read_text()).get('dependencies', {})
                            if p.name.casefold() in used and used[p.name.casefold()] != digest:
                                raise Error(f'{p.name} conflicts with the dependency used by {other}. Reset {other} first.')
                    replacements.append((child(self.mods, p.name), p))
                    hashes[p.name.casefold()] = digest
                manifest = stage / 'manifest.json'
                atomic_json(manifest, {'metadata': info, 'dependencies': hashes})
                replacements.append((self.state / f'{campaign}.json', manifest))
                # Preflight every destination before touching any active file.
                for dst, _ in replacements:
                    safe_tree(dst)
                self.transaction(replacements)
                return info
