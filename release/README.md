# Complete release contract

`dolphin-release.json` pins the exact Dolphin component used by every client build. The referenced
repository must publish these assets for the pinned tag:

- `Brawlback-Dolphin-Windows-x86_64.zip` and `.sha256`
- `Brawlback-Dolphin-Linux-x86_64.zip` and `.sha256`
- `Brawlback-Dolphin-macOS-x86_64.zip` and `.sha256`

Client CI verifies the component checksum and assembles:

- `Brawlback-<version>-windows-x86_64-complete.zip`
- `Brawlback-<version>-linux-x86_64-complete.zip`
- `Brawlback-<version>-macos-x86_64-complete.zip`

Each archive has one `Brawlback Client` root containing the platform launcher, `Dolphin`,
`GameConfigs`, and `.brawlback-release.json`. The metadata records the exact Dolphin repository,
tag, commit, asset, hash, and size used for the package.

GameConfig manifests and their small support files are included, but manifest-declared SD images
are deliberately excluded. A missing SD leaves only that game unavailable; the client will not
enter matchmaking, join a lobby, accept a challenge, launch offline play, or play its replays until
the required file is present.

To change Dolphin, publish its component release first, update all three fields in
`dolphin-release.json`, and push the client change. Never point a stable client build at `latest`.
