import type { AspectRatio, ClientSettings, FrameBoundary, LatencyMode, User, VideoBackend } from "./types";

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
export type QueueState = "idle" | "searching" | "matched";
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
  matchId: string;
  state: "connecting" | "started" | "failed";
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
  characters: string[];
}

export interface PlayerMenu {
  player: User;
  x: number;
  y: number;
}

export interface AuthSubmission {
  displayName?: string;
  email?: string;
  username: string;
  password: string;
  confirmPassword?: string;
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

export const defaultSettings: ClientSettings = {
  serverUrl: "ws://15.204.91.26",
  settingsDefaultsVersion: 3,
  saveReplays: true,
  disableProjectPlusMusic: false,
  enableDeepLogging: false,
  enableNetplayReplays: true,
  enableRandomInputs: false,
  remoteRamMatch: false,
  frameBoundary: 2,
  startFullscreen: false,
  aspectRatio: 5,
  videoBackend: "D3D",
  internalResolution: 1,
  latencyMode: SAFE_LATENCY_MODE,
  latencyOverrideEnabled: false,
  latencyOverrideDelay: 1,
  latencyOverrideRollback: 5,
  brawlIsoPath: "",
  projectPlusSdPath: "",
  otherGamesPath: "",
  setupComplete: false,
};

export function isFrameBoundary(value: unknown): value is FrameBoundary {
  return value === 1 || value === 2 || value === 3 || value === 4 || value === 5;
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
