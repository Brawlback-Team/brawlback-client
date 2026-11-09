import type { ClientSettings, MatchFound } from "./types";
import type { DolphinGame } from "./app-model";

/** What the client resolved for the matched game: the disc it boots, or a launcher's base disc. */
export interface LaunchGameFiles {
  customGame?: DolphinGame;
  baseDiscPath?: string;
  supportsControllerTags?: boolean;
}

export function buildManagedLaunchRequest(
  assignment: MatchFound,
  settings: ClientSettings,
  files: LaunchGameFiles = {},
  gamecubeMemoryCardPath = "",
  wiiNandPath = "",
) {
  const { customGame, baseDiscPath } = files;
  return {
    assignment,
    saveReplays: settings.saveReplays,
    enableDeepLogging: settings.enableDeepLogging,
    enableNetplayReplays: settings.enableNetplayReplays,
    enableRandomInputs: settings.enableRandomInputs,
    remoteRamMatch: settings.remoteRamMatch,
    disableProjectPlusMusic: settings.disableProjectPlusMusic,
    startFullscreen: settings.startFullscreen,
    aspectRatio: settings.aspectRatio,
    videoBackend: settings.videoBackend,
    internalResolution: settings.internalResolution,
    latencyOverrideEnabled: settings.latencyOverrideEnabled,
    latencyOverrideDelay: settings.latencyOverrideDelay,
    baseDiscPath: baseDiscPath ?? settings.brawlIsoPath,
    projectPlusSdPath: settings.projectPlusSdPath,
    gamecubeMemoryCardPath,
    wiiNandPath,
    customGamePath: customGame?.path ?? "",
    customGameId: customGame?.gameId ?? "",
    customGameRevision: customGame?.revision ?? 0,
    customGamePlatform: customGame?.platform ?? 2,
  };
}
