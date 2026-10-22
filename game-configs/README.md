# Game configs

Brawlback loads optional custom-game launch settings from `GameConfigs`, beside the client
executable. Each game has one directory containing `game.json` and any files referenced by it.
Referenced paths are relative to that directory, which keeps a packaged config portable.

```text
GameConfigs/
  tatsunoko-vs-capcom/
    game.json
    codes.ini
    sd.raw
    nand/
```

`game.json` uses this schema:

```json
{
  "schema_version": 1,
  "game_id": "STKE08",
  "revision": 0,
  "frame_boundary": "vi_pre_si_poll",
  "gecko_codes": "codes.ini",
  "sd_card": "sd.raw",
  "save": {
    "type": "wii_nand",
    "path": "nand"
  }
}
```

Required fields:

- `schema_version`: currently `1`.
- `game_id`: Dolphin's internal game ID, using printable ASCII.
- `revision`: Dolphin's disc revision byte.

Optional fields:

- `frame_boundary`: `brawl_hook`, `vi_begin_field`, `vi_end_field`, `vi_new_field`,
  `vi_pre_new_field`, or `vi_pre_si_poll`.
- `gecko_codes`: a relative path to a Dolphin-style INI containing a `[Gecko]` section. Every code
  in the file is enabled and the host synchronizes that exact code set to every peer.
- `sd_card`: a relative path to a `.raw` or `.img` SD-card image.
- `save`: one save override. Its `type` is `gamecube_memory_card` for a memory-card file or
  `wii_nand` for a NAND directory, or `wii_data_bin` for an exported Wii `data.bin`; `path` is
  relative to the config directory. A `wii_data_bin` is imported into an isolated per-game NAND
  before NetPlay save synchronization.

An omitted option uses the generic `vi_pre_si_poll` default. The built-in Brawl and Project+
launch modes have configs selecting `vi_begin_field`. Configs apply to games whose game ID and
revision both match. Duplicate matches, unknown fields, missing assets, absolute paths, and paths
escaping the config directory are rejected before matchmaking starts.

Config values are session proposals, not local emulator overrides. The host's frame boundary is
distributed to every peer. Rollback state and region identity must match on every peer or the
server refuses the match before Dolphin launches.

Both peers must install the same config and adjacent assets. The matchmaking service does not
transfer SD cards or save data.

Random matchmaking only pairs players whose boot files are byte-identical. The client sends the
SHA-256 of the file Dolphin boots; for a `.dol` or `.elf` launcher, the SHA-256 of its `sd_card`
is prepended as a salt, so a launcher with a modified SD card queues separately. Digests are cached
in `brawlback-file-hashes.json` beside the client and recomputed when a file's size or
modification time changes.

`codes.ini` uses Dolphin's normal game-INI syntax. Codes do not need separate enabled entries:

```ini
[Gecko]
$Example Code
04000000 60000000
```
