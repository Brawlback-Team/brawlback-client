# Complete release contract

The canonical `Brawlback-Team/Brawlback-Dolphin` repository must be public so client and fork builds
can consume the current approved emulator through its moving `stable` release. That release contains:

- `Brawlback-Dolphin-Windows-x86_64.zip`
- `Brawlback-Dolphin-Linux-x86_64.zip`
- `Brawlback-Dolphin-macOS-x86_64.zip`

Client CI downloads the matching platform package and assembles:

- `Brawlback-<version>-windows-x86_64-complete.zip`
- `Brawlback-<version>-linux-x86_64-complete.zip`
- `Brawlback-<version>-macos-x86_64-complete.zip`

Each archive has one `Brawlback Client` root containing the platform launcher, `Dolphin`,
`GameConfigs`, and `.brawlback-release.json`.

GameConfig manifests and their small support files are included, but manifest-declared SD images
are deliberately excluded. A missing SD leaves only that game unavailable; the client will not
enter matchmaking, join a lobby, accept a challenge, launch offline play, or play its replays until
the required file is present.

Dolphin CI produces all three platform artifacts without changing `stable`. After testing a build,
manually run the Dolphin repository's `Publish Brawlback Dolphin Stable` workflow for that commit.
Client builds continue using the previous stable release until that promotion completes.
