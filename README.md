# sc2ccm

An unofficial Linux implementation of the original [StarCraft II Custom
Campaign Manager](https://github.com/7thAce/SC2CCM) by 7thAce and GiantGrantGames.

## Install

Install with Cargo or build from source.
Requires `fzf` 0.63.0 or later in `PATH`.

**Cargo**

```
cargo install --locked sc2ccm
```

To build from source, use Rust 1.88 or later.

## Usage

Run `sc2ccm` to open the mod manager TUI. Press `?` for controls. Run `sc2ccm -h` for help.
Mods can be downloaded from the official GGGCCM discord server (https://discord.gg/UCDyZyr6gg).

---
<img width="878" height="470" alt="image" src="https://github.com/user-attachments/assets/00165de4-52d5-48a8-9c1c-357deedfb888" />

---
<img width="1232" height="530" alt="image" src="https://github.com/user-attachments/assets/67a9b52b-e894-4876-902b-5818082e4268" />

---

## Compatibility

The manager uses the original CCM library directory at `Maps/CustomCampaigns`. A package needs a CCM `metadata.txt` with a title and supported campaign. Imports with identical metadata are rejected. Shared `.SC2Mod` dependencies are installed under `Mods/` and stay there when a campaign is restored.

[MIT license](LICENSE) and [upstream notice](LICENSE.upstream).
