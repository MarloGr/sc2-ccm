import argparse
import sys
import zipfile
from .core import CAMPAIGNS, Error, Manager
from . import locations


def main(argv=None):
    parser = argparse.ArgumentParser(prog='sc2ccm', description='Manage StarCraft II custom campaigns.')
    commands = parser.add_subparsers(dest='command', required=True)
    commands.add_parser('list', help='show all metadata for each applied campaign mod')
    apply = commands.add_parser('apply', help='apply a CCM ZIP to a campaign')
    apply.add_argument('campaign', choices=CAMPAIGNS)
    apply.add_argument('zip', metavar='ZIP')
    reset = commands.add_parser('reset', help='reset a campaign to default')
    reset.add_argument('campaign', choices=CAMPAIGNS)
    directory = commands.add_parser('dir', help='show, discover, or set the SC2 directory')
    directory.add_argument('path', nargs='?', metavar='PATH', help='save the folder containing StarCraft II.exe')
    args = parser.parse_args(argv)
    try:
        if args.command == 'dir':
            print(locations.save(args.path) if args.path else locations.resolve())
        else:
            manager = Manager(locations.resolve())
            if args.command == 'list':
                for campaign, info in manager.list():
                    print(f'{campaign}:')
                    for key, value in info.items():
                        print(f'  {key}={value}')
            elif args.command == 'apply':
                info = manager.apply(args.zip, args.campaign)
                print(f"Applied {info['title']} to {args.campaign}.")
            else:
                manager.reset(args.campaign)
                print(f'Reset {args.campaign} to default.')
        return 0
    except (Error, OSError, ValueError, zipfile.BadZipFile, RuntimeError) as e:
        print(f'sc2ccm: {e}', file=sys.stderr)
        return 1
    except KeyboardInterrupt:
        return 130


if __name__ == '__main__':
    sys.exit(main())
