import { invoke } from "@tauri-apps/api/core";
import { getVersion } from "@tauri-apps/api/app";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open } from "@tauri-apps/plugin-dialog";
import type {
  ClientState,
  ClientUpdateProgress,
  DolphinExited,
  DolphinGame,
  DolphinStatus,
  ReplayEntry,
  SetupKind,
} from "../app-model";
import type { ClientSettings, IncomingChallenge, MatchFound, OutgoingChallenge, PeerPingResult } from "../types";

export function loadClientState(): Promise<ClientState> {
  return invoke<ClientState>("load_client_state");
}

export function currentClientVersion(): Promise<string> {
  return getVersion();
}

export function openExternalUrl(url: string): Promise<void> {
  return invoke("open_external_url", { url });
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

export function subscribePeerPingResult(
  onResult: (result: PeerPingResult) => void,
): Promise<() => void> {
  return listen<PeerPingResult>("peer-ping-result", ({ payload }) => onResult(payload));
}

export function startPeerPing(challenge: IncomingChallenge | OutgoingChallenge): Promise<void> {
  if (!challenge.ping_probe_id || !challenge.ping_probe_token || !challenge.ping_probe_secret ||
      !challenge.ping_rendezvous_addr || !challenge.ping_player_id) {
    return Promise.reject(new Error("Peer ping is unavailable for this challenge"));
  }
  return invoke("start_peer_ping", {
    challengeId: challenge.challenge_id,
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
  customGame?: DolphinGame,
  gamecubeMemoryCardPath = "",
  wiiNandPath = "",
): Promise<void> {
  const launchTicket = {
    ...ticket,
    frame_boundary: settings.frameBoundary,
    ...(settings.latencyOverrideEnabled
      ? {
        input_delay_override: settings.latencyOverrideDelay,
        rollback_window_override: settings.latencyOverrideRollback,
      }
      : {}),
  };
  return invoke("launch_dolphin", {
    saveReplays: settings.saveReplays,
    disableProjectPlusMusic: settings.disableProjectPlusMusic,
    enableDeepLogging: settings.enableDeepLogging,
    enableNetplayReplays: settings.enableNetplayReplays,
    enableRandomInputs: settings.enableRandomInputs,
    remoteRamMatch: settings.remoteRamMatch,
    startFullscreen: settings.startFullscreen,
    aspectRatio: settings.aspectRatio,
    videoBackend: settings.videoBackend,
    internalResolution: settings.internalResolution,
    brawlIsoPath: settings.brawlIsoPath,
    projectPlusSdPath: settings.projectPlusSdPath,
    gamecubeMemoryCardPath,
    wiiNandPath,
    customGamePath: customGame?.path ?? "",
    customGameId: customGame?.gameId ?? "",
    customGameRevision: customGame?.revision ?? 0,
    customGamePlatform: customGame?.platform ?? 2,
    ticket: launchTicket,
  });
}

export function stopDolphinMatch(matchId: string, retry: boolean): Promise<void> {
  return invoke("stop_dolphin", { matchId, retry });
}

export function listReplays(): Promise<ReplayEntry[]> {
  return invoke<ReplayEntry[]>("list_replays");
}

export function launchReplay(replay: ReplayEntry, settings: ClientSettings, customGame?: DolphinGame): Promise<void> {
  return invoke("launch_replay", {
    replayPath: replay.path,
    game: replay.gameKey,
    startFullscreen: settings.startFullscreen,
    aspectRatio: settings.aspectRatio,
    videoBackend: settings.videoBackend,
    internalResolution: settings.internalResolution,
    brawlIsoPath: settings.brawlIsoPath,
    projectPlusSdPath: settings.projectPlusSdPath,
    customGamePath: customGame?.path ?? "",
    customGameId: customGame?.gameId ?? "",
    customGameRevision: customGame?.revision ?? 0,
  });
}

export function configureDolphin(): Promise<void> {
  return invoke("configure_dolphin");
}

export function refreshDolphinGameList(otherGamesPath: string, brawlIsoPath: string): Promise<DolphinGame[]> {
  return invoke<DolphinGame[]>("refresh_dolphin_game_list", { otherGamesPath, brawlIsoPath });
}

export async function selectOtherGamesFolder(): Promise<string | null> {
  const selected = await open({ multiple: false, directory: true });
  return typeof selected === "string" ? selected : null;
}

export function validateSetupFile(kind: SetupKind, path: string): Promise<string> {
  return invoke<string>("validate_setup_file", { kind, path });
}

export async function selectSetupFile(kind: SetupKind): Promise<string | null> {
  const selected = await open({
    multiple: false,
    directory: false,
    filters: kind === "brawl"
      ? [{ name: "Super Smash Bros. Brawl ISO", extensions: ["iso"] }]
      : [{ name: "Project+ SD card image", extensions: ["raw", "img"] }],
  });
  if (typeof selected !== "string") return null;
  return validateSetupFile(kind, selected);
}

export async function subscribeFileDrop(
  onPath: (path: string) => void,
): Promise<() => void> {
  return getCurrentWebview().onDragDropEvent((event) => {
    if (event.payload.type === "drop" && event.payload.paths[0])
      onPath(event.payload.paths[0]);
  });
}
