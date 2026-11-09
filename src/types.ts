export interface User {
  id: string;
  username: string;
  display_name: string;
  email?: string;
  country_code?: string;
  avatar_url?: string;
  connection_type?: "wifi" | "ethernet" | null;
  availability?: Availability;
}

export type Availability = "online" | "away";
export type LatencyMode = "safe" | "normal" | "aggressive";
export type FrameBoundary = 0 | 1 | 2 | 3 | 4 | 5;
export type AspectRatio = 0 | 1 | 2 | 3 | 4 | 5;
export type VideoBackend = "D3D" | "D3D12" | "Vulkan" | "OGL";
/** The audio backends a Windows build of Dolphin offers. */
export type AudioBackend = "Cubeb" | "WASAPI (Exclusive Mode)" | "No Audio Output";
export type ShaderCompilationMode = 0 | 1 | 2 | 3;

/** Dolphin's MSAA and SSAA settings. One sample is no anti-aliasing. */
export interface AntiAliasing {
  samples: number;
  supersampling: boolean;
}

/** Dolphin's ForceTextureFiltering (default, nearest, linear) and MaxAnisotropy (-1 default, 0-4 for 1x-16x). */
export interface TextureFiltering {
  mode: number;
  anisotropy: number;
}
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
  | { type: "queue"; state: "idle" | "searching" | "checking" }
  | MatchProbe
  | ({ type: "challenge_received" } & IncomingChallenge)
  | ({ type: "challenge_sent" } & OutgoingChallenge)
  | { type: "challenge_resolved"; challenge_id: string; status: "accepted" | "declined" | "expired"; user: User }
  | { type: "game_lobby_list"; query: string; lobbies: GameLobbySummary[] }
  | ({ type: "game_lobby_snapshot" } & GameLobbyState)
  | { type: "game_lobby_left" }
  | { type: "game_lobby_closed"; lobby_id: string; reason: string }
  | { type: "match_cancelled"; match_id: string; reason: string }
  | MatchFound
  | { type: "error"; error: string }
  | { type: "connection_type_updated"; user_id: string; connection_type: "wifi" | "ethernet" | null }
  | { type: "availability_updated"; user_id: string; availability: Availability };

export interface ClientSettings {
  serverUrl: string;
  settingsDefaultsVersion: number;
  saveReplays: boolean;
  disableProjectPlusMusic: boolean;
  enableDeepLogging: boolean;
  enableNetplayReplays: boolean;
  enableRandomInputs: boolean;
  remoteRamMatch: boolean;
  startFullscreen: boolean;
  aspectRatio: AspectRatio;
  videoBackend: VideoBackend;
  internalResolution: number;
  shaderCompilationMode: ShaderCompilationMode;
  waitForShadersBeforeStarting: boolean;
  loadCustomTextures: boolean;
  antiAliasing: AntiAliasing;
  textureFiltering: TextureFiltering;
  /** A shader's file name without .glsl, or empty for none. */
  postProcessingShader: string;
  showFps: boolean;
  showFrameTimes: boolean;
  showNetplayPing: boolean;
  showNetplayChat: boolean;
  audioBackend: AudioBackend;
  /** Dolphin's volume, 0 to 100 percent. */
  volume: number;
  controllerType: ControllerType;
  controllerTagProfile: BrawlControllerTagProfile;
  latencyMode: LatencyMode;
  latencyOverrideEnabled: boolean;
  latencyOverrideDelay: number;
  latencyOverrideRollback: number;
  maximumMatchPingMs: number;
  availability: Availability;
  brawlIsoPath: string;
  projectPlusSdPath: string;
  otherGamesPath: string;
  extraGameFiles: string[];
  setupComplete: boolean;
  dolphinGraphicsSynced: boolean;
}

/** Dolphin's on-screen display toggles that the client offers, named as in ClientSettings. */
export type OnScreenDisplayToggle = "showFps" | "showFrameTimes" | "showNetplayPing" | "showNetplayChat";
