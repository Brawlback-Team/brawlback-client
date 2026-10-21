import { useState } from "react";
import { defaultSettings, games, type ActiveView, type AuthMode } from "../app-model";
import type { GameLobbySummary, IncomingChallenge, User } from "../types";
import { AuthView } from "./AuthView";
import { MainView, type MainViewProps } from "./MainView";
import { CreateLobbyDialog, GameSetup, PasswordLobbyDialog, SettingsDialog, UpdateDialog, type SetupCallbacks } from "./overlays";

type Scenario = "play" | "replays" | "settings" | "setup-iso" | "setup-sd" | "setup-games" | "create-lobby" | "password-lobby" | "challenge" | "update" | "sign-in" | "register";

const self: User = { id: "designer", username: "designer", display_name: "Designer Preview", email: "designer@example.com", country_code: "JP" };
const users: User[] = [
  self,
  { id: "2", username: "whitepoison", display_name: "WhiteTPoison" },
  { id: "3", username: "pine", display_name: "PiNE" },
  { id: "4", username: "long", display_name: "A Very Long Player Name Used For Overflow" },
];
const lobbies: GameLobbySummary[] = [
  { id: "open", name: "Tournament warmups", game: "project-plus", players: 3, max_players: 4, password_protected: false },
  { id: "private", name: "Friends only", game: "brawl", players: 2, max_players: 4, password_protected: true },
];
const challenge: IncomingChallenge = {
  challenge_id: "preview",
  from: users[1],
  game: "project-plus",
  expires_at: new Date(Date.now() + 25_000).toISOString(),
  ping: { challengeId: "preview", state: "complete", pingMs: 84, jitterMs: 4, lossPercent: 0 },
};
const setupFiles: SetupCallbacks = {
  selectFile: async () => null,
  selectOtherGamesFolder: async () => null,
  validateFile: async (_kind, path) => path,
  subscribeFileDrop: async () => () => undefined,
};

export function DesignGallery() {
  const [scenario, setScenario] = useState<Scenario>("play");
  const [activeView, setActiveView] = useState<ActiveView>("lobby");
  const [authMode, setAuthMode] = useState<AuthMode>("login");
  const [settings, setSettings] = useState({ ...defaultSettings, setupComplete: true, brawlIsoPath: "C:\\Games\\Super Smash Bros. Brawl.iso", projectPlusSdPath: "C:\\Brawlback\\Project+\\sd.raw" });

  function choose(next: Scenario) {
    setScenario(next);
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
    queueState: "idle",
    queueGame: "project-plus",
    partySize: 2,
    match: null,
    launchState: "idle",
    gameLobbies: lobbies,
    gameLobbyFilter: "",
    gameLobby: null,
    incomingChallenge: scenario === "challenge" ? challenge : null,
    outgoingChallenge: null,
    playerMenu: null,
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
    onPlayerMenuOpen: () => undefined,
    onSignOut: () => choose("sign-in"),
    onOpenSettings: () => choose("settings"),
    onOpenProfile: () => choose("settings"),
    onDismissError: () => undefined,
    onSendChat: () => true,
    onQueueGameChange: () => undefined,
    onPartySizeChange: () => undefined,
    latencyOverrideEnabled: settings.latencyOverrideEnabled,
    latencyOverrideDelay: settings.latencyOverrideDelay,
    latencyOverrideRollback: settings.latencyOverrideRollback,
    maximumMatchPingMs: settings.maximumMatchPingMs,
    onLatencyOverrideChange: ({ enabled, delay, rollback }) => setSettings((current) => ({ ...current, latencyOverrideEnabled: enabled, latencyOverrideDelay: delay, latencyOverrideRollback: rollback })),
    onMaximumMatchPingChange: (maximumMatchPingMs) => setSettings((current) => ({ ...current, maximumMatchPingMs })),
    onToggleQueue: () => undefined,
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
    onReplayFolderChange: () => undefined,
    onReplayFilterChange: () => undefined,
    onRefreshReplays: () => undefined,
    onPlayReplay: () => undefined,
    onChallengeGameChange: () => undefined,
    onChallengePlayer: () => undefined,
  };

  const auth = scenario === "sign-in" || scenario === "register";
  return <>
    {auth ? <AuthView mode={authMode} error="" onModeChange={setAuthMode} onSubmit={async () => undefined} /> : <MainView {...mainProps} />}
    {scenario === "settings" && <SettingsDialog user={self} settings={settings} onChange={setSettings} onUpdateProfile={async () => undefined} onOpenGravatar={async () => undefined} onClose={() => choose("play")} onConfigureDolphin={async () => undefined} onSelectOtherGamesFolder={async () => "C:\\Games"} files={setupFiles} />}
    {scenario === "setup-iso" && <GameSetup settings={{ ...settings, brawlIsoPath: "" }} onChange={setSettings} onClose={() => choose("play")} files={setupFiles} />}
    {scenario === "setup-sd" && <GameSetup settings={{ ...settings, projectPlusSdPath: "" }} onChange={setSettings} onClose={() => choose("play")} files={setupFiles} />}
    {scenario === "setup-games" && <GameSetup settings={settings} onChange={setSettings} onClose={() => choose("play")} files={setupFiles} />}
    {scenario === "create-lobby" && <CreateLobbyDialog defaultGame="project-plus" displayName={self.display_name} settings={settings} games={games} isAvailable={() => true} onSubmit={(submission) => { setSettings((current) => ({ ...current, latencyOverrideEnabled: submission.latencyOverrideEnabled, latencyOverrideDelay: submission.latencyOverrideDelay, latencyOverrideRollback: submission.latencyOverrideRollback })); choose("play"); }} onClose={() => choose("play")} />}
    {scenario === "password-lobby" && <PasswordLobbyDialog lobby={lobbies[1]} onJoin={() => choose("play")} onClose={() => choose("play")} />}
    {scenario === "update" && <UpdateDialog update={{ version: "0.2.0", downloadUrl: "https://example.invalid/client.zip", sha256: "preview", size: 1, publishedAt: new Date().toISOString() }} currentVersion="0.1.9" phase="downloading" progress={{ downloaded: 62, total: 100 }} onDownload={() => undefined} />}
    <label className="design-gallery-picker">Preview<select value={scenario} onChange={(event) => choose(event.target.value as Scenario)}>
      <option value="play">Play</option><option value="replays">Replays</option><option value="settings">Settings</option><option value="setup-iso">Setup: ISO</option><option value="setup-sd">Setup: SD</option><option value="setup-games">Setup: Games folder</option><option value="create-lobby">Create lobby</option><option value="password-lobby">Private lobby</option><option value="challenge">Incoming challenge</option><option value="update">Client update</option><option value="sign-in">Sign in</option><option value="register">Register</option>
    </select></label>
  </>;
}
