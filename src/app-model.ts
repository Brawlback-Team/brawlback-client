import type { AntiAliasing, AspectRatio, AudioBackend, BrawlControllerAction, BrawlControllerTagProfile, ClientSettings, LatencyMode, OnScreenDisplayToggle, ShaderCompilationMode, TextureFiltering, User, VideoBackend } from "./types";

export type GameId = string;
export type AuthMode = "login" | "register";
export type ActiveView = "lobby" | "replays";

export interface ClientUpdate {
  version: string;
  downloadUrl: string;
  sha256: string;
  size: number;
  publishedAt: string;
}
export interface ClientUpdateProgress {
  downloaded: number;
  total: number;
}
export type ClientUpdatePhase = "prompt" | "downloading" | "installing";

/** Bytes a zipped config export has written so far, out of its total. */
export interface GameConfigExportProgress {
  written: number;
  total: number;
}
export type QueueState = "idle" | "verifying" | "searching" | "checking" | "matched";
export type LaunchState = "idle" | "launching" | "connecting" | "started" | "failed";
export type SetupKind = "brawl" | "project-plus";

export interface GameOption {
  id: GameId;
  name: string;
  bannerDataUrl?: string;
  category?: GameConfigType;
}

export interface ClientState {
  settings: ClientSettings;
  token: string;
  user: User | null;
}

export interface ChatLine {
  key: string;
  messageId?: string;
  authorId?: string;
  author: string;
  body: string;
  system?: boolean;
}

export type ModerationCommand = "mute" | "unmute" | "ban" | "unban";

export interface DolphinExited {
  matchId: string;
  result: "normal" | "failed" | "error" | "unknown" | "restart" | "cancelled";
  exitCode: number | null;
}

export interface DolphinStatus {
  schemaVersion: 1;
  matchId: string;
  sequence: number;
  state: "preparing" | "connecting" | "synchronizing" | "started" | "failed" | "stopped";
  reason: string;
}

export interface DolphinGame {
  name: string;
  path: string;
  gameId: string;
  revision: number;
  discNumber: number;
  platform: number;
  region: number;
  country: number;
  regionName: string;
  bannerDataUrl: string;
}

export interface ReplayEntry {
  path: string;
  folder: string;
  fileName: string;
  game: string;
  gameKey: string;
  size: number;
  modifiedMs: number;
  recordedAt?: string;
  playerCount: number;
  playerNames: string[];
  characters: string[];
}

export interface PlayerMenu {
  player: User;
  x: number;
  y: number;
}

export interface CreateLobbySubmission {
  name: string;
  game: GameId;
  maxPlayers: 2 | 3 | 4;
  password: string;
  latencyOverrideEnabled: boolean;
  latencyOverrideDelay: number;
  latencyOverrideRollback: number;
}

export const SAFE_LATENCY_MODE: LatencyMode = "safe";

export const defaultControllerTagProfile: BrawlControllerTagProfile = {
  enabled: false,
  tag: "",
  rumble: true,
  l: 3,
  r: 3,
  z: 4,
  tauntUp: 10,
  tauntSide: 11,
  tauntDown: 12,
  a: 0,
  b: 1,
  cStick: 5,
  y: 2,
  x: 2,
  tapJump: true,
};

const BRAWL_BUTTON_ACTIONS = new Set([0, 1, 2, 3, 4, 10, 11, 12, 14]);
const BRAWL_C_STICK_ACTIONS = new Set([0, 1, 2, 3, 4, 5, 10, 11, 12, 14]);

