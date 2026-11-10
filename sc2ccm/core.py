"""CCM ZIP placement: loose maps override Blizzard's bundled campaigns."""
from contextlib import contextmanager
import fcntl
import os
from pathlib import Path
import shutil
import stat
import tempfile
import zipfile

CAMPAIGNS = ('wol', 'hots', 'lotv', 'nco')
RESERVED = {'swarm', 'void', 'voidprologue', 'nova'}


class Error(Exception):
    pass


def child(parent, name):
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
    if path.is_dir():
        shutil.rmtree(path)
    else:
        path.unlink(missing_ok=True)


def metadata(path):
    values = {}
    for line in path.read_text(encoding='utf-8-sig').splitlines():
        key, sep, value = line.partition('=')
        if sep:
            values[key.strip().lower()] = value.strip()
    return values


def campaign_name(value):
    for name, terms in [('wol', ('wings', 'liberty', 'wol')), ('hots', ('heart', 'swarm', 'hots')),
                        ('lotv', ('legacy', 'void', 'lotv')), ('nco', ('nova', 'covert', 'ops', 'nco'))]:
        if any(term in value.lower() for term in terms):
            return name
    return None


def extract(archive, dest):
    with zipfile.ZipFile(archive) as z:
        members = z.infolist()
        if len(members) > 150000 or sum(i.file_size for i in members) > 32 * 1024**3:
            raise Error('ZIP exceeds 150,000 entries or 32 GiB expanded size.')
        seen = {}
        for info in members:
            name = info.filename.replace('\\', '/')
            parts = name.rstrip('/').split('/')
            if name.startswith('/') or any(p in ('', '.', '..') or ':' in p for p in parts):
                raise Error(f'Unsafe ZIP path: {info.filename!r}')
            if stat.S_IFMT(info.external_attr >> 16) not in (0, stat.S_IFREG, stat.S_IFDIR):
                raise Error(f'ZIP contains a link or special file: {name}')
            is_dir = name.endswith('/')
            for end in range(1, len(parts) + 1):
                actual = '/'.join(parts[:end])
                kind = 'dir' if end < len(parts) or is_dir else 'file'
                previous = seen.get(actual.casefold())
                if previous and (previous != (actual, 'dir') or kind != 'dir'):
                    raise Error(f'Duplicate or case-conflicting ZIP path: {name}')
                seen[actual.casefold()] = (actual, kind)
            target = dest.joinpath(*parts)
            if is_dir:
                target.mkdir(parents=True, exist_ok=True)
            else:
                target.parent.mkdir(parents=True, exist_ok=True)
                with z.open(info) as src, target.open('wb') as out:
                    shutil.copyfileobj(src, out)


def outside_asset(path, root):
    return not any(p.lower().endswith(('.sc2map', '.sc2mod')) for p in path.relative_to(root).parts[:-1])


def package(root, campaign):
    candidates = []
    for p in root.rglob('*'):
        if p.name.lower() == 'metadata.txt' and p.is_file() and outside_asset(p, root):
            info = metadata(p)
            if campaign_name(info.get('campaign', '')) == campaign:
                candidates.append((p.parent, info))
    if len(candidates) != 1 or not candidates[0][1].get('title'):
        raise Error(f'ZIP needs exactly one metadata.txt with a title and campaign={campaign}.')
    return candidates[0]


class Manager:
    def __init__(self, root):
        self.root = Path(root).expanduser().resolve()
        if not self.root.is_dir() or not child(self.root, 'StarCraft II.exe').is_file():
            raise Error(f'Not a StarCraft II installation: {self.root}')
        self.maps = child(self.root, 'Maps')
        self.base = child(self.maps, 'Campaign')
        self.mods = child(self.root, 'Mods')
        self.state = self.root / '.sc2ccm'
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

    def list(self):
        rows = []
        for campaign in CAMPAIGNS:
            paths = self.owned(campaign)
            for p in paths:
                safe_tree(p)
            meta = child(self.target(campaign), 'metadata.txt')
            info = metadata(meta) if meta.is_file() else {}
            files = any(p.is_file() or any(f.is_file() for f in p.rglob('*')) for p in paths)
            title = info.get('title', 'Unknown loose overrides' if files else 'Default')
            rows.append((campaign, ' '.join(v for v in (title, info.get('version', '')) if v)))
        return rows

    @contextmanager
    def staging(self):
        self.state.mkdir(exist_ok=True)
        lock = self.state / 'lock'
        if lock.is_symlink():
            raise Error(f'Refusing symbolic link: {lock}')
        with lock.open('a') as f:
            try:
                fcntl.flock(f, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except BlockingIOError:
                raise Error('Another sc2ccm command is using this installation.') from None
            with tempfile.TemporaryDirectory(prefix='stage-', dir=self.state) as tmp:
                yield Path(tmp)

    def replace(self, replacements, stage):
        # Preflight all destinations, then retain originals until every move succeeds.
        for dst, _ in replacements:
            safe_tree(dst)
            for parent in dst.parents:
                if parent == self.root:
                    break
                if parent.is_symlink():
                    raise Error(f'Refusing symbolic link: {parent}')
        backup = stage / 'backup'
        backup.mkdir()
        moved, installed = [], []
        try:
            for i, (dst, src) in enumerate(replacements):
                if dst.exists():
                    original = backup / str(i)
                    dst.replace(original)
                    moved.append((original, dst))
                if src is not None:
                    dst.parent.mkdir(parents=True, exist_ok=True)
                    src.replace(dst)
                    installed.append(dst)
        except BaseException:
            try:
                for dst in reversed(installed):
                    remove(dst)
                for original, dst in reversed(moved):
                    original.replace(dst)
            except BaseException as error:
                recovery = stage.with_name('recovery-' + stage.name)
                stage.rename(recovery)
                raise Error(f'Rollback failed; originals retained in {recovery}/backup: {error}') from error
            raise

    def reset(self, campaign):
        with self.staging() as stage:
            self.replace([(p, None) for p in self.owned(campaign)], stage)

    def apply(self, archive, campaign):
        with self.staging() as stage:
            unpacked = stage / 'unpacked'
            extract(archive, unpacked)
            source, info = package(unpacked, campaign)
            deps = stage / 'deps'
            deps.mkdir()
            for p in sorted(unpacked.rglob('*')):
                if p.name.lower().endswith('.sc2mod') and outside_asset(p, unpacked):
                    dest = child(deps, p.name)
                    if dest.exists():
                        raise Error(f'Duplicate dependency name: {p.name}')
                    p.replace(dest)
            if campaign == 'wol' and any(p.name.lower() in RESERVED for p in source.iterdir()):
                raise Error('WoL package contains folders belonging to another campaign.')
            old = self.owned(campaign)
            if campaign == 'wol':
                replacements = [(p, None) for p in old if not child(source, p.name).exists()]
                replacements += [(child(self.base, p.name), p) for p in source.iterdir()]
            else:
                replacements = [(self.target(campaign), source)]
                if campaign == 'lotv':
                    prologues = [p for p in source.rglob('*') if p.is_dir() and p.name.lower() == 'voidprologue' and outside_asset(p, source)]
                    if len(prologues) > 1:
                        raise Error('Multiple voidprologue folders are ambiguous.')
                    prologue = stage / 'prologue'
                    if prologues:
                        shutil.copytree(prologues[0], prologue)
                    else:
                        prologue.mkdir()
                    replacements.append((child(self.base, 'voidprologue'), prologue))
            replacements += [(child(self.mods, p.name), p) for p in deps.iterdir()]
            self.replace(replacements, stage)
            return info
