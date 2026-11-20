import { useEffect, useRef, useState } from "react";
import {
  addKnownGoodHashes,
  BRAWL_DISC_IDS,
  BRAWL_KNOWN_GOOD_HASHES,
  gameConfigTypeLabel,
  gameIdFromQuery,
  isBrawlDiscId,
  launcherGameId,
  resolveBaseDisc,
  setupFileName,
  type ConfigFileInput,
  type DolphinGame,
  type FileDragHandlers,
  type FrameBoundaryName,
  type GameConfigCatalog,
  type GameConfigDocument,
  type GameConfigFileKind,
  type GameConfigSaveType,
  type GameConfigSource,
  type GameConfigSummary,
  type GameConfigType,
  type GameTitle,
  type GameTitlePage,
  type SaveGameConfigRequest,
} from "../app-model";
import type { ClientSettings } from "../types";
import { AnimatedDots, Icon, SettingsToggle } from "./shared";

export interface GameConfigCallbacks {
  read: (source: GameConfigSource, folder: string) => Promise<GameConfigDocument>;
  save: (request: SaveGameConfigRequest) => Promise<string>;
  remove: (folder: string) => Promise<void>;
  selectFile: (kind: GameConfigFileKind) => Promise<string | null>;
  /** Titles whose IDs are in `preferred` come first. */
  searchTitles: (query: string, page: number, preferred: ReadonlyArray<string>) => Promise<GameTitlePage>;
  importConfig: (path: string) => Promise<string>;
  /** Resolves to where the config was written, or null when the player cancels. */
  exportConfig: (folder: string, suggestedName: string, withFiles: boolean) => Promise<string | null>;
  selectImport: () => Promise<string | null>;
  /** The MD5 of the disc a saved user config boots or chain-loads on this computer. */
  hashConfig: (folder: string) => Promise<string>;
  subscribeDragDrop: (handlers: FileDragHandlers) => Promise<() => void>;
}

interface ImportResult {
  key: number;
  ok: boolean;
  text: string;
}

type BootKind = "disc" | "bundled" | "file";
type SdKind = "none" | "file" | "project_plus_sd";
type SaveKind = "none" | GameConfigSaveType;
type BaseDiscMode = "none" | "brawl" | "custom";

/** A launcher, SD card, or save: the path the config has, and one the player just picked. */
interface FileSlot {
  existing?: string;
  chosen?: string;
}

interface Draft {
  folder: string | null;
  readOnly: boolean;
  category: GameConfigType;
  name: string;
  boot: BootKind;
  gameId: string;
  /** The title the game ID was picked under, shown beside the ID. */
  gameTitle: string;
  revision: number;
  bundledLauncher: string;
  launcherFile: FileSlot;
  /** Empty when Play offline boots the launcher above. */
  bundledOfflineLauncher: string;
  offlineLauncherFile: FileSlot;
  key: string;
  baseDiscMode: BaseDiscMode;
  baseDiscIds: string[];
  frameBoundary: FrameBoundaryName | "";
  sdKind: SdKind;
  sdFile: FileSlot;
  saveKind: SaveKind;
  saveFile: FileSlot;
  controllerTags: boolean;
  replayFolder: string;
  geckoCodes: string;
  knownGoodHashes: string[];
}

const frameBoundaries: ReadonlyArray<readonly [FrameBoundaryName | "", string]> = [
  ["", "Default (VI pre-SI poll)"],
  ["vi_begin_field", "VI begin field"],
  ["vi_end_field", "VI end field"],
  ["vi_new_field", "VI new field"],
  ["vi_pre_new_field", "VI pre-new field"],
  ["vi_pre_si_poll", "VI pre-SI poll"],
  ["brawl_hook", "Brawl hook"],
];

const saveKinds: ReadonlyArray<readonly [SaveKind, string]> = [
  ["none", "Player's own save"],
  ["gamecube_memory_card", "GameCube memory card"],
  ["wii_nand", "Wii NAND folder"],
  ["wii_data_bin", "Wii save (data.bin)"],
];

function baseDiscMode(ids: ReadonlyArray<string>): BaseDiscMode {
  if (ids.length === 0) return "none";
  const brawl = ids.length === BRAWL_DISC_IDS.length && BRAWL_DISC_IDS.every((id) => ids.includes(id));
  return brawl ? "brawl" : "custom";
}

function emptyDraft(): Draft {
  return {
    folder: null,
    readOnly: false,
    category: "brawl_mod",
    name: "",
    boot: "bundled",
    gameId: "",
    gameTitle: "",
    revision: 0,
    bundledLauncher: "",
    launcherFile: {},
    bundledOfflineLauncher: "",
    offlineLauncherFile: {},
    key: "",
    baseDiscMode: "brawl",
    baseDiscIds: [],
    frameBoundary: "",
    sdKind: "none",
    sdFile: {},
    saveKind: "none",
    saveFile: {},
    controllerTags: false,
    replayFolder: "",
    geckoCodes: "",
    knownGoodHashes: [],
  };
}

function draftFromDocument(document: GameConfigDocument): Draft {
  const { manifest } = document;
  const launcher = manifest.launcher;
  const offlineLauncher = manifest.offline_launcher;
  const draft: Draft = {
    folder: document.folder,
    readOnly: document.source === "bundled",
    category: document.category,
    name: manifest.name ?? "",
    boot: !launcher ? "disc" : "bundled" in launcher ? "bundled" : "file",
    gameId: manifest.game_id,
    gameTitle: manifest.launcher ? "" : manifest.name ?? "",
    revision: manifest.revision,
    bundledLauncher: launcher && "bundled" in launcher ? launcher.bundled : "",
    launcherFile: launcher && "path" in launcher ? { existing: launcher.path } : {},
    bundledOfflineLauncher: offlineLauncher && "bundled" in offlineLauncher ? offlineLauncher.bundled : "",
    offlineLauncherFile: offlineLauncher && "path" in offlineLauncher && offlineLauncher.path ? { existing: offlineLauncher.path } : {},
    key: manifest.key ?? "",
    baseDiscMode: baseDiscMode(manifest.base_disc ?? []),
    // Only Other discs lists its discs; the other modes start it empty.
    baseDiscIds: baseDiscMode(manifest.base_disc ?? []) === "custom" ? manifest.base_disc ?? [] : [],
    frameBoundary: manifest.frame_boundary ?? "",
    sdKind: manifest.sd_card === undefined ? "none" : typeof manifest.sd_card === "string" ? "file" : "project_plus_sd",
    sdFile: typeof manifest.sd_card === "string" ? { existing: manifest.sd_card } : {},
    saveKind: manifest.save?.type ?? "none",
    saveFile: manifest.save ? { existing: manifest.save.path } : {},
    controllerTags: Boolean(manifest.controller_tags),
    replayFolder: manifest.replay_folder ?? "",
    geckoCodes: document.geckoCodes,
    knownGoodHashes: manifest.known_good_hashes ?? [],
  };
  // The draft holds only the hashes the player added; saving adds Brawl's back.
  if (usesBrawlHashes(draft)) draft.knownGoodHashes = draft.knownGoodHashes.filter((hash) => !BRAWL_KNOWN_GOOD_HASHES.includes(hash));
  return draft;
}

