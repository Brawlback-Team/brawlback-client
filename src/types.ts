export interface User {
  id: string;
  username: string;
  display_name: string;
  email?: string;
  country_code?: string;
  avatar_url?: string;
  connection_type?: "wifi" | "ethernet" | null;
  // Live status, present on directory entries (players list) only.
  activity?: PresenceActivity;
  availability?: Availability;
}

/** Derived by the server: in a managed or offline game, in a custom lobby, or free. */
export type PresenceActivity = "available" | "in_lobby" | "in_game";

/** Server-owned player status. `availability: "away"` (Do Not Disturb) blocks challenges independently of activity. */
export interface PresenceStatus {
  activity: PresenceActivity;
  availability: Availability;
}

export type Availability = "online" | "away";
export type LatencyMode = "safe" | "normal" | "aggressive";
export type FrameBoundary = 0 | 1 | 2 | 3 | 4 | 5;
export type AspectRatio = 0 | 1 | 2 | 3 | 4 | 5;
/** Renderer selected in the client's graphics settings. */
export type VideoBackend = 'D3D'|'D3D12'|'Metal'|'Vulkan'|'OGL';
export type ControllerType = "gamecube" | "wiimote";
export type BrawlControllerAction = 0 | 1 | 2 | 3 | 4 | 5 | 10 | 11 | 12 | 14;

export interface BrawlControllerTagProfile {
  enabled: boolean;
  tag: string;
  rumble: boolean;
  l: BrawlControllerAction;
  r: BrawlControllerAction;
  z: BrawlControllerAction;
  tauntUp: BrawlControllerAction;
  tauntSide: BrawlControllerAction;
  tauntDown: BrawlControllerAction;
  a: BrawlControllerAction;
  b: BrawlControllerAction;
  cStick: BrawlControllerAction;
  y: BrawlControllerAction;
  x: BrawlControllerAction;
  tapJump: boolean;
}

export interface RosterPlayer {
  player_id: string;
  display_name: string;
  seat: number;
  controller_type: ControllerType;
  controller_tag?: string;
  controller_profile?: string;
}

export interface MatchFound {
  type: "match_found";
  contract_version: 1;
  match_id: string;
  player_id: string;
  seat: number;
  players: RosterPlayer[];
  rendezvous_addr: string;
  rendezvous_token: string;
  expires_at: string;
  test_solo: boolean;
  game: string;
  input_delay_mode: LatencyMode;
  rollback_window_override?: number;
  frame_boundary: FrameBoundary;
}

export interface ChatMessage {
  message_id: string;
  lobby: string;
  user: User;
  body: string;
  sent_at: string;
}

export interface ModerationCapabilities {
  mute_users: boolean;
  ban_users: boolean;
  delete_messages: boolean;
  manage_chat: boolean;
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

export interface MatchProbe {
  type: "match_probe";
  candidate_id: string;
  ping_probe_id: string;
  ping_probe_token: string;
  ping_probe_secret: string;
  ping_rendezvous_addr: string;
  ping_player_id: string;
  expires_at: string;
}

export interface GameLobbySummary {
  id: string;
  name: string;
  game: string;
  game_name?: string;
  players: number;
  max_players: 2 | 3 | 4;
  password_protected: boolean;
  members?: User[];
}

export interface GameLobbyState {
  lobby: GameLobbySummary;
  host_id: string;
  members: User[];
}

export interface IncomingLobbyInvite {
  invite_id: string;
  from: User;
  lobby: GameLobbySummary;
  expires_at: string;
}

export interface OutgoingLobbyInvite {
  invite_id: string;
  to: User;
  lobby: GameLobbySummary;
  expires_at: string;
}

export type ServerEvent =
  | { type: "hello"; user: User; status?: PresenceStatus; moderation?: ModerationCapabilities; lobby: string; rendezvous: string; users: User[]; online_count: number; history: ChatMessage[]; chat_enabled?: boolean }
  | { type: "lobby_snapshot"; lobby: string; users: User[]; online_count: number; history: ChatMessage[]; chat_enabled?: boolean }
  | { type: "player_directory"; query: string; users: User[]; online_count: number }
  | { type: "presence_summary"; online_count: number; membership_changed?: boolean; status_updates?: Array<{ user_id: string } & PresenceStatus> }
  | { type: "presence_status"; status: PresenceStatus }
  | { type: "presence"; event: "join" | "leave"; user: User }
  | { type: "presence_batch"; joined: User[]; left: string[] }
  | { type: "profile_updated"; user: User }
  | { type: "chat"; message_id: string; lobby: string; user: User; body: string; sent_at: string }
  | { type: "chat_deleted"; message_id: string; lobby: string }
  | { type: "chat_status"; enabled: boolean }
  | { type: "moderation_result"; command: "mute" | "unmute" | "ban" | "unban" | "delete_message" | "set_chat_enabled"; target_user_id?: string; message_id?: string; enabled?: boolean }
  | { type: "moderation_notice"; command: "mute" | "ban"; reason: string; expires_at?: string }
  | { type: "queue"; state: "idle" | "searching" | "checking" }
  | MatchProbe
  | ({ type: "challenge_received" } & IncomingChallenge)
  | ({ type: "challenge_sent" } & OutgoingChallenge)
  | { type: "challenge_resolved"; challenge_id: string; status: "accepted" | "declined" | "expired"; user: User }
  | { type: "game_lobby_list"; query: string; lobbies: GameLobbySummary[] }
  | ({ type: "game_lobby_snapshot" } & GameLobbyState)
  | { type: "game_lobby_left" }
  | { type: "game_lobby_closed"; lobby_id: string; reason: string }
  | ({ type: "game_lobby_invite_received" } & IncomingLobbyInvite)
  | ({ type: "game_lobby_invite_sent" } & OutgoingLobbyInvite)
  | { type: "game_lobby_invite_resolved"; invite_id: string; status: "accepted" | "declined" | "expired" | "failed"; user: User }
  | { type: "match_cancelled"; match_id: string; reason: string }
  | MatchFound
  | { type: "error"; error: string }
  | { type: "connection_type_updated"; user_id: string; connection_type: "wifi" | "ethernet" | null };

export interface ClientSettings {
  serverUrl: string;
  settingsDefaultsVersion: number;
  saveReplays: boolean;
  enableInGameChat: boolean;
  disableProjectPlusMusic: boolean;
  enableDeepLogging: boolean;
  enableNetplayReplays: boolean;
  enableRandomInputs: boolean;
  remoteRamMatch: boolean;
  startFullscreen: boolean;
  aspectRatio: AspectRatio;
  videoBackend: VideoBackend;
  internalResolution: number;
  controllerType: ControllerType;
  controllerTagProfile: BrawlControllerTagProfile;
  latencyMode: LatencyMode;
  latencyOverrideEnabled: boolean;
  latencyOverrideDelay: number;
  latencyOverrideRollback: number;
  maximumMatchPingMs: number;
  brawlIsoPath: string;
  projectPlusSdPath: string;
  otherGamesPath: string;
  extraGameFiles: string[];
  setupComplete: boolean;
}
