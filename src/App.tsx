import { useEffect, useMemo, useRef, useState } from "react";
import { AuthenticationRequiredError, checkForClientUpdate, connectSocket, createBrawlbackSession, createLocalTestSession, deleteBrawlbackSession, getProfile, updateProfile } from "./api";
import type { ClientSettings, GameLobbyState, GameLobbySummary, IncomingChallenge, IncomingLobbyInvite, MatchFound, MatchProbe, ModerationCapabilities, OutgoingChallenge, OutgoingLobbyInvite, PeerPingResult, PresenceStatus, ServerEvent, User } from "./types";
import {
  buildGameDefinitions,
  defaultSettings,
  controllerTagSessionFields,
  controllerTypeForSession,
  emptyGameConfigCatalog,
  gameAvailability,
  normalizeControllerTagProfile,
  configDiscPath,
  dolphinGameKey,
  gameName,
  isAspectRatio,
  isInternalResolution,
  isShaderCompilationMode,
  isAntiAliasing,
  isTextureFiltering,
  isVideoBackend,
  resolveBaseDisc,
  rollbackWindowProposal,
  SAFE_LATENCY_MODE,
  ON_SCREEN_DISPLAY_TOGGLES,
  isAudioBackend,
  isVolume,
  resetSettings,
  type ActiveView,
  type AuthMode,
  type ChatLine,
  type ClientState,
  type ClientUpdate,
  type ClientUpdatePhase,
  type ClientUpdateProgress,
  type GameConfigExportProgress,
  type CreateLobbySubmission,
  type DolphinGame,
  type GameConfigCatalog,
  type GameDefinition,
  type GameOption,
  type GameId,
  type LaunchState,
  type ModerationCommand,
  type PlayerMenu,
  type QueueState,
  type ReplayEntry,
} from "./app-model";
import {
  authenticateWithWorkOS,
  type ConnectionType,
  configureDolphin,
  clientRuntimeInfo,
  detectConnectionType,
  deleteGameConfig,
  cancelGameConfigExport,
  chooseGameConfigExportPath,
  exportGameConfig,
  preventWindowClose,
  subscribeGameConfigExportProgress,
  importGameConfig,
  downloadClientUpdate,
  installClientUpdate,
  launchDolphinMatch,
  launchOfflineGame,
  launchReplay,
  listGameConfigs,
  listReplays,
  loadClientState,
  openExternalUrl,
  readGameConfig,
  refreshDolphinGameList,
  requestChallengeAttention,
  hashDisc,
  resolveGameHash,
  resolveMatchSessionConfig,
  saveClientState,
  saveGameConfig,
  searchGameTitles,
  selectGameConfigFile,
  selectGameConfigImport,
  selectOtherGamesFolder,
  selectSetupFile,
  startPeerPing,
  stopDolphinMatch,
  readDolphinGraphicsSettings,
  readDolphinStartupSettings,
  setDolphinAspectRatio,
  setDolphinInternalResolution,
  setDolphinShaderCompilationMode,
  setDolphinAntiAliasing,
  setDolphinTextureFiltering,
  setDolphinPostProcessingShader,
  setDolphinOnScreenDisplay,
  setDolphinAudioBackend,
  setDolphinVolume,
  listDolphinPostProcessingShaders,
  setDolphinStartFullscreen,
  setDolphinVideoBackend,
  setDolphinWaitForShaders,
  setDolphinLoadCustomTextures,
  subscribeDolphinConfigureOpen,
  subscribeDolphinGameRunning,
  subscribeDolphinSettings,
  subscribeDolphinStartupSettings,
  subscribeDolphinExit,
  subscribeClientUpdateProgress,
  subscribePeerPingResult,
  subscribeDolphinStatus,
  subscribeFileDragDrop,
  subscribeFileDrop,
  testServerOverride,
  testPlayerNumber,
  validateSetupFile,
  writeClientLog,
} from "./services/native";
import { buildQueueJoinRequest, buildSessionProposal } from "./matchmaking-contract";
import { AuthView, LoadingView, LoginTransition } from "./ui/AuthView";
import { MainView, challengeBlockReason } from "./ui/MainView";
import { CreateLobbyDialog, PasswordLobbyDialog } from "./ui/dialogs/LobbyDialogs";
import { ExportLock, UpdateDialog } from "./ui/dialogs/Overlays";
import { SettingsDialog, type SettingsSection } from "./ui/dialogs/SettingsDialog";
import { GameSetup, type SetupCallbacks } from "./ui/dialogs/SetupWizard";
import type { GameConfigCallbacks } from "./ui/GameConfigSettings";

let nextMessageKey = 0;
function messageKey(): string {
  nextMessageKey += 1;
  return `${Date.now()}-${nextMessageKey}`;
}

function formatErrorMessage(message: string): string {
  const trimmed = message.trim();
  if (!trimmed) return "";
  return `${trimmed[0].toLocaleUpperCase()}${trimmed.slice(1)}`;
}

// Managed launches used to ignore Dolphin's config, so the first sync keeps the settings players have
// been playing with. Dolphin's config wins after that. A client without Dolphin beside it has nothing
// to sync.
/** Writes every Dolphin-synced setting to Dolphin's config. Refused while any Dolphin is open. */
async function writeDolphinSettings(settings: ClientSettings) {
  await setDolphinInternalResolution(settings.internalResolution);
  await setDolphinAspectRatio(settings.aspectRatio);
  await setDolphinShaderCompilationMode(settings.shaderCompilationMode);
  await setDolphinAntiAliasing(settings.antiAliasing);
  await setDolphinTextureFiltering(settings.textureFiltering);
  await setDolphinPostProcessingShader(settings.postProcessingShader);
  for (const [toggle] of ON_SCREEN_DISPLAY_TOGGLES) await setDolphinOnScreenDisplay(toggle, settings[toggle]);
  await setDolphinVolume(settings.volume);
  await setDolphinStartFullscreen(settings.startFullscreen);
  await setDolphinVideoBackend(settings.videoBackend);
  await setDolphinWaitForShaders(settings.waitForShadersBeforeStarting);
  await setDolphinLoadCustomTextures(settings.loadCustomTextures);
  await setDolphinAudioBackend(settings.audioBackend);
}

async function syncDolphinGraphics(settings: ClientSettings) {
  try {
    if (!settings.dolphinGraphicsSynced) {
      await writeDolphinSettings(settings);
      settings.dolphinGraphicsSynced = true;
      return;
    }
    const graphics = await readDolphinGraphicsSettings();
    if (isInternalResolution(graphics?.internalResolution)) settings.internalResolution = graphics.internalResolution;
    if (isAspectRatio(graphics?.aspectRatio)) settings.aspectRatio = graphics.aspectRatio;
    if (isShaderCompilationMode(graphics?.shaderCompilationMode)) settings.shaderCompilationMode = graphics.shaderCompilationMode;
    if (isAntiAliasing(graphics?.antiAliasing)) settings.antiAliasing = graphics.antiAliasing;
    if (isTextureFiltering(graphics?.textureFiltering)) settings.textureFiltering = graphics.textureFiltering;
    if (typeof graphics?.postProcessingShader === "string") settings.postProcessingShader = graphics.postProcessingShader;
    for (const [toggle] of ON_SCREEN_DISPLAY_TOGGLES) {
      const shown = graphics?.[toggle];
      if (typeof shown === "boolean") settings[toggle] = shown;
    }
    if (isVolume(graphics?.volume)) settings.volume = graphics.volume;
    const startup = await readDolphinStartupSettings();
    if (typeof startup?.startFullscreen === "boolean") settings.startFullscreen = startup.startFullscreen;
    if (typeof startup?.waitForShadersBeforeStarting === "boolean") settings.waitForShadersBeforeStarting = startup.waitForShadersBeforeStarting;
    if (typeof startup?.loadCustomTextures === "boolean") settings.loadCustomTextures = startup.loadCustomTextures;
    if (isVideoBackend(startup?.videoBackend)) settings.videoBackend = startup.videoBackend;
    if (isAudioBackend(startup?.audioBackend)) settings.audioBackend = startup.audioBackend;
  } catch (reason) {
    console.warn("Could not sync Dolphin graphics settings", reason);
  }
}