function slotPath(slot: FileSlot): string | undefined {
  return slot.chosen || slot.existing || undefined;
}

function slotName(slot: FileSlot): string | undefined {
  const path = slotPath(slot);
  return path ? setupFileName(path) : undefined;
}

function isAbsolutePath(path: string): boolean {
  return /^(?:[a-zA-Z]:[\\/]|\\\\|\/)/.test(path);
}

/** Paths stay where the player keeps the file; only hand-made configs hold files in their folder. */
function slotInput(slot: FileSlot): ConfigFileInput {
  const path = slotPath(slot);
  if (!path) return { kind: "unset" };
  return slot.chosen || isAbsolutePath(path) ? { kind: "local", path } : { kind: "existing", path };
}

function samePath(left: string, right: string): boolean {
  const normalize = (path: string) => path.replace(/\\/g, "/").toLocaleLowerCase();
  return normalize(left) === normalize(right);
}

/** Games always boot their disc; only Brawl mods can boot a launcher. */
function effectiveBoot(draft: Draft): BootKind {
  return draft.category === "game" ? "disc" : draft.boot;
}

/** The discs a draft's known-good hashes describe: the disc it boots, or the base discs its launcher loads. */
function draftDiscIds(draft: Draft): string[] {
  if (effectiveBoot(draft) === "disc") return draft.gameId ? [draft.gameId] : [];
  return draft.baseDiscMode === "brawl" ? [...BRAWL_DISC_IDS] : draft.baseDiscMode === "custom" ? draft.baseDiscIds : [];
}

/** Brawl's known-good ISOs are NTSC (RSBE01) discs, so a Brawl mod lists them when it uses RSBE01. */
function usesBrawlHashes(draft: Draft): boolean {
  return draft.category === "brawl_mod" && draftDiscIds(draft).includes("RSBE01");
}

/** Other regions' discs have their own hashes, which the player adds. */
function addsOwnHashes(draft: Draft): boolean {
  return draftDiscIds(draft).some((id) => id !== "RSBE01");
}

function launcherIdentity(draft: Draft): { gameId: string; revision: number } {
  if (effectiveBoot(draft) === "disc") return { gameId: draft.gameId.trim(), revision: draft.revision };
  const fileName = draft.boot === "bundled" ? draft.bundledLauncher : slotName(draft.launcherFile);
  // An imported launcher config keeps its identity until the player picks their copy.
  return { gameId: fileName ? launcherGameId(fileName) : draft.gameId, revision: 0 };
}

function requestFromDraft(draft: Draft): SaveGameConfigRequest {
  const boot = effectiveBoot(draft);
  const brawlMod = draft.category === "brawl_mod";
  const { gameId, revision } = launcherIdentity(draft);
  if (!draft.name.trim()) throw new Error("Give the game a name");
  if (!gameId) throw new Error(boot === "disc" ? "Choose the game this config applies to" : "Choose a launcher");
  if (boot === "disc" && brawlMod !== isBrawlDiscId(gameId)) {
    throw new Error(brawlMod ? `${gameId} is not a Brawl disc; set it up as a Game` : `${gameId} is a Brawl disc; set it up as a Brawl mod`);
  }
  if (boot !== "disc" && draft.baseDiscMode === "custom" && draft.baseDiscIds.length === 0) {
    throw new Error("Add at least one base disc, or set Base disc to None");
  }
  const otherDisc = boot !== "disc" && draft.baseDiscMode === "custom" ? draft.baseDiscIds.find((id) => !isBrawlDiscId(id)) : undefined;
  if (otherDisc) throw new Error(`${otherDisc} is not a Brawl disc; remove it from the base discs`);
  const launcher = boot === "disc"
    ? null
    : boot === "bundled"
      ? { kind: "bundled" as const, file: draft.bundledLauncher }
      : slotInput(draft.launcherFile);
  // Each boot kind offers its own kind of offline launcher; none means offline play boots the launcher.
  const offlineLauncher = boot === "bundled" && draft.bundledOfflineLauncher
    ? { kind: "bundled" as const, file: draft.bundledOfflineLauncher }
    : boot === "file" && slotPath(draft.offlineLauncherFile)
      ? slotInput(draft.offlineLauncherFile)
      : null;
  // Brawl-only fields hidden for a game are dropped rather than saved.
  return {
    folder: draft.folder,
    type: draft.category,
    name: draft.name.trim(),
    key: boot !== "disc" && draft.key.trim() ? draft.key.trim() : null,
    gameId,
    revision,
    launcher,
    offlineLauncher,
    baseDisc: boot === "disc" || draft.baseDiscMode === "none"
      ? []
      : draft.baseDiscMode === "brawl" ? [...BRAWL_DISC_IDS] : draft.baseDiscIds,
    frameBoundary: draft.frameBoundary || null,
    geckoCodes: draft.geckoCodes,
    sdCard: !brawlMod || draft.sdKind === "none"
      ? null
      : draft.sdKind === "project_plus_sd"
        ? { kind: "user_file", user_file: "project_plus_sd" }
        : slotInput(draft.sdFile),
    save: draft.saveKind === "none" ? null : { type: draft.saveKind, file: slotInput(draft.saveFile) },
    controllerTags: brawlMod && draft.controllerTags,
    replayFolder: brawlMod ? draft.replayFolder.trim() || null : null,
    // Known-good hashes describe discs, so a launcher without a base disc has none.
    knownGoodHashes: [...new Set([
      ...(usesBrawlHashes(draft) ? BRAWL_KNOWN_GOOD_HASHES : []),
      ...(addsOwnHashes(draft) ? draft.knownGoodHashes : []),
    ])],
  };
}

const configTypeDescriptions: Record<GameConfigType, string> = {
  brawl_mod: "Vanilla Brawl, a launcher mod like Project+, or a modded Brawl ISO",
  game: "Any other Wii or GameCube disc, booted as-is",
};

function configTitle(config: GameConfigSummary): string {
  return config.manifest?.name ?? config.key ?? config.manifest?.game_id ?? config.folder;
}

function configDetail(config: GameConfigSummary): string {
  if (!config.manifest) return config.folder;
  const { game_id: gameId, revision, launcher } = config.manifest;
  const category = config.category ? `${gameConfigTypeLabel(config.category, config.key)} · ` : "";
  return `${category}${launcher ? `Launcher · ${config.key}` : `${gameId} · Rev ${revision}`}`;
}