export function normalizeControllerTagProfile(profile?: Partial<BrawlControllerTagProfile>): BrawlControllerTagProfile {
  const merged = { ...defaultControllerTagProfile, ...(profile ?? {}) };
  const button = (value: number, fallback: BrawlControllerAction) =>
    (BRAWL_BUTTON_ACTIONS.has(value) ? value : fallback) as BrawlControllerAction;
  // Older clients exposed 0x09 as C-stick Taunt. Project+'s stored value is 0x0A.
  const storedCStick = Number(merged.cStick);
  const legacyCStick = storedCStick === 9 ? 10 : storedCStick;
  const cStick = (BRAWL_C_STICK_ACTIONS.has(legacyCStick) ? legacyCStick : defaultControllerTagProfile.cStick) as BrawlControllerAction;

  return {
    enabled: Boolean(merged.enabled),
    tag: normalizeBrawlTag(merged.tag),
    rumble: Boolean(merged.rumble),
    l: button(merged.l, defaultControllerTagProfile.l),
    r: button(merged.r, defaultControllerTagProfile.r),
    z: button(merged.z, defaultControllerTagProfile.z),
    tauntUp: button(merged.tauntUp, defaultControllerTagProfile.tauntUp),
    tauntSide: button(merged.tauntSide, defaultControllerTagProfile.tauntSide),
    tauntDown: button(merged.tauntDown, defaultControllerTagProfile.tauntDown),
    a: button(merged.a, defaultControllerTagProfile.a),
    b: button(merged.b, defaultControllerTagProfile.b),
    cStick,
    y: button(merged.y, defaultControllerTagProfile.y),
    x: button(merged.x, defaultControllerTagProfile.x),
    tapJump: Boolean(merged.tapJump),
  };
}

const BRAWL_DEFAULT_LAYOUT: number[] = [
  0x03, 0x03, 0x04, 0x0a, 0x0b, 0x0c, 0x00, 0x01, 0x05, 0x02, 0x02, 0x80,
  0x01, 0x00, 0x05, 0x09, 0x03, 0x04, 0x02, 0x04, 0x0a, 0x0c, 0x0b, 0x00,
  0x01, 0x04, 0x03, 0x02, 0x02, 0x04, 0x03, 0x40, 0x03, 0x03, 0x04, 0x04,
  0x0a, 0x0b, 0x0c, 0x00, 0x01, 0x05, 0x02, 0x02, 0x80,
];

export function normalizeBrawlTag(value: string): string {
  // This is Brawl's literal sora_menu_name keyboard repertoire. Dolphin converts the supported
  // narrow aliases below to the exact fullwidth UTF-16BE code units stored in autosv0.bin.
  const keyboardCharacters = new Set(Array.from(
    "　＠（）＾：；ＡＢＣＤＥＦＧＨＩＪＫＬＭＮＯＰＱＲＳＴＵＶＷＸＹＺ" +
    "ａｂｃｄｅｆｇｈｉｊｋｌｍｎｏｐｑｒｓｔｕｖｗｘｙｚ！？＆％＄・，．／～" +
    "１２３４５６７８９－＋×＝０" +
    "ÀÁÂÄàáâäÇçÈÉÊËèéêëÌÍÎÏìíîïÒÓÔÖŒòóôöœÑñßÞþÙÚÛÜùúûü" +
    "¡¿￡€＿′°＃↑↓→←" +
    "あいうえおぁぃぅぇぉかきくけこさしすせそたちつてとっなにぬねのはひふへほ" +
    "まみむめもやゆよゃゅょらりるれろわをんゎー、。" +
    "がぎぐげござじずぜぞだぢづでどばびぶべぼぱぴぷぺぽ" +
    "アイウエオァィゥェォカキクケコサシスセソタチツテトッナニヌネノハヒフヘホ" +
    "マミムメモヤユヨャュョラリルレロワヲンヮ" +
    "ガギグゲゴザジズゼゾダヂヅデドバビブベボパピプペポヴ",
  ));
  const narrowAliases = new Set(Array.from(
    " !#$%&'()+,-./0123456789:;=?@ABCDEFGHIJKLMNOPQRSTUVWXYZ^_abcdefghijklmnopqrstuvwxyz~·£",
  ));

  const normalized: string[] = [];
  for (const character of value.normalize("NFC")) {
    if (keyboardCharacters.has(character) || narrowAliases.has(character)) {
      normalized.push(character);
      if (normalized.length === 5) break;
    }
  }
  return normalized.join("");
}

