import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { getCurrentWindow, UserAttentionType } from "@tauri-apps/api/window";
import { open, save } from "@tauri-apps/plugin-dialog";
import {
  controllerTagSessionFields,
  type ClientState,
  type ClientUpdateProgress,
  type DolphinExited,
  type DolphinGame,
  type DolphinStatus,
  type FileDragHandlers,
  type GameConfigCatalog,
  type GameConfigDocument,
  type GameConfigExportProgress,
  type GameConfigFileKind,
  type GameConfigSource,
  type GameHashes,
  type GameTitlePage,
  type ReplayEntry,
  type SaveGameConfigRequest,
  type SetupKind,
} from "../app-model";
import type {
  AntiAliasing,
  ClientSettings,
  FrameBoundary,
  IncomingChallenge,
  MatchFound,
  MatchProbe,
  OnScreenDisplayToggle,
  OutgoingChallenge,
  PeerPingResult,
  TextureFiltering,
} from "../types";
import { buildManagedLaunchRequest, type LaunchGameFiles } from "../launch-contract";

export function loadClientState(): Promise<ClientState> {
  return invoke<ClientState>("load_client_state");
}

export function testServerOverride(): Promise<string | null> {
  return invoke<string | null>("test_server_override");
}

export function testPlayerNumber(): Promise<number | null> {
  return invoke<number | null>("test_player_number");
}

export interface ClientRuntimeInfo {
  version: string;
  executablePath: string;
  previousUpdateError: string | null;
}

export function clientRuntimeInfo(): Promise<ClientRuntimeInfo> {
  return invoke<ClientRuntimeInfo>("client_runtime_info");
}

export function openExternalUrl(url: string): Promise<void> {
  return invoke("open_external_url", { url });
}

export function authenticateWithWorkOS(mode: "sign-in" | "sign-up"): Promise<{ code: string; codeVerifier: string }> {
  return invoke("authenticate_with_workos", { mode });
}

export function subscribeClientUpdateProgress(
  onProgress: (progress: ClientUpdateProgress) => void,
): Promise<() => void> {
  return listen<ClientUpdateProgress>("client-update-progress", ({ payload }) => onProgress(payload));
}

export function downloadClientUpdate(downloadUrl: string, sha256: string, size: number): Promise<void> {
  return invoke("download_client_update", { downloadUrl, sha256, size });
}

export function installClientUpdate(): Promise<void> {
  return invoke("install_client_update");
}

export function saveClientState(state: ClientState): Promise<void> {
  return invoke("save_client_state", { state });
}

export function writeClientLog(category: string, message: string): void {
  void invoke("write_client_log", { category, message }).catch(() => undefined);
}

export async function requestChallengeAttention(): Promise<void> {
  const currentWindow = getCurrentWindow();
  if (!(await currentWindow.isFocused())) {
    await currentWindow.requestUserAttention(UserAttentionType.Informational);
  }
}

export function subscribeDolphinStatus(
  onStatus: (status: DolphinStatus) => void,
): Promise<() => void> {
  return listen<DolphinStatus>("dolphin-status", ({ payload }) => onStatus(payload));
}

export function subscribeDolphinExit(
  onExit: (exit: DolphinExited) => void,
): Promise<() => void> {
  return listen<DolphinExited>("dolphin-exited", ({ payload }) => onExit(payload));
}

export interface DolphinGraphicsSettings {
  internalResolution?: number;
  aspectRatio?: number;
  shaderCompilationMode?: number;
  antiAliasing?: AntiAliasing;
  textureFiltering?: TextureFiltering;
  postProcessingShader?: string;
  showFps?: boolean;
  showFrameTimes?: boolean;
  showNetplayPing?: boolean;
  showNetplayChat?: boolean;
  volume?: number;
}

export function subscribeDolphinSettings(
  onSettings: (settings: DolphinGraphicsSettings) => void,
): Promise<() => void> {
  return listen<DolphinGraphicsSettings>("dolphin-settings", ({ payload }) => onSettings(payload));
}

