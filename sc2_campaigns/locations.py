"""Bounded discovery of common Wine/Proton installations and XDG config."""
import os
from pathlib import Path
from .core import Error, atomic_json, child


def config_path():
    return Path(os.environ.get('XDG_CONFIG_HOME', Path.home() / '.config')) / 'sc2-campaigns' / 'config.json'


def validate(value):
    p = Path(value).expanduser().resolve()
    if not p.is_dir() or not child(p, 'StarCraft II.exe').is_file():
        raise Error(f'Not a StarCraft II installation: {p} (select the folder containing StarCraft II.exe)')
    return p


def discover(home=None):
    home = Path.home() if home is None else Path(home)
    candidates = set()
    prefixes = {home / '.wine'}
    if os.environ.get('WINEPREFIX'):
        prefixes.add(Path(os.environ['WINEPREFIX']).expanduser())
    patterns = (
        'Games/*', 'Games/*/prefix', 'Games/*/pfx',
        '.local/share/lutris/prefixes/*',
        '.local/share/bottles/bottles/*',
        '.var/app/com.usebottles.bottles/data/bottles/bottles/*',
        '.steam/steam/steamapps/compatdata/*/pfx',
        '.local/share/Steam/steamapps/compatdata/*/pfx',
        '.var/app/com.valvesoftware.Steam/data/Steam/steamapps/compatdata/*/pfx',
    )
    for pattern in patterns:
        prefixes.update(home.glob(pattern))
    for prefix in prefixes:
        for parent in ('drive_c/Program Files (x86)', 'drive_c/Program Files', 'drive_c/Games'):
            location = prefix / parent / 'StarCraft II'
            if location.is_dir() and child(location, 'StarCraft II.exe').is_file():
                candidates.add(location.resolve())
    for location in (home / 'Games/StarCraft II', home / 'StarCraft II'):
        if location.is_dir() and child(location, 'StarCraft II.exe').is_file():
            candidates.add(location.resolve())
    return sorted(candidates)


def saved_location():
    import json
    p = config_path()
    if not p.exists():
        return None
    try:
        value = json.loads(p.read_text())['sc2_dir']
        if not isinstance(value, str):
            raise ValueError('sc2_dir must be a string')
        return validate(value)
    except (KeyError, ValueError) as e:
        raise Error(f'Invalid config {p}: {e}') from e


def resolve(override=None):
    if override:
        return validate(override)
    if os.environ.get('SC2_DIR'):
        return validate(os.environ['SC2_DIR'])
    saved = saved_location()
    if saved:
        return saved
    found = discover()
    if len(found) == 1:
        return found[0]
    if found:
        raise Error('Multiple SC2 installations found; select one with config --sc2-dir PATH:\n' + '\n'.join(map(str, found)))
    raise Error('No SC2 installation found. Run sc2-campaigns config --sc2-dir PATH.')


def save(value):
    location = validate(value)
    p = config_path()
    p.parent.mkdir(parents=True, exist_ok=True)
    atomic_json(p, {'sc2_dir': str(location)})
    return location