export function controllerTagSessionFields(settings: ClientSettings, supportsControllerTags: boolean): { controller_tag: string; controller_profile: string } {
  const profile = settings.controllerTagProfile;
  if (!profile.enabled || !supportsControllerTags) {
    return { controller_tag: "", controller_profile: "" };
  }

  const tag = normalizeBrawlTag(profile.tag);
  if (!tag) return { controller_tag: "", controller_profile: "" };

  const layout = [...BRAWL_DEFAULT_LAYOUT];
  layout[0] = profile.l;
  layout[1] = profile.r;
  layout[2] = profile.z;
  layout[3] = profile.tauntUp;
  layout[4] = profile.tauntSide;
  layout[5] = profile.tauntDown;
  layout[6] = profile.a;
  layout[7] = profile.b;
  layout[8] = profile.cStick;
  layout[9] = profile.y;
  layout[10] = profile.x;
  // Project+ uses bits 4-6 to mark the tag's controller mappings as complete.
  layout[11] = 0x70 | (profile.tapJump ? 0x80 : 0x00);
  const bytes = [profile.rumble ? 1 : 0, ...layout];
  return {
    controller_tag: tag,
    controller_profile: bytes.map((byte) => byte.toString(16).padStart(2, "0")).join(""),
  };
}

export function controllerTypeForSession(settings: ClientSettings): ClientSettings["controllerType"] {
  // Random Inputs emits the deterministic GameCube C-stick/trigger test pattern. Advertising the
  // seat as a Wii Remote would make both peers decode that seat through the Wii Remote path and
  // bypass the generator entirely.
  return settings.enableRandomInputs ? "gamecube" : settings.controllerType;
}

export function rollbackWindowProposal(settings: ClientSettings): { rollback_window_override?: number } {
  return settings.latencyOverrideEnabled
    ? { rollback_window_override: settings.latencyOverrideRollback }
    : {};
}

export const defaultSettings: ClientSettings = {
  serverUrl: import.meta.env?.VITE_BRAWLBACK_SERVER_URL?.trim() || "wss://15.204.91.26",
  settingsDefaultsVersion: 3,
  saveReplays: true,
  disableProjectPlusMusic: false,
  enableDeepLogging: false,
  enableNetplayReplays: true,
  enableRandomInputs: false,
  remoteRamMatch: false,
  startFullscreen: false,
  aspectRatio: 5,
  videoBackend: "Vulkan",
  internalResolution: 1,
  // This Dolphin build defaults to skip drawing, unlike upstream Dolphin.
  shaderCompilationMode: 3,
  waitForShadersBeforeStarting: false,
  loadCustomTextures: false,
  antiAliasing: { samples: 1, supersampling: false },
  textureFiltering: { mode: 0, anisotropy: -1 },
  postProcessingShader: "",
  // This Dolphin build shows FPS by default, unlike upstream Dolphin.
  showFps: true,
  showFrameTimes: false,
  showNetplayPing: true,
  showNetplayChat: true,
  audioBackend: "Cubeb",
  // This Dolphin build defaults to 10 percent, unlike upstream Dolphin.
  volume: 10,
  controllerType: "gamecube",
  controllerTagProfile: defaultControllerTagProfile,
  latencyMode: SAFE_LATENCY_MODE,
  latencyOverrideEnabled: false,
  latencyOverrideDelay: 1,
  latencyOverrideRollback: 5,
  maximumMatchPingMs: 150,
  brawlIsoPath: "",
  projectPlusSdPath: "",
  otherGamesPath: "",
  extraGameFiles: [],
  setupComplete: false,
  dolphinGraphicsSynced: false,
};

export function defaultLobbyName(displayName: string): string {
  return `${displayName}'s Lobby`.slice(0, 32);
}

const INTERNAL_RESOLUTION_TARGETS: ReadonlyArray<string> = [
  "",
  "720p",
  "1080p",
  "1440p",
  "",
  "4K",
  "",
  "5K",
  "",
  "",
  "",
  "8K",
];

export function internalResolutionLabel(scale: number): string {
  if (scale === 0) return "Auto (Multiple of 640x528)";
  const width = 640 * scale;
  const height = 528 * scale;
  const target = INTERNAL_RESOLUTION_TARGETS[scale - 1] ?? "";
  const base = scale === 1 ? `Native (${width}x${height})` : `${scale}× Native (${width}x${height})`;
  return target ? `${base} for ${target}` : base;
}

export const ON_SCREEN_DISPLAY_TOGGLES: ReadonlyArray<readonly [OnScreenDisplayToggle, string]> = [
  ["showFps", "Show FPS"],
  ["showFrameTimes", "Show frame times"],
  ["showNetplayPing", "Show netplay ping"],
  ["showNetplayChat", "Show netplay chat"],
];