export function setDolphinAspectRatio(aspectRatio: number): Promise<void> {
  return invoke("set_dolphin_aspect_ratio", { aspectRatio });
}

export function setDolphinAntiAliasing(antiAliasing: AntiAliasing): Promise<void> {
  return invoke("set_dolphin_anti_aliasing", { antiAliasing });
}

export function setDolphinTextureFiltering(textureFiltering: TextureFiltering): Promise<void> {
  return invoke("set_dolphin_texture_filtering", { textureFiltering });
}

/** An empty name turns post-processing off. */
export function setDolphinPostProcessingShader(postProcessingShader: string): Promise<void> {
  return invoke("set_dolphin_post_processing_shader", { postProcessingShader });
}

export function setDolphinOnScreenDisplay(toggle: OnScreenDisplayToggle, enabled: boolean): Promise<void> {
  return invoke("set_dolphin_on_screen_display", { toggle, enabled });
}

/** The post-processing shaders the client offers: Dolphin's, less those with options. */
export function listDolphinPostProcessingShaders(): Promise<string[]> {
  return invoke("list_dolphin_post_processing_shaders");
}

export function setDolphinShaderCompilationMode(shaderCompilationMode: number): Promise<void> {
  return invoke("set_dolphin_shader_compilation_mode", { shaderCompilationMode });
}

export function subscribeDolphinConfigureOpen(
  onChange: (open: boolean) => void,
): Promise<() => void> {
  return listen<boolean>("dolphin-configure-open", ({ payload }) => onChange(payload));
}

export function subscribeDolphinGameRunning(
  onChange: (running: boolean) => void,
): Promise<() => void> {
  return listen<boolean>("dolphin-game-running", ({ payload }) => onChange(payload));
}

export function readDolphinGraphicsSettings(): Promise<DolphinGraphicsSettings | null> {
  return invoke("read_dolphin_graphics_settings");
}

export function setDolphinInternalResolution(internalResolution: number): Promise<void> {
  return invoke("set_dolphin_internal_resolution", { internalResolution });
}

export interface DolphinStartupSettings {
  startFullscreen?: boolean;
  videoBackend?: string;
  waitForShadersBeforeStarting?: boolean;
  loadCustomTextures?: boolean;
  audioBackend?: string;
}

export function subscribeDolphinStartupSettings(
  onSettings: (settings: DolphinStartupSettings) => void,
): Promise<() => void> {
  return listen<DolphinStartupSettings>("dolphin-startup-settings", ({ payload }) => onSettings(payload));
}

export function readDolphinStartupSettings(): Promise<DolphinStartupSettings | null> {
  return invoke("read_dolphin_startup_settings");
}

export function setDolphinStartFullscreen(startFullscreen: boolean): Promise<void> {
  return invoke("set_dolphin_start_fullscreen", { startFullscreen });
}

export function setDolphinVideoBackend(videoBackend: string): Promise<void> {
  return invoke("set_dolphin_video_backend", { videoBackend });
}

export function setDolphinAudioBackend(audioBackend: string): Promise<void> {
  return invoke("set_dolphin_audio_backend", { audioBackend });
}

/** Also applies while Dolphin is open through Configure Dolphin. */
export function setDolphinVolume(volume: number): Promise<void> {
  return invoke("set_dolphin_volume", { volume });
}

export function setDolphinWaitForShaders(waitForShaders: boolean): Promise<void> {
  return invoke("set_dolphin_wait_for_shaders", { waitForShaders });
}

export function setDolphinLoadCustomTextures(loadCustomTextures: boolean): Promise<void> {
  return invoke("set_dolphin_load_custom_textures", { loadCustomTextures });
}

export function subscribePeerPingResult(
  onResult: (result: PeerPingResult) => void,
): Promise<() => void> {
  return listen<PeerPingResult>("peer-ping-result", ({ payload }) => onResult(payload));
}