type SetupPaths = Pick<ClientSettings, "brawlIsoPath" | "projectPlusSdPath">;

/** What an imported config still needs from this player before it can be played. */
function needsSetup(document: GameConfigDocument, dolphinGames: ReadonlyArray<DolphinGame>, paths: SetupPaths): boolean {
  const { manifest } = document;
  const launcher = manifest.launcher;
  const discMissing = !launcher && !dolphinGames.some((game) => game.gameId === manifest.game_id && game.revision === manifest.revision);
  const baseDiscMissing = (manifest.base_disc?.length ?? 0) > 0 && !resolveBaseDisc(manifest.base_disc!, dolphinGames, paths.brawlIsoPath);
  return discMissing || baseDiscMissing ||
    (launcher !== undefined && "path" in launcher && !launcher.path) ||
    manifest.sd_card === "" ||
    manifest.save?.path === "" ||
    (typeof manifest.sd_card === "object" && !paths.projectPlusSdPath);
}

export function GameConfigSettings({ catalog, dolphinGames, callbacks, settings, onAddGameFile }: { catalog: GameConfigCatalog; dolphinGames: ReadonlyArray<DolphinGame>; callbacks: GameConfigCallbacks; settings: SetupPaths; onAddGameFile: (path: string) => void }) {
  const [draft, setDraft] = useState<Draft | null>(null);
  // Imported configs that still need this player's files, set up one at a time.
  const [setupQueue, setSetupQueue] = useState<GameConfigDocument[]>([]);
  const [opening, setOpening] = useState<string | null>(null);
  const [error, setError] = useState("");
  const [dragging, setDragging] = useState(false);
  const [importing, setImporting] = useState(false);
  const [importResults, setImportResults] = useState<ImportResult[]>([]);
  const importPathsRef = useRef<(paths: string[]) => Promise<void>>(async () => undefined);
  const listShown = draft === null && setupQueue.length === 0;

  async function importPaths(paths: string[]) {
    if (paths.length === 0 || importing) return;
    setError("");
    // A new import replaces the last one's results, including its errors.
    setImportResults([]);
    setImporting(true);
    const results: ImportResult[] = [];
    const toSetUp: GameConfigDocument[] = [];
    for (const path of paths) {
      try {
        const folder = await callbacks.importConfig(path);
        results.push({ key: results.length, ok: true, text: `Imported ${setupFileName(path)} as ${folder}` });
        const document = await callbacks.read("user", folder);
        if (needsSetup(document, dolphinGames, settings)) toSetUp.push(document);
      } catch (reason) {
        results.push({ key: results.length, ok: false, text: `${setupFileName(path)}: ${reason instanceof Error ? reason.message : String(reason)}` });
      }
    }
    setImportResults(results);
    setSetupQueue(toSetUp);
    setImporting(false);
  }
  importPathsRef.current = importPaths;

  // Files dropped anywhere on the window import while the list is shown.
  useEffect(() => {
    if (!listShown) return;
    let unlisten: (() => void) | undefined;
    let disposed = false;
    void callbacks.subscribeDragDrop({
      onHover: setDragging,
      onDrop: (paths) => void importPathsRef.current(paths),
    }).then((stop) => {
      if (disposed) stop();
      else unlisten = stop;
    });
    return () => {
      disposed = true;
      unlisten?.();
      setDragging(false);
    };
  }, [listShown]);

  async function browseImport() {
    setError("");
    try {
      const selected = await callbacks.selectImport();
      if (selected) await importPaths([selected]);
    } catch (reason) {
      setError(String(reason));
    }
  }

  async function open(config: GameConfigSummary) {
    setError("");
    setOpening(`${config.source}/${config.folder}`);
    try {
      setDraft(draftFromDocument(await callbacks.read(config.source, config.folder)));
    } catch (reason) {
      setError(String(reason));
    } finally {
      setOpening(null);
    }
  }

  if (draft) return <GameConfigEditor initial={draft} catalog={catalog} dolphinGames={dolphinGames} settings={settings} callbacks={callbacks} onClose={() => setDraft(null)} />;
  if (setupQueue.length > 0) {
    return <ImportSetup
      key={setupQueue[0].folder}
      document={setupQueue[0]}
      remaining={setupQueue.length - 1}
      dolphinGames={dolphinGames}
      settings={settings}
      callbacks={callbacks}
      onAddGameFile={onAddGameFile}
      onDone={() => setSetupQueue((queue) => queue.slice(1))}
    />;
  }

  const bundled = catalog.configs.filter((config) => config.source === "bundled");
  const user = catalog.configs.filter((config) => config.source === "user");
  const row = (config: GameConfigSummary) => {
    const id = `${config.source}/${config.folder}`;
    return <li className="game-config-row" key={id}>
      <span className="game-config-row-text">
        <strong>{configTitle(config)}</strong>
        <small>{configDetail(config)}</small>
        {config.error && <small className="game-config-row-error"><Icon name="alert" />{config.error}</small>}
      </span>
      <button type="button" className="text-button" disabled={opening !== null || !config.manifest} onClick={() => void open(config)}>
        {opening === id ? <>Opening<AnimatedDots /></> : config.source === "bundled" ? "View" : "Edit"}
      </button>
    </li>;
  };

  return <>
    <div><h3>Configs</h3><p className="settings-hint">Each game config describes how Brawlback boots a game, and both players need the same one. Configs that ship with Brawlback are replaced by updates, so they are read-only.</p></div>
    <button className="settings-action" onClick={() => { setError(""); setDraft(emptyDraft()); }}><Icon name="plus" className="settings-action-icon" /><span><strong>New game config</strong></span><Icon name="chevron-right" className="settings-action-arrow" /></button>
    <div className={`game-config-dropzone${dragging ? " active" : ""}`} aria-busy={importing}>
      <Icon name="files" className="game-config-dropzone-icon" />
      <span>
        <strong aria-live="polite">{importing ? <>Importing<AnimatedDots /></> : dragging ? "Release to import" : "Drop a game config here"}</strong>
        <small>An exported .json or .zip, a config folder, or its game.json. Shared configs import into your configs.</small>
      </span>
      <button type="button" className="text-button" disabled={importing} onClick={() => void browseImport()}>Browse</button>
    </div>
    {importResults.length > 0 && <ul className="game-config-import-results" aria-label="Import results">
      {importResults.map((result) => <li className={result.ok ? "ok" : "failed"} key={result.key}><Icon name={result.ok ? "check" : "alert"} />{result.text}</li>)}
    </ul>}
    {error && <p className="error" role="alert">{error}</p>}
    <section className="game-config-group" aria-label="Your game configs">
      <h4>Your configs</h4>
      {user.length === 0 ? <p className="settings-hint">You have not created any game configs.</p> : <ul className="game-config-list">{user.map(row)}</ul>}
    </section>
    <section className="game-config-group" aria-label="Bundled game configs">
      <h4>Bundled with Brawlback</h4>
      {bundled.length === 0 ? <p className="settings-hint">No bundled game configs were found.</p> : <ul className="game-config-list">{bundled.map(row)}</ul>}
    </section>
  </>;
}