// The Dolphin-synced settings that can be changed while Dolphin is running a game. Set one to false
// to lock it during games, such as after finding it desyncs rollback, and a setting that is not
// listed stays locked. All of them are locked while Configure Dolphin is open.
const LIVE_DOLPHIN_SETTINGS: Partial<Record<keyof ClientSettings, boolean>> = {
  internalResolution: true,
  aspectRatio: true,
  shaderCompilationMode: true,
  antiAliasing: true,
  textureFiltering: true,
  postProcessingShader: true,
  showFps: true,
  showFrameTimes: true,
  showNetplayPing: true,
  showNetplayChat: true,
  volume: true,
  // Dolphin only reads these when a game starts.
  startFullscreen: false,
  videoBackend: false,
  waitForShadersBeforeStarting: false,
  loadCustomTextures: false,
  audioBackend: false,
  // Not synced with Dolphin's config, but sent to Dolphin when a game starts.
  controllerType: false,
  controllerTagProfile: false,
};

// The live settings Configure Dolphin also applies while it is open. Dolphin overwrites the others
// when it saves.
const CONFIGURE_DOLPHIN_LIVE_SETTINGS: Partial<Record<keyof ClientSettings, boolean>> = {
  volume: true,
};

/** Why a Dolphin-synced setting cannot be changed right now, or "" when it can. */
export function dolphinSettingLockReason(
  setting: keyof ClientSettings,
  dolphin: { configureOpen: boolean; gameRunning: boolean },
): string {
  if (dolphin.configureOpen && !CONFIGURE_DOLPHIN_LIVE_SETTINGS[setting]) return "Close Dolphin to change this here";
  if (dolphin.gameRunning && !LIVE_DOLPHIN_SETTINGS[setting]) return "Can't be changed during a game";
  return "";
}

export function isAspectRatio(value: unknown): value is AspectRatio {
  return value === 0 || value === 1 || value === 2 || value === 3 || value === 4 || value === 5;
}

export function isShaderCompilationMode(value: unknown): value is ShaderCompilationMode {
  return value === 0 || value === 1 || value === 2 || value === 3;
}

// Dolphin's Graphics window lists the sample counts the GPU supports. These are the common ones, and
// Dolphin falls back to none for one the GPU lacks.
export const ANTI_ALIASING_CHOICES: ReadonlyArray<readonly [AntiAliasing, string]> = [
  [{ samples: 1, supersampling: false }, "None"],
  [{ samples: 2, supersampling: false }, "2x MSAA"],
  [{ samples: 4, supersampling: false }, "4x MSAA"],
  [{ samples: 8, supersampling: false }, "8x MSAA"],
  [{ samples: 2, supersampling: true }, "2x SSAA"],
  [{ samples: 4, supersampling: true }, "4x SSAA"],
  [{ samples: 8, supersampling: true }, "8x SSAA"],
];

/** The choice's index, or -1. One sample is no anti-aliasing whatever SSAA says, as in Dolphin. */
export function antiAliasingChoice(value: AntiAliasing): number {
  if (value.samples === 1) return 0;
  return ANTI_ALIASING_CHOICES.findIndex(([choice]) =>
    choice.samples === value.samples && choice.supersampling === value.supersampling);
}

export function isAntiAliasing(value: unknown): value is AntiAliasing {
  const candidate = value as AntiAliasing | null | undefined;
  return typeof candidate?.samples === "number" && typeof candidate.supersampling === "boolean"
    && antiAliasingChoice(candidate) >= 0;
}