export function startPeerPing(challenge: IncomingChallenge | OutgoingChallenge | MatchProbe): Promise<void> {
  if (!challenge.ping_probe_id || !challenge.ping_probe_token || !challenge.ping_probe_secret ||
      !challenge.ping_rendezvous_addr || !challenge.ping_player_id) {
    return Promise.reject(new Error("Peer ping is unavailable for this challenge"));
  }
  return invoke("start_peer_ping", {
    challengeId: "candidate_id" in challenge ? challenge.candidate_id : challenge.challenge_id,
    probeId: challenge.ping_probe_id,
    playerId: challenge.ping_player_id,
    token: challenge.ping_probe_token,
    secret: challenge.ping_probe_secret,
    rendezvousAddr: challenge.ping_rendezvous_addr,
  });
}

export function launchDolphinMatch(
  ticket: MatchFound,
  settings: ClientSettings,
  files: LaunchGameFiles,
  gamecubeMemoryCardPath = "",
  wiiNandPath = "",
): Promise<void> {
  return invoke("launch_dolphin", {
    request: buildManagedLaunchRequest(
      ticket,
      settings,
      files,
      gamecubeMemoryCardPath,
      wiiNandPath,
    ),
  });
}

/**
 * Boots `game` alone in Dolphin: a Brawl mod's offline launcher (or its netplay launcher when it
 * names none), or any other game's disc. It plays on the player's own save with no input delay.
 * Resolves to the launch's ID, which its `dolphin-exited` event carries.
 */
export function launchOfflineGame(
  game: string,
  settings: ClientSettings,
  { customGame, baseDiscPath, supportsControllerTags }: LaunchGameFiles,
): Promise<string> {
  const controllerTag = controllerTagSessionFields(settings, Boolean(supportsControllerTags));
  return invoke<string>("launch_offline_game", {
    request: {
      game,
      startFullscreen: settings.startFullscreen,
      aspectRatio: settings.aspectRatio,
      videoBackend: settings.videoBackend,
      internalResolution: settings.internalResolution,
      controllerType: settings.controllerType,
      disableProjectPlusMusic: settings.disableProjectPlusMusic,
      baseDiscPath: baseDiscPath ?? settings.brawlIsoPath,
      projectPlusSdPath: settings.projectPlusSdPath,
      customGamePath: customGame?.path ?? "",
      customGameId: customGame?.gameId ?? "",
      customGameRevision: customGame?.revision ?? 0,
      controllerTag: controllerTag.controller_tag,
      controllerProfile: controllerTag.controller_profile,
    },
  });
}

export interface MatchSessionConfig {
  frameBoundary: FrameBoundary;
}

export function resolveMatchSessionConfig(game: string, customGame?: DolphinGame): Promise<MatchSessionConfig> {
  return invoke<MatchSessionConfig>("resolve_match_session_config", {
    game,
    customGameId: customGame?.gameId ?? "",
    customGameRevision: customGame?.revision ?? 0,
  });
}

/**
 * The queue's hash for `game`: SHA-256 over its launcher (salted with the SD card) and the MD5
 * Dolphin computes for the disc it boots or chain-loads, plus the hashes the same setup would
 * have with each of its config's known-good discs. The server matches two queued players when
 * each one's accepted hashes include the other's game hash.
 */
export function resolveGameHash(game: string, settings: ClientSettings, { customGame, baseDiscPath }: LaunchGameFiles): Promise<GameHashes> {
  return invoke<GameHashes>("resolve_game_hash", {
    game,
    projectPlusSdPath: settings.projectPlusSdPath,
    baseDiscPath: baseDiscPath ?? "",
    customGamePath: customGame?.path ?? "",
    customGameId: customGame?.gameId ?? "",
    customGameRevision: customGame?.revision ?? 0,
  });
}

