import { useEffect, useState } from "react";
import { createPortal } from "react-dom";
import { defaultSettings, resetSettings, type ActiveView, type AuthMode, type PlayerMenu, type GameConfigCatalog, type GameConfigManifest, type GameOption, type GameTitle } from "../app-model";
import type { GameLobbyState, GameLobbySummary, IncomingChallenge, IncomingLobbyInvite, OutgoingLobbyInvite, PresenceStatus, User } from "../types";
import { AuthView } from "./AuthView";
import { MainView, type MainViewProps } from "./MainView";
import { CreateLobbyDialog, PasswordLobbyDialog } from "./dialogs/LobbyDialogs";
import { UpdateDialog } from "./dialogs/Overlays";
import { SettingsDialog, type GameConfigSettingsProps } from "./dialogs/SettingsDialog";
import { GameSetup, type SetupCallbacks } from "./dialogs/SetupWizard";

type Scenario = "play" | "play-hosting" | "replays" | "settings" | "settings-configs" | "setup-iso" | "setup-sd" | "setup-games" | "create-lobby" | "password-lobby" | "challenge" | "lobby-invite" | "update" | "sign-in" | "register";

const self: User = { id: "designer", username: "designer", display_name: "Designer Preview", email: "designer@example.com", country_code: "JP" };
const users: User[] = [
  self,
  { id: "2", username: "whitepoison", display_name: "WhiteTPoison" },
  { id: "3", username: "pine", display_name: "PiNE", activity: "in_game" },
  { id: "4", username: "long", display_name: "A Very Long Player Name Used For Overflow", availability: "away" },
  { id: "5", username: "host", display_name: "LobbyHost", activity: "in_lobby" },
];
const lobbies: GameLobbySummary[] = [
  { id: "open", name: "Tournament warmups", game: "project-plus", players: 3, max_players: 4, password_protected: false, members: users.slice(1) },
  { id: "private", name: "Friends only", game: "brawl", players: 2, max_players: 4, password_protected: true },
];
const hostedLobby: GameLobbyState = {
  lobby: { id: "hosted", name: "Designer's private lobby", game: "project-plus", players: 2, max_players: 4, password_protected: true },
  host_id: self.id,
  members: [self, users[1]],
};
const challenge: IncomingChallenge = {
  challenge_id: "preview",
  from: users[1],
  game: "project-plus",
  expires_at: new Date(Date.now() + 25_000).toISOString(),
  ping: { challengeId: "preview", state: "complete", pingMs: 84, jitterMs: 4, lossPercent: 0 },
};
const lobbyInvite: IncomingLobbyInvite = {
  invite_id: "preview-invite",
  from: users[2],
  lobby: { id: "invite", name: "PiNE's practice room", game: "project-plus", players: 2, max_players: 4, password_protected: true },
  expires_at: new Date(Date.now() + 30_000).toISOString(),
};
const games: ReadonlyArray<GameOption> = [
  { id: "project-plus", name: "Project+", category: "brawl_mod" },
  { id: "brawl", name: "Super Smash Bros. Brawl", category: "brawl_mod" },
  { id: "dolphin:GALE01:2:0:0:1:1", name: "Super Smash Bros. Melee", category: "game" },
];
const brawlDiscs = ["RSBE01", "RSBP01", "RSBJ01", "RSBK01"];
const gameConfigCatalog: GameConfigCatalog = {
  configs: [
    { folder: "project-plus", source: "bundled", category: "brawl_mod", key: "project-plus", error: null, manifest: { schema_version: 2, type: "brawl_mod", name: "Project+", key: "project-plus", game_id: "ID-Project+ Netplay Launcher", revision: 0, launcher: { bundled: "Project+ Netplay Launcher.dol" }, base_disc: ["RSBE01"], frame_boundary: "vi_begin_field", sd_card: { user_file: "project_plus_sd" }, gecko_codes: "codes.ini", controller_tags: true, replay_folder: "Project+" } },
    { folder: "vbrawl", source: "bundled", category: "brawl_mod", key: "brawl", error: null, manifest: { schema_version: 2, type: "brawl_mod", name: "Super Smash Bros. Brawl", key: "brawl", game_id: "ID-vBrawl Netplay Launcher", revision: 0, launcher: { bundled: "vBrawl Netplay Launcher.dol" }, base_disc: brawlDiscs, sd_card: "vBrawl_V4.raw", controller_tags: true, replay_folder: "Brawl" } },
    { folder: "naruto-revolution-3-pal", source: "bundled", category: "game", key: null, error: null, manifest: { schema_version: 1, game_id: "RNEPDA", revision: 0, frame_boundary: "vi_end_field", gecko_codes: "codes.ini", save: { type: "wii_data_bin", path: "save.bin" } } },
    { folder: "my-mod", source: "user", category: "brawl_mod", key: "config:ID-My Mod:0", error: "Launcher not chosen: pick your copy in Settings → Configs", manifest: { schema_version: 2, type: "brawl_mod", name: "My Brawl Mod", game_id: "ID-My Mod", revision: 0, launcher: { path: "" }, base_disc: ["RSBE01"] } },
    { folder: "melee-netplay", source: "user", category: "game", key: null, error: null, manifest: { schema_version: 2, type: "game", name: "Super Smash Bros. Melee", game_id: "GALE01", revision: 2, frame_boundary: "vi_new_field", save: { type: "gamecube_memory_card", path: "C:\\Users\\Designer\\Documents\\Dolphin Emulator\\GC\\MemoryCardA.USA.raw" }, known_good_hashes: ["8c1a6e2f4b0d93a7c5e1f86b2d04a9c3", "d94f0b7c2e61a8355f0c9e4b7a1d26f8"] } },
  ],
  bundledLaunchers: ["Project+ Netplay Launcher.dol", "Project+ Offline Launcher.dol", "vBrawl Netplay Launcher.dol"],
  bundledLauncherDirectory: null,
};
const previewTitles: GameTitle[] = [
  { id: "GALE01", title: "Super Smash Bros. Melee" },
  { id: "GALP01", title: "Super Smash Bros. Melee" },
  { id: "RSBE01", title: "Super Smash Bros. Brawl" },
  { id: "RSBP01", title: "Super Smash Bros. Brawl" },
  { id: "RSBJ01", title: "Dairantou Smash Brothers X" },
  { id: "RMCE01", title: "Mario Kart Wii" },
  { id: "GM4E01", title: "Mario Kart: Double Dash!!" },
  ...Array.from({ length: 40 }, (_, index) => ({ id: `PRV${String(index).padStart(3, "0")}`, title: `Preview Title ${index + 1}` })),
].sort((left, right) => left.title.localeCompare(right.title));
const importedPreview: GameConfigManifest = {
  schema_version: 2, type: "brawl_mod", name: "Brawl Minus", game_id: "RSBE09", revision: 0,
  sd_card: "", save: { type: "wii_nand", path: "" },
};
const gameConfigs: GameConfigSettingsProps = {
  catalog: gameConfigCatalog,
  dolphinGames: [],
  callbacks: {
    searchTitles: async (query, page, preferred) => {
      const terms = query.trim().toLowerCase().split(/\s+/).filter(Boolean);
      const matches = previewTitles
        .filter((entry) => terms.every((term) => `${entry.id} ${entry.title}`.toLowerCase().includes(term)))
        .sort((left, right) => Number(preferred.includes(right.id)) - Number(preferred.includes(left.id)));
      const pageCount = Math.max(1, Math.ceil(matches.length / 20));
      const current = Math.min(page, pageCount - 1);
      return { entries: matches.slice(current * 20, current * 20 + 20), total: matches.length, page: current, pageCount };
    },
    read: async (source, folder) => {
      const config = gameConfigCatalog.configs.find((candidate) => candidate.source === source && candidate.folder === folder);
      // Anything else was just imported: a shared config whose files each player chooses.
      if (!config) return { source, folder, category: "brawl_mod", manifest: importedPreview, geckoCodes: "" };
      return { source, folder, category: config.category!, manifest: config.manifest!, geckoCodes: "[Gecko]\n$Preview code\n04000000 60000000\n" };
    },
    save: async () => "my-mod",
    remove: async () => undefined,
    selectFile: async (kind) => kind === "disc" ? "C:\\Games\\Brawl Minus.iso" : kind === "sd_card" ? "C:\\Mods\\Brawl Minus\\sd.raw" : null,
    importConfig: async (path) => {
      if (!/\.(json|zip)$/i.test(path)) throw new Error(`${path} is not a game config; drop an exported .json or .zip, a config folder, or its game.json`);
      return path.replace(/\.(json|zip)$/i, "").toLowerCase().replace(/[^a-z0-9]+/g, "-");
    },
    selectImport: async () => null,
    exportConfig: async (folder, _name, withFiles) => `C:\\Users\\Designer\\Desktop\\${folder}.${withFiles ? "zip" : "json"}`,
    hashConfig: async () => "3f9a2c7e51b04d8a96e2f1c0b7d54a8e",
    // Browser drag events stand in for the native window's file drops.
    subscribeDragDrop: async ({ onHover, onDrop }) => {
      const over = (event: DragEvent) => { event.preventDefault(); onHover(true); };
      const leave = () => onHover(false);
      const drop = (event: DragEvent) => {
        event.preventDefault();
        onHover(false);
        onDrop([...(event.dataTransfer?.files ?? [])].map((file) => file.name));
      };
      window.addEventListener("dragover", over);
      window.addEventListener("dragleave", leave);
      window.addEventListener("drop", drop);
      return () => {
        window.removeEventListener("dragover", over);
        window.removeEventListener("dragleave", leave);
        window.removeEventListener("drop", drop);
      };
    },
  },
};
const setupFiles: SetupCallbacks = {
  selectFile: async () => null,
  selectOtherGamesFolder: async () => null,
  validateFile: async (_kind, path) => path,
  subscribeFileDrop: async () => () => undefined,
};