// Dolphin's Graphics window choices, in its order.
export const TEXTURE_FILTERING_CHOICES: ReadonlyArray<readonly [TextureFiltering, string]> = [
  [{ mode: 0, anisotropy: -1 }, "Default"],
  [{ mode: 0, anisotropy: 0 }, "1x Anisotropic"],
  [{ mode: 0, anisotropy: 1 }, "2x Anisotropic"],
  [{ mode: 0, anisotropy: 2 }, "4x Anisotropic"],
  [{ mode: 0, anisotropy: 3 }, "8x Anisotropic"],
  [{ mode: 0, anisotropy: 4 }, "16x Anisotropic"],
  [{ mode: 1, anisotropy: 0 }, "Force Nearest and 1x Anisotropic"],
  [{ mode: 2, anisotropy: 0 }, "Force Linear and 1x Anisotropic"],
  [{ mode: 2, anisotropy: 1 }, "Force Linear and 2x Anisotropic"],
  [{ mode: 2, anisotropy: 2 }, "Force Linear and 4x Anisotropic"],
  [{ mode: 2, anisotropy: 3 }, "Force Linear and 8x Anisotropic"],
  [{ mode: 2, anisotropy: 4 }, "Force Linear and 16x Anisotropic"],
];

/** The choice's index, or -1. */
export function textureFilteringChoice(value: TextureFiltering): number {
  return TEXTURE_FILTERING_CHOICES.findIndex(([choice]) =>
    choice.mode === value.mode && choice.anisotropy === value.anisotropy);
}

export function isTextureFiltering(value: unknown): value is TextureFiltering {
  const candidate = value as TextureFiltering | null | undefined;
  return typeof candidate?.mode === "number" && typeof candidate.anisotropy === "number"
    && textureFilteringChoice(candidate) >= 0;
}

export const AUDIO_BACKEND_CHOICES: ReadonlyArray<readonly [AudioBackend, string]> = [
  ["Cubeb", "Cubeb"],
  ["WASAPI (Exclusive Mode)", "WASAPI (Exclusive Mode)"],
  ["No Audio Output", "No audio output"],
];

export function isAudioBackend(value: unknown): value is AudioBackend {
  return AUDIO_BACKEND_CHOICES.some(([backend]) => backend === value);
}

export function isVolume(value: unknown): value is number {
  return Number.isInteger(value) && Number(value) >= 0 && Number(value) <= 100;
}

/**
 * Every setting back to its default, except what the player set up: the game files and folders,
 * the server, and whether setup and the first Dolphin sync have happened.
 */
export function resetSettings(settings: ClientSettings): ClientSettings {
  return {
    ...defaultSettings,
    serverUrl: settings.serverUrl,
    settingsDefaultsVersion: settings.settingsDefaultsVersion,
    brawlIsoPath: settings.brawlIsoPath,
    projectPlusSdPath: settings.projectPlusSdPath,
    otherGamesPath: settings.otherGamesPath,
    extraGameFiles: settings.extraGameFiles,
    setupComplete: settings.setupComplete,
    dolphinGraphicsSynced: settings.dolphinGraphicsSynced,
  };
}

export function isVideoBackend(value: unknown): value is VideoBackend {
  return value === "D3D" || value === "D3D12" || value === "Vulkan" || value === "OGL";
}

export function isInternalResolution(value: unknown): value is number {
  return Number.isInteger(value) && Number(value) >= 0 && Number(value) <= 12;
}

export function dolphinGameKey(game: Pick<DolphinGame, "gameId" | "revision" | "discNumber" | "platform" | "region" | "country">): string {
  return [
    "dolphin",
    encodeURIComponent(game.gameId),
    game.revision,
    game.discNumber,
    game.platform,
    game.region,
    game.country,
  ].join(":");
}

export function gameName(game: string, options: ReadonlyArray<GameOption> = []): string {
  return options.find((candidate) => candidate.id === game)?.name ?? game;
}

export function setupFileName(path: string): string {
  return path.split(/[\\/]/).filter(Boolean).pop() ?? path;
}

export type FrameBoundaryName = "brawl_hook" | "vi_begin_field" | "vi_end_field" | "vi_new_field" | "vi_pre_new_field" | "vi_pre_si_poll";
export type GameConfigSaveType = "gamecube_memory_card" | "wii_nand" | "wii_data_bin";
export type GameConfigUserFile = "project_plus_sd";
export type GameConfigLauncher = { path: string } | { bundled: string };
export type GameConfigSdCard = string | { user_file: GameConfigUserFile };
export type GameConfigSource = "bundled" | "user";
/** A Brawl mod is vanilla Brawl or anything built on it; a game is any other disc. */
export type GameConfigType = "game" | "brawl_mod";

export const gameConfigTypeLabels: Record<GameConfigType, string> = {
  brawl_mod: "Brawl mod",
  game: "Game",
};