/** The disc's MD5 as Dolphin's Verify tab computes it, which Redump lists for good dumps. */
export function hashDisc(path: string): Promise<string> {
  return invoke<string>("hash_disc", { path });
}

export function stopDolphinMatch(matchId: string, retry: boolean): Promise<void> {
  return invoke("stop_dolphin", { matchId, retry });
}

export function listReplays(): Promise<ReplayEntry[]> {
  return invoke<ReplayEntry[]>("list_replays");
}

export function launchReplay(replay: ReplayEntry, settings: ClientSettings, { customGame, baseDiscPath, supportsControllerTags }: LaunchGameFiles): Promise<void> {
  const controllerTag = controllerTagSessionFields(settings, Boolean(supportsControllerTags));
  return invoke("launch_replay", {
    replayPath: replay.path,
    game: replay.gameKey,
    startFullscreen: settings.startFullscreen,
    aspectRatio: settings.aspectRatio,
    videoBackend: settings.videoBackend,
    internalResolution: settings.internalResolution,
    disableProjectPlusMusic: settings.disableProjectPlusMusic,
    baseDiscPath: baseDiscPath ?? settings.brawlIsoPath,
    projectPlusSdPath: settings.projectPlusSdPath,
    customGamePath: customGame?.path ?? "",
    customGameId: customGame?.gameId ?? "",
    customGameRevision: customGame?.revision ?? 0,
    controllerTag: controllerTag.controller_tag,
    controllerProfile: controllerTag.controller_profile,
  });
}

export function configureDolphin(): Promise<void> {
  return invoke("configure_dolphin");
}

export function refreshDolphinGameList(otherGamesPath: string, brawlIsoPath: string, extraGameFiles: string[]): Promise<DolphinGame[]> {
  return invoke<DolphinGame[]>("refresh_dolphin_game_list", { otherGamesPath, brawlIsoPath, extraGameFiles });
}

export async function selectOtherGamesFolder(): Promise<string | null> {
  const selected = await open({
    multiple: false,
    directory: true,
    title: "Select your Other Games folder",
  });
  return typeof selected === "string" ? selected : null;
}

export function validateSetupFile(kind: SetupKind, path: string): Promise<string> {
  return invoke<string>("validate_setup_file", { kind, path });
}

export async function selectSetupFile(kind: SetupKind): Promise<string | null> {
  const bIsBrawl = kind === "brawl";
  const selected = await open({
    multiple: false,
    directory: false,
    title: bIsBrawl
      ? "Select your Brawl ISO"
      : "Select your Project+ SD card image",
    filters: bIsBrawl
      ? [{ name: "Super Smash Bros. Brawl ISO", extensions: ["iso"] }]
      : [{ name: "Project+ SD card image", extensions: ["raw", "img"] }],
  });
  if (typeof selected !== "string") return null;
  return validateSetupFile(kind, selected);
}

export function listGameConfigs(): Promise<GameConfigCatalog> {
  return invoke<GameConfigCatalog>("list_game_configs");
}

export function readGameConfig(source: GameConfigSource, folder: string): Promise<GameConfigDocument> {
  return invoke<GameConfigDocument>("read_game_config", { source, folder });
}

export function saveGameConfig(request: SaveGameConfigRequest): Promise<string> {
  return invoke<string>("save_game_config", { request });
}

export function deleteGameConfig(folder: string): Promise<void> {
  return invoke("delete_game_config", { folder });
}

export function importGameConfig(path: string): Promise<string> {
  return invoke<string>("import_game_config", { path });
}

export async function selectGameConfigImport(): Promise<string | null> {
  const selected = await open({
    multiple: false,
    directory: false,
    filters: [{ name: "Game config (exported .json or .zip, or game.json)", extensions: ["json", "zip"] }],
  });
  return typeof selected === "string" ? selected : null;
}

