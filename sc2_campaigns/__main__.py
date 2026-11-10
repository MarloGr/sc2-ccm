import argparse
import json
import sys
import zipfile
from . import __version__
from .core import CAMPAIGNS, Error, Manager
from . import locations


def parser():
    p = argparse.ArgumentParser(prog='sc2-campaigns', description='Apply CCM ZIPs, show active mods, and reset SC2 campaigns.')
    p.add_argument('--version', action='version', version=__version__)
    p.add_argument('--sc2-dir', help='SC2 installation folder (overrides config and discovery)')
    sub = p.add_subparsers(dest='command', required=True)
    apply = sub.add_parser('apply', help='apply one CCM ZIP to a campaign')
    apply.add_argument('zip', help='path to a CCM campaign ZIP')
    apply.add_argument('campaign', choices=CAMPAIGNS)
    reset = sub.add_parser('reset', help='remove loose overrides and use the bundled Blizzard campaign')
    reset.add_argument('campaign', choices=CAMPAIGNS)
    status = sub.add_parser('status', help='show mods currently applied to all four campaigns')
    status.add_argument('--json', action='store_true', help='machine-readable status')
    config = sub.add_parser('config', help='show or save the SC2 installation location')
    config.add_argument('--discover', action='store_true', help='list discovered installations without saving')
    for command in (apply, reset, status, config):
        command.add_argument('--sc2-dir', default=argparse.SUPPRESS, help='SC2 installation folder; config saves this path')
    return p


def main(argv=None):
    args = parser().parse_args(argv)
    try:
        if args.command == 'config':
            if args.discover:
                print('\n'.join(map(str, locations.discover())) or 'No SC2 installations found.')
            elif args.sc2_dir:
                print(f'Saved SC2 location: {locations.save(args.sc2_dir)}')
            else:
                print(locations.resolve())
            return 0
        root = locations.resolve(args.sc2_dir)
        manager = Manager(root)
        if args.command == 'status':
            rows = manager.status()
            if args.json:
                print(json.dumps({'sc2_dir': str(root), 'campaigns': rows}, indent=2))
            else:
                print(f'SC2: {root}')
                for row in rows:
                    extra = ' · '.join(v for v in (row['title'], row['version'], row['author']) if v)
                    print(f"{row['campaign']:<5} {row['status']:<8} {extra}")
        elif args.command == 'apply':
            info = manager.apply(args.zip, args.campaign)
            print(f"Applied {info['title']} to {args.campaign}.")
        else:
            manager.reset(args.campaign)
            print(f'Reset {args.campaign} to default.')
        return 0
    except (Error, OSError, ValueError, zipfile.BadZipFile, RuntimeError, UnicodeError) as e:
        print(f'sc2-campaigns: {e}', file=sys.stderr)
        return 1
    except KeyboardInterrupt:
        print('sc2-campaigns: interrupted', file=sys.stderr)
        return 130


if __name__ == '__main__':
    sys.exit(main())