/** The `game.json` document, with the snake_case keys it has on disk. */
export interface GameConfigManifest {
  schema_version: number;
  type?: GameConfigType;
  name?: string;
  key?: string;
  game_id: string;
  revision: number;
  launcher?: GameConfigLauncher;
  /** What Play offline boots; without one it boots `launcher`. */
  offline_launcher?: GameConfigLauncher;
  base_disc?: string[];
  frame_boundary?: FrameBoundaryName;
  gecko_codes?: string;
  sd_card?: GameConfigSdCard;
  save?: { type: GameConfigSaveType; path: string };
  controller_tags?: boolean;
  replay_folder?: string;
  known_good_hashes?: string[];
}

export interface GameConfigSummary {
  folder: string;
  source: GameConfigSource;
  category: GameConfigType | null;
  key: string | null;
  manifest: GameConfigManifest | null;
  error: string | null;
}

export interface GameConfigCatalog {
  configs: GameConfigSummary[];
  bundledLaunchers: string[];
  bundledLauncherDirectory: string | null;
}

export const emptyGameConfigCatalog: GameConfigCatalog = { configs: [], bundledLaunchers: [], bundledLauncherDirectory: null };

export interface GameConfigDocument {
  folder: string;
  source: GameConfigSource;
  category: GameConfigType;
  manifest: GameConfigManifest;
  geckoCodes: string;
}

/** A file slot: one inside the config folder, the player's own file, or not chosen yet. */
export type ConfigFileInput = { kind: "existing"; path: string } | { kind: "local"; path: string } | { kind: "unset" };
export type LauncherInput = { kind: "bundled"; file: string } | ConfigFileInput;
export type SdCardInput = { kind: "user_file"; user_file: GameConfigUserFile } | ConfigFileInput;
export type GameConfigFileKind = "launcher" | "sd_card" | "disc" | GameConfigSaveType;

export interface SaveGameConfigRequest {
  folder: string | null;
  type: GameConfigType;
  name: string;
  key: string | null;
  gameId: string;
  revision: number;
  launcher: LauncherInput | null;
  offlineLauncher: LauncherInput | null;
  baseDisc: string[];
  frameBoundary: FrameBoundaryName | null;
  geckoCodes: string;
  sdCard: SdCardInput | null;
  save: { type: GameConfigSaveType; file: ConfigFileInput } | null;
  controllerTags: boolean;
  replayFolder: string | null;
  knownGoodHashes: string[];
}

/** The server accepts at most this many known-good hashes in one queue request. */
export const MAX_KNOWN_GOOD_HASHES = 32;

/** A disc hash: the lowercase hex MD5 Dolphin's Verify tab shows and Redump lists. */
export function isDiscHash(value: string): boolean {
  return /^[0-9a-f]{32}$/.test(value);
}

/** Adds pasted disc hashes, separated by spaces, commas, or lines, to a known-good list. */
export function addKnownGoodHashes(current: ReadonlyArray<string>, pasted: string): string[] {
  const pastedHashes = pasted.split(/[\s,;]+/).filter(Boolean);
  const invalid = pastedHashes.find((hash) => !isDiscHash(hash.toLowerCase()));
  if (invalid) throw new Error(`${invalid} is not a disc hash; a disc hash is an MD5 of 32 hex characters`);
  const added = [...new Set([...current, ...pastedHashes.map((hash) => hash.toLowerCase())])];
  if (added.length > MAX_KNOWN_GOOD_HASHES) throw new Error(`A config can list at most ${MAX_KNOWN_GOOD_HASHES} known-good hashes`);
  return added;
}

/** What the queue sends for a game: its own hash and the setups its known-good discs accept. */
export interface GameHashes {
  gameHash: string;
  acceptedGameHashes: string[];
}

/** A playable game: a launcher config, or a disc from Dolphin's game list and its optional config. */
export interface GameDefinition {
  id: GameId;
  name: string;
  category: GameConfigType;
  kind: "launcher" | "disc";
  bannerDataUrl?: string;
  disc?: DolphinGame;
  baseDisc: string[];
  requiresProjectPlusSd: boolean;
  controllerTags: boolean;
  error?: string;
}

