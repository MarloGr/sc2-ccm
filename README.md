# sc2ccm

An unofficial Linux implementation of the original StarCraft II Custom
Campaign Manager by 7thAce and GiantGrantGames. It manages custom campaigns in
StarCraft II installations under Wine and Proton. [Original SC2CCM](https://github.com/7thAce/SC2CCM)

## Install

After publication, install `sc2ccm` from the AUR or run
`cargo install --locked sc2ccm`. The interactive pickers require `fzf` 0.63.0
or later on `PATH`. The Arch package installs it as a dependency.

To build from source, use Rust 1.88 or later.

```sh
cargo build --release --locked
cargo test --locked
```

To build and install the local Arch package, run these as your normal user.

```sh
./scripts/prepare-package
cd packaging
makepkg -si
```

## Use

Run `sc2ccm` to open the manager. Use the arrow keys or `h`, `j`, `k`, and `l`
to navigate. Press `?` for controls or `q` to quit.

- `s` selects the StarCraft II executable when automatic discovery needs help.
- `i` imports a ZIP into the library.
- Enter opens a campaign or applies the selected mod. `[*]` marks the active
  entry. Choose **Default** to restore the original maps.
- `d` stages deletion. Press it again to delete, or move to another entry to
  cancel. Deleting a library entry leaves its active maps installed until you
  switch or restore the campaign.
- `r` refreshes the library.

Close StarCraft II before applying or restoring a campaign.

## Command line

```sh
sc2ccm --source '/path/to/StarCraft II/StarCraft II.exe'
sc2ccm --import '/path/to/mod.zip'
sc2ccm --library
sc2ccm --apply 'library name'
sc2ccm --restore wol
sc2ccm --help
```

The CLI also imports unpacked mods. Omit the campaign from `--restore` to
restore all four campaigns.

## Compatibility

The manager uses the original CCM library at `Maps/CustomCampaigns`. A package
needs a CCM `metadata.txt` with a title and supported campaign. Imports with
identical metadata are rejected. Shared `.SC2Mod` dependencies are installed
under `Mods/` and stay there when a campaign is restored.
[CCM behavior notes](docs/ccm-behavior.md)

[MIT license](LICENSE) and [upstream notice](LICENSE.upstream).
