# sc2ccm

An unofficial Linux implementation of the original [StarCraft II Custom
Campaign Manager](https://github.com/7thAce/SC2CCM) by 7thAce and GiantGrantGames.

## Install

Install with Cargo or build from source.
Requires `fzf` 0.63.0 or later in `PATH`.

**Cargo**

```
cargo install sc2ccm
```

To build from source, use Rust 1.89 or later.

## Usage

Run `sc2ccm` to open the mod manager TUI. Press `?` for controls. Run `sc2ccm -h` for help.
Mods can be downloaded from the official GGGCCM discord server (https://discord.gg/UCDyZyr6gg).

If the StarCraft II executable is not detected automatically, set it with `sc2ccm --source "/path/to/StarCraft II.exe"`.

---
<img width="1056" height="458" alt="image" src="https://github.com/user-attachments/assets/6945c5f0-7ef5-4288-bf89-5e4fea5e9497" />

---
<img width="1258" height="582" alt="image" src="https://github.com/user-attachments/assets/d11e013b-76b0-4b35-92f3-f3e099914465" />

---

<img width="558" height="338" alt="image" src="https://github.com/user-attachments/assets/fe2bfec7-c349-44f8-a7b8-bc5576451341" />


## Compatibility

The manager uses the original CCM library directory at `Maps/CustomCampaigns`. A package needs a CCM `metadata.txt` with a title and supported campaign. Imports with identical metadata are rejected. Shared `.SC2Mod` dependencies are installed under `Mods/` and stay there when a campaign is restored.

[MIT license](LICENSE) and [upstream notice](LICENSE.upstream).
