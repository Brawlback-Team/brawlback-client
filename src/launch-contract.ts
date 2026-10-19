import type { ClientSettings, MatchFound } from "./types";
import type { DolphinGame } from "./app-model";

export function buildManagedLaunchRequest(
  assignment: MatchFound,
  settings: ClientSettings,
  customGame?: DolphinGame,
  gamecubeMemoryCardPath = "",
  wiiNandPath = "",
) {
  return {
    assignment,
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
    latencyOverrideEnabled: settings.latencyOverrideEnabled,
    latencyOverrideDelay: settings.latencyOverrideDelay,
    brawlIsoPath: settings.brawlIsoPath,
    projectPlusSdPath: settings.projectPlusSdPath,
    gamecubeMemoryCardPath,
    wiiNandPath,
    customGamePath: customGame?.path ?? "",
    customGameId: customGame?.gameId ?? "",
    customGameRevision: customGame?.revision ?? 0,
    customGamePlatform: customGame?.platform ?? 2,
  };
}