function App() {
  const testServerOverrideRef = useRef<string | null>(null);
  const [settings, setSettings] = useState(defaultSettings);
  const [dolphinGames, setDolphinGames] = useState<DolphinGame[]>([]);
  const [dolphinGamesLoaded, setDolphinGamesLoaded] = useState(false);
  const [gameConfigCatalog, setGameConfigCatalog] = useState<GameConfigCatalog>(emptyGameConfigCatalog);
  const [gameConfigsLoaded, setGameConfigsLoaded] = useState(false);
  // Dolphin's game list scans configs' own launcher files for their banners, so it is refreshed
  // whenever those change.
  const configLauncherFiles = gameConfigCatalog.configs
    .flatMap((config) => [config.manifest?.launcher, config.manifest?.offline_launcher]
      .flatMap((launcher) => launcher && "path" in launcher && launcher.path ? [`${config.source}/${config.folder}/${launcher.path}`] : []))
    .join("\n");
  const [stateLoaded, setStateLoaded] = useState(false);
  const [showSettings, setShowSettings] = useState(false);
  const [settingsSection, setSettingsSection] = useState<SettingsSection>("netplay");
  const [dolphinConfigureOpen, setDolphinConfigureOpen] = useState(false);
  const [dolphinGameRunning, setDolphinGameRunning] = useState(false);
  const [showSetup, setShowSetup] = useState(false);
  const [exporting, setExporting] = useState<{ name: string; withFiles: boolean; progress?: GameConfigExportProgress; cancelling?: boolean } | null>(null);
  const exportCancelled = useRef(false);
  const [authMode, setAuthMode] = useState<AuthMode>("login");
  const [token, setToken] = useState("");
  const [user, setUser] = useState<User | null>(null);
  const [loginTransition, setLoginTransition] = useState<"idle" | "hold" | "fade">("idle");
  const [error, setError] = useState("");
  const [connected, setConnected] = useState(false);
  const [queueState, setQueueState] = useState<QueueState>("idle");
  const [partySize, setPartySize] = useState<2 | 4>(2);
  const [queueGame, setQueueGame] = useState<GameId>("project-plus");
  const [challengeGame, setChallengeGame] = useState<GameId>("project-plus");
  const [chat, setChat] = useState<ChatLine[]>([]);
  const [chatCoolingDown, setChatCoolingDown] = useState(false);
  const [moderation, setModeration] = useState<ModerationCapabilities | null>(null);
  const [online, setOnline] = useState<Map<string, User>>(new Map());
  const [onlineCount, setOnlineCount] = useState(0);
  const [ownStatus, setOwnStatus] = useState<PresenceStatus>({ activity: "available", availability: "online" });
  const [playerFilter, setPlayerFilter] = useState("");
  const [gameLobbies, setGameLobbies] = useState<GameLobbySummary[]>([]);
  const [gameLobbyFilter, setGameLobbyFilter] = useState("");
  const [gameLobby, setGameLobby] = useState<GameLobbyState | null>(null);
  const pendingLobbyPasswordRef = useRef("");
  const [createdLobbyPassword, setCreatedLobbyPassword] = useState<{ lobbyId: string; password: string } | null>(null);
  const [showCreateLobby, setShowCreateLobby] = useState(false);
  const [passwordLobby, setPasswordLobby] = useState<GameLobbySummary | null>(null);
  const [match, setMatch] = useState<MatchFound | null>(null);
  const [launchState, setLaunchState] = useState<LaunchState>("idle");
  const [offlineLaunchState, setOfflineLaunchState] = useState<"idle" | "launching" | "running">("idle");
  const [incomingChallenge, setIncomingChallenge] = useState<IncomingChallenge | null>(null);
  const [outgoingChallenge, setOutgoingChallenge] = useState<OutgoingChallenge | null>(null);
  const [incomingLobbyInvite, setIncomingLobbyInvite] = useState<IncomingLobbyInvite | null>(null);
  const [outgoingLobbyInvite, setOutgoingLobbyInvite] = useState<OutgoingLobbyInvite | null>(null);
  const [playerMenu, setPlayerMenu] = useState<PlayerMenu | null>(null);
  const [activeView, setActiveView] = useState<ActiveView>("lobby");
  const [replays, setReplays] = useState<ReplayEntry[]>([]);
  const [replayFolder, setReplayFolder] = useState("");
  const [replayFilter, setReplayFilter] = useState("");
  const [replayLoading, setReplayLoading] = useState(false);
  const [availableUpdate, setAvailableUpdate] = useState<ClientUpdate | null>(null);
  const [runningClientVersion, setRunningClientVersion] = useState("");
  const [updatePhase, setUpdatePhase] = useState<ClientUpdatePhase>("prompt");
  const [updateProgress, setUpdateProgress] = useState<ClientUpdateProgress>({ downloaded: 0, total: 1 });
  const [updateError, setUpdateError] = useState("");
  const socketRef = useRef<WebSocket | null>(null);
  const settingsRef = useRef(settings);
  const playerFilterRef = useRef(playerFilter);
  const customGameMapRef = useRef<Map<string, DolphinGame>>(new Map());
  // Match launches run from socket handlers bound at connect time, so they read these refs.
  const gameDefinitionsRef = useRef<Map<string, GameDefinition>>(new Map());
  const dolphinGamesRef = useRef<DolphinGame[]>([]);
  const launchedMatchesRef = useRef<Set<string>>(new Set());
  const offlineLaunchIdRef = useRef("");
  const pendingMatchProbeRef = useRef<MatchProbe | null>(null);
  const queueAttemptRef = useRef(0);
  const challengeAudioRef = useRef<HTMLAudioElement | null>(null);

  useEffect(() => {
    writeClientLog("app", "launcher started");
    const challengeAudio = new Audio("/audio/brawlback-challenge.mp3");
    challengeAudio.preload = "auto";
    challengeAudioRef.current = challengeAudio;
    return () => {
      challengeAudio.pause();
      challengeAudioRef.current = null;
    };
  }, []);

  useEffect(() => {
    settingsRef.current = settings;
  }, [settings]);

  useEffect(() => {
    playerFilterRef.current = playerFilter;
  }, [playerFilter]);

  useEffect(() => {
    let disposed = false;
    const stops: Array<() => void> = [];
    const keep = (stop: () => void) => { if (disposed) stop(); else stops.push(stop); };
    void subscribeDolphinSettings((graphics) => {
      const { internalResolution, aspectRatio, shaderCompilationMode, antiAliasing, textureFiltering, postProcessingShader } = graphics;
      const updatedSettings = { ...settingsRef.current };
      if (isInternalResolution(internalResolution)) updatedSettings.internalResolution = internalResolution;
      if (isAspectRatio(aspectRatio)) updatedSettings.aspectRatio = aspectRatio;
      if (isShaderCompilationMode(shaderCompilationMode)) updatedSettings.shaderCompilationMode = shaderCompilationMode;
      if (isAntiAliasing(antiAliasing)) updatedSettings.antiAliasing = antiAliasing;
      if (isTextureFiltering(textureFiltering)) updatedSettings.textureFiltering = textureFiltering;
      if (typeof postProcessingShader === "string") updatedSettings.postProcessingShader = postProcessingShader;
      for (const [toggle] of ON_SCREEN_DISPLAY_TOGGLES) {
        const shown = graphics[toggle];
        if (typeof shown === "boolean") updatedSettings[toggle] = shown;
      }
      if (isVolume(graphics.volume)) updatedSettings.volume = graphics.volume;
      settingsRef.current = updatedSettings;
      setSettings(updatedSettings);
    }).then(keep).catch((reason) => setError(`Could not monitor Dolphin settings: ${String(reason)}`));
    void subscribeDolphinStartupSettings(({ startFullscreen, videoBackend, waitForShadersBeforeStarting, loadCustomTextures, audioBackend }) => {
      const updatedSettings = { ...settingsRef.current };
      if (typeof startFullscreen === "boolean") updatedSettings.startFullscreen = startFullscreen;
      if (isVideoBackend(videoBackend)) updatedSettings.videoBackend = videoBackend;
      if (typeof waitForShadersBeforeStarting === "boolean") updatedSettings.waitForShadersBeforeStarting = waitForShadersBeforeStarting;
      if (typeof loadCustomTextures === "boolean") updatedSettings.loadCustomTextures = loadCustomTextures;
      if (isAudioBackend(audioBackend)) updatedSettings.audioBackend = audioBackend;
      settingsRef.current = updatedSettings;
      setSettings(updatedSettings);
    }).then(keep).catch((reason) => setError(`Could not monitor Dolphin settings: ${String(reason)}`));
    void subscribeDolphinConfigureOpen(setDolphinConfigureOpen).then(keep).catch((reason) => setError(`Could not monitor Dolphin settings: ${String(reason)}`));
    void subscribeDolphinGameRunning(setDolphinGameRunning).then(keep).catch((reason) => setError(`Could not monitor Dolphin settings: ${String(reason)}`));
    return () => { disposed = true; stops.forEach((stop) => stop()); };
  }, []);

  useEffect(() => {
    let stopExitListening: (() => void) | undefined;
    let stopStatusListening: (() => void) | undefined;
    let stopPeerPingListening: (() => void) | undefined;
    void subscribeDolphinStatus((payload) => {
      if (!launchedMatchesRef.current.has(payload.matchId)) return;
      if (payload.state === "preparing") setLaunchState("launching");
      else if (payload.state === "connecting") setLaunchState("connecting");
      else if (payload.state === "synchronizing") setLaunchState("connecting");
      else if (payload.state === "started") setLaunchState("started");
      else if (payload.state === "stopped") setLaunchState("idle");
      else {
        setLaunchState("failed");
        setError(payload.reason || "Dolphin could not start the game");
      }
    }).then((unlisten) => {
      stopStatusListening = unlisten;
    }).catch((reason) => setError(`Could not monitor Dolphin status: ${String(reason)}`));
    void subscribeDolphinExit((payload) => {
      if (payload.matchId.startsWith("replay-")) {
        if (payload.result !== "normal") setError(`Replay playback ended unexpectedly${payload.exitCode === null ? "" : ` (code ${payload.exitCode})`}`);
        return;
      }
      if (payload.matchId.startsWith("offline-")) {
        if (offlineLaunchIdRef.current === payload.matchId) offlineLaunchIdRef.current = "";
        setOfflineLaunchState("idle");
        if (payload.result !== "normal" && payload.result !== "cancelled")
          setError(`Offline game ended unexpectedly${payload.exitCode === null ? "" : ` (code ${payload.exitCode})`}`);
        return;
      }
      if (payload.result === "restart") return;
      launchedMatchesRef.current.delete(payload.matchId);
      if (payload.result === "cancelled") {
        setMatch((current) => current?.match_id === payload.matchId ? null : current);
        setQueueState("idle");
        setLaunchState("idle");
        return;
      }
      if (payload.result === "failed") {
        setLaunchState("failed");
        return;
      }
      if (socketRef.current?.readyState === WebSocket.OPEN)
        socketRef.current.send(JSON.stringify({ action: "match_ended", match_id: payload.matchId }));
      setMatch((current) => current?.match_id === payload.matchId ? null : current);
      setQueueState("idle");
      setLaunchState("idle");
      const description = payload.result === "normal"
        ? "Match ended"
        : `Dolphin exited unexpectedly${payload.exitCode === null ? "" : ` (code ${payload.exitCode})`}`;
      setChat((current) => [...current.slice(-199), {
        key: messageKey(),
        author: "System",
        body: description,
        system: true,
      }]);
      if (payload.result !== "normal") setError(description);
    }).then((unlisten) => {
      stopExitListening = unlisten;
    }).catch((reason) => setError(`Could not monitor Dolphin: ${String(reason)}`));
    void subscribePeerPingResult((result) => {
      writeClientLog("peer-ping", `result candidate=${result.challengeId.slice(0, 8)} state=${result.state} ping_ms=${result.pingMs ?? "none"} jitter_ms=${result.jitterMs ?? "none"} loss_percent=${result.lossPercent ?? "none"}`);
      const pendingProbe = pendingMatchProbeRef.current;
      if (pendingProbe?.candidate_id === result.challengeId) {
        const accepted = result.state === "complete" && result.pingMs !== undefined &&
          result.pingMs <= settingsRef.current.maximumMatchPingMs;
        if (socketRef.current?.readyState === WebSocket.OPEN) {
          writeClientLog("matchmaking", `connection check candidate=${pendingProbe.candidate_id.slice(0, 8)} accepted=${accepted} limit_ms=${settingsRef.current.maximumMatchPingMs}`);
          socketRef.current.send(JSON.stringify({
            action: "match_probe_result",
            candidate_id: pendingProbe.candidate_id,
            accepted,
            ping_ms: result.pingMs,
            jitter_ms: result.jitterMs,
            loss_percent: result.lossPercent,
          }));
        }
        pendingMatchProbeRef.current = null;
        return;
      }
      const applyResult = <T extends IncomingChallenge | OutgoingChallenge>(challenge: T | null): T | null =>
        challenge?.challenge_id === result.challengeId ? { ...challenge, ping: result } : challenge;
      setIncomingChallenge(applyResult);
      setOutgoingChallenge(applyResult);
    }).then((unlisten) => {
      stopPeerPingListening = unlisten;
    }).catch((reason) => setError(`Could not monitor peer ping: ${String(reason)}`));
    return () => {
      stopStatusListening?.();
      stopExitListening?.();
      stopPeerPingListening?.();
    };
  }, []);

  useEffect(() => {
    let disposed = false;
    const minimumBootDisplay = new Promise<void>((resolve) => window.setTimeout(resolve, 800));
    const stateLoad = Promise.all([
      loadClientState().catch((reason) => {
        throw new Error(`Could not load local client settings: ${String(reason)}`);
      }),
      testServerOverride().catch((reason) => {
        throw new Error(`Could not read the local test-server override: ${String(reason)}`);
      }),
      testPlayerNumber().catch((reason) => {
        throw new Error(`Could not read the local test player: ${String(reason)}`);
      }),
    ])
      .then(async ([state, localServerOverride, localTestPlayer]) => {
        testServerOverrideRef.current = localServerOverride;
        const loadedSettings: ClientSettings = {
          serverUrl: localServerOverride ?? ([
            "",
            "ws://127.0.0.1:8080",
            "ws://localhost:8080",
            "ws://15.204.91.26",
            "ws://15.204.91.26:8080",
          ].includes(state.settings?.serverUrl?.trim() ?? "")
            ? defaultSettings.serverUrl
            : state.settings.serverUrl.trim()),
          settingsDefaultsVersion: state.settings?.settingsDefaultsVersion ?? defaultSettings.settingsDefaultsVersion,
          saveReplays: state.settings?.saveReplays ?? defaultSettings.saveReplays,
          disableProjectPlusMusic: state.settings?.disableProjectPlusMusic ?? defaultSettings.disableProjectPlusMusic,
          enableDeepLogging: state.settings?.enableDeepLogging ?? defaultSettings.enableDeepLogging,
          enableNetplayReplays: state.settings?.enableNetplayReplays ?? defaultSettings.enableNetplayReplays,
          enableRandomInputs: state.settings?.enableRandomInputs ?? defaultSettings.enableRandomInputs,
          remoteRamMatch: state.settings?.remoteRamMatch ?? defaultSettings.remoteRamMatch,
          startFullscreen: state.settings?.startFullscreen ?? defaultSettings.startFullscreen,
          aspectRatio: isAspectRatio(state.settings?.aspectRatio)
            ? state.settings.aspectRatio
            : defaultSettings.aspectRatio,
          videoBackend: isVideoBackend(state.settings?.videoBackend)
            ? state.settings.videoBackend
            : defaultSettings.videoBackend,
          internalResolution: isInternalResolution(state.settings?.internalResolution)
            ? state.settings.internalResolution
            : defaultSettings.internalResolution,
          shaderCompilationMode: isShaderCompilationMode(state.settings?.shaderCompilationMode)
            ? state.settings.shaderCompilationMode
            : defaultSettings.shaderCompilationMode,
          antiAliasing: isAntiAliasing(state.settings?.antiAliasing)
            ? state.settings.antiAliasing
            : defaultSettings.antiAliasing,
          textureFiltering: isTextureFiltering(state.settings?.textureFiltering)
            ? state.settings.textureFiltering
            : defaultSettings.textureFiltering,
          postProcessingShader: typeof state.settings?.postProcessingShader === "string"
            ? state.settings.postProcessingShader
            : defaultSettings.postProcessingShader,
          waitForShadersBeforeStarting: state.settings?.waitForShadersBeforeStarting ?? defaultSettings.waitForShadersBeforeStarting,
          loadCustomTextures: state.settings?.loadCustomTextures ?? defaultSettings.loadCustomTextures,
          showFps: state.settings?.showFps ?? defaultSettings.showFps,
          showFrameTimes: state.settings?.showFrameTimes ?? defaultSettings.showFrameTimes,
          showNetplayPing: state.settings?.showNetplayPing ?? defaultSettings.showNetplayPing,
          showNetplayChat: state.settings?.showNetplayChat ?? defaultSettings.showNetplayChat,
          audioBackend: isAudioBackend(state.settings?.audioBackend)
            ? state.settings.audioBackend
            : defaultSettings.audioBackend,
          volume: isVolume(state.settings?.volume) ? state.settings.volume : defaultSettings.volume,
          controllerType: state.settings?.controllerType === "wiimote" ? "wiimote" : "gamecube",
          controllerTagProfile: normalizeControllerTagProfile(state.settings?.controllerTagProfile),
          latencyMode: SAFE_LATENCY_MODE,
          latencyOverrideEnabled: state.settings?.latencyOverrideEnabled ?? defaultSettings.latencyOverrideEnabled,
          latencyOverrideDelay: state.settings?.latencyOverrideDelay ?? defaultSettings.latencyOverrideDelay,
          latencyOverrideRollback: state.settings?.latencyOverrideRollback ?? defaultSettings.latencyOverrideRollback,
          maximumMatchPingMs: Number.isInteger(state.settings?.maximumMatchPingMs) && state.settings.maximumMatchPingMs >= 50 && state.settings.maximumMatchPingMs <= 500
            ? state.settings.maximumMatchPingMs
            : defaultSettings.maximumMatchPingMs,
          brawlIsoPath: state.settings?.brawlIsoPath ?? defaultSettings.brawlIsoPath,
          projectPlusSdPath: state.settings?.projectPlusSdPath ?? defaultSettings.projectPlusSdPath,
          otherGamesPath: state.settings?.otherGamesPath ?? defaultSettings.otherGamesPath,
          extraGameFiles: Array.isArray(state.settings?.extraGameFiles)
            ? state.settings.extraGameFiles.filter((file): file is string => typeof file === "string")
            : defaultSettings.extraGameFiles,
          setupComplete: state.settings?.setupComplete ?? defaultSettings.setupComplete,
          dolphinGraphicsSynced: state.settings?.dolphinGraphicsSynced ?? defaultSettings.dolphinGraphicsSynced,
        };
        await syncDolphinGraphics(loadedSettings);
        settingsRef.current = loadedSettings;
        let loadedToken = state.token ?? "";
        let loadedUser = state.user ?? null;
        if (localServerOverride) {
          if (!localTestPlayer) throw new Error("The local test client is missing its player number");
          const session = await createLocalTestSession(loadedSettings, localTestPlayer).catch((reason) => {
            throw new Error(`Could not connect to the local test server at ${localServerOverride}: ${String(reason)}`);
          });
          loadedToken = session.token;
          loadedUser = session.user;
        }
        setSettings(loadedSettings);
        setToken(loadedToken);
        setUser(loadedUser);
        localStorage.removeItem("brawlback.settings");
        const updateTimeout = new AbortController();
        const timeout = window.setTimeout(() => updateTimeout.abort(), 3000);
        try {
          const runtime = await clientRuntimeInfo();
          const update = await checkForClientUpdate(loadedSettings.serverUrl, runtime.version, updateTimeout.signal);
          if (!disposed) {
            setRunningClientVersion(runtime.version);
            setAvailableUpdate(update);
            if (update && runtime.previousUpdateError) {
              setUpdateError(`Previous update failed: ${runtime.previousUpdateError}`);
            }
          }
        } catch (reason) {
          if (!updateTimeout.signal.aborted) console.warn("Could not check for Brawlback updates", reason);
        } finally {
          window.clearTimeout(timeout);
        }
      })
      .catch((reason) => setError(reason instanceof Error ? reason.message : String(reason)));
    void Promise.all([stateLoad, minimumBootDisplay]).then(() => {
      if (!disposed) setStateLoaded(true);
    });
    return () => { disposed = true; };
  }, []);

  useEffect(() => {
    if (!stateLoaded || !gameConfigsLoaded) return;
    let disposed = false;
    void refreshDolphinGameList(settings.otherGamesPath, settings.brawlIsoPath, settings.extraGameFiles)
      .then((result) => {
        if (disposed) return;
        customGameMapRef.current = new Map(result.map((game) => [dolphinGameKey(game), game]));
        setDolphinGames(result);
      })
      .catch((reason) => { if (!disposed) setError(`Could not refresh Dolphin game list: ${String(reason)}`); })
      .finally(() => { if (!disposed) setDolphinGamesLoaded(true); });
    return () => { disposed = true; };
  }, [stateLoaded, gameConfigsLoaded, configLauncherFiles, settings.otherGamesPath, settings.brawlIsoPath, settings.extraGameFiles.join("\n")]);

  useEffect(() => {
    if (stateLoaded) void reloadGameConfigs();
  }, [stateLoaded]);

  useEffect(() => {
    if (!stateLoaded) return;
    const saveTimer = window.setTimeout(() => {
      const persistedSettings = testServerOverrideRef.current
        ? { ...settings, serverUrl: defaultSettings.serverUrl }
        : settings;
      const persistedToken = testServerOverrideRef.current ? "" : token;
      const persistedUser = testServerOverrideRef.current ? null : user;
      void saveClientState({ settings: persistedSettings, token: persistedToken, user: persistedUser })
        .catch((reason) => setError(`Could not save local client settings: ${String(reason)}`));
    }, 100);
    return () => window.clearTimeout(saveTimer);
  }, [settings, token, user, stateLoaded]);

  useEffect(() => {
    if (stateLoaded && user && !settings.setupComplete) setShowSetup(true);
  }, [stateLoaded, user, settings.setupComplete]);

  useEffect(() => {
    if (loginTransition === "idle") return;
    const delay = loginTransition === "hold" ? 2000 : 320;
    const timer = window.setTimeout(
      () => setLoginTransition(loginTransition === "hold" ? "fade" : "idle"),
      delay,
    );
    return () => window.clearTimeout(timer);
  }, [loginTransition]);


  useEffect(() => {
    if (!stateLoaded || !token) return;
    let disposed = false;
    void getProfile(settings, token)
      .then((profile) => { if (!disposed) setUser(profile); })
      .catch((reason) => {
        if (disposed) return;
        if (reason instanceof AuthenticationRequiredError) {
          setToken("");
          setUser(null);
          setError("Session expired. Sign in again.");
        }
      });
    return () => { disposed = true; };
  }, [token, settings.serverUrl, stateLoaded]);

  useEffect(() => {
    if (!stateLoaded || !token) return;
    let disposed = false;
    let retryTimer: number | undefined;

    const scheduleReconnect = () => {
      writeClientLog("websocket", "disconnected; reconnect scheduled in 5 seconds");
      setConnected(false);
      setModeration(null);

      // These states belong to the disconnected socket. The server removes queued players,
      // challenges, and custom-lobby membership when that connection closes.
      pendingMatchProbeRef.current = null;
      setQueueState("idle");
      setGameLobby(null);
      setIncomingChallenge(null);
      setOutgoingChallenge(null);
      setIncomingLobbyInvite(null);
      setOutgoingLobbyInvite(null);
      setPasswordLobby(null);
      if (disposed || retryTimer !== undefined) return;
      retryTimer = window.setTimeout(connect, 5000);
    };

    const connect = async () => {
      retryTimer = undefined;
      if (disposed) return;
      try {
        writeClientLog("websocket", "requesting connection");
        const socket = await connectSocket(
          settings,
          token,
          (event) => handleEvent(event),
          scheduleReconnect,
        );
        if (disposed) {
          socket.close();
          return;
        }
        socket.onopen = () => {
          if (disposed) return;
          writeClientLog("websocket", "connected");
          setConnected(true);
          setError((current) => current === "Connection failed" ? "" : current);
        };
        socketRef.current = socket;
      } catch (reason) {
        writeClientLog("websocket", `connection attempt failed: ${reason instanceof Error ? reason.message : String(reason)}`);
        if (reason instanceof AuthenticationRequiredError) {
          setToken("");
          setUser(null);
          setError("Session expired. Sign in again.");
          return;
        }
        setError("Connection failed");
        scheduleReconnect();
      }
    };

    connect();
    return () => {
      disposed = true;
      if (retryTimer !== undefined) window.clearTimeout(retryTimer);
      const socket = socketRef.current;
      socketRef.current = null;
      socket?.close();
      setConnected(false);
      setModeration(null);
    };
  }, [token, settings.serverUrl, stateLoaded]);

  useEffect(() => {
    if (!connected) return;
    let cancelled = false;
    let lastSent: ConnectionType | undefined;
    const publishConnectionType = async () => {
      let connectionType: ConnectionType;
      try {
        connectionType = await detectConnectionType();
      } catch {
        return;
      }
      if (cancelled || connectionType === lastSent) return;
      const socket = socketRef.current;
      if (!socket || socket.readyState !== WebSocket.OPEN) return;
      socket.send(
        JSON.stringify({
          action: "connection_type_update",
          connection_type: connectionType,
        }),
      );
      lastSent = connectionType;
    };
    void publishConnectionType();
    const timer = window.setInterval(() => {
      void publishConnectionType();
    }, 30_000);
    return () => {
      cancelled = true;
      window.clearInterval(timer);
    };
  }, [connected]);

  // The server can't see offline play, so report it; it shows this player as "in game" to others.
  // Re-sent on every (re)connect because the server clears it when a connection ends.
  const offlineGameActive = offlineLaunchState !== "idle";
  useEffect(() => {
    if (!connected || socketRef.current?.readyState !== WebSocket.OPEN) return;
    socketRef.current.send(JSON.stringify({ action: "offline_game_update", active: offlineGameActive }));
  }, [connected, offlineGameActive]);

  useEffect(() => {
    if (!connected) return;
    const timer = window.setTimeout(() => {
      if (socketRef.current?.readyState === WebSocket.OPEN)
        socketRef.current.send(JSON.stringify({ action: "players_search", query: playerFilter.trim() }));
    }, 250);
    return () => window.clearTimeout(timer);
  }, [connected, playerFilter]);

  useEffect(() => {
    if (!connected) return;
    const timer = window.setTimeout(() => {
      if (socketRef.current?.readyState === WebSocket.OPEN)
        socketRef.current.send(JSON.stringify({ action: "game_lobbies_list", query: gameLobbyFilter.trim() }));
    }, 250);
    return () => window.clearTimeout(timer);
  }, [connected, gameLobbyFilter]);

  useEffect(() => {
    if (!playerMenu) return;
    const closeMenu = () => setPlayerMenu(null);
    window.addEventListener("pointerdown", closeMenu);
    return () => window.removeEventListener("pointerdown", closeMenu);
  }, [playerMenu]);

  useEffect(() => {
    if (!user || !error) return;
    const timer = window.setTimeout(() => setError(""), 6000);
    return () => window.clearTimeout(timer);
  }, [error, user]);

  useEffect(() => {
    if (!incomingChallenge) return;
    const remaining = Math.max(0, Date.parse(incomingChallenge.expires_at) - Date.now());
    const timer = window.setTimeout(() => {
      setIncomingChallenge((current) => current?.challenge_id === incomingChallenge.challenge_id ? null : current);
    }, remaining);
    return () => window.clearTimeout(timer);
  }, [incomingChallenge]);

  useEffect(() => {
    if (!outgoingChallenge) return;
    const remaining = Math.max(0, Date.parse(outgoingChallenge.expires_at) - Date.now());
    const timer = window.setTimeout(() => {
      setOutgoingChallenge((current) => current?.challenge_id === outgoingChallenge.challenge_id ? null : current);
    }, remaining);
    return () => window.clearTimeout(timer);
  }, [outgoingChallenge]);

  useEffect(() => {
    if (!incomingLobbyInvite) return;
    const remaining = Math.max(0, Date.parse(incomingLobbyInvite.expires_at) - Date.now());
    const timer = window.setTimeout(() => {
      setIncomingLobbyInvite((current) => current?.invite_id === incomingLobbyInvite.invite_id ? null : current);
    }, remaining);
    return () => window.clearTimeout(timer);
  }, [incomingLobbyInvite]);

  useEffect(() => {
    if (!outgoingLobbyInvite) return;
    const remaining = Math.max(0, Date.parse(outgoingLobbyInvite.expires_at) - Date.now());
    const timer = window.setTimeout(() => {
      setOutgoingLobbyInvite((current) => current?.invite_id === outgoingLobbyInvite.invite_id ? null : current);
    }, remaining);
    return () => window.clearTimeout(timer);
  }, [outgoingLobbyInvite]);

  function measureChallengePing(challenge: IncomingChallenge | OutgoingChallenge): PeerPingResult {
    const measuring: PeerPingResult = {
      challengeId: challenge.challenge_id,
      state: challenge.ping_probe_id ? "measuring" : "unavailable",
    };
    if (challenge.ping_probe_id) {
      void startPeerPing(challenge).catch(() => {
        const unavailable: PeerPingResult = { challengeId: challenge.challenge_id, state: "unavailable" };
        setIncomingChallenge((current) => current?.challenge_id === challenge.challenge_id ? { ...current, ping: unavailable } : current);
        setOutgoingChallenge((current) => current?.challenge_id === challenge.challenge_id ? { ...current, ping: unavailable } : current);
      });
    }
    return measuring;
  }

  function handleEvent(event: ServerEvent) {
    if (event.type === "hello") {
      setConnected(true);
      // A hello starts a new server-side connection, which has no inherited custom-lobby state.
      setGameLobby(null);
      setUser((current) => current?.id === event.user.id
        ? { ...current, ...event.user, email: event.user.email ?? current.email }
        : event.user);
      setOnline(new Map(event.users.map((presentUser) => [presentUser.id, presentUser])));
      setOnlineCount(event.online_count);
      setOwnStatus(event.status ?? { activity: "available", availability: "online" });
      setModeration(event.moderation ?? null);
      setChat(event.history.map((message, index) => ({
        key: message.message_id || `history-${message.sent_at}-${index}`,
        messageId: message.message_id,
        authorId: message.user.id,
        author: message.user.display_name,
        body: message.body,
      })));
      return;
    }
    if (event.type === "presence_status") {
      setOwnStatus(event.status);
      return;
    }
    if (event.type === "lobby_snapshot") {
      setOnline(new Map(event.users.map((presentUser) => [presentUser.id, presentUser])));
      setOnlineCount(event.online_count);
      setChat(event.history.map((message, index) => ({
        key: message.message_id || `history-${message.sent_at}-${index}`,
        messageId: message.message_id,
        authorId: message.user.id,
        author: message.user.display_name,
        body: message.body,
      })));
      return;
    }
    if (event.type === "player_directory") {
      setOnline(new Map(event.users.map((presentUser) => [presentUser.id, presentUser])));
      setOnlineCount(event.online_count);
      return;
    }
    if (event.type === "presence_summary") {
      setOnlineCount(event.online_count);
      const statusUpdates = event.status_updates ?? [];
      if (statusUpdates.length > 0) {
        setOnline((current) => {
          let next: Map<string, User> | null = null;
          for (const { user_id, activity, availability } of statusUpdates) {
            const existing = current.get(user_id);
            if (!existing) continue;
            next ??= new Map(current);
            next.set(user_id, { ...existing, activity, availability });
          }
          return next ?? current;
        });
      }
      // Status-only batches are patched above; only joins/leaves need a fresh directory page.
      if (event.membership_changed !== false && socketRef.current?.readyState === WebSocket.OPEN) {
        socketRef.current.send(JSON.stringify({ action: "players_search", query: playerFilterRef.current.trim() }));
      }
      return;
    }
    if (event.type === "game_lobby_list") {
      setGameLobbies(event.lobbies);
      return;
    }
    if (event.type === "game_lobby_snapshot") {
      setGameLobby({ lobby: event.lobby, host_id: event.host_id, members: event.members });
      if (pendingLobbyPasswordRef.current) {
        setCreatedLobbyPassword({ lobbyId: event.lobby.id, password: pendingLobbyPasswordRef.current });
        pendingLobbyPasswordRef.current = "";
      }
      setPasswordLobby(null);
      setShowCreateLobby(false);
      setQueueState("idle");
      return;
    }
    if (event.type === "game_lobby_left") {
      setGameLobby(null);
      return;
    }
    if (event.type === "game_lobby_closed") {
      setGameLobby(null);
      setError(event.reason);
      return;
    }
    if (event.type === "presence") {
      setOnline((current) => {
        const next = new Map(current);
        if (event.event === "join") next.set(event.user.id, event.user);
        else next.delete(event.user.id);
        return next;
      });
      return;
    }
    if (event.type === "presence_batch") {
      setOnline((current) => {
        const next = new Map(current);
        for (const player of event.joined) next.set(player.id, player);
        for (const playerId of event.left) next.delete(playerId);
        return next;
      });
      return;
    }
    if (event.type === "profile_updated") {
      setUser((current) => current?.id === event.user.id ? { ...current, ...event.user } : current);
      setOnline((current) => {
        if (!current.has(event.user.id)) return current;
        const next = new Map(current);
        next.set(event.user.id, event.user);
        return next;
      });
      setGameLobby((current) => current ? { ...current, members: current.members.map((member) => member.id === event.user.id ? event.user : member) } : current);
      setIncomingChallenge((current) => current?.from.id === event.user.id ? { ...current, from: event.user } : current);
      setIncomingLobbyInvite((current) => current?.from.id === event.user.id ? { ...current, from: event.user } : current);
      setPlayerMenu((current) => current?.player.id === event.user.id ? { ...current, player: event.user } : current);
      return;
    }
    if (event.type === "chat") {
      setChat((current) => [...current.slice(-199), { key: event.message_id || messageKey(), messageId: event.message_id, authorId: event.user.id, author: event.user.display_name, body: event.body }]);
      return;
    }
    if (event.type === "chat_deleted") {
      setChat((current) => current.filter((line) => line.messageId !== event.message_id));
      return;
    }
    if (event.type === "moderation_notice") {
      const expiry = event.expires_at ? ` until ${new Date(event.expires_at).toLocaleString()}` : "";
      setError(event.command === "ban" ? `Your account was banned${expiry}: ${event.reason}` : `You were muted${expiry}: ${event.reason}`);
      return;
    }
    if (event.type === "moderation_result") {
      return;
    }
    if (event.type === "queue") {
      writeClientLog("matchmaking", `queue state=${event.state}`);
      if (event.state !== "checking") pendingMatchProbeRef.current = null;
      setQueueState(event.state);
      return;
    }
    if (event.type === "match_probe") {
      writeClientLog("matchmaking", `connection check requested candidate=${event.candidate_id.slice(0, 8)}`);
      pendingMatchProbeRef.current = event;
      setQueueState("checking");
      void startPeerPing(event).catch(() => {
        if (pendingMatchProbeRef.current?.candidate_id !== event.candidate_id) return;
        pendingMatchProbeRef.current = null;
        writeClientLog("matchmaking", `connection check failed to start candidate=${event.candidate_id.slice(0, 8)}`);
        send({ action: "match_probe_result", candidate_id: event.candidate_id, accepted: false });
      });
      return;
    }
    if (event.type === "challenge_received") {
      setIncomingChallenge({ ...event, ping: measureChallengePing(event) });
      alertPlayer("challenge");
      return;
    }
    if (event.type === "game_lobby_invite_received") {
      setIncomingLobbyInvite(event);
      alertPlayer("lobby-invite");
      return;
    }
    if (event.type === "game_lobby_invite_sent") {
      setOutgoingLobbyInvite(event);
      setChat((current) => [...current.slice(-199), { key: messageKey(), author: "System", body: `Lobby invite sent to ${event.to.display_name}`, system: true }]);
      return;
    }
    if (event.type === "game_lobby_invite_resolved") {
      setIncomingLobbyInvite((current) => current?.invite_id === event.invite_id ? null : current);
      setOutgoingLobbyInvite((current) => current?.invite_id === event.invite_id ? null : current);
      const body = event.status === "failed"
        ? `${event.user.display_name} couldn't join the lobby`
        : `${event.user.display_name} ${event.status} the lobby invite`;
      setChat((current) => [...current.slice(-199), { key: messageKey(), author: "System", body, system: true }]);
      return;
    }
    if (event.type === "challenge_sent") {
      setOutgoingChallenge({ ...event, ping: measureChallengePing(event) });
      setChat((current) => [...current.slice(-199), { key: messageKey(), author: "System", body: `Challenge sent to ${event.to.display_name}`, system: true }]);
      return;
    }
    if (event.type === "challenge_resolved") {
      setIncomingChallenge((current) => current?.challenge_id === event.challenge_id ? null : current);
      setOutgoingChallenge((current) => current?.challenge_id === event.challenge_id ? null : current);
      setChat((current) => [...current.slice(-199), { key: messageKey(), author: "System", body: `${event.user.display_name} ${event.status} the challenge`, system: true }]);
      return;
    }
    if (event.type === "match_cancelled") {
      setMatch((current) => current?.match_id === event.match_id ? null : current);
      setQueueState("idle");
      setLaunchState("idle");
      setError(event.reason);
      return;
    }
    if (event.type === "match_found") {
      writeClientLog("matchmaking", `match found match=${event.match_id.slice(0, 8)} seat=${event.seat} players=${event.players.length}`);
      pendingMatchProbeRef.current = null;
      setGameLobby(null);
      setQueueState("matched");
      setMatch(event);
      setLaunchState("launching");
      void launchDolphin(event);
      setChat((current) => [...current, { key: messageKey(), author: "System", body: `Match ${event.match_id.slice(0, 8)} found`, system: true }]);
      return;
    }
    if (event.type === "error") {
      writeClientLog("error", event.error);
      setError(event.error);
    }
  }

  function send(message: object): boolean {
    if (socketRef.current?.readyState !== WebSocket.OPEN) {
      setError("Not connected to the server");
      return false;
    }
    const action = "action" in message && typeof message.action === "string" ? message.action : "unknown";
    if (["queue_join", "queue_leave", "match_probe_result"].includes(action)) {
      const details = message as Record<string, unknown>;
      writeClientLog("outbound", `action=${action}${action === "queue_join" ? ` game=${String(details.game)} players=${String(details.players)}` : ""}${action === "match_probe_result" ? ` candidate=${String(details.candidate_id).slice(0, 8)} accepted=${String(details.accepted)}` : ""}`);
    }
    socketRef.current.send(JSON.stringify(message));
    return true;
  }

  function submitChat(body: string): boolean {
    if (chatCoolingDown || !body.trim()) return false;
    if (!send({ action: "chat_send", body: body.trim() })) return false;
    setChatCoolingDown(true);
    window.setTimeout(() => setChatCoolingDown(false), 2000);
    return true;
  }

  function submitModeration(player: User, command: ModerationCommand, durationSeconds: number, reason: string): boolean {
    const sent = send({
      action: "moderation_action",
      command,
      target_user_id: player.id,
      duration_seconds: durationSeconds,
      reason: reason.trim(),
    });
    if (sent) setPlayerMenu(null);
    return sent;
  }

  function deleteChatMessage(messageId: string): boolean {
    return send({ action: "moderation_action", command: "delete_message", message_id: messageId, reason: "" });
  }

  async function submitAuth(mode: AuthMode, displayName?: string) {
    setError("");
    try {
      const workos = await authenticateWithWorkOS(mode === "register" ? "sign-up" : "sign-in");
      const result = await createBrawlbackSession(settings, workos, displayName);
      setUser(result.user);
      setToken(result.token);
      setLoginTransition("hold");
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : "Authentication failed");
    }
  }

  async function signOut() {
    const currentToken = token;
    setLoginTransition("idle");
    setToken("");
    setUser(null);
    setOnline(new Map());
    setOnlineCount(0);
    setChat([]);
    if (!currentToken) return;
    try {
      const result = await deleteBrawlbackSession(settings, currentToken);
      if (result.logoutUrl) await openExternalUrl(result.logoutUrl);
    } catch (reason) {
      console.warn("Could not revoke Brawlback session", reason);
    }
  }

  async function updateUserProfile(changes: { displayName?: string; countryCode?: string }) {
    if (!user || !token) throw new Error("You must be signed in");
    const updated = await updateProfile(settings, token, changes);
    setUser(updated);
  }

  async function reloadGameConfigs() {
    try {
      setGameConfigCatalog(await listGameConfigs());
    } catch (reason) {
      setError(`Could not load game configs: ${String(reason)}`);
    } finally {
      setGameConfigsLoaded(true);
    }
  }

  /** Shows why a game cannot be played and opens setup when the missing piece is a setup file. */
  function reportUnavailable(game: string, displayName = gameName(game, gameOptions)): boolean {
    // A second Dolphin shares this one's config, and whichever saves last would undo the other.
    if (dolphinConfigureOpen) {
      setError("Close Dolphin before starting or joining a game");
      return true;
    }
    const definition = gameDefinitionMap.get(game);
    const availability = gameAvailability(definition, settings, dolphinGames);
    if (availability.available) return false;
    setError(definition ? availability.reason ?? `${displayName} is not available` : `${displayName} is not in your Dolphin game list or game configs`);
    if (availability.needsSetup) setShowSetup(true);
    return true;
  }

  function launchFiles(game: string) {
    const definition = gameDefinitionsRef.current.get(game);
    return {
      customGame: customGameMapRef.current.get(game),
      baseDiscPath: resolveBaseDisc(definition?.baseDisc ?? [], dolphinGamesRef.current, settingsRef.current.brawlIsoPath),
      supportsControllerTags: Boolean(definition?.controllerTags),
    };
  }

  async function sessionProposal(game: string) {
    const customGame = customGameMapRef.current.get(game);
    const sessionConfig = await resolveMatchSessionConfig(game, customGame);
    const controllerType = controllerTypeForSession(settingsRef.current);
    // A tag's layout only covers GameCube buttons, so a Wii Remote seat never sends one.
    const supportsControllerTags = controllerType === "gamecube" && Boolean(gameDefinitionsRef.current.get(game)?.controllerTags);
    return buildSessionProposal({
      inputDelayMode: SAFE_LATENCY_MODE,
      rollback: rollbackWindowProposal(settingsRef.current),
      frameBoundary: sessionConfig.frameBoundary,
      controllerType: controllerTypeForSession(settingsRef.current),
      controllerTag: controllerTagSessionFields(settingsRef.current, supportsControllerTags)
    });
  }

  async function toggleQueue() {
    if (queueState === "verifying") {
      queueAttemptRef.current += 1;
      setQueueState("idle");
      return;
    }
    if (queueState === "searching" || queueState === "checking") {
      pendingMatchProbeRef.current = null;
      send({ action: "queue_leave" });
      setQueueState("idle");
      return;
    }
    if (reportUnavailable(queueGame)) return;
    setMatch(null);
    setLaunchState("idle");
    // The first hash of a large disc image can take a while; a cancel bumps the attempt so a late
    // result is discarded instead of queueing.
    const attempt = ++queueAttemptRef.current;
    setQueueState("verifying");
    try {
      const hashes = await resolveGameHash(queueGame, settingsRef.current, launchFiles(queueGame));
      const proposal = await sessionProposal(queueGame);
      if (attempt !== queueAttemptRef.current) return;
      writeClientLog("matchmaking", `joining queue game=${queueGame} hash=${hashes.gameHash.slice(0, 12)} accepted=${hashes.acceptedGameHashes.length} players=${partySize} maximum_ping_ms=${settingsRef.current.maximumMatchPingMs}`);
      if (!send(buildQueueJoinRequest(queueGame, hashes, partySize, proposal))) {
        setQueueState("idle");
        return;
      }
    } catch (reason) {
      if (attempt !== queueAttemptRef.current) return;
      setError(String(reason));
      setQueueState("idle");
      return;
    }
    setQueueState("searching");
  }

  async function joinGameLobby(lobby: GameLobbySummary, password = "") {
    if (reportUnavailable(lobby.game, lobby.game_name || gameName(lobby.game, gameOptions))) return;
    if (lobby.password_protected && !password) {
      setPasswordLobby(lobby);
      return;
    }
    try {
      send({ action: "game_lobby_join", lobby_id: lobby.id, password, ...(await sessionProposal(lobby.game)) });
    } catch (reason) {
      setError(String(reason));
    }
  }

  async function createGameLobby(submission: CreateLobbySubmission) {
    if (reportUnavailable(submission.game)) return;
    const updatedSettings = {
      ...settingsRef.current,
      latencyMode: SAFE_LATENCY_MODE,
      latencyOverrideEnabled: submission.latencyOverrideEnabled,
      latencyOverrideDelay: submission.latencyOverrideDelay,
      latencyOverrideRollback: submission.latencyOverrideRollback,
    };
    settingsRef.current = updatedSettings;
    setSettings(updatedSettings);
    try {
      pendingLobbyPasswordRef.current = submission.password;
      send({
        action: "game_lobby_create",
        name: submission.name,
        game: submission.game,
        game_name: gameName(submission.game, gameOptions),
        max_players: submission.maxPlayers,
        password: submission.password,
        ...(await sessionProposal(submission.game)),
      });
    } catch (reason) {
      setError(String(reason));
    }
  }

  async function challengePlayer(player: User) {
    const blocked = challengeBlockReason(player);
    if (blocked) {
      setError(`Can't challenge ${player.display_name}: ${blocked.toLowerCase()}`);
      setPlayerMenu(null);
      return;
    }
    if (reportUnavailable(challengeGame)) return;
    try {
      send({ action: "challenge_send", target_player_id: player.id, game: challengeGame, ...(await sessionProposal(challengeGame)) });
    } catch (reason) {
      setError(String(reason));
    }
    setPlayerMenu(null);
  }

  async function respondToChallenge(accept: boolean) {
    if (!incomingChallenge) return;
    if (accept && reportUnavailable(incomingChallenge.game)) return;
    try {
      send({ action: "challenge_respond", challenge_id: incomingChallenge.challenge_id, accept, ...(await sessionProposal(incomingChallenge.game)) });
    } catch (reason) {
      setError(String(reason));
      return;
    }
    setIncomingChallenge(null);
  }

  function invitePlayerToLobby(player: User) {
    send({ action: "game_lobby_invite_send", target_player_id: player.id });
    setPlayerMenu(null);
  }

  async function respondToLobbyInvite(accept: boolean) {
    if (!incomingLobbyInvite) return;
    const { invite_id, lobby } = incomingLobbyInvite;
    if (accept && reportUnavailable(lobby.game, lobby.game_name || gameName(lobby.game, gameOptions))) return;
    try {
      // Joining needs the same session details as a regular join; declining needs nothing else.
      send(accept
        ? { action: "game_lobby_invite_respond", invite_id, accept, ...(await sessionProposal(lobby.game)) }
        : { action: "game_lobby_invite_respond", invite_id, accept });
    } catch (reason) {
      setError(String(reason));
      return;
    }
    setIncomingLobbyInvite(null);
  }

  /** Plays the alert sound and flashes the taskbar for something the player needs to answer. */
  function alertPlayer(source: string) {
    const challengeAudio = challengeAudioRef.current;
    if (challengeAudio) {
      challengeAudio.currentTime = 0;
      void challengeAudio.play().catch((reason) => {
        writeClientLog(source, `could not play alert: ${String(reason)}`);
      });
    }
    void requestChallengeAttention().catch((reason) => {
      writeClientLog(source, `could not request taskbar attention: ${String(reason)}`);
    });
  }

  async function launchDolphin(ticket: MatchFound | null = match) {
    if (!ticket || launchedMatchesRef.current.has(ticket.match_id)) return;
    launchedMatchesRef.current.add(ticket.match_id);
    setLaunchState("launching");
    setError("");
    try {
      await launchDolphinMatch(ticket, settingsRef.current, launchFiles(ticket.game));
    } catch (reason) {
      launchedMatchesRef.current.delete(ticket.match_id);
      setLaunchState("failed");
      setError(String(reason));
    }
  }

  async function playOffline() {
    if (reportUnavailable(queueGame)) return;
    setOfflineLaunchState("launching");
    setError("");
    try {
      const launchId = await launchOfflineGame(queueGame, settingsRef.current, launchFiles(queueGame));
      offlineLaunchIdRef.current = launchId;
      setOfflineLaunchState("running");
    } catch (reason) {
      setOfflineLaunchState("idle");
      setError(`Could not start offline game: ${String(reason)}`);
    }
  }

  async function retryDolphinLaunch() {
    if (!match) return;
    const ticket = match;
    setLaunchState("launching");
    setError("");
    try {
      await stopDolphinMatch(ticket.match_id, true);
      launchedMatchesRef.current.delete(ticket.match_id);
      await launchDolphin(ticket);
    } catch (reason) {
      setLaunchState("failed");
      setError(String(reason));
    }
  }

  async function leaveFailedMatch() {
    if (!match) return;
    const matchId = match.match_id;
    launchedMatchesRef.current.delete(matchId);
    if (socketRef.current?.readyState === WebSocket.OPEN)
      socketRef.current.send(JSON.stringify({ action: "match_ended", match_id: matchId }));
    setMatch(null);
    setQueueState("idle");
    setLaunchState("idle");
    setError("");
    try {
      await stopDolphinMatch(matchId, false);
    } catch (reason) {
      setError(`Could not close Dolphin: ${String(reason)}`);
    }
  }

  async function refreshReplays() {
    setReplayLoading(true);
    setError("");
    try {
      const result = await listReplays();
      setReplays(result);
      const folders = [...new Set(result.map((entry) => entry.folder))];
      setReplayFolder((current) => current && folders.includes(current) ? current : (folders[0] ?? ""));
    } catch (reason) {
      setError(`Could not load replays: ${String(reason)}`);
    } finally {
      setReplayLoading(false);
    }
  }

  async function playReplay(replay: ReplayEntry) {
    if (dolphinConfigureOpen) {
      setError("Close Dolphin before playing a replay");
      return;
    }
    setError("");
    try {
      await launchReplay(replay, settingsRef.current, launchFiles(replay.gameKey));
    } catch (reason) {
      setError(`Could not play replay: ${String(reason)}`);
    }
  }

  async function changeDolphinSetting<Key extends keyof ClientSettings>(key: Key, value: ClientSettings[Key], apply: (value: ClientSettings[Key]) => Promise<void>) {
    const previous = settingsRef.current[key];
    const updatedSettings = { ...settingsRef.current, [key]: value };
    settingsRef.current = updatedSettings;
    setSettings(updatedSettings);
    try {
      await apply(value);
    } catch (reason) {
      const restoredSettings = { ...settingsRef.current, [key]: previous };
      settingsRef.current = restoredSettings;
      setSettings(restoredSettings);
      throw reason;
    }
  }

  /** Refused while Dolphin is open, since it would overwrite the reset when it saves. */
  async function resetAllSettings() {
    if (dolphinConfigureOpen || dolphinGameRunning) throw new Error("Close Dolphin to reset settings");
    const reset = resetSettings(settingsRef.current);
    await writeDolphinSettings(reset);
    settingsRef.current = reset;
    setSettings(reset);
  }

  async function changeVolume(volume: number) {
    await changeDolphinSetting("volume", volume, setDolphinVolume);
  }

  async function openDolphinToConfigure() {
    if (queueState !== "idle" || gameLobby || match) throw new Error("Leave the queue, lobby, or match before opening Dolphin");
    await configureDolphin();
  }

  async function downloadUpdate() {
    if (!availableUpdate || updatePhase !== "prompt") return;
    setUpdateError("");
    setUpdateProgress({ downloaded: 0, total: availableUpdate.size });
    setUpdatePhase("downloading");
    let stopProgress: (() => void) | undefined;
    try {
      stopProgress = await subscribeClientUpdateProgress(setUpdateProgress);
      await downloadClientUpdate(availableUpdate.downloadUrl, availableUpdate.sha256, availableUpdate.size);
      setUpdatePhase("installing");
      await installClientUpdate();
    } catch (reason) {
      setUpdateError(`Could not install the update: ${String(reason)}`);
      setUpdatePhase("prompt");
    } finally {
      stopProgress?.();
    }
  }

  useEffect(() => {
    if (activeView === "replays") void refreshReplays();
  }, [activeView]);

  const gameDefinitions = useMemo(() => buildGameDefinitions(gameConfigCatalog, dolphinGames), [gameConfigCatalog, dolphinGames]);
  const gameDefinitionMap = useMemo(() => new Map(gameDefinitions.map((definition) => [definition.id, definition])), [gameDefinitions]);
  const gameOptions = useMemo<ReadonlyArray<GameOption>>(
    () => gameDefinitions.map(({ id, name, bannerDataUrl, category }) => ({ id, name, bannerDataUrl, category })),
    [gameDefinitions],
  );
  useEffect(() => {
    gameDefinitionsRef.current = gameDefinitionMap;
    dolphinGamesRef.current = dolphinGames;
  }, [gameDefinitionMap, dolphinGames]);
  const sortedUsers = useMemo(() => [...online.values()].sort((a, b) => a.display_name.localeCompare(b.display_name)), [online]);
  function isGameAvailable(game: string): boolean {
    return gameAvailability(gameDefinitionMap.get(game), settings, dolphinGames).available;
  }

  // Default to a playable game once Dolphin has reported the game list.
  useEffect(() => {
    if (!dolphinGamesLoaded) return;
    const firstAvailable = gameDefinitions.find((definition) => gameAvailability(definition, settings, dolphinGames).available)?.id;
    if (!firstAvailable) return;
    if (!isGameAvailable(queueGame)) setQueueGame(firstAvailable);
    if (!isGameAvailable(challengeGame)) setChallengeGame(firstAvailable);
  }, [dolphinGamesLoaded, gameDefinitions, settings.brawlIsoPath, settings.projectPlusSdPath]);
  const filteredUsers = useMemo(() => {
    const query = playerFilter.trim().toLocaleLowerCase();
    if (!query) return sortedUsers;
    return sortedUsers.filter((player) => player.display_name.toLocaleLowerCase().includes(query));
  }, [playerFilter, sortedUsers]);
  const filteredGameLobbies = useMemo(() => {
    const query = gameLobbyFilter.trim().toLocaleLowerCase();
    if (!query) return gameLobbies;
    return gameLobbies.filter((lobby) => lobby.name.toLocaleLowerCase().includes(query) || (lobby.game_name || gameName(lobby.game, gameOptions)).toLocaleLowerCase().includes(query));
  }, [gameLobbies, gameLobbyFilter, gameOptions]);
  const replayFolders = useMemo(() => [...new Set(replays.map((entry) => entry.folder))].sort().reverse(), [replays]);
  const filteredReplays = useMemo(() => {
    const query = replayFilter.trim().toLocaleLowerCase();
    return replays.filter((entry) => (!replayFolder || entry.folder === replayFolder) && (!query || entry.fileName.toLocaleLowerCase().includes(query) || entry.playerNames.some((player) => player.toLocaleLowerCase().includes(query)) || entry.characters.some((character) => character.toLocaleLowerCase().includes(query))));
  }, [replays, replayFolder, replayFilter]);

  const gameConfigCallbacks: GameConfigCallbacks = {
    read: readGameConfig,
    save: async (request) => {
      const folder = await saveGameConfig(request);
      await reloadGameConfigs();
      return folder;
    },
    remove: async (folder) => {
      await deleteGameConfig(folder);
      await reloadGameConfigs();
    },
    selectFile: selectGameConfigFile,
    searchTitles: searchGameTitles,
    importConfig: async (path) => {
      const folder = await importGameConfig(path);
      await reloadGameConfigs();
      return folder;
    },
    selectImport: selectGameConfigImport,
    exportConfig: async (folder, suggestedName, withFiles) => {
      const destination = await chooseGameConfigExportPath(suggestedName, withFiles);
      if (!destination) return null;
      // The whole launcher is locked, and the window kept open, until the export finishes.
      exportCancelled.current = false;
      setExporting({ name: suggestedName, withFiles });
      const allowClose = await preventWindowClose().catch(() => undefined);
      const stopProgress = withFiles
        ? await subscribeGameConfigExportProgress((progress) => setExporting((current) => current && { ...current, progress })).catch(() => undefined)
        : undefined;
      try {
        await exportGameConfig(folder, destination, withFiles);
        return destination;
      } catch (reason) {
        // A cancelled export ends like a cancelled save dialog: nothing written, nothing to report.
        if (exportCancelled.current) return null;
        throw reason;
      } finally {
        stopProgress?.();
        allowClose?.();
        setExporting(null);
      }
    },
    hashConfig: async (folder) => {
      const manifest = gameConfigCatalog.configs.find((candidate) => candidate.source === "user" && candidate.folder === folder)?.manifest;
      const disc = manifest && configDiscPath(manifest, dolphinGames, settingsRef.current.brawlIsoPath);
      if (!disc) throw new Error("Add this game's disc to Dolphin's game list before hashing it");
      return hashDisc(disc);
    },
    subscribeDragDrop: subscribeFileDragDrop,
  };

  const setupCallbacks: SetupCallbacks = {
    selectFile: selectSetupFile,
    selectOtherGamesFolder,
    validateFile: validateSetupFile,
    subscribeFileDrop,
  };

  const displayedError = formatErrorMessage(error);

  const overlays = (
    <>
      {showCreateLobby && (
        <CreateLobbyDialog
          defaultGame={queueGame}
          displayName={user?.display_name ?? "Player"}
          settings={settings}
          games={gameOptions}
          isAvailable={isGameAvailable}
          onSubmit={createGameLobby}
          onClose={() => setShowCreateLobby(false)}
        />
      )}
      {passwordLobby && (
        <PasswordLobbyDialog
          lobby={passwordLobby}
          onJoin={(password) => joinGameLobby(passwordLobby, password)}
          onClose={() => setPasswordLobby(null)}
        />
      )}
      {user && showSettings && (
        <SettingsDialog
          user={user}
          initialSection={settingsSection}
          settings={settings}
          onChange={setSettings}
          onUpdateProfile={updateUserProfile}
          onOpenGravatar={() => openExternalUrl("https://gravatar.com/profile")}
          onClose={() => setShowSettings(false)}
          onConfigureDolphin={openDolphinToConfigure}
          dolphinConfigureOpen={dolphinConfigureOpen}
          dolphinGameRunning={dolphinGameRunning}
          onInternalResolutionChange = {
            (scale) => changeDolphinSetting("internalResolution", scale, setDolphinInternalResolution)
          }
          onStartFullscreenChange = {
            (startFullscreen) => changeDolphinSetting("startFullscreen", startFullscreen, setDolphinStartFullscreen)
          }
          onVideoBackendChange = {
            (videoBackend) => changeDolphinSetting("videoBackend", videoBackend, setDolphinVideoBackend)
          }
          onAspectRatioChange = {
            (aspectRatio) => changeDolphinSetting("aspectRatio", aspectRatio, setDolphinAspectRatio)
          }
          onShaderCompilationModeChange = {
            (mode) => changeDolphinSetting("shaderCompilationMode", mode, setDolphinShaderCompilationMode)
          }
          onAntiAliasingChange = {
            (antiAliasing) => changeDolphinSetting("antiAliasing", antiAliasing, setDolphinAntiAliasing)
          }
          onTextureFilteringChange = {
            (textureFiltering) => changeDolphinSetting("textureFiltering", textureFiltering, setDolphinTextureFiltering)
          }
          onPostProcessingShaderChange = {
            (shader) => changeDolphinSetting("postProcessingShader", shader, setDolphinPostProcessingShader)
          }
          loadPostProcessingShaders={listDolphinPostProcessingShaders}
          onVolumeChange={changeVolume}
          onAudioBackendChange = {
            (audioBackend) => changeDolphinSetting("audioBackend", audioBackend, setDolphinAudioBackend)
          }
          onResetAllSettings={resetAllSettings}
          onOnScreenDisplayChange = {
            (toggle, enabled) => changeDolphinSetting(toggle, enabled, (shown) => setDolphinOnScreenDisplay(toggle, shown))
          }
          onWaitForShadersChange = {
            (waitForShaders) => changeDolphinSetting("waitForShadersBeforeStarting", waitForShaders, setDolphinWaitForShaders)
          }
          onLoadCustomTexturesChange = {
            (loadCustomTextures) => changeDolphinSetting("loadCustomTextures", loadCustomTextures, setDolphinLoadCustomTextures)
          }
          onSelectOtherGamesFolder={selectOtherGamesFolder}
          files={setupCallbacks}
          gameConfigs={{
            catalog: gameConfigCatalog,
            dolphinGames,
            callbacks: gameConfigCallbacks,
          }}
        />
      )}
      {showSetup && (
        <GameSetup
          settings={settings}
          onChange={setSettings}
          onClose={() => setShowSetup(false)}
          files={setupCallbacks}
        />
      )}
      {exporting && (
        <ExportLock
          name={exporting.name}
          withFiles={exporting.withFiles}
          progress={exporting.progress}
          cancelling={Boolean(exporting.cancelling)}
          onCancel={
            exporting.withFiles
              ? () => {
                  exportCancelled.current = true;
                  setExporting(
                    (current) => current && { ...current, cancelling: true },
                  );
                  void cancelGameConfigExport();
                }
              : undefined
          }
        />
      )}
    </>
  );

  if (!stateLoaded) return <LoadingView />;

  if (availableUpdate) {
    return <>
      <LoadingView />
      <UpdateDialog update={availableUpdate} currentVersion={runningClientVersion} phase={updatePhase} progress={updateProgress} error={updateError} onDownload={() => void downloadUpdate()} />
    </>;
  }

  if (!user) {
    return <AuthView
      mode={authMode}
      error={displayedError}
      onModeChange={(mode) => { setError(""); setAuthMode(mode); }}
      onSubmit={submitAuth}
    >{overlays}</AuthView>;
  }

  return <>
    <MainView
      user={user}
      connected={connected}
      activeView={activeView}
      error={displayedError}
      onlineCount={onlineCount}
      users={sortedUsers}
      filteredUsers={filteredUsers}
      playerFilter={playerFilter}
      chat={chat}
      chatCoolingDown={chatCoolingDown}
      moderation={moderation}
      queueState={queueState}
      queueGame={queueGame}
      partySize={partySize}
      match={match}
      launchState={launchState}
      offlineLaunchState={offlineLaunchState}
      gameLobbies={filteredGameLobbies}
      gameLobbyFilter={gameLobbyFilter}
      gameLobby={gameLobby}
      gameLobbyPassword={gameLobby && createdLobbyPassword?.lobbyId === gameLobby.lobby.id ? createdLobbyPassword.password : undefined}
      incomingChallenge={incomingChallenge}
      outgoingChallenge={outgoingChallenge}
      incomingLobbyInvite={incomingLobbyInvite}
      outgoingLobbyInvite={outgoingLobbyInvite}
      playerMenu={playerMenu}
      challengeGame={challengeGame}
      replayFolders={replayFolders}
      replayFolder={replayFolder}
      replayFilter={replayFilter}
      replays={filteredReplays}
      replayLoading={replayLoading}
      gameOptions={gameOptions}
      isGameAvailable={isGameAvailable}
      onActiveViewChange={setActiveView}
      onPlayerFilterChange={setPlayerFilter}
      onPlayerMenuOpen={(player, x, y) => {
        setChallengeGame(queueGame);
        setPlayerMenu({ player, x, y });
      }}
      onSignOut={() => void signOut()}
      onOpenSettings={() => { setSettingsSection("netplay"); setShowSettings(true); }}
      volume={settings.volume}
      onVolumeChange={(volume) => changeVolume(volume).catch((reason) => setError(String(reason)))}
      onOpenProfile={() => { setSettingsSection("profile"); setShowSettings(true); }}
      onAvailabilityChange={(availability) => send({ action: "availability_update", availability })}
      onDismissError={() => setError("")}
      onSendChat={submitChat}
      onModeratePlayer={submitModeration}
      onDeleteChatMessage={deleteChatMessage}
      onQueueGameChange={setQueueGame}
      onPartySizeChange={setPartySize}
      latencyOverrideEnabled={settings.latencyOverrideEnabled}
      latencyOverrideDelay={settings.latencyOverrideDelay}
      latencyOverrideRollback={settings.latencyOverrideRollback}
      maximumMatchPingMs={settings.maximumMatchPingMs}
      onLatencyOverrideChange={({ enabled, delay, rollback }) => {
        const updatedSettings = { ...settingsRef.current, latencyOverrideEnabled: enabled, latencyOverrideDelay: delay, latencyOverrideRollback: rollback };
        settingsRef.current = updatedSettings;
        setSettings(updatedSettings);
      }}
      onMaximumMatchPingChange={(maximumMatchPingMs) => {
        const updatedSettings = { ...settingsRef.current, maximumMatchPingMs };
        settingsRef.current = updatedSettings;
        setSettings(updatedSettings);
      }}
      onToggleQueue={toggleQueue}
      onOpenSetup={() => setShowSetup(true)}
      onRetryLaunch={() => void retryDolphinLaunch()}
      onLeaveMatch={() => void leaveFailedMatch()}
      onPlayOffline={() => void playOffline()}
      onGameLobbyFilterChange={setGameLobbyFilter}
      onOpenCreateLobby={() => setShowCreateLobby(true)}
      onJoinLobby={joinGameLobby}
      onKickLobbyMember={(playerId) => send({ action: "game_lobby_kick", player_id: playerId })}
      onStartLobby={() => { send({ action: "game_lobby_start" }); }}
      onLeaveLobby={() => { send({ action: "game_lobby_leave" }); }}
      onRespondToChallenge={respondToChallenge}
      onRespondToLobbyInvite={(accept) => void respondToLobbyInvite(accept)}
      onInvitePlayerToLobby={invitePlayerToLobby}
      onReplayFolderChange={setReplayFolder}
      onReplayFilterChange={setReplayFilter}
      onRefreshReplays={() => void refreshReplays()}
      onPlayReplay={(replay) => void playReplay(replay)}
      onChallengeGameChange={setChallengeGame}
      onChallengePlayer={challengePlayer}
      ownStatus={ownStatus}
    />
    {loginTransition !== "idle" && <LoginTransition fading={loginTransition === "fade"} />}
    {overlays}
  </>;
}

export default App;