function GameConfigEditor({ initial, catalog, dolphinGames, settings, callbacks, onClose }: { initial: Draft; catalog: GameConfigCatalog; dolphinGames: ReadonlyArray<DolphinGame>; settings: SetupPaths; callbacks: GameConfigCallbacks; onClose: () => void }) {
  const [draft, setDraft] = useState(initial);
  const [advancedOpen, setAdvancedOpen] = useState(Boolean(initial.key || initial.replayFolder));
  const [busy, setBusy] = useState<"saving" | "deleting" | "exporting" | "hashing" | GameConfigFileKind | null>(null);
  const [notice, setNotice] = useState("");
  const [hashInput, setHashInput] = useState("");
  // Export writes the saved config, so it waits until edits are saved.
  const unsaved = JSON.stringify(draft) !== JSON.stringify(initial);
  const [confirmDelete, setConfirmDelete] = useState(false);
  // Only a Brawl mod's own launcher, SD card image, and save travel with it; a Dolphin launcher and
  // the Project+ SD card are every player's own.
  const hasOwnFiles = initial.category === "brawl_mod" && (initial.boot === "file" || initial.sdKind === "file" || initial.saveKind !== "none");
  const [exportWithFiles, setExportWithFiles] = useState(false);
  const [error, setError] = useState("");
  const update = (changes: Partial<Draft>) => setDraft((current) => ({ ...current, ...changes }));
  const disabled = draft.readOnly || busy !== null;
  const identity = launcherIdentity(draft);
  const boot = effectiveBoot(draft);
  const brawlMod = draft.category === "brawl_mod";
  const offlineLauncherPath = slotPath(draft.offlineLauncherFile);
  // A config can name a launcher this Dolphin doesn't bundle; keep it selectable instead of dropping it.
  const unlistedOfflineLauncher = Boolean(draft.bundledOfflineLauncher) && !catalog.bundledLaunchers.includes(draft.bundledOfflineLauncher);
  // GameTDB has no revisions, so the player's own copies of a game suggest which one to use.
  const gameListRevisions = (gameId: string) => [...new Set(dolphinGames
    .filter((game) => game.gameId === gameId)
    .map((game) => game.revision))].sort((left, right) => left - right);
  const inGameList = (gameId: string) => dolphinGames.some((game) => game.gameId === gameId);
  // The player's own games lead every title search.
  const ownedIds = [...new Set(dolphinGames.map((game) => game.gameId))];
  const searchOwnedFirst = (query: string, page: number) => callbacks.searchTitles(query, page, ownedIds);
  const [baseDiscTitles, setBaseDiscTitles] = useState<Record<string, string>>({});
  // Dolphin can only hash the player's own disc: the one the saved config uses on this computer.
  const ownsDisc = boot === "disc"
    ? dolphinGames.some((game) => game.gameId === draft.gameId && game.revision === draft.revision)
    : Boolean(resolveBaseDisc(draftDiscIds(draft), dolphinGames, settings.brawlIsoPath));
  const discsChanged = JSON.stringify(draftDiscIds(draft)) !== JSON.stringify(draftDiscIds(initial)) || draft.revision !== initial.revision;
  const hashBlocked = !ownsDisc
    ? boot === "disc" ? `${draft.gameId || "This game"} revision ${draft.revision} isn't in your Dolphin game list` : "None of the base discs are in your Dolphin game list"
    : !draft.folder || discsChanged
      ? "Save the config, then add your disc"
      : undefined;

  // A Brawl mod's disc is Brawl: GameTDB's regions, plus modded ISOs in the player's game list.
  async function searchBrawlTitles(query: string): Promise<GameTitlePage> {
    const listed = (await callbacks.searchTitles("RSB", 0, ownedIds)).entries.filter((entry) => isBrawlDiscId(entry.id));
    const titles = new Map(listed.map((entry) => [entry.id, entry]));
    for (const game of dolphinGames) {
      if (isBrawlDiscId(game.gameId) && !titles.has(game.gameId)) titles.set(game.gameId, { id: game.gameId, title: game.name });
    }
    const terms = query.trim().toLowerCase().split(/\s+/).filter(Boolean);
    const entries = [...titles.values()]
      .filter((entry) => terms.every((term) => `${entry.id} ${entry.title}`.toLowerCase().includes(term)))
      .sort((left, right) => Number(inGameList(right.id)) - Number(inGameList(left.id)));
    return { entries, total: entries.length, page: 0, pageCount: 1 };
  }

  function chooseDiscGame(title: GameTitle) {
    const revisions = gameListRevisions(title.id);
    const nameIsAutomatic = !draft.name || draft.name === draft.gameTitle;
    update({
      gameId: title.id,
      gameTitle: title.title,
      revision: revisions[0] ?? draft.revision,
      name: nameIsAutomatic && title.title ? title.title : draft.name,
    });
  }

  async function chooseFile(kind: GameConfigFileKind, apply: (path: string) => void) {
    setError("");
    setBusy(kind);
    try {
      const selected = await callbacks.selectFile(kind);
      if (selected) apply(selected);
    } catch (reason) {
      setError(String(reason));
    } finally {
      setBusy(null);
    }
  }

  function addPastedHashes() {
    setError("");
    try {
      update({ knownGoodHashes: addKnownGoodHashes(draft.knownGoodHashes, hashInput) });
      setHashInput("");
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : String(reason));
    }
  }

  async function addOwnHash() {
    if (!draft.folder) return;
    setError("");
    setNotice("");
    setBusy("hashing");
    try {
      const hash = await callbacks.hashConfig(draft.folder);
      if (draft.knownGoodHashes.includes(hash)) {
        setNotice("Your hash is already listed");
      } else {
        update({ knownGoodHashes: addKnownGoodHashes(draft.knownGoodHashes, hash) });
      }
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : String(reason));
    } finally {
      setBusy(null);
    }
  }

  async function save() {
    setError("");
    let request: SaveGameConfigRequest;
    try {
      request = requestFromDraft(draft);
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : String(reason));
      return;
    }
    setBusy("saving");
    try {
      await callbacks.save(request);
      onClose();
    } catch (reason) {
      setError(String(reason));
      setBusy(null);
    }
  }

  async function exportConfig() {
    if (!draft.folder) return;
    setError("");
    setNotice("");
    setBusy("exporting");
    try {
      const destination = await callbacks.exportConfig(draft.folder, initial.name || draft.folder, hasOwnFiles && exportWithFiles);
      if (destination) setNotice(`Exported to ${destination}`);
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : String(reason));
    } finally {
      setBusy(null);
    }
  }

  async function remove() {
    if (!draft.folder) return;
    if (!confirmDelete) {
      setConfirmDelete(true);
      return;
    }
    setError("");
    setBusy("deleting");
    try {
      await callbacks.remove(draft.folder);
      onClose();
    } catch (reason) {
      setError(String(reason));
      setBusy(null);
    }
  }

  const fileRow = (label: string, slot: FileSlot, kind: GameConfigFileKind, onSelect: (path: string) => void) =>
    <div className="settings-file-row">
      <strong>{label}</strong>
      <div className="settings-file-value"><span title={slotPath(slot)}>{slotPath(slot) ?? "Not chosen"}</span>
        {!draft.readOnly && <button type="button" disabled={disabled} onClick={() => void chooseFile(kind, onSelect)}>{busy === kind ? <>Selecting<AnimatedDots /></> : slotPath(slot) ? "Change" : "Choose"}</button>}</div>
      <small className="settings-file-note">Stays on this computer. Exported configs leave it out, so each player chooses their own copy.</small>
    </div>;

  return <div className="game-config-editor">
    <header className="game-config-editor-header">
      <button type="button" className="text-button" onClick={onClose} disabled={busy === "saving" || busy === "deleting"}>Back to configs</button>
      <h3>{initial.name || (initial.folder ? initial.gameId : "New game config")}</h3>
      {draft.readOnly && <p className="settings-hint">This config ships with Brawlback and is replaced by updates, so it can't be edited here.</p>}
    </header>
    <fieldset className="game-config-fields" disabled={disabled}>
      <div className="config-type-options" role="radiogroup" aria-label="Config type">
        {(["brawl_mod", "game"] as const).map((category) => <label className={`config-type-option${draft.category === category ? " selected" : ""}`} key={category}>
          <input type="radio" name="config-type" value={category} checked={draft.category === category} onChange={() => update({ category })} />
          <strong>{gameConfigTypeLabel(category, initial.key)}</strong>
          <small>{configTypeDescriptions[category]}</small>
        </label>)}
      </div>
      <label className="game-config-field"><span>Name</span><input value={draft.name} maxLength={64} placeholder="Shown in the game picker" onChange={(event) => update({ name: event.target.value })} /></label>
      {brawlMod && <label className="settings-select"><span><strong>Boots</strong></span><span className="native-selector"><select value={draft.boot} onChange={(event) => update({ boot: event.target.value as BootKind })}>
        <option value="disc">A Brawl ISO from your game list</option>
        <option value="bundled">A launcher bundled with Dolphin</option>
        <option value="file">A launcher file on this computer</option>
      </select><Icon name="chevron-down" /></span></label>}

      {boot === "disc" && <>
        <div className="game-config-field"><span>Game</span><GameTitlePicker
          label="Game"
          value={draft.gameId ? `${draft.gameTitle ? `${draft.gameTitle} · ` : ""}${draft.gameId}` : undefined}
          placeholder={brawlMod ? "Search for Brawl or a modded Brawl ISO" : "Search Wii and GameCube titles"}
          search={brawlMod ? (query) => searchBrawlTitles(query) : searchOwnedFirst}
          unavailable={brawlMod
            ? (id) => isBrawlDiscId(id) ? undefined : "Not a Brawl disc"
            : (id) => isBrawlDiscId(id) ? "Set up Brawl as a Brawl mod" : undefined}
          inGameList={inGameList}
          disabled={disabled}
          onSelect={chooseDiscGame}
        /></div>
        <label className="settings-select"><span><strong>Revision</strong></span><input type="number" min={0} max={255} value={draft.revision} onChange={(event) => update({ revision: Math.max(0, Math.min(255, Math.trunc(Number(event.target.value) || 0))) })} /></label>
        <p className="settings-hint">{draft.gameId && gameListRevisions(draft.gameId).length > 0
          ? `Your game list has ${draft.gameId} revision ${gameListRevisions(draft.gameId).join(", ")}. `
          : ""}The config applies to every copy of {draft.gameId || "this game"} revision {draft.revision}. Players are matched by their game-list entry.</p>
      </>}
      {boot === "bundled" && <label className="settings-select"><span><strong>Launcher</strong></span><span className="native-selector"><select value={draft.bundledLauncher} onChange={(event) => update({ bundledLauncher: event.target.value })}>
        {!catalog.bundledLaunchers.includes(draft.bundledLauncher) && <option value={draft.bundledLauncher}>{draft.bundledLauncher || "Choose a launcher"}</option>}
        {catalog.bundledLaunchers.map((name) => <option value={name} key={name}>{name}</option>)}
      </select><Icon name="chevron-down" /></span></label>}
      {boot === "file" && fileRow("Launcher file", draft.launcherFile, "launcher", (path) => update({ launcherFile: { ...draft.launcherFile, chosen: path } }))}
      {boot === "bundled" && (
        <label className="settings-select">
          <span><strong>Offline launcher</strong></span>
          <span className="native-selector">
            <select
              value={draft.bundledOfflineLauncher}
              onChange={(event) => update({ bundledOfflineLauncher: event.target.value })}
            >
              <option value="">Same as the launcher</option>
              {unlistedOfflineLauncher && (
                <option value={draft.bundledOfflineLauncher}>{draft.bundledOfflineLauncher}</option>
              )}
              {catalog.bundledLaunchers.map((name) => (
                <option value={name} key={name}>{name}</option>
              ))}
            </select>
            <Icon name="chevron-down" />
          </span>
        </label>
      )}
      {boot === "file" && <>
        {fileRow(
          "Offline launcher file",
          draft.offlineLauncherFile,
          "launcher",
          (path) => update({ offlineLauncherFile: { ...draft.offlineLauncherFile, chosen: path } }),
        )}
        <p className="settings-hint">
          {offlineLauncherPath ? "Play offline boots this file." : "Optional. Without one, Play offline boots the launcher above."}
          {!draft.readOnly && offlineLauncherPath && <>
            {" "}
            <button type="button" className="text-button" disabled={disabled} onClick={() => update({ offlineLauncherFile: {} })}>
              Use the launcher instead
            </button>
          </>}
        </p>
      </>}
      {boot !== "disc" && <>
        {identity.gameId && <p className="settings-hint">Dolphin identifies this launcher as {identity.gameId}. Players queue under {draft.key.trim() || `config:${identity.gameId}:0`}.</p>}
        <label className="settings-select"><span><strong>Base disc</strong></span><span className="native-selector"><select value={draft.baseDiscMode} onChange={(event) => update({ baseDiscMode: event.target.value as BaseDiscMode, baseDiscIds: event.target.value === "custom" && initial.baseDiscMode === "custom" ? initial.baseDiscIds : [] })}>
          <option value="none">None</option>
          <option value="brawl">Super Smash Bros. Brawl (any region)</option>
          <option value="custom">Other discs</option>
        </select><Icon name="chevron-down" /></span></label>
        {draft.baseDiscMode === "custom" && <div className="game-config-field"><span>Base discs</span>
          {draft.baseDiscIds.length > 0 && <ul className="title-chips" aria-label="Selected base discs">
            {draft.baseDiscIds.map((id) => <li key={id}>
              <span>{baseDiscTitles[id] ? `${baseDiscTitles[id]} · ${id}` : id}</span>
              {!draft.readOnly && <button type="button" aria-label={`Remove ${id}`} disabled={disabled} onClick={() => update({ baseDiscIds: draft.baseDiscIds.filter((candidate) => candidate !== id) })}><Icon name="close" /></button>}
            </li>)}
          </ul>}
          {!draft.readOnly && <GameTitlePicker
            label="Add a base disc"
            placeholder="Add a Brawl disc"
            search={(query) => searchBrawlTitles(query)}
            unavailable={(id) => isBrawlDiscId(id) ? undefined : "Not a Brawl disc"}
            inGameList={inGameList}
            disabled={disabled || draft.baseDiscIds.length >= 16}
            onSelect={(title) => {
              setBaseDiscTitles((current) => ({ ...current, [title.id]: title.title }));
              if (!draft.baseDiscIds.includes(title.id)) update({ baseDiscIds: [...draft.baseDiscIds, title.id] });
            }}
          />}
          <small>Players can boot this launcher with any of these Brawl discs.</small>
        </div>}
      </>}

      <label className="settings-select"><span><strong>Frame boundary</strong></span><span className="native-selector"><select value={draft.frameBoundary} onChange={(event) => update({ frameBoundary: event.target.value as FrameBoundaryName | "" })}>
        {frameBoundaries.map(([value, label]) => <option value={value} key={value}>{label}</option>)}
      </select><Icon name="chevron-down" /></span></label>

      {brawlMod && <label className="settings-select"><span><strong>SD card</strong></span><span className="native-selector"><select value={draft.sdKind} onChange={(event) => update({ sdKind: event.target.value as SdKind })}>
        <option value="none">None</option>
        <option value="file">An image on this computer</option>
        {initial.sdKind === "project_plus_sd" && <option value="project_plus_sd">The player's Project+ SD card</option>}
      </select><Icon name="chevron-down" /></span></label>}
      {brawlMod && draft.sdKind === "file" && fileRow("SD card image", draft.sdFile, "sd_card", (path) => update({ sdFile: { ...draft.sdFile, chosen: path } }))}

      <label className="settings-select"><span><strong>Save data</strong></span><span className="native-selector"><select value={draft.saveKind} onChange={(event) => update({ saveKind: event.target.value as SaveKind, saveFile: event.target.value === initial.saveKind ? initial.saveFile : {} })}>
        {saveKinds.map(([value, label]) => <option value={value} key={value}>{label}</option>)}
      </select><Icon name="chevron-down" /></span></label>
      {draft.saveKind !== "none" && fileRow(saveKinds.find(([value]) => value === draft.saveKind)![1], draft.saveFile, draft.saveKind, (path) => update({ saveFile: { ...draft.saveFile, chosen: path } }))}

      {
        brawlMod &&
        <SettingsToggle label="Brawl controller tags"
          description="Brings each player's custom controller tag and its button layout into the match"
          checked = {
            draft.controllerTags
          }
          onChange={
            (controllerTags) => update({
              controllerTags
            })
          }
      />}

      <label className="game-config-field game-config-codes"><span>Gecko codes</span><textarea value={draft.geckoCodes} spellCheck={false} rows={8} placeholder={"$Code name\n04000000 60000000"} onChange={(event) => update({ geckoCodes: event.target.value })} /><small>Every code is enabled and the host shares this exact set with every player.</small></label>

      {draftDiscIds(draft).length > 0 && <div className="game-config-field"><span>Known-good discs</span>
        {(usesBrawlHashes(draft) || (addsOwnHashes(draft) && draft.knownGoodHashes.length > 0)) && <ul className="game-config-hashes" aria-label="Known-good disc hashes">
          {usesBrawlHashes(draft) && BRAWL_KNOWN_GOOD_HASHES.map((hash) => <li key={hash}><code>{hash}</code></li>)}
          {addsOwnHashes(draft) && draft.knownGoodHashes.filter((hash) => !usesBrawlHashes(draft) || !BRAWL_KNOWN_GOOD_HASHES.includes(hash)).map((hash) => <li key={hash}>
            <code>{hash}</code>
            {!draft.readOnly && <button type="button" aria-label={`Remove ${hash}`} disabled={disabled} onClick={() => update({ knownGoodHashes: draft.knownGoodHashes.filter((candidate) => candidate !== hash) })}><Icon name="close" /></button>}
          </li>)}
        </ul>}
        {usesBrawlHashes(draft) && <small>The known-good Super Smash Bros. Brawl (NTSC) ISOs are listed for you.{addsOwnHashes(draft) ? " Other regions' discs have their own hashes; add them below." : ""}</small>}
        {addsOwnHashes(draft) && !draft.readOnly && <div className="game-config-hash-add">
          <input value={hashInput} aria-label="Hashes to add" placeholder="Paste MD5 hashes" spellCheck={false} disabled={disabled}
            onChange={(event) => setHashInput(event.target.value)}
            onKeyDown={(event) => {
              if (event.key !== "Enter") return;
              event.preventDefault();
              if (hashInput.trim()) addPastedHashes();
            }} />
          <button type="button" className="text-button" disabled={disabled || !hashInput.trim()} onClick={addPastedHashes}>Add</button>
          <button type="button" className="text-button" disabled={disabled || Boolean(hashBlocked)} title={hashBlocked ?? (boot === "disc" ? "Hashes this game's disc from your Dolphin game list" : "Hashes the base disc this launcher loads on this computer")} onClick={() => void addOwnHash()}>{busy === "hashing" ? <>Hashing<AnimatedDots /></> : "Add my disc"}</button>
        </div>}
        {addsOwnHashes(draft) && !draft.readOnly && hashBlocked && <small>Add my disc: {hashBlocked}.</small>}
        <small>MD5s of {boot === "disc" ? "this game's disc" : "the base discs"} as Dolphin's Verify tab and Redump list them. Players with different listed discs can match; others only match an identical disc.{addsOwnHashes(draft) ? " Hashing a disc reads all of it once." : ""}</small>
      </div>}

      {brawlMod && <div className="game-lobby-advanced">
        <button type="button" className="matchmaking-disclosure" aria-expanded={advancedOpen} onClick={() => setAdvancedOpen((open) => !open)}><Icon name="chevron-right" />Advanced</button>
        {advancedOpen && <div className="matchmaking-foldout game-config-advanced">
          {boot !== "disc" && <label className="game-config-field"><span>Matchmaking key</span><input value={draft.key} maxLength={256} placeholder={identity.gameId ? `config:${identity.gameId}:0` : "Derived from the launcher"} onChange={(event) => update({ key: event.target.value })} /><small>Players only match others using the same key. Keep it when editing a config other players already use.</small></label>}
          <label className="game-config-field"><span>Replay folder</span><input value={draft.replayFolder} maxLength={64} placeholder="Defaults to the game name" onChange={(event) => update({ replayFolder: event.target.value })} /><small>The folder Dolphin saves in-game replays to.</small></label>
        </div>}
      </div>}
    </fieldset>
    {error && <p className="error" role="alert">{error}</p>}
    {notice && <p className="game-config-notice" role="status"><Icon name="check" />{notice}</p>}
    {!draft.readOnly && draft.folder && hasOwnFiles && <SettingsToggle label="Bundle files on export" description="Exports a .zip with this config's launcher, SD card, and save, so players don't choose their own" checked={exportWithFiles} disabled={busy !== null} onChange={setExportWithFiles} />}
    {!draft.readOnly && <footer className="game-config-footer">
      {draft.folder && <button type="button" className="danger" disabled={busy !== null} onClick={() => void remove()} onBlur={() => setConfirmDelete(false)}>{busy === "deleting" ? <>Deleting<AnimatedDots /></> : confirmDelete ? "Confirm delete" : "Delete"}</button>}
      {draft.folder && <button type="button" className="secondary" disabled={busy !== null || unsaved} title={unsaved ? "Save your changes before exporting" : hasOwnFiles && exportWithFiles ? "Save this config and its files as one .zip to share" : "Save this config as one .json file to share"} onClick={() => void exportConfig()}>{busy === "exporting" ? <>Exporting<AnimatedDots /></> : "Export"}</button>}
      <button type="button" className="primary" disabled={busy !== null} onClick={() => void save()}>{busy === "saving" ? <>Saving<AnimatedDots /></> : "Save config"}</button>
    </footer>}
  </div>;
}

/**
 * Asks the player where their own files are after importing a config: the disc (or a launcher's
 * base disc) for Dolphin's game list, and the launcher, SD card, and save the config leaves out.
 */
function ImportSetup({ document, remaining, dolphinGames, settings, callbacks, onAddGameFile, onDone }: { document: GameConfigDocument; remaining: number; dolphinGames: ReadonlyArray<DolphinGame>; settings: SetupPaths; callbacks: GameConfigCallbacks; onAddGameFile: (path: string) => void; onDone: () => void }) {
  const { manifest } = document;
  const [draft, setDraft] = useState(() => {
    const initial = draftFromDocument(document);
    return { ...initial, name: initial.name || document.folder };
  });
  const [addedDisc, setAddedDisc] = useState<string>();
  // The game list when the disc was added; a newer list without the disc means Dolphin rejected it.
  const [listWhenAdded, setListWhenAdded] = useState<ReadonlyArray<DolphinGame>>();
  const [busy, setBusy] = useState<"saving" | GameConfigFileKind | null>(null);
  const [error, setError] = useState("");
  const launcher = manifest.launcher;
  const needsLauncher = launcher !== undefined && "path" in launcher && !launcher.path;
  const needsSd = manifest.sd_card === "";
  const needsSave = manifest.save?.path === "";
  const needsProjectPlusSd = typeof manifest.sd_card === "object" && !settings.projectPlusSdPath;
  const baseDisc = manifest.base_disc ?? [];
  const neededDiscs = launcher ? baseDisc : [manifest.game_id];
  const discFound = launcher
    ? baseDisc.length === 0 || Boolean(resolveBaseDisc(baseDisc, dolphinGames, settings.brawlIsoPath))
    : dolphinGames.some((game) => game.gameId === manifest.game_id && game.revision === manifest.revision);
  // Dolphin identifies an added disc once its game list refreshes.
  const addedEntry = addedDisc ? dolphinGames.find((game) => samePath(game.path, addedDisc)) : undefined;
  const expectedLauncher = `${manifest.game_id.replace(/^ID-/, "")}.dol`;

  async function choose(kind: GameConfigFileKind, apply: (path: string) => void) {
    setError("");
    setBusy(kind);
    try {
      const selected = await callbacks.selectFile(kind);
      if (selected) apply(selected);
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : String(reason));
    } finally {
      setBusy(null);
    }
  }

  async function save() {
    setError("");
    setBusy("saving");
    try {
      await callbacks.save(requestFromDraft(draft));
      onDone();
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : String(reason));
      setBusy(null);
    }
  }

  const row = (label: string, value: string | undefined, done: boolean, action: React.ReactNode, note?: string) =>
    <li className={`import-setup-row${done ? " done" : ""}`}>
      <Icon name={done ? "check" : "alert"} className="import-setup-status" />
      <span>
        <strong>{label}</strong>
        <small title={value}>{value ?? "Not chosen"}</small>
        {note && <small className="import-setup-note">{note}</small>}
      </span>
      {action}
    </li>;
  const chooseButton = (kind: GameConfigFileKind, chosen: boolean, apply: (path: string) => void) =>
    <button type="button" className="text-button" disabled={busy !== null} onClick={() => void choose(kind, apply)}>{busy === kind ? <>Selecting<AnimatedDots /></> : chosen ? "Change" : "Choose"}</button>;

  const discLabel = launcher ? "Base disc" : "Game disc";
  const discValue = discFound
    ? addedDisc ?? "In your Dolphin game list"
    : addedDisc
      ? addedEntry
        ? `${setupFileName(addedDisc)} is ${addedEntry.gameId} revision ${addedEntry.revision}`
        : dolphinGames !== listWhenAdded
          ? `Dolphin could not read ${setupFileName(addedDisc)} as a game disc`
          : `Checking ${setupFileName(addedDisc)}…`
      : undefined;
  const discNote = discFound ? undefined : `Needs ${neededDiscs.join(" or ")}${launcher ? "" : ` revision ${manifest.revision}`}`;

  return <div className="game-config-editor import-setup">
    <header className="game-config-editor-header">
      <h3>Finish setting up {draft.name}</h3>
      <p className="settings-hint">Shared configs leave out each player's own files. Choose where yours are on this computer.{remaining > 0 ? ` ${remaining} more imported ${remaining === 1 ? "config needs" : "configs need"} setup after this one.` : ""}</p>
    </header>
    <ul className="import-setup-list">
      {(neededDiscs.length > 0) && row(discLabel, discValue, discFound, !discFound && chooseButton("disc", Boolean(addedDisc), (path) => {
        setAddedDisc(path);
        setListWhenAdded(dolphinGames);
        onAddGameFile(path);
      }), discNote)}
      {needsLauncher && row("Launcher file", slotPath(draft.launcherFile), Boolean(draft.launcherFile.chosen), chooseButton("launcher", Boolean(draft.launcherFile.chosen), (path) => setDraft((current) => ({ ...current, launcherFile: { chosen: path } }))), `Dolphin needs it named ${expectedLauncher} (or .elf)`)}
      {needsSd && row("SD card image", slotPath(draft.sdFile), Boolean(draft.sdFile.chosen), chooseButton("sd_card", Boolean(draft.sdFile.chosen), (path) => setDraft((current) => ({ ...current, sdFile: { chosen: path } }))))}
      {needsSave && manifest.save && row(saveKinds.find(([value]) => value === manifest.save!.type)![1], slotPath(draft.saveFile), Boolean(draft.saveFile.chosen), chooseButton(manifest.save.type, Boolean(draft.saveFile.chosen), (path) => setDraft((current) => ({ ...current, saveFile: { chosen: path } }))))}
      {needsProjectPlusSd && row("Project+ SD card", undefined, false, null, "Choose it in Settings → Game Files")}
    </ul>
    {error && <p className="error" role="alert">{error}</p>}
    <footer className="game-config-footer">
      <button type="button" className="text-button" disabled={busy !== null} onClick={onDone}>Skip for now</button>
      <button type="button" className="primary" disabled={busy !== null} onClick={() => void save()}>{busy === "saving" ? <>Saving<AnimatedDots /></> : "Save"}</button>
    </footer>
  </div>;
}