/**
 * The open modal dialog on top, or null. A modal makes everything outside it inert, so the
 * scenario picker is portaled into this one to stay usable.
 */
function useTopModalDialog() {
  const [top, setTop] = useState<HTMLDialogElement | null>(null);
  useEffect(() => {
    // Modals in the order they opened; the DOM order says nothing about which is on top.
    let stack: HTMLDialogElement[] = [];
    const update = () => {
      stack = stack.filter((dialog) => dialog.isConnected && dialog.matches(":modal"));
      for (const dialog of Array.from(document.querySelectorAll<HTMLDialogElement>("dialog:modal"))) {
        if (!stack.includes(dialog)) stack.push(dialog);
      }
      setTop(stack[stack.length - 1] ?? null);
    };
    const observer = new MutationObserver(update);
    observer.observe(document.body, { subtree: true, childList: true, attributes: true, attributeFilter: ["open"] });
    update();
    return () => observer.disconnect();
  }, []);
  return top;
}

export function DesignGallery() {
  const [scenario, setScenario] = useState<Scenario>("play");
  const [activeView, setActiveView] = useState<ActiveView>("lobby");
  const [authMode, setAuthMode] = useState<AuthMode>("login");
  const [ownStatus, setOwnStatus] = useState<PresenceStatus>({ activity: "available", availability: "online" });
  const [settings, setSettings] = useState({ ...defaultSettings, setupComplete: true, brawlIsoPath: "C:\\Games\\Super Smash Bros. Brawl.iso", projectPlusSdPath: "C:\\Brawlback\\Project+\\sd.raw" });
  const [playerMenu, setPlayerMenu] = useState<PlayerMenu | null>(null);
  const [outgoingLobbyInvite, setOutgoingLobbyInvite] = useState<OutgoingLobbyInvite | null>(null);
  const topModal = useTopModalDialog();

  // Mirrors the app: any click outside the open player menu closes it.
  useEffect(() => {
    if (!playerMenu) return;
    const close = () => setPlayerMenu(null);
    window.addEventListener("pointerdown", close);
    return () => window.removeEventListener("pointerdown", close);
  }, [playerMenu]);

  function choose(next: Scenario) {
    setScenario(next);
    setPlayerMenu(null);
    setOutgoingLobbyInvite(null);
    if (next === "replays") setActiveView("replays");
    else if (!next.startsWith("sign") && next !== "register") setActiveView("lobby");
    if (next === "register") setAuthMode("register");
    if (next === "sign-in") setAuthMode("login");
  }

  const mainProps: MainViewProps = {
    user: self,
    connected: true,
    activeView,
    error: "",
    onlineCount: 10_000,
    users,
    filteredUsers: users,
    playerFilter: "",
    chat: [
      { key: "1", author: "WhiteTPoison", body: "Anyone up for a set?" },
      { key: "2", author: "PiNE", body: "Testing the new rollback build." },
      { key: "3", author: "System", body: "A match has started.", system: true },
    ],
    chatCoolingDown: false,
    moderation: null,
    queueState: "idle",
    queueGame: "project-plus",
    partySize: 2,
    match: null,
    launchState: "idle",
    offlineLaunchState: "idle",
    gameLobbies: lobbies,
    gameLobbyFilter: "",
    gameLobby: scenario === "play-hosting" ? hostedLobby : null,
    gameLobbyPassword: scenario === "play-hosting" ? "preview-password" : undefined,
    incomingChallenge: scenario === "challenge" ? challenge : null,
    outgoingChallenge: null,
    incomingLobbyInvite: scenario === "lobby-invite" ? lobbyInvite : null,
    outgoingLobbyInvite,
    playerMenu,
    challengeGame: "project-plus",
    replayFolders: ["Project+\\2026-10", "Brawl\\2026-09"],
    replayFolder: "Project+\\2026-10",
    replayFilter: "",
    replays: [
      { path: "preview-1", folder: "Project+\\2026-10", fileName: "rp_261010_0005_18.bin", game: "Project+", gameKey: "project-plus", size: 3072, modifiedMs: Date.now(), recordedAt: "2026-10-10T00:05:18", playerCount: 2, playerNames: ["XynTheSword", "NyxTheShield"], characters: ["Mr. Game & Watch", "Wolf"] },
      { path: "preview-2", folder: "Project+\\2026-10", fileName: "four_player_replay_with_a_very_long_filename.bin", game: "Project+", gameKey: "project-plus", size: 8192, modifiedMs: Date.now() - 60_000, playerCount: 4, playerNames: ["Player One", "Player Two", "Player Three", "Player Four"], characters: ["Mario", "Mewtwo", "Roy", "Knuckles"] },
    ],
    replayLoading: false,
    gameOptions: games,
    isGameAvailable: () => true,
    onActiveViewChange: setActiveView,
    onPlayerFilterChange: () => undefined,
    onPlayerMenuOpen: (player, x, y) => setPlayerMenu({ player, x, y }),
    onSignOut: () => choose("sign-in"),
    onOpenSettings: () => choose("settings"),
    volume: settings.volume,
    onVolumeChange: async (volume) => setSettings((current) => ({ ...current, volume })),
    onOpenProfile: () => choose("settings"),
    onAvailabilityChange: (availability) => setOwnStatus((current) => ({ ...current, availability })),
    onDismissError: () => undefined,
    onSendChat: () => true,
    onModeratePlayer: () => true,
    onDeleteChatMessage: () => true,
    onQueueGameChange: () => undefined,
    onPartySizeChange: () => undefined,
    latencyOverrideEnabled: settings.latencyOverrideEnabled,
    latencyOverrideDelay: settings.latencyOverrideDelay,
    latencyOverrideRollback: settings.latencyOverrideRollback,
    maximumMatchPingMs: settings.maximumMatchPingMs,
    onLatencyOverrideChange: ({ enabled, delay, rollback }) => setSettings((current) => ({ ...current, latencyOverrideEnabled: enabled, latencyOverrideDelay: delay, latencyOverrideRollback: rollback })),
    onMaximumMatchPingChange: (maximumMatchPingMs) => setSettings((current) => ({ ...current, maximumMatchPingMs })),
    onToggleQueue: () => undefined,
    onPlayOffline: () => undefined,
    onOpenSetup: () => choose("setup-iso"),
    onRetryLaunch: () => undefined,
    onLeaveMatch: () => undefined,
    onGameLobbyFilterChange: () => undefined,
    onOpenCreateLobby: () => choose("create-lobby"),
    onJoinLobby: (lobby) => { if (lobby.password_protected) choose("password-lobby"); },
    onKickLobbyMember: () => undefined,
    onStartLobby: () => undefined,
    onLeaveLobby: () => undefined,
    onRespondToChallenge: () => choose("play"),
    onRespondToLobbyInvite: () => choose("play"),
    onInvitePlayerToLobby: (player) => {
      setPlayerMenu(null);
      setOutgoingLobbyInvite({ invite_id: `preview-${player.id}`, to: player, lobby: hostedLobby.lobby, expires_at: new Date(Date.now() + 30_000).toISOString() });
    },
    onReplayFolderChange: () => undefined,
    onReplayFilterChange: () => undefined,
    onRefreshReplays: () => undefined,
    onPlayReplay: () => undefined,
    onChallengeGameChange: () => undefined,
    onChallengePlayer: () => undefined,
    ownStatus,
  };

  const auth = scenario === "sign-in" || scenario === "register";
  const dialogs = (
    <>
      {(scenario === "settings" || scenario === "settings-configs") && (
        <SettingsDialog
          key={scenario}
          user={self}
          initialSection={
            scenario === "settings-configs" ? "configs" : "netplay"
          }
          settings={settings}
          gameConfigs={gameConfigs}
          onChange={setSettings}
          onUpdateProfile={async () => undefined}
          onOpenGravatar={async () => undefined}
          onClose={() => choose("play")}
          onConfigureDolphin={async () => undefined}
          dolphinConfigureOpen={false}
          dolphinGameRunning={false}
          onInternalResolutionChange={async (internalResolution) =>
            setSettings((current) => ({ ...current, internalResolution }))
          }
          onStartFullscreenChange={async (startFullscreen) =>
            setSettings((current) => ({ ...current, startFullscreen }))
          }
          onVideoBackendChange={async (videoBackend) =>
            setSettings((current) => ({ ...current, videoBackend }))
          }
          onAspectRatioChange={async (aspectRatio) =>
            setSettings((current) => ({ ...current, aspectRatio }))
          }
          onShaderCompilationModeChange={async (shaderCompilationMode) =>
            setSettings((current) => ({ ...current, shaderCompilationMode }))
          }
          onWaitForShadersChange={async (waitForShadersBeforeStarting) =>
            setSettings((current) => ({ ...current, waitForShadersBeforeStarting }))
          }
          onLoadCustomTexturesChange={async (loadCustomTextures) =>
            setSettings((current) => ({ ...current, loadCustomTextures }))
          }
          onAntiAliasingChange={async (antiAliasing) =>
            setSettings((current) => ({ ...current, antiAliasing }))
          }
          onTextureFilteringChange={async (textureFiltering) =>
            setSettings((current) => ({ ...current, textureFiltering }))
          }
          onPostProcessingShaderChange={async (postProcessingShader) =>
            setSettings((current) => ({ ...current, postProcessingShader }))
          }
          loadPostProcessingShaders={async () => ["16bit", "FXAA", "grayscale", "sepia"]}
          onVolumeChange={async (volume) => setSettings((current) => ({ ...current, volume }))}
          onAudioBackendChange={async (audioBackend) => setSettings((current) => ({ ...current, audioBackend }))}
          onResetAllSettings={async () => setSettings((current) => resetSettings(current))}
          onOnScreenDisplayChange={async (toggle, enabled) =>
            setSettings((current) => ({ ...current, [toggle]: enabled }))
          }
          onSelectOtherGamesFolder={async () => "C:\\Games"}
          files={setupFiles}
        />
      )}
      {scenario === "setup-iso" && (
        <GameSetup
          settings={{ ...settings, brawlIsoPath: "" }}
          onChange={setSettings}
          onClose={() => choose("play")}
          files={setupFiles}
        />
      )}
      {scenario === "setup-sd" && (
        <GameSetup
          settings={{ ...settings, projectPlusSdPath: "" }}
          onChange={setSettings}
          onClose={() => choose("play")}
          files={setupFiles}
        />
      )}
      {scenario === "setup-games" && (
        <GameSetup
          settings={settings}
          onChange={setSettings}
          onClose={() => choose("play")}
          files={setupFiles}
        />
      )}
      {scenario === "create-lobby" && (
        <CreateLobbyDialog
          defaultGame="project-plus"
          displayName={self.display_name}
          settings={settings}
          games={games}
          isAvailable={() => true}
          onSubmit={(submission) => {
            setSettings((current) => ({
              ...current,
              latencyOverrideEnabled: submission.latencyOverrideEnabled,
              latencyOverrideDelay: submission.latencyOverrideDelay,
              latencyOverrideRollback: submission.latencyOverrideRollback,
            }));
            choose("play");
          }}
          onClose={() => choose("play")}
        />
      )}
      {scenario === "password-lobby" && (
        <PasswordLobbyDialog
          lobby={lobbies[1]}
          onJoin={() => choose("play")}
          onClose={() => choose("play")}
        />
      )}
      {scenario === "update" && (
        <UpdateDialog
          update={{
            version: "0.2.0",
            downloadUrl: "https://example.invalid/client.zip",
            sha256: "preview",
            size: 1,
            publishedAt: new Date().toISOString(),
          }}
          currentVersion="0.1.9"
          phase="downloading"
          progress={{ downloaded: 62, total: 100 }}
          onDownload={() => undefined}
        />
      )}
    </>
  );

  const picker =
    <label className="design-gallery-picker">
      Preview
      <select value={scenario} onChange={
        (event) => choose(event.target.value as Scenario)
      }>
        <option value="play">Play</option>
        <option value="play-hosting">Play: Host locked lobby</option>
        <option value="replays">Replays</option>
        <option value="settings">Settings</option>
        <option value="settings-configs">Settings: Configs</option>
        <option value="setup-iso">Setup: ISO</option>
        <option value="setup-sd">Setup: SD</option>
        <option value="setup-games">Setup: Games folder</option>
        <option value="create-lobby">Create lobby</option>
        <option value="password-lobby">Private lobby</option>
        <option value="challenge">Incoming challenge</option>
        <option value="lobby-invite">Incoming lobby invite</option>
        <option value="update">Client update</option>
        <option value="sign-in">Sign in</option>
        <option value="register">Register</option>
      </select>
    </label>;

  return <>
    {auth ? 
      <AuthView mode={authMode} error="" onModeChange={setAuthMode} onSubmit={async () => undefined} /> :
      <MainView {...mainProps} />}
    {dialogs}
    {topModal
      ? createPortal(picker, topModal)
      : picker}
  </>;
}
