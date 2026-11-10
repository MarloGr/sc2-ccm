# sc2ccm

An unofficial Linux implementation of the original [StarCraft II Custom
Campaign Manager](https://github.com/7thAce/SC2CCM) by 7thAce and GiantGrantGames.

## Install

Install from the AUR, Cargo or build from source.
Requires `fzf` 0.63.0 or later in `PATH`.

**AUR**

```
yay -S sc2-ccm
```
**Cargo**

```
cargo install --locked sc2ccm
```

To build from source, use Rust 1.88 or later.

## Usage

Run `sc2ccm` to open the mod manager TUI. Press `?` for controls. Run `sc2ccm -h` for help.
Mods can be downloaded from the official GGGCCM discord server (https://discord.gg/UCDyZyr6gg).

## Compatibility

The manager uses the original CCM library directory at `Maps/CustomCampaigns`. A package needs a CCM `metadata.txt` with a title and supported campaign. Imports with identical metadata are rejected. Shared `.SC2Mod` dependencies are installed under `Mods/` and stay there when a campaign is restored.

[MIT license](LICENSE) and [upstream notice](LICENSE.upstream).
