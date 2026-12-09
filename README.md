# Brawlback Client (Private Dev)

Desktop matchmaking and Dolphin launcher for Brawlback, built with Tauri, React, and TypeScript.

Download the portable ZIP for your OS and extract the entire `Brawlback Client` folder to a writable location. Run `Brawlback Client.exe` on Windows, `Brawlback.AppImage` on Linux, or `Brawlback.app` on macOS. Keep the launcher, `Dolphin/`, and `GameConfigs/` together when moving the folder.

On all three platforms the client starts the adjacent Dolphin and stores Dolphin settings, saves, and logs in `Dolphin/User/`. **Settings → Open Dolphin user folder** opens the active profile. Client updates download the next portable ZIP and update the launcher, Dolphin, and packaged GameConfigs together, preserving player data. Each ZIP includes the vBrawl SD image and its netplay and offline launchers. Supply your own game disc and, for Project+, your own Project+ SD image.

To switch from v0.1.43 or an earlier native build, open its Dolphin user folder from Settings before closing it. Extract the new release into a fresh folder. Copy your saves, settings, and other personal files into its `Dolphin/User/`, keeping the newly shipped launcher files in `Dolphin/User/Launcher/`. Copy personal SD images and custom GameConfigs you stored beside the old launcher. Keep the previous installation until you have checked your saves.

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

1. Build the platform client, then run Rust tests against the same release target.
2. Download stable Dolphin and package the client, Dolphin, and GameConfigs into one ZIP per OS.
3. On a stable release, publish the three tested ZIPs from the tagged commit and upload `SHA256SUMS` last.

Public Dolphin releases support anonymous downloads. For private releases, add
`CI_PAT` to the client repository's Actions secrets. Use a fine-grained
PAT with read-only Contents access to the Dolphin repository. Only the download step receives it.

Forks can select a Dolphin channel through repository variables:

- `DOLPHIN_RELEASE_REPOSITORY`: GitHub `owner/repository` name; defaults to
  `Brawlback-Team/Brawlback-Dolphin`.
- `DOLPHIN_RELEASE_TAG`: release tag; defaults to `stable`.
