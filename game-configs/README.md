# Game configs

Brawlback loads optional custom-game launch settings from `GameConfigs`, beside the client
executable. Each game has one directory containing `game.json` and any files referenced by it.
Referenced paths are relative to that directory, which keeps a packaged config portable.

```text
GameConfigs/
  tatsunoko-vs-capcom/
    game.json
    sd.raw
    nand/
```

`game.json` uses this schema:

```json
{
  "schema_version": 1,
  "game_id": "STKE08",
  "revision": 0,
  "frame_boundary": "vi_new_field",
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

- `frame_boundary`: `brawl_hook`, `vi_begin_field`, `vi_end_field`, or `vi_new_field`.
- `sd_card`: a relative path to a `.raw` or `.img` SD-card image.
- `save`: one save override. Its `type` is `gamecube_memory_card` for a memory-card file or
  `wii_nand` for a NAND directory; `path` is relative to the config directory.

An omitted option preserves the normal Brawlback setting. The general default is `vi_end_field`;
the built-in Brawl and Project+ launch modes use `vi_begin_field`. Configs apply to custom Dolphin
games whose game ID and revision both match. Duplicate matches, unknown fields, missing assets,
absolute paths, and paths escaping the config directory are rejected before Dolphin starts.

Both peers must install the same config and adjacent assets. The matchmaking service does not
transfer SD cards or save data.
