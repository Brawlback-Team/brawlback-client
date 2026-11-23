# Brawlback Client

Desktop matchmaking and Dolphin launcher for Brawlback, built with Tauri, React, and TypeScript.

Stable client releases are complete distributions. Client CI builds the launcher, downloads the
exact Dolphin release pinned by `release/dolphin-release.json`, verifies it, and publishes complete
packages for Windows, Linux, and macOS alongside the native installers.

On first launch, choose **Download** to install Dolphin from the complete package attached to the
latest stable `Brawlback-Team/brawlback-client` release. The configured VPS package remains a
Windows fallback when GitHub or the platform package is unavailable. At later startups, Brawlback
checks the release identity and downloads only when it has changed. A failed update keeps the
working installation, and updates wait while Dolphin is running.

The launcher also updates from `Brawlback-Team/brawlback-client` (overridable at build time with
`BRAWLBACK_CLIENT_REPOSITORY`). Packaged clients check and download in the background.
  Verified updates install when you exit, or through **Updates → Restart to update**.
  Installation waits until games, matchmaking, and file operations have finished.

Dolphin is extracted from the matching complete client package, verified, staged, and checked for
startup before activation. Its program and bundled launchers are replaced together; settings and saves
remain in the separate `User/` directory. Client updates use the Windows installer,
Linux AppImage, or macOS app package. Complete release ZIPs also carry Dolphin, GameConfigs,
and the small GameConfig support files. SD images are intentionally excluded; a game whose
required SD is missing remains unavailable for matchmaking and offline play.
The **Updates** icon beside Settings opens update status and controls, including checking both
sources again after a network failure. A dot marks a client update ready to install. The panel
opens only when requested; update checks continue in the background.
The sidebar footer shows **Client version** and **Dolphin Version**. The full **Dolphin**
card in **Settings → Launcher** and on the sign-in screen shows the installed build's version,
application path, update mode, and version controls. Launcher settings also show the user-data
path. Both paths can be selected and copied. **Open User Folder** opens the active Dolphin
profile in your system file manager. Versions come from
Dolphin's `--version` output (including build hashes), never from the ZIP filename.
An unrecognized version is shown as **Version unknown** with a warning; it does not
prevent using an otherwise working installation. Missing or broken installations prompt
for setup before continuing. Returning to the client rechecks the installation.

If the download server is unavailable, choose **Setup Manually** on the setup screen
(or **Change Version** on the Dolphin card later), then select the Brawlback Dolphin release **ZIP for your OS**.
Do not extract it first. Manual and downloaded ZIPs use the same validation, extraction,
startup check, and installation path. A damaged, incomplete, or incompatible ZIP leaves
an existing working installation in place.

Both setup methods install Dolphin under `Dolphin/install/` and keep settings, saves,
and logs in the shared `Dolphin/User/` profile. Existing user files are preserved. The
source ZIP can be moved or deleted after installation; settings show the installed
application path. Choosing a ZIP keeps that version and pauses automatic Dolphin updates,
including on subsequent startups. **Use Latest Stable** fetches the current stable release
and resumes automatic Dolphin updates after success. A failed download or installation
keeps the previous build and its update mode. Client updates remain independent.
An identical release ZIP is recognized by its SHA-256 so it is not downloaded again.
Existing manual ZIP installations also stay selected when upgrading the client.

Downloads and user data live beneath the OS's local application-data directory at
`gg.brawlback.client/`: Dolphin uses `Dolphin/install/` and `Dolphin/User/`, while client
settings, replays, and custom game configs use `Client/`. Existing portable client data
is imported once without overwriting files already present there. Local `--test-player`
instances continue to use their own portable data and Dolphin.

Both repositories are currently private. For development, set
`BRAWLBACK_DOLPHIN_GITHUB_TOKEN` and `BRAWLBACK_CLIENT_GITHUB_TOKEN` to tokens that can
read the respective releases. Tokens are read at runtime, never embedded or saved in
settings, and are removed from Dolphin's environment. Public distribution needs readable
releases or an authenticated download service. Development builds can manually check and
download client updates, but do not replace themselves or install updates on exit.

## Publishing client updates

The build workflow tests and creates separate Windows, Linux, and macOS client installers.
CI builds use `Brawlback-Team/brawlback-client` for client updates, including builds made in forks.
Non-PR builds also fetch the pinned Dolphin release and assemble complete packages. They synchronize
the small vBrawl GameConfig files but exclude its SD image. Tests use small fixtures and never need
the real SD image.

Update the application version consistently in `package.json`, `package-lock.json`,
`src-tauri/Cargo.toml`, `src-tauri/Cargo.lock`, and `src-tauri/tauri.conf.json`. Push the
commit to `master`, then publish a stable GitHub release tagged `v<version>` at that
commit. The release workflow waits for that commit's successful builds, attaches their
installers, and uploads `SHA256SUMS` last. The updater requires this completion file and
checks both package size and SHA-256 before installation. No updater signing key is used.
A failed installation retains the downloaded package for retry; the next launch checks
whether the expected client version is running.

The native regression suite covers independent package selection, interrupted downloads,
Dolphin settings preservation and recovery, concurrent processes, and client replacement.
An opt-in live Dolphin installation/update test can be run with repository access:

```sh
cargo test --locked --manifest-path src-tauri/Cargo.toml live_dolphin_setup -- --ignored --nocapture
```

## Commands

```powershell
# Install dependencies
npm install

# Run the complete Tauri application in development mode
npm run tauri dev

# Run only the web interface
npm run dev

# Run the UI design gallery
npm run design

# Check and build the web interface
npm run build

# Run TypeScript contract, architecture, and type checks
npm test

# Build the release application and installers
npm run tauri build

# Copy the release client and bundled Dolphin build into the test folders
powershell -ExecutionPolicy Bypass -File .\package-test-clients.ps1
```
