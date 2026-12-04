# Game configs

Every game Brawlback can play, other than a plain disc from Dolphin's game list, is described by a
game config. Each config is a folder containing `game.json` and its Gecko codes.

Installed clients read the bundled configs from `GameConfigs/` beside the client. Each portable
ZIP includes the manifests, Gecko codes, and saves. SD card images are player files and are never
included in a release package.
Configs created or imported in **Settings → Configs** live in `Client/UserGameConfigs` under
the player's Brawlback application data. A locally installed vBrawl SD image can stay in
`Client/GameConfigs/vbrawl/vBrawl_V4.raw`.

Portable test clients use `GameConfigs` and `UserGameConfigs` beside the executable.
Debug builds read the bundled configs directly from this checkout.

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

A Brawl mod config with its own launcher, SD card image, or save can instead be exported with
**Bundle files on export** turned on. That writes a `.zip` of a config folder holding `game.json`,
`codes.ini`, and copies of those files under `launcher/`, `sd/`, and `save/`, with the manifest
pointing at them by relative path, so importers play with the exporter's exact files and match each
other. A launcher bundled with Dolphin and the player's Project+ SD card stay references, and a file
the exporter has not chosen stays empty.

Players import either by dropping the exported `.json` or `.zip` onto **Settings → Configs**, or by
choosing **Browse**. A config folder, or its `game.json`, can be dropped too. An import is checked like any
config before it is installed, and is refused if another config already claims the same matchmaking key
or disc. After importing, the client asks for the player's own files: the game disc (or a launcher's
base disc) when Dolphin's game list does not have it, and the launcher, SD card, and save the config
left empty. A disc chosen there is added to Dolphin's game list and listed under
**Settings → Game Files**.

```text
GameConfigs/
  vbrawl/
    game.json
    codes.ini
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
  "offline_launcher": { "bundled": "Project+ Offline Launcher.dol" },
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
- `save`: one save. Its `type` is `gamecube_memory_card` for a memory-card file, `wii_nand` for
  a NAND directory, or `wii_data_bin` for an exported Wii `data.bin`. Its `path` is a player file.
  - For a **game**, the save is imported into Dolphin's own save folder when the config is saved or
    imported, and again whenever the player picks a different save. Only this game's save is replaced;
    the previous one is moved to `GameData/<id>-r<rev>/Backup/`. Offline play and opening the game in
    Dolphin directly share that writable save.
  - Online matches, and replays of them, never read Dolphin's folder. They play from a fixed copy in
    `GameData/<id>-r<rev>/Online/`, or from a blank save when the config names none or the disc has no
    config. A `wii_data_bin` is imported into that copy's NAND before every match. Nothing is written
    back after a match.
  - For a **Brawl mod**, the save is used online only. A `wii_data_bin` is imported into an isolated
    per-game NAND before NetPlay save synchronization. A launcher without a `save` also plays from an
    empty isolated per-game NAND, so every peer starts from Dolphin's bundled Brawl save rather than
    the save in the player's own NAND, which the offline launchers create and change.
- `known_good_hashes`: up to 32 disc MD5s (32 lowercase hex characters, see below) that play
  together with this config: the disc a game config boots, or the base disc a launcher loads, so a
  launcher needs `base_disc` to use them. Exported configs keep them.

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

Random matchmaking checks each player's game hash, built from two parts:

- **The disc:** its MD5 as Dolphin's Verify tab computes it. The client runs the bundled Dolphin
  (`--brawlback-disc-hash`), which hashes the raw disc its blob reader reconstructs, so an ISO and a
  lossless RVZ, WIA, GCZ, or CISO of one dump hash alike, and a good dump matches its
  [Redump](http://redump.org/) MD5. Scrubbed images such as WBFS do not.
- **The launcher:** for a `.dol` or `.elf`, the SHA-256 of the launcher with the SHA-256 of its
  `sd_card` prepended as a salt, so a launcher with a modified SD card hashes differently.

For a directly booted disc, the game hash is the SHA-256 of its MD5. When a player chooses the
global Brawl ISO during setup or in Settings, it must match the built-in known-good Brawl
allowlist. Matchmaking does not hash that base ISO again: a launcher-based Brawl mod uses the
launcher digest plus its SD-card salt. This keeps approved Brawl revisions in one pool.
Digests are cached in `brawlback-file-hashes.json` beside the client and recomputed when a file's
size or modification time changes; the first hash of a dual-layer disc reads the whole image.

For directly booted discs, the client also sends the game hash corresponding to each of the
config's `known_good_hashes`. Two players are paired when each one's accepted hashes include the
other's game hash. In the editor, **Add my disc** adds the MD5 of the disc a saved config uses on
this computer, so it needs that disc in Dolphin's game list; hashes of other discs, such as
Redump's, can be pasted in.

The known-good Brawl ISOs below are NTSC (`RSBE01`) discs. The editor lists them for any Brawl mod
that boots or chain-loads `RSBE01` and fills them in when it saves; hashes for other regions' discs
are added like any other.

The bundled Project+ and Brawl configs list these known-good Brawl ISOs:

| ISO | MD5 |
| --- | --- |
| Super Smash Bros. Brawl (USA) (Rev 1), NTSC 1.01 (Redump) | `d18726e6dfdc8bdbdad540b561051087` |
| Known-good Brawl ISO | `d8560b021835c9234c28be7ff9bcaaeb` |
| Known-good Brawl ISO | `5052e2e15f22772ab6ce4fd078221e96` |
| Super Smash Bros. Brawl (USA, Canada) (Rev 2), NTSC 1.02 (Redump) | `52ce7160ced2505ad5e397477d0ea4fe` |
| Known-good Brawl ISO | `9f677c78eacb7e9b8617ab358082be32` |
| Known-good Brawl ISO | `1c4d6175e3cbb2614bd805d32aea7311` |

`codes.ini` uses Dolphin's normal game-INI syntax. Codes do not need separate enabled entries:

```ini
[Gecko]
$Example Code
04000000 60000000
```