/** Reports files dragged over the window as well as dropped, so a drop zone can highlight. */
export function subscribeFileDragDrop({ onHover, onDrop }: FileDragHandlers): Promise<() => void> {
  return getCurrentWebview().onDragDropEvent((event) => {
    const { payload } = event;
    if (payload.type === "enter" || payload.type === "over") onHover(true);
    else if (payload.type === "leave") onHover(false);
    else {
      onHover(false);
      onDrop(payload.paths);
    }
  });
}

/**
 * Asks where to save an exported config; resolves to the path, or null if cancelled. With its
 * files, a Brawl mod config is a .zip carrying its launcher, SD card, and save.
 */
export async function chooseGameConfigExportPath(suggestedName: string, withFiles: boolean): Promise<string | null> {
  const extension = withFiles ? "zip" : "json";
  const destination = await save({
    defaultPath: `${suggestedName}.${extension}`,
    filters: [{ name: withFiles ? "Game config with files" : "Game config", extensions: [extension] }],
  });
  if (!destination) return null;
  return destination.toLowerCase().endsWith(`.${extension}`) ? destination : `${destination}.${extension}`;
}

export async function exportGameConfig(folder: string, destination: string, withFiles: boolean): Promise<void> {
  await invoke("export_game_config", { folder, destination, withFiles });
}

/** Stops a zipped export; its exportGameConfig call then rejects and leaves no partial file. */
export function cancelGameConfigExport(): Promise<void> {
  return invoke("cancel_game_config_export");
}

export function subscribeGameConfigExportProgress(
  onProgress: (progress: GameConfigExportProgress) => void,
): Promise<() => void> {
  return listen<GameConfigExportProgress>("game-config-export-progress", ({ payload }) => onProgress(payload));
}

/** Keeps the window open until the returned function is called. */
export function preventWindowClose(): Promise<() => void> {
  return getCurrentWindow().onCloseRequested((event) => event.preventDefault());
}

export function searchGameTitles(query: string, page: number, preferred: ReadonlyArray<string>): Promise<GameTitlePage> {
  return invoke<GameTitlePage>("search_game_titles", { query, page, preferred });
}

const gameConfigFileFilters: Record<Exclude<GameConfigFileKind, "wii_nand">, { name: string; extensions: string[] }> = {
  launcher: { name: "Launcher", extensions: ["dol", "elf"] },
  disc: { name: "Game disc", extensions: ["iso", "gcm", "wbfs", "ciso", "gcz", "rvz", "wia"] },
  sd_card: { name: "SD card image", extensions: ["raw", "img"] },
  gamecube_memory_card: { name: "GameCube memory card", extensions: ["raw", "gcp", "mci"] },
  wii_data_bin: { name: "Wii save (data.bin)", extensions: ["bin"] },
};

const gameConfigFileTitles: Record<GameConfigFileKind, string> = {
  launcher: "Select the game's launcher (.dol or .elf)",
  disc: "Select the game disc",
  sd_card: "Select the SD card image",
  gamecube_memory_card: "Select the GameCube memory card",
  wii_data_bin: "Select the Wii save (data.bin)",
  wii_nand: "Select the Wii NAND folder",
};

export async function selectGameConfigFile(kind: GameConfigFileKind): Promise<string | null> {
  const title = gameConfigFileTitles[kind];
  const selected = await open(kind === "wii_nand"
    ? { multiple: false, directory: true, title }
    : { multiple: false, directory: false, title, filters: [gameConfigFileFilters[kind]] });
  return typeof selected === "string" ? selected : null;
}

export async function subscribeFileDrop(
  onPath: (path: string) => void,
): Promise<() => void> {
  return getCurrentWebview().onDragDropEvent((event) => {
    if (event.payload.type === "drop" && event.payload.paths[0])
      onPath(event.payload.paths[0]);
  });
}

export type ConnectionType = "wifi" | "ethernet" | null;

export async function detectConnectionType(): Promise<ConnectionType> {
  return invoke<ConnectionType>("detect_connection_type");
}
