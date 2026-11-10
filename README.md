# sc2-campaigns

A standalone Linux command-line tool for StarCraft II campaign mods. Apply a CCM
ZIP, see the mod active on each campaign, or reset a campaign to Blizzard's maps.
The campaign names are `wol`, `hots`, `lotv`, and `nco`.

Requires Python 3.10+ at runtime. No Wine, .NET, original CCM installation, or
Python third-party runtime dependencies are required by the tool. Running SC2
itself on Linux still requires your existing game setup.

## Run from this checkout

```sh
python -m sc2_campaigns config --discover
python -m sc2_campaigns config --sc2-dir '/path/to/StarCraft II'
python -m sc2_campaigns status
python -m sc2_campaigns apply '/path/to/mod.zip' wol
python -m sc2_campaigns reset wol
```

After installing the package, replace `python -m sc2_campaigns` with
`sc2-campaigns`. Close SC2 before applying or resetting campaigns.

`config --discover` lists candidates without saving. Automatic discovery searches
common Wine, Lutris, Bottles, and Steam Proton prefixes under your home directory,
including `~/Games/*`, as well as `$WINEPREFIX`. Custom Steam libraries and game
folders outside these locations should be set manually. If multiple installations
are found, select one explicitly.

Location precedence is `--sc2-dir PATH`, then `$SC2_DIR`, then the saved location,
then automatic discovery. Configuration is stored in
`$XDG_CONFIG_HOME/sc2-campaigns/config.json` (default `~/.config/sc2-campaigns/config.json`).
A saved location is validated each time; a missing installation produces an error.
Every command accepts a temporary override:

```sh
sc2-campaigns status --sc2-dir '/another/StarCraft II' --json
```

## ZIP compatibility and reset behavior

ZIPs must contain CCM `metadata.txt` with a `title` and matching `campaign`.
Single wrapper directories, packed `.SC2Map` files, unpacked `.SC2Map` folders,
and packed or unpacked `.SC2Mod` dependencies are supported. Metadata values may
contain `=`. When there are several campaign metadata files, exactly one must
match the selected campaign. Archives without metadata or with ambiguous matching
metadata are rejected before changing active files.

| Campaign | Active map location inside SC2 |
| --- | --- |
| `wol` | `Maps/Campaign/`, excluding the other campaign folders |
| `hots` | `Maps/Campaign/swarm/`, including `evolution/` |
| `lotv` | `Maps/Campaign/void/` and `Maps/Campaign/voidprologue/` |
| `nco` | `Maps/Campaign/nova/` |

Applying replaces the selected campaign's existing loose overrides. Reset removes
those overrides, including mods previously installed by CCM. The original maps
remain in Blizzard's game archives; no default map download or backup is needed.
WoL operations preserve the other three campaigns and LotV prologue. Saves, banks,
accounts, Blizzard archives, and `Maps/CustomCampaigns` are never targeted.

Dependencies are flattened into `Mods/`, as in CCM. Reset leaves these shared
`.SC2Mod` dependencies in place. Applying can replace an existing dependency with
the same name, including switching between a file and folder. The tool rejects
incompatible versions needed by another campaign applied with this tool; it cannot
infer dependency ownership for mods installed by another manager. Use one manager
at a time.

`status` reads the live installed `metadata.txt` files, including existing CCM
installs. Loose overrides without metadata are reported as `unknown`, rather than
incorrectly claiming the campaign is default. Status identifies the installed mod;
it does not verify every map's contents or whether SC2 can launch that mod.

Changes use a lock, staging, a journal, and temporary backups inside the game
folder's `.sc2-campaigns/` directory. A normal failure rolls back automatically.
After a killed process, the next `apply` or `reset` recovers the previous state
before starting. Do not delete `.sc2-campaigns/` during an interrupted operation.
ZIP path traversal, links, special files, case collisions, and writes through
existing symlinks are rejected. This protects file placement; it does not audit
mod content. Interrupted staging directories may be removed after recovery.

## Local Arch package

The packaging is prepared for a future AUR release; nothing is published and there
is no remote configured. Create a local source archive, checksum, and `.SRCINFO`:

```sh
./scripts/prepare-package
cd packaging
makepkg -s
```

`makepkg -s` needs the usual Arch build tools and installs declared build
dependencies if missing. It runs the tests and creates a local `.pkg.tar.zst`.
Install it yourself with `sudo pacman -U ./sc2-campaigns-*.pkg.tar.zst` when desired.

Before a future AUR submission, assign a project URL, host a versioned source
archive, and replace the local `source` entry with that URL and its checksum.
The current PKGBUILD intentionally uses a local archive so it builds without
publishing the project. Do not submit this local-source recipe as-is.

## Development

```sh
python -m unittest discover -s tests -v
```

Tests use disposable fake installations. See [the behavior notes](docs/ccm-behavior.md)
for the upstream reference, file placement rules, and deliberate differences.
This is an independent CLI; it is not the official CCM. Original attribution and
permission notice are retained in `LICENSE.upstream`.
