# Brawlback Client

Desktop matchmaking and Dolphin launcher for Brawlback, built with Tauri, React, and TypeScript.

Every published artifact is self-contained. CI downloads the `stable` Dolphin release before
building the Windows, Linux, and macOS applications. Portable packages include that same stable
build beside the client. There is no runtime Dolphin downloader or manual Dolphin setup flow.

Client updates replace the complete application, including bundled Dolphin, after active games and
matchmaking operations finish. User settings, saves, logs, replays, and custom GameConfigs are kept
outside replaceable application resources. Large SD images are intentionally not distributed.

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

From the workspace root, use `Build-Client.ps1` for a production client build. It packages the
public server configuration and copies the client with the verified clean Dolphin release into the
local test installations. It does not bump a version or deploy anything.

CI uses the following release sequence:

1. Download the platform package from the Dolphin `stable` release.
2. Stage Dolphin under `src-tauri/Dolphin` as a native application resource.
3. Run Rust and frontend tests.
4. Build self-contained native installers and portable packages.
5. Publish only artifacts produced by the exact tagged commit, with `SHA256SUMS` uploaded last.

Public Dolphin releases support anonymous downloads. For private releases, add
`CI_PAT` to the client repository's Actions secrets. Use a fine-grained
PAT with read-only Contents access to the Dolphin repository. Only the download step receives it.

Forks can select a Dolphin channel through repository variables:

- `DOLPHIN_RELEASE_REPOSITORY`: GitHub `owner/repository` name; defaults to
  `Brawlback-Team/Brawlback-Dolphin`.
- `DOLPHIN_RELEASE_TAG`: release tag; defaults to `stable`.
