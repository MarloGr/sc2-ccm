# sc2ccm

A small Linux CLI for StarCraft II custom campaigns. Python 3.10+, standard library
only. Independent of the official CCM; no Wine or .NET needed by this tool.

```sh
sc2ccm list
sc2ccm apply wol /path/to/mod.zip
sc2ccm reset wol
sc2ccm dir
sc2ccm dir '/path/to/StarCraft II'
sc2ccm -h
```

Campaigns: `wol`, `hots`, `lotv`, `nco`. `apply CAMPAIGN ZIP` replaces the selected
campaign's loose map overrides. `reset CAMPAIGN` removes them, exposing Blizzard's
bundled maps again. Close SC2 before applying or resetting.

`list` shows every field from the active `metadata.txt` under each campaign,
including title, author, description, version, and any custom fields. It also
recognizes mods installed by the original CCM.
Overrides without metadata appear as `Unknown loose overrides`.

`dir` shows the saved or automatically discovered install folder. `dir PATH` saves
the folder containing `StarCraft II.exe` in `~/.config/sc2ccm/dir` (or under
`$XDG_CONFIG_HOME`). Discovery checks common Wine, Lutris, Bottles, and Steam Proton
locations, including `~/Games/*` and `$WINEPREFIX`. If it finds multiple installs,
it lists them so you can select one with `dir PATH`.

ZIPs need a CCM `metadata.txt` containing `title` and a matching `campaign`.
Wrapper folders and packed/unpacked SC2 maps and dependencies are supported.

| Campaign | Map overrides inside SC2 |
| --- | --- |
| `wol` | `Maps/Campaign/`, excluding the other campaign folders |
| `hots` | `Maps/Campaign/swarm/`, including `evolution/` |
| `lotv` | `Maps/Campaign/void/` and `Maps/Campaign/voidprologue/` |
| `nco` | `Maps/Campaign/nova/` |

Dependencies go into `Mods/` by basename. Like CCM, applying replaces dependencies
with the same name; reset leaves shared dependencies in place. Saves, banks,
Blizzard archives, and `Maps/CustomCampaigns` are not targeted.

The implementation stages files, blocks concurrent changes, rejects unsafe ZIP
paths and links, and rolls back ordinary failures. It has no mod library,
dependency ownership database, or automatic recovery after a killed process.
Temporary files and backups live under `.sc2ccm/` in the game folder; retain them
for manual recovery if a process is killed during a change.

## Run or build locally

From this checkout, use `python -m sc2ccm` in place of `sc2ccm`.

```sh
python -m unittest discover -s tests -v
./scripts/prepare-package
cd packaging
makepkg -s
```

This creates a local Arch package. Install it with
`sudo pacman -U ./sc2ccm-*.pkg.tar.zst` when desired. Before a future AUR submission,
set the project URL and replace the local source archive in `PKGBUILD` with a
hosted release URL and checksum. Nothing is published by these commands.

See [CCM behavior notes](docs/ccm-behavior.md) and `LICENSE.upstream` for attribution.