/** A searchable, paginated dropdown over GameTDB's Wii and GameCube titles. */
function GameTitlePicker({ label, value, placeholder, search, unavailable, inGameList, disabled = false, onSelect }: {
  label: string;
  value?: string;
  placeholder: string;
  search: (query: string, page: number) => Promise<GameTitlePage>;
  /** Why a title can't be chosen here, or undefined when it can. */
  unavailable?: (id: string) => string | undefined;
  inGameList: (id: string) => boolean;
  disabled?: boolean;
  onSelect: (title: GameTitle) => void;
}) {
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [page, setPage] = useState(0);
  const [result, setResult] = useState<GameTitlePage | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState("");
  const container = useRef<HTMLDivElement>(null);
  const requestId = useRef(0);

  useEffect(() => {
    if (!open) return;
    const current = ++requestId.current;
    setLoading(true);
    const timer = window.setTimeout(() => {
      search(query, page)
        .then((next) => {
          if (current !== requestId.current) return;
          setResult(next);
          setError("");
        })
        .catch((reason) => { if (current === requestId.current) setError(String(reason)); })
        .finally(() => { if (current === requestId.current) setLoading(false); });
    }, query ? 150 : 0);
    return () => window.clearTimeout(timer);
  }, [open, query, page]);

  useEffect(() => {
    if (!open) return;
    const close = (event: PointerEvent) => {
      if (!container.current?.contains(event.target as Node)) setOpen(false);
    };
    window.addEventListener("pointerdown", close);
    return () => window.removeEventListener("pointerdown", close);
  }, [open]);

  function choose(title: GameTitle) {
    onSelect(title);
    setOpen(false);
  }

  const typedId = gameIdFromQuery(query);
  // Words like "smash" also look like IDs, so a typed ID is offered only when it contains a digit
  // (as disc IDs' maker codes do) or nothing in GameTDB matches it.
  const offerTypedId = typedId && result && !loading && (/\d/.test(typedId) || result.total === 0) &&
    !result.entries.some((entry) => entry.id === typedId);
  const typedIdReason = typedId ? unavailable?.(typedId) : undefined;
  const pageCount = result?.pageCount ?? 1;

  return <div className="title-picker" ref={container} onKeyDown={(event) => {
    if (event.key === "Escape" && open) {
      // Also cancels the Escape's close request, which would otherwise close the settings dialog.
      event.preventDefault();
      event.stopPropagation();
      setOpen(false);
    }
  }}>
    <button type="button" className="game-selector-trigger title-picker-trigger" aria-haspopup="listbox" aria-expanded={open} aria-label={label} disabled={disabled} onClick={() => setOpen((current) => !current)}>
      <span className="game-selector-current"><span className={value ? "game-selector-title" : "game-selector-title title-picker-placeholder"}>{value ?? placeholder}</span></span><Icon name="chevron-down" />
    </button>
    {open && <div className="title-picker-panel">
      <div className="game-picker-search"><Icon name="search" /><input autoFocus value={query} placeholder="Search by title or game ID" aria-label={`${label}: search titles`} onChange={(event) => { setQuery(event.target.value); setPage(0); }} /></div>
      {error && <p className="error" role="alert">{error}</p>}
      <ul className="game-picker-list title-picker-list" role="listbox" aria-label={label} aria-busy={loading}>
        {result?.entries.map((entry) => {
          const reason = unavailable?.(entry.id);
          return <li key={entry.id}><button type="button" role="option" aria-selected={false} aria-disabled={Boolean(reason)} disabled={Boolean(reason)} onClick={() => choose(entry)}>
            <span><strong>{entry.title}</strong><small>{reason ? `${entry.id} · ${reason}` : entry.id}</small></span>
            {!reason && inGameList(entry.id) && <span className="title-picker-owned">In your games</span>}
          </button></li>;
        })}
        {offerTypedId && <li><button type="button" role="option" aria-selected={false} aria-disabled={Boolean(typedIdReason)} disabled={Boolean(typedIdReason)} onClick={() => choose({ id: typedId, title: "" })}>
          <span><strong>Use game ID {typedId}</strong><small>{typedIdReason ?? "For a title GameTDB does not list"}</small></span>
        </button></li>}
        {!result && loading && <li className="game-picker-empty">Loading GameTDB titles<AnimatedDots /></li>}
        {result && result.total === 0 && !offerTypedId && <li className="game-picker-empty">No matching titles</li>}
      </ul>
      <footer className="title-picker-pagination">
        <button type="button" className="text-button" disabled={loading || page === 0} onClick={() => setPage((current) => current - 1)}>Previous</button>
        <span aria-live="polite">{result ? `Page ${result.page + 1} of ${pageCount} · ${result.total.toLocaleString()} titles` : "Titles from GameTDB"}</span>
        <button type="button" className="text-button" disabled={loading || page + 1 >= pageCount} onClick={() => setPage((current) => current + 1)}>Next</button>
      </footer>
    </div>}
  </div>;
}
