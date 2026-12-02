# Brawlback Client

Desktop matchmaking and Dolphin launcher for Brawlback, built with Tauri, React, and TypeScript.

On macOS, extract the universal ZIP and open `Brawlback.app`. The same app runs
natively on Intel and Apple Silicon. On first launch it installs its included
Dolphin and GameConfigs in your Application Support folder. You can move the
app on its own. The bundled Dolphin emulator uses Rosetta on Apple Silicon.

On Windows and Linux, extract the entire `Brawlback Client` folder to a writable
location. Run `Brawlback Client.exe` on Windows or `Brawlback.AppImage` on Linux.
Keep the launcher, `Dolphin/`, and `GameConfigs/` together.

**Settings → Open Dolphin user folder** opens the active profile on every
platform. Client updates include Dolphin and the packaged GameConfigs. Each
release includes the vBrawl SD image and its netplay and offline launchers.
Supply your own game disc and, for Project+, your own Project+ SD image.

To switch from the Intel-only Mac launcher, download the universal ZIP once.
If the previous portable installation is visible beside the app on first
launch, Brawlback imports its player data automatically.

To switch from v0.1.43 or an earlier native build, open its Dolphin user folder
from Settings before closing it. Extract the new release into a fresh folder
and open its Dolphin user folder from Settings too. Copy your saves, settings,
and other personal files into the new profile, keeping the shipped files in
`Launcher/`. Import custom GameConfigs in **Settings → Configs**. Select your
Project+ SD image in **Settings → Game Files**. Keep the old installation
until you have checked your saves.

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

# Run TypeScript, contract, updater, and UI-boundary tests
npm test

# Build the production web interface
npm run build
```

For native development, place the extracted Dolphin release in `Dolphin/` beside the debug client binary.

From the workspace root, use `Build-Client.ps1` for a production client build. It packages the
public server configuration and copies the client with the verified clean Dolphin release into the
local test installations. It does not bump a version or deploy anything.

CI uses the following release sequence:

1.  Fetch stable Dolphin, the vBrawl launchers, and the GameConfigs.
2.  Build and test each platform, including both slices of the universal macOS
    launcher. Package one ZIP per OS.
3.  Publish the three tested ZIPs from the tagged commit and upload
    `SHA256SUMS` last.

See the [macOS build instructions](release/README.md#build-a-universal-macos-app) for a local
universal build.

Public Dolphin releases support anonymous downloads. For private releases, add
`CI_PAT` to the client repository's Actions secrets. Use a fine-grained
PAT with read-only Contents access to the Dolphin repository. Only the download step receives it.

Forks can select a Dolphin channel through repository variables:

- `DOLPHIN_RELEASE_REPOSITORY`: GitHub `owner/repository` name; defaults to
  `Brawlback-Team/Brawlback-Dolphin`.
- `DOLPHIN_RELEASE_TAG`: release tag; defaults to `stable`.
