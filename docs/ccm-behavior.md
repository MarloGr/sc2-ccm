# CCM behavior analysis

Reference: [7thAce/SC2CCM](https://github.com/7thAce/SC2CCM), inspected at commit
`3c844f489a62d5be0dee93766e78b6aa29dec448`. The local installed executable at
`~/Documents/SC2CCM/SC2 Custom Campaign Manager.exe` was inspected for .NET strings
to identify its upstream project and confirm relevant paths. No upstream binaries,
game assets, or real mod payloads are included in this repository.

The primary implementation examined was `CCM/Form1.cs`; the newer split
`FormMain.cs`/`ZipService.cs` was also inspected. The installed executable's strings
include the LotV prologue logic found in `Form1.cs`.

- `unzipFiles` and `populateModLists` extract ZIPs into `Maps/CustomCampaigns`,
  recursively find `metadata.txt`, and use its containing directory as the map
  payload. Fields include `title`, `desc`, `campaign`, `version`, and `author`.
- `ModManager.StarCraft.Base/Mod.cs::SetCampaign` recognizes names and abbreviations
  for Wings of Liberty, Heart of the Swarm, Legacy of the Void, and Nova Covert Ops.
- `handleDependencies` moves all `.SC2Mod` files and directories into the game's
  `Mods/` directory by basename. File-to-folder transitions replace the old object.
- `wolSetButton_Click`, `hotsSetButton_Click`, `lotvSetButton_Click`, and
  `ncoSetButton_Click` clear overrides and copy the selected payload to the campaign
  locations below. LotV additionally copies a `voidprologue`
  subtree into the sibling `Maps/Campaign/voidprologue` location.
- `setInfoBoxes` reads metadata from the active map locations. The original reports
  a default when metadata is absent, even if unmanaged overrides remain.
- `clearDir` and the four restore handlers delete loose campaign files. WoL excludes
  the other campaign directories; HotS restore explicitly clears `evolution`;
  LotV restore clears both `void` and the sibling `voidprologue`. Shared dependencies
  remain in `Mods`. Blizzard's bundled campaign maps are not rewritten.

| Campaign | Map overrides inside SC2 |
| --- | --- |
| `wol` | `Maps/Campaign/`, excluding the other campaign folders |
| `hots` | `Maps/Campaign/swarm/`, including `evolution/` |
| `lotv` | `Maps/Campaign/void/` and `Maps/Campaign/voidprologue/` |
| `nco` | `Maps/Campaign/nova/` |

The Rust implementation uses the same library directory and recognizes both
extracted CCM folders and ZIPs placed in it. It imports ZIPs and folders,
displays package and active metadata, activates one package per campaign,
restores defaults, and removes local library entries. Activation copies the
package and its dependencies so that users can reapply it after switching.
Dependencies are installed at activation, with shared dependencies retained on
restore, matching the Linux CLI's dependency behavior. Existing shared
dependencies from the original CCM can still be used.

The terminal interface lists all four campaigns and opens the selected
campaign's mod library. Import ZIPs or folders with `sc2ccm -i`. The manager
records library activations with the map changes and can recognize an activation
from the Windows manager when a single library entry matches the installed
metadata. The application is updated through the Linux package.

The core stages changes and checks source and destination paths. It serializes
modifications with a lock and retains originals until replacement succeeds.
Forced termination can require manual recovery from staging data.

The Rust tests use disposable installations and cover the four campaigns,
dependency placement, metadata, import and reuse, restoration, rollback,
locking, unsafe inputs, filename case, and installation discovery.
