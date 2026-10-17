export interface User {
  id: string;
  username: string;
  display_name: string;
  email?: string;
  country_code?: string;
  avatar_url?: string;
}

export type LatencyMode = "safe" | "normal" | "aggressive";
export type FrameBoundary = 1 | 2 | 3 | 4 | 5;
export type AspectRatio = 0 | 1 | 2 | 3 | 4 | 5;
export type VideoBackend = "D3D" | "D3D12" | "Vulkan" | "OGL";

export interface RosterPlayer {
  player_id: string;
  display_name: string;
  seat: number;
}

export interface MatchFound {
  type: "match_found";
  match_id: string;
  player_id: string;
  seat: number;
  players: RosterPlayer[];
  rendezvous_addr: string;
  rendezvous_token: string;
  expires_at: string;
  test_solo?: boolean;
  game: string;
  input_delay_mode: LatencyMode;
  input_delay_override?: number;
  rollback_window_override?: number;
}

export interface ChatMessage {
  lobby: string;
  user: User;
  body: string;
  sent_at: string;
}

export interface IncomingChallenge {
  challenge_id: string;
  from: User;
  game: string;
  expires_at: string;
  ping_probe_id?: string;
  ping_probe_token?: string;
  ping_probe_secret?: string;
  ping_rendezvous_addr?: string;
  ping_player_id?: string;
  ping?: PeerPingResult;
}

export interface OutgoingChallenge {
  challenge_id: string;
  to: User;
  game: string;
  expires_at: string;
  ping_probe_id?: string;
  ping_probe_token?: string;
  ping_probe_secret?: string;
  ping_rendezvous_addr?: string;
  ping_player_id?: string;
  ping?: PeerPingResult;
}

export interface PeerPingResult {
  challengeId: string;
  state: "measuring" | "complete" | "unavailable";
  pingMs?: number;
  jitterMs?: number;
  lossPercent?: number;
}

export interface GameLobbySummary {
  id: string;
  name: string;
  game: string;
  game_name?: string;
  players: number;
  max_players: 2 | 3 | 4;
  password_protected: boolean;
}

export interface GameLobbyState {
  lobby: GameLobbySummary;
  host_id: string;
  members: User[];
}

export type ServerEvent =
  | { type: "hello"; user: User; lobby: string; rendezvous: string; users: User[]; online_count: number; history: ChatMessage[] }
  | { type: "lobby_snapshot"; lobby: string; users: User[]; online_count: number; history: ChatMessage[] }
  | { type: "player_directory"; query: string; users: User[]; online_count: number }
  | { type: "presence_summary"; online_count: number }
  | { type: "presence"; event: "join" | "leave"; user: User }
  | { type: "presence_batch"; joined: User[]; left: string[] }
  | { type: "profile_updated"; user: User }
  | { type: "chat"; lobby: string; user: User; body: string; sent_at: string }
  | { type: "queue"; state: "idle" | "searching" }
  | ({ type: "challenge_received" } & IncomingChallenge)
  | ({ type: "challenge_sent" } & OutgoingChallenge)
  | { type: "challenge_resolved"; challenge_id: string; status: "accepted" | "declined" | "expired"; user: User }
  | { type: "game_lobby_list"; query: string; lobbies: GameLobbySummary[] }
  | ({ type: "game_lobby_snapshot" } & GameLobbyState)
  | { type: "game_lobby_left" }
  | { type: "game_lobby_closed"; lobby_id: string; reason: string }
  | { type: "match_cancelled"; match_id: string; reason: string }
  | MatchFound
  | { type: "error"; error: string };

export interface ClientSettings {
  serverUrl: string;
  settingsDefaultsVersion: number;
  saveReplays: boolean;
  disableProjectPlusMusic: boolean;
  enableDeepLogging: boolean;
  enableNetplayReplays: boolean;
  enableRandomInputs: boolean;
  remoteRamMatch: boolean;
  frameBoundary: FrameBoundary;
  startFullscreen: boolean;
  aspectRatio: AspectRatio;
  videoBackend: VideoBackend;
  internalResolution: number;
  latencyMode: LatencyMode;
  latencyOverrideEnabled: boolean;
  latencyOverrideDelay: number;
  latencyOverrideRollback: number;
  brawlIsoPath: string;
  projectPlusSdPath: string;
  otherGamesPath: string;
  setupComplete: boolean;
}
