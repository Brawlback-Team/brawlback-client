# Portable releases

Client builds consume the approved emulator through the `stable` release of
`Brawlback-Team/Brawlback-Dolphin` by default. For private releases, configure the
`CI_PAT` Actions secret in the client repository with read access
to the Dolphin repository. The release contains:

- `Brawlback-Dolphin-Windows-x86_64.zip`
- `Brawlback-Dolphin-Linux-x86_64.zip`
- `Brawlback-Dolphin-macOS-x86_64.zip`

Client CI downloads the matching platform package and assembles:

- `Brawlback-<version>-windows-x86_64-portable.zip`
- `Brawlback-<version>-linux-x86_64-portable.zip`
- `Brawlback-<version>-macos-x86_64-portable.zip`

Each ZIP extracts to one `Brawlback Client/` folder containing the client application, `Dolphin/`, `GameConfigs/`, and `.brawlback-release.json`. First-time setup and automatic updates use the same ZIP. Release assets target x86_64.

For the Windows fallback, serve the same Windows ZIP and list its version, download URL, size, and SHA-256 in `/v1/client/latest`. The client verifies and applies the ZIP in place from either source.

CI fetches `gameconfig.7z` and `launcher.zip` from the same [vBrawl release](https://github.com/djpvstv/vBrawl/releases/latest).
Each portable ZIP includes the SD image at `GameConfigs/vbrawl/vBrawl_V4.raw`, along with the Gecko
codes and NAND files. Both vBrawl launchers and their PNG and XML files go in `Dolphin/User/Launcher/`.
Players select their own Project+ SD image.

For a local Windows package test, run `scripts/Sync-VBrawlNetplayGameConfig.ps1 -ArchivePath path/to/gameconfig.7z`
and pass the matching `-LauncherArchive path/to/launcher.zip` to `scripts/Test-CompleteRelease.ps1`.

Dolphin CI produces all three platform artifacts without changing `stable`. After testing a build,
manually run the Dolphin repository's `Publish Brawlback Dolphin Stable` workflow for that commit.
Client builds continue using the previous stable release until that promotion completes.
