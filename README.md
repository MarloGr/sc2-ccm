# sc2ccm

A native Linux terminal manager for StarCraft II custom campaigns, written in
Rust. It works with StarCraft II installations under Wine and Proton.

## Terminal interface

Open `sc2ccm` in a terminal. If the installation picker opens, navigate to the
folder containing `StarCraft II.exe` and press `i` to use it. Press `Tab` to cycle
through detected installations, or `:` to enter a path.

Each Blizzard campaign has its own column and mod list. Use `h`/`l`, the left
and right arrows, or `Tab` to switch campaigns. Use `j`/`k` or the up and down
arrows to move within the selected campaign's list. Titles wrap across lines, and
the applied entry appears in green with a trailing `*`. As the terminal narrows,
other columns collapse to their campaign names first.

1. Press `i` to open the import browser. Highlight a ZIP or unpacked campaign folder
   and press `i` to import it. Press `Space` to mark multiple items, or `I` to
   import the folder you are currently browsing. Press `:` to enter a path.
2. Highlight a package in the library and press `Enter`, then confirm to make it
   active. Close StarCraft II before switching campaigns.
3. Select **Default** and confirm to restore the Blizzard campaign. To remove a
   package from the library, highlight it and press `d`. The active campaign stays
   installed until you switch or restore it.

Press `/` to filter packages, `s` to change installations, `r` to rescan the library,
`!` to view any entries that failed to load, `?` for keys, and `q` to quit.

## Library and installation

The library lives in `Maps/CustomCampaigns` in the selected installation. The
manager reads existing CCM package folders and ZIPs from this directory. Importing
a ZIP extracts a reusable copy into the library. Importing a directory copies it.
Importing again with the same filename creates a separate numbered entry. Shared
dependencies already moved by the original CCM remain available in the game's
`Mods/` directory.

Packages require a CCM `metadata.txt` with a title and supported campaign.
Wrapper folders and packed or unpacked SC2 assets are supported. Applying a package
uses the directory containing `metadata.txt` as the map payload and installs
`.SC2Mod` dependencies by basename. A dependency with the same name is replaced.
Restoring a campaign leaves dependencies installed.

| Campaign | Map overrides inside SC2 |
| --- | --- |
| `wol` | `Maps/Campaign/`, excluding the other campaign folders |
| `hots` | `Maps/Campaign/swarm/`, including `evolution/` |
| `lotv` | `Maps/Campaign/void/` and `Maps/Campaign/voidprologue/` |
| `nco` | `Maps/Campaign/nova/` |

The manager writes loose overrides. StarCraft II loads the bundled maps when the
overrides are removed. The installation lock serializes changes, and a failed
file replacement rolls back on ordinary errors. A forced termination during a
switch can require manual recovery from the stage and backups under `.sc2ccm/`
in the game directory.

## Command line

```sh
sc2ccm dir '/path/to/StarCraft II'
sc2ccm import '/path/to/package.zip' '/path/to/unpacked campaign'
sc2ccm library
sc2ccm activate 'package'
sc2ccm list
sc2ccm reset wol
sc2ccm remove 'package'
sc2ccm apply wol '/path/to/package.zip'
sc2ccm --help
```

`activate` and `remove` take the package name from `sc2ccm library`.
`apply` applies a ZIP or folder directly. `list` prints all metadata fields for
each active campaign. Loose overrides without metadata are shown as **Unknown
loose overrides**.

`dir` shows the saved or automatically detected installation. The manager reads the
existing configuration from `$XDG_CONFIG_HOME/sc2ccm/dir` or
`~/.config/sc2ccm/dir`. Discovery covers common Wine, Lutris, Bottles, and Steam
Proton locations, including `~/Games` and `$WINEPREFIX`.

## Build and package

```sh
cargo run --locked
cargo test --locked
./scripts/prepare-package
cd packaging
makepkg -s
```

Install the locally built package with `sudo pacman -U ./sc2ccm-*.pkg.tar.zst`.
The PKGBUILD currently uses a generated local tarball. AUR publication needs a
project URL and a hosted release archive. Arch package updates handle application
updates.

See the [CCM behavior notes](docs/ccm-behavior.md) and
[upstream notice](LICENSE.upstream).
