# Discord Rich Presence

Discord Rich Presence is **turned on** by default! You can enable it in **Settings → Netplay → Discord Rich Presence**

The Rust backend uses the `discord-rich-presence` crate. If Discord is not running, connection failures are logged and the launcher continues normally. No Discord account login is required in the Brawlback client itself!

Th Discord presence is shown for online matches, offline games, and replays, and cleared when Dolphin exits or when the setting is disabled (as it should!). It also shows the total session time

## Discord Application ID

Set the `DISCORD_CLIENT_ID` Actions variable under **Settings → Secrets and variables → Actions → Variables**. The CI workflow passes it to Rust as `BRAWLBACK_DISCORD_CLIENT_ID` at build time.

For a local build in PowerShell, set the variable before building to test:

```powershell
$env:BRAWLBACK_DISCORD_CLIENT_ID = "YOUR_DISCORD_APPLICATION_ID"
npm run tauri build
```

If the variable is absent or empty, the feature remains optional and the client still builds!

Log stuff is written to `Logs/brawlback-client.log` in Brawlback's client data directory. Search for `[discord]` entries.