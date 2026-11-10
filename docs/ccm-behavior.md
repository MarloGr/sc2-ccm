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
  locations documented in the README. LotV additionally copies a `voidprologue`
  subtree into the sibling `Maps/Campaign/voidprologue` location.
- `setInfoBoxes` reads metadata from the active map locations. The original reports
  a default when metadata is absent, even if unmanaged overrides remain.
- `clearDir` and the four restore handlers delete loose campaign files. WoL excludes
  the other campaign directories; HotS restore explicitly clears `evolution`;
  LotV restore clears both `void` and the sibling `voidprologue`. Shared dependencies
  remain in `Mods`. Blizzard's bundled campaign maps are not rewritten.

This implementation replaces WinForms, Windows registry discovery, library
management, updater, downloads, and mod deletion with a small native CLI. It
extracts to temporary staging rather than maintaining a duplicate mod library.
It uses filesystem discovery/manual configuration, validates ZIP paths, refuses
ambiguous metadata, preserves unrelated campaigns, fully clears HotS evolution
when switching, handles errors with rollback, and labels unmanaged overrides
without metadata as unknown. It retains LotV's nested prologue copy as well as
the sibling copy for compatibility with upstream layout.

Validation includes fake-install lifecycle tests for all four campaigns, rollback
and interrupted-operation recovery, unsafe ZIP and destination-link rejection,
shared dependency conflicts, metadata from preexisting CCM installs, case-insensitive
path lookup, and configuration/discovery. The user's Revolution Overdrive ZIP is
also exercised against a disposable installation. No live game files are modified
by these tests, and this does not constitute in-game validation.