export interface GameAvailability {
  available: boolean;
  reason?: string;
  needsSetup?: boolean;
}

export interface FileDragHandlers {
  onHover: (hovering: boolean) => void;
  onDrop: (paths: string[]) => void;
}

/** A Wii or GameCube title from GameTDB. */
export interface GameTitle {
  id: string;
  title: string;
}

export interface GameTitlePage {
  entries: GameTitle[];
  total: number;
  page: number;
  pageCount: number;
}

/** Whether a search query is itself a disc or channel ID, for titles GameTDB does not list. */
export function gameIdFromQuery(query: string): string | undefined {
  const id = query.trim().toUpperCase();
  return /^[A-Z0-9]{4,6}$/.test(id) ? id : undefined;
}

/** The disc IDs the setup wizard accepts for the selected Brawl ISO. */
export const BRAWL_DISC_IDS: ReadonlyArray<string> = ["RSBE01", "RSBP01", "RSBJ01", "RSBK01"];

/** Whether a disc ID is Brawl's: any region, and modded ISOs that only change the maker code. */
export function isBrawlDiscId(id: string): boolean {
  return id.toUpperCase().startsWith("RSB");
}

/** The known-good Brawl ISOs every Brawl mod lists, as the bundled Project+ and Brawl configs do. */
export const BRAWL_KNOWN_GOOD_HASHES: ReadonlyArray<string> = [
  "d18726e6dfdc8bdbdad540b561051087",
  "d8560b021835c9234c28be7ff9bcaaeb",
  "5052e2e15f22772ab6ce4fd078221e96",
  "52ce7160ced2505ad5e397477d0ea4fe",
  "9f677c78eacb7e9b8617ab358082be32",
  "1c4d6175e3cbb2614bd805d32aea7311",
];

/** The game ID Dolphin assigns to a DOL or ELF file. */
export function launcherGameId(fileName: string): string {
  const dot = fileName.lastIndexOf(".");
  return `ID-${dot === -1 ? fileName : fileName.slice(0, dot)}`;
}

function comparablePath(path: string): string {
  return path.replace(/^\\\\\?\\/, "").replace(/\\/g, "/").replace(/\/+$/, "").toLocaleLowerCase();
}

function comparableDirectory(path: string): string {
  const normalized = comparablePath(path);
  return normalized.slice(0, Math.max(0, normalized.lastIndexOf("/")));
}

function usesProjectPlusSd(manifest: GameConfigManifest | null | undefined): boolean {
  return typeof manifest?.sd_card === "object" && manifest.sd_card.user_file === "project_plus_sd";
}

// Brawl mods come first, then games; each alphabetically.
const byCategoryAndName = (left: GameDefinition, right: GameDefinition) =>
  Number(left.category === "game") - Number(right.category === "game") || left.name.localeCompare(right.name);

