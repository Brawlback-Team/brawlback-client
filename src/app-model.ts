import type { AspectRatio, BrawlControllerAction, BrawlControllerTagProfile, ClientSettings, LatencyMode, User, VideoBackend } from "./types";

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
export type QueueState = "idle" | "verifying" | "searching" | "checking" | "matched";
export type LaunchState = "idle" | "launching" | "connecting" | "started" | "failed";
export type SetupKind = "brawl" | "project-plus";

export interface GameLaunchParameters {
  gamecubeMemoryCardPath?: string;
  wiiNandPath?: string;
}

export interface GameOption {
  id: GameId;
  name: string;
  bannerDataUrl?: string;
  launch?: GameLaunchParameters;
}

export interface ClientState {
  settings: ClientSettings;
  token: string;
  user: User | null;
}

export interface ChatLine {
  key: string;
  author: string;
  body: string;
  system?: boolean;
}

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

export function controllerTagSessionFields(settings: ClientSettings, game: string): { controller_tag: string; controller_profile: string } {
  const profile = settings.controllerTagProfile;
  if (!profile.enabled || (game !== "brawl" && game !== "project-plus")) {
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
  setupComplete: false,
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
  const width = 640 * scale;
  const height = 528 * scale;
  const target = INTERNAL_RESOLUTION_TARGETS[scale - 1] ?? "";
  const base = scale === 1 ? `Native (${width}x${height})` : `${scale}× Native (${width}x${height})`;
  return target ? `${base} for ${target}` : base;
}

export function isAspectRatio(value: unknown): value is AspectRatio {
  return value === 0 || value === 1 || value === 2 || value === 3 || value === 4 || value === 5;
}

export function isVideoBackend(value: unknown): value is VideoBackend {
  return value === "D3D" || value === "D3D12" || value === "Vulkan" || value === "OGL";
}

export function isInternalResolution(value: unknown): value is number {
  return Number.isInteger(value) && Number(value) >= 1 && Number(value) <= 12;
}

export const games: ReadonlyArray<GameOption> = [
  { id: "project-plus", name: "Project+" },
  { id: "brawl", name: "Super Smash Bros. Brawl" },
];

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

export function gameName(game: string, options: ReadonlyArray<GameOption> = games): string {
  return options.find((candidate) => candidate.id === game)?.name ?? game;
}

export function setupFileName(path: string): string {
  return path.split(/[\\/]/).filter(Boolean).pop() ?? path;
}
