# sc2ccm

A native Linux terminal manager for StarCraft II custom campaigns, written in
Rust. It works with StarCraft II installations under Wine and Proton.

## Terminal interface

Run `sc2ccm` to open the manager below the command in your terminal. The
**Campaigns** list shows the active mod's title and version next to each
Blizzard campaign. The details below show the selected campaign's author,
version, and library mod count. The **Mods** list shows the highlighted mod's
author and version above its description.

- Use the up and down arrows or `k` and `j` to move. Both lists wrap at the ends.
- Press Right, `l`, Enter, or Space to open the campaign's **Mods** list.
- Press Enter or Space to activate the selected mod. Select **Default** to
  restore the Blizzard campaign. `[*]` marks the active entry. Close
  StarCraft II before switching campaigns.
- Press `D` or Delete to stage removal of the selected mod. The row shifts
  right and turns red, and its description reads **Confirm deletion?**. Press
  `D`, Delete, Enter, or Space to remove its library files. Moving to another
  row cancels the staged deletion.
- Press Left, `h`, or Esc to return from **Mods** to **Campaigns**. Press `q` or
  `Q` from either list to quit.
- Press `r` to refresh the library, `s` to find the game executable, or `i` to
  import a ZIP. The two pickers use `fzf` to search your
  home, current and game directories, and common mount locations. A failed
  selection shows the error and keeps the search open.
- Press `?` to show the controls.

Import ZIPs from the terminal with `sc2ccm -i '/path/to/mod.zip'`.
Imported mods appear in the library and can be activated separately.

## Library and installation

The library lives in `Maps/CustomCampaigns` in the selected installation. The
manager reads existing CCM package folders and ZIPs from this directory. Importing
a ZIP extracts a reusable copy into the library. Importing a directory copies it.
Imports with identical metadata are rejected, even if the package names or the
order of metadata fields differ. Different mods with the same filename receive
numbered library entries. Shared dependencies moved by the original CCM remain
available in the game's `Mods/` directory.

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
sc2ccm --source '/path/to/StarCraft II'
sc2ccm -i '/path/to/package.zip' '/path/to/unpacked campaign'
sc2ccm -L
sc2ccm -a 'package'
sc2ccm -l
sc2ccm -r wol
sc2ccm -r
sc2ccm --delete 'package'
sc2ccm --import --apply '/path/to/package.zip'
sc2ccm -h
```

`--apply` and `--delete` take the library name from `sc2ccm -L`.
Deleting a library entry leaves its active overrides installed until the
campaign is switched or restored. Combine `--import` and `--apply` to import and
apply a single ZIP or folder. Use `-l` and `-L` together or add them to an
operation to list the resulting state. Loose overrides without metadata are
listed as **Unknown loose overrides**.

`-s` or `--source` shows the saved or automatically detected installation.
To set it, provide `StarCraft II.exe` or its installation folder. The source
picker also recognizes game binaries in `Versions` and switchers in
`Support` or `Support64`. Use `-d` or `--delete` with a library name to delete
a mod.

The manager reads `$XDG_CONFIG_HOME/sc2ccm/dir` or `~/.config/sc2ccm/dir` and
continues discovery if the saved installation has moved. Discovery checks the
current directory, `$WINEPREFIX`, common launcher prefixes, and the StarCraft II
installation path recorded in their Wine registry.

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
