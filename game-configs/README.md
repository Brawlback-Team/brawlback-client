# Game configs

Every game Brawlback can play, other than a plain disc from Dolphin's game list, is described by a
game config. Each config is a folder containing `game.json` and its Gecko codes.

Configs are loaded from two folders beside the client executable:

- `GameConfigs`: ships with the client. This folder is packaged from `game-configs/` in this repository.
  Updates replace it, so the client shows these configs read-only.
- `UserGameConfigs`: configs created or imported in **Settings → Configs**. Updates never touch this
  folder.

Debug builds read `GameConfigs` from this repository's `game-configs/` folder instead, so `tauri dev`
always matches the source.

### Player files

A launcher, SD card image, or save in a config is a path:

- a relative path is a file inside the config folder, as the bundled configs use;
- an absolute path is the player's own copy, chosen in the editor and left where it is;
- an empty path (`""`) means the player has not chosen their copy yet. The config is listed as
  missing that file, and cannot be played, until they do.

### Sharing configs

To share one of your configs, open it in **Settings → Configs** and choose **Export**. Export writes a
single `.json` file holding the manifest and the Gecko codes. Launcher, SD card, and save paths are
left empty, since they point at files on the exporter's computer:

```json
{
  "brawlback_game_config": 1,
  "manifest": {
    "schema_version": 2, "type": "brawl_mod", "name": "Brawl Minus", "game_id": "RSBE09", "revision": 0,
    "gecko_codes": "codes.ini", "sd_card": "", "save": { "type": "wii_nand", "path": "" }
  },
  "gecko_codes": "[Gecko]\n$Example Code\n04000000 60000000\n"
}
```

Players import it by dropping the exported `.json` onto **Settings → Configs**, or by choosing
**Browse**. A config folder, or its `game.json`, can be dropped too. An import is checked like any
config before it is installed, and is refused if another config already claims the same matchmaking key
or disc. After importing, the client asks for the player's own files: the game disc (or a launcher's
base disc) when Dolphin's game list does not have it, and the launcher, SD card, and save the config
left empty. A disc chosen there is added to Dolphin's game list and listed under
**Settings → Game Files**.

```text
GameConfigs/
  vbrawl-netplay-launcher/
    game.json
    codes.ini
    vBrawl_V4.raw
    nand/
```

## Brawl mods and games

Every config has a `type`:

- A **Brawl mod** (`"brawl_mod"`) is vanilla Brawl or anything built on it: a launcher such as
  Project+ or vBrawl, or a modded Brawl ISO. Brawl mods can use the Brawl-specific options: a
  launcher, a base disc, an SD card, controller tags, and an in-game replay folder.
- A **game** (`"game"`) is any other Wii or GameCube disc, booted as-is from Dolphin's game list.
  A game can set a frame boundary, Gecko codes, and save data, and nothing Brawl-specific.

A Brawl mod either boots a launcher or a disc. A **launcher** Brawl mod is a complete game. It names the
DOL or ELF file Dolphin boots, the base disc that launcher chain-loads, and the matchmaking key players
queue under. Brawl and Project+ are launcher Brawl mods:

```json
{
  "schema_version": 2,
  "type": "brawl_mod",
  "name": "Project+",
  "key": "project-plus",
  "game_id": "ID-Project+ Netplay Launcher",
  "revision": 0,
  "launcher": { "bundled": "Project+ Netplay Launcher.dol" },
  "base_disc": ["RSBE01"],
  "frame_boundary": "vi_begin_field",
  "sd_card": { "user_file": "project_plus_sd" },
  "gecko_codes": "codes.ini",
  "controller_tags": true,
  "replay_folder": "Project+"
}
```

A config without a `launcher`, whether a game or a Brawl mod ISO, adjusts every copy of a disc from
Dolphin's game list with a matching `game_id` and `revision`. Players still match on that game-list
entry. Discs that only serve as a launcher's base disc are hidden from the game picker unless a config
describes them directly:

```json
{
  "schema_version": 2,
  "type": "game",
  "name": "Naruto Shippuden: Clash of Ninja Revolution 3",
  "game_id": "RNEPDA",
  "revision": 0,
  "frame_boundary": "vi_end_field",
  "gecko_codes": "codes.ini",
  "save": { "type": "wii_data_bin", "path": "save.bin" }
}
```

## Fields

Required fields:

- `schema_version`: `2`. Version `1` manifests still load, but only support `game_id`, `revision`,
  `frame_boundary`, `gecko_codes`, a file `sd_card`, and `save`. They have no `type`: one with an
  `sd_card` is a Brawl mod, and any other is a game.
- `type`: `brawl_mod` or `game`.
- `game_id`: Dolphin's internal game ID, using printable ASCII. For a launcher, it must be the ID
  Dolphin gives the file: `ID-` followed by the file name without its extension.
- `revision`: Dolphin's disc revision byte. Launchers are always revision `0`.

Optional fields for every config:

- `name`: the name shown in the game picker.
- `frame_boundary`: `brawl_hook`, `vi_begin_field`, `vi_end_field`, `vi_new_field`,
  `vi_pre_new_field`, or `vi_pre_si_poll`. If omitted, the default is `vi_pre_si_poll`.
- `gecko_codes`: a Dolphin-style INI containing a `[Gecko]` section. Every code in the file is enabled
  and the host synchronizes that exact code set to every peer.
- `save`: one save override. Its `type` is `gamecube_memory_card` for a memory-card file, `wii_nand` for
  a NAND directory, or `wii_data_bin` for an exported Wii `data.bin`. Its `path` is a player file. A
  `wii_data_bin` is imported into an isolated per-game NAND before NetPlay save
  synchronization.

Optional fields for Brawl mods only:

- `launcher`: `{ "path": "<player file>" }` or `{ "bundled": "<file in Dolphin/User/Launcher>" }`. A
  player's launcher file must keep the name the `game_id` came from, because Dolphin identifies a
  launcher by its file name.
- `key` (launchers only): the matchmaking key. It defaults to `config:<game_id>:<revision>`, and may not
  start with `dolphin:`. Players only match others whose config has the same key, so keep the key
  when editing a config other players already use. Brawl and Project+ use `brawl` and `project-plus`.
- `base_disc` (launchers only): disc IDs the launcher can chain-load. The client picks a matching disc
  from Dolphin's game list, preferring the Brawl ISO chosen during setup.
- `sd_card`: a `.raw` or `.img` player file, or `{ "user_file": "project_plus_sd" }` for
  the Project+ SD card the player chose during setup.
- `controller_tags`: send each player's Brawl name tag and controller layout.
- `replay_folder`: the folder Dolphin saves in-game replays to. If omitted, the game's name is used.
  In-game (`.bin`) replays only play back for the `Brawl` and `Project+` folders.

## Validation

Unknown fields, missing files, relative paths escaping the config folder, and games that set a Brawl
mod option are rejected. Two configs may not claim the same matchmaking key, or the same disc `game_id` and `revision`. A broken
config only blocks the game it describes, and the editor shows its error.

Config values are session proposals, not local emulator overrides. The host's frame boundary is
distributed to every peer. Rollback state and region identity must match on every peer, or the server
refuses the match before Dolphin launches.

Both peers must install the same config and their own copies of its files. The matchmaking service
does not transfer configs, SD cards, or save data.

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