export function buildGameDefinitions(catalog: GameConfigCatalog, dolphinGames: ReadonlyArray<DolphinGame>): GameDefinition[] {
  const configs = catalog.configs.filter((config) => config.manifest);
  const launcherConfigs = configs.filter((config) => config.manifest?.launcher && config.key);
  const discConfigs = configs.filter((config) => !config.manifest?.launcher);
  // Launcher files and the discs they chain-load are parts of other games, not games themselves,
  // unless a config describes that disc directly (vanilla Brawl as a Brawl mod, for example).
  const launcherIds = new Set(launcherConfigs.map((config) => config.manifest!.game_id));
  for (const config of launcherConfigs) {
    const offline = config.manifest!.offline_launcher;
    const fileName = offline && ("bundled" in offline ? offline.bundled : offline.path.split(/[\\/]/).pop());
    if (fileName) launcherIds.add(launcherGameId(fileName));
  }
  const baseDiscIds = new Set(configs.flatMap((config) => config.manifest?.base_disc ?? []));
  const launcherDirectory = catalog.bundledLauncherDirectory ? comparablePath(catalog.bundledLauncherDirectory) : undefined;

  const launchers = launcherConfigs.map((config): GameDefinition => {
    const manifest = config.manifest!;
    const baseDisc = manifest.base_disc ?? [];
    return {
      id: config.key!,
      name: manifest.name ?? config.key!,
      category: config.category ?? "brawl_mod",
      kind: "launcher",
      bannerDataUrl: dolphinGames.find((game) => game.gameId === manifest.game_id)?.bannerDataUrl ??
        dolphinGames.find((game) => baseDisc.includes(game.gameId))?.bannerDataUrl,
      baseDisc,
      requiresProjectPlusSd: usesProjectPlusSd(manifest),
      controllerTags: Boolean(manifest.controller_tags),
      error: config.error ?? undefined,
    };
  });

  const discs = new Map<string, GameDefinition>();
  for (const game of dolphinGames) {
    if (game.revision > 255 || launcherIds.has(game.gameId)) continue;
    if (launcherDirectory && comparableDirectory(game.path) === launcherDirectory) continue;
    const id = dolphinGameKey(game);
    if (discs.has(id)) continue;
    const config = discConfigs.find((candidate) => candidate.manifest!.game_id === game.gameId && candidate.manifest!.revision === game.revision);
    if (!config && baseDiscIds.has(game.gameId)) continue;
    discs.set(id, {
      id,
      name: config?.manifest?.name ?? `${game.name} · ${game.gameId} · ${game.regionName || "Unknown region"} · Rev ${game.revision}`,
      category: config?.category ?? "game",
      kind: "disc",
      bannerDataUrl: game.bannerDataUrl,
      disc: game,
      baseDisc: [],
      requiresProjectPlusSd: usesProjectPlusSd(config?.manifest),
      controllerTags: Boolean(config?.manifest?.controller_tags),
      error: config?.error ?? undefined,
    });
  }
  return [...launchers, ...discs.values()].sort(byCategoryAndName);
}

/**
 * The disc a config's known-good hashes describe on this computer: the disc a game config boots,
 * or the base disc a launcher chain-loads. Undefined when there is none to hash.
 */
export function configDiscPath(manifest: GameConfigManifest, dolphinGames: ReadonlyArray<DolphinGame>, brawlIsoPath: string): string | undefined {
  if (manifest.launcher) return resolveBaseDisc(manifest.base_disc ?? [], dolphinGames, brawlIsoPath);
  return dolphinGames.find((game) => game.gameId === manifest.game_id && game.revision === manifest.revision)?.path;
}

/**
 * Picks the base disc a launcher chain-loads. The setup wizard's Brawl ISO is preferred when it
 * qualifies, and stands in for the game list until Dolphin has reported it.
 */
export function resolveBaseDisc(baseDisc: ReadonlyArray<string>, dolphinGames: ReadonlyArray<DolphinGame>, brawlIsoPath: string): string | undefined {
  if (baseDisc.length === 0) return undefined;
  const candidates = dolphinGames
    .filter((game) => baseDisc.includes(game.gameId))
    .sort((left, right) => left.path.localeCompare(right.path));
  const preferred = brawlIsoPath ? comparablePath(brawlIsoPath) : undefined;
  const match = candidates.find((game) => comparablePath(game.path) === preferred) ?? candidates[0];
  if (match) return match.path;
  // Once the game list reports the setup ISO, its real ID decides; a PAL Brawl ISO does not stand
  // in for a launcher that needs RSBE01.
  if (!brawlIsoPath || dolphinGames.some((game) => comparablePath(game.path) === preferred)) return undefined;
  return baseDisc.some((id) => BRAWL_DISC_IDS.includes(id)) ? brawlIsoPath : undefined;
}

export function gameAvailability(definition: GameDefinition | undefined, settings: ClientSettings, dolphinGames: ReadonlyArray<DolphinGame>): GameAvailability {
  if (!definition) return { available: false, reason: "This game is not installed" };
  if (definition.error) return { available: false, reason: `${definition.name} has an invalid game config: ${definition.error}` };
  if (definition.baseDisc.length > 0 && !resolveBaseDisc(definition.baseDisc, dolphinGames, settings.brawlIsoPath)) {
    return { available: false, needsSetup: true, reason: `${definition.name} needs one of these discs in your Dolphin game list: ${definition.baseDisc.join(", ")}` };
  }
  if (definition.requiresProjectPlusSd && !settings.projectPlusSdPath) {
    return { available: false, needsSetup: true, reason: `Select your Project+ SD card before playing ${definition.name}` };
  }
  return { available: true };
}
