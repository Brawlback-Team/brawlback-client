import type { ClientUpdate } from "./app-model";
import type { ClientSettings, FrameBoundary, MatchFound, MatchProbe, ServerEvent, User } from "./types";

export interface AuthResult {
  token: string;
  user: User;
}

interface LogoutResult {
  logoutUrl?: string;
}

export class AuthenticationRequiredError extends Error {}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function isFrameBoundary(value: unknown): value is FrameBoundary {
  return Number.isInteger(value) && Number(value) >= 0 && Number(value) <= 5;
}

function parseMatchFound(value: Record<string, unknown>): MatchFound {
  const invalid = [];
  if (value.contract_version !== 1) invalid.push("contract_version");
  if (typeof value.match_id !== "string" || !value.match_id) invalid.push("match_id");
  if (typeof value.player_id !== "string" || !value.player_id) invalid.push("player_id");
  if (!Number.isInteger(value.seat) || Number(value.seat) < 1 || Number(value.seat) > 4) invalid.push("seat");
  if (typeof value.rendezvous_addr !== "string" || !value.rendezvous_addr) invalid.push("rendezvous_addr");
  if (typeof value.rendezvous_token !== "string" || !value.rendezvous_token) invalid.push("rendezvous_token");
  if (typeof value.expires_at !== "string" || !value.expires_at) invalid.push("expires_at");
  if (typeof value.test_solo !== "boolean") invalid.push("test_solo");
  if (typeof value.game !== "string" || !value.game) invalid.push("game");
  if (!["safe", "normal", "aggressive"].includes(String(value.input_delay_mode))) invalid.push("input_delay_mode");
  if (value.rollback_window_override !== undefined &&
      (!Number.isInteger(value.rollback_window_override) || Number(value.rollback_window_override) < 1 || Number(value.rollback_window_override) > 10))
    invalid.push("rollback_window_override");
  if (!isFrameBoundary(value.frame_boundary)) invalid.push("frame_boundary");
  if (typeof value.disable_project_plus_music !== "boolean") invalid.push("disable_project_plus_music");

  const players = value.players;
  if (!Array.isArray(players) || players.length < 1 || players.length > 4) {
    invalid.push("players");
  } else {
    const seats = new Set();
    for (const [index, player] of players.entries()) {
      if (!isRecord(player) ||
          typeof player.player_id !== "string" || !player.player_id ||
          typeof player.display_name !== "string" || !player.display_name ||
          !Number.isInteger(player.seat) || Number(player.seat) < 1 || Number(player.seat) > 4 ||
          typeof player.controller_type !== "string" || !player.controller_type ||
          typeof player.controller_tag !== "string" ||
          typeof player.controller_profile !== "string") {
        invalid.push(`players[${index}]`);
        continue;
      }
      seats.add(player.seat);
    }
    if (seats.size !== players.length ||
        players.some((_, index) => !seats.has(index + 1))) invalid.push("players.seats");
    if (typeof value.player_id === "string" && Number.isInteger(value.seat) &&
        !players.some((player) => isRecord(player) && player.player_id === value.player_id && player.seat === value.seat))
      invalid.push("player_id/seat");
    if (typeof value.test_solo === "boolean" && value.test_solo !== (players.length === 1))
      invalid.push("test_solo/players");
  }
  if (invalid.length > 0)
    throw new Error(`Server sent an invalid match_found contract: ${[...new Set(invalid)].join(", ")}`);
  return value as unknown as MatchFound;
}

function parseMatchProbe(value: Record<string, unknown>): MatchProbe {
  const required = ["candidate_id", "ping_probe_id", "ping_probe_token", "ping_probe_secret",
    "ping_rendezvous_addr", "ping_player_id", "expires_at"] as const;
  const invalid = required.filter((field) => typeof value[field] !== "string" || !value[field]);
  if (invalid.length > 0)
    throw new Error(`Server sent an invalid match_probe contract: ${invalid.join(", ")}`);
  return value as unknown as MatchProbe;
}

export function parseServerEvent(value: unknown): ServerEvent {
  if (!isRecord(value) || typeof value.type !== "string")
    throw new Error("Server sent an invalid message");
  if (value.type === "match_found") return parseMatchFound(value);
  if (value.type === "match_probe") return parseMatchProbe(value);

  const arrayFields: Partial<Record<ServerEvent["type"], string[]>> = {
    hello: ["users", "history"],
    lobby_snapshot: ["users", "history"],
    player_directory: ["users"],
    presence_batch: ["joined", "left"],
    game_lobby_list: ["lobbies"],
  };
  const fields = arrayFields[value.type as ServerEvent["type"]];
  if (fields) {
    const normalized = { ...value };
    for (const field of fields) {
      if (normalized[field] === null) normalized[field] = [];
      if (!Array.isArray(normalized[field]))
        throw new Error(`Server sent an invalid ${value.type} contract: ${field}`);
    }
    return normalized as ServerEvent;
  }
  return value as ServerEvent;
}

function httpBase(serverUrl: string): string {
  const url = new URL(serverUrl);
  url.protocol = url.protocol === "wss:" ? "https:" : "http:";
  url.pathname = "";
  url.search = "";
  return url.toString().replace(/\/$/, "");
}

function versionParts(version: string): [number, number, number] | null {
  const match = /^(\d+)\.(\d+)\.(\d+)$/.exec(version.trim());
  if (!match) return null;
  return [Number(match[1]), Number(match[2]), Number(match[3])];
}

function isNewerVersion(candidate: string, current: string): boolean {
  const candidateParts = versionParts(candidate);
  const currentParts = versionParts(current);
  if (!candidateParts || !currentParts) return false;
  for (let index = 0; index < candidateParts.length; index += 1) {
    if (candidateParts[index] !== currentParts[index])
      return candidateParts[index] > currentParts[index];
  }
  return false;
}

export async function checkForClientUpdate(serverUrl: string, currentVersion: string, signal?: AbortSignal): Promise<ClientUpdate | null> {
  const base = httpBase(serverUrl);
  const response = await fetch(`${base}/v1/client/latest`, { cache: "no-store", signal });
  if (response.status === 404) return null;
  if (!response.ok) throw new Error(`Update check failed (${response.status})`);
  const manifest = (await response.json()) as ClientUpdate;
  if (!isNewerVersion(manifest.version, currentVersion)) return null;
  if (!manifest.downloadUrl || !manifest.sha256 || manifest.size <= 0)
    throw new Error("The update manifest is incomplete");
  return {
    ...manifest,
    downloadUrl: new URL(manifest.downloadUrl, `${base}/`).toString(),
  };
}

export async function createBrawlbackSession(
  settings: ClientSettings,
  authentication: { code: string; codeVerifier: string },
  displayName?: string,
): Promise<AuthResult> {
  const base = new URL(httpBase(settings.serverUrl));
  if (base.protocol !== "https:" && base.hostname !== "127.0.0.1" && base.hostname !== "localhost")
    throw new Error("Secure authentication requires an HTTPS Brawlback server");
  const response = await fetch(`${base.toString().replace(/\/$/, "")}/v1/accounts/session`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({
      code: authentication.code,
      code_verifier: authentication.codeVerifier,
      ...(displayName ? { display_name: displayName } : {}),
    }),
  });
  const payload = (await response.json()) as AuthResult & { error?: string };
  if (!response.ok) throw new Error(payload.error ?? "Authentication failed");
  return payload;
}

export async function createLocalTestSession(settings: ClientSettings, player: number): Promise<AuthResult> {
  const base = new URL(httpBase(settings.serverUrl));
  if (base.hostname !== "127.0.0.1" && base.hostname !== "localhost")
    throw new Error("Local test sessions require a loopback Brawlback server");
  const response = await fetch(`${base.toString().replace(/\/$/, "")}/v1/test/session`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ player }),
  });
  const payload = (await response.json()) as AuthResult & { error?: string };
  if (!response.ok) throw new Error(payload.error ?? "Could not create local test session");
  return payload;
}

export async function deleteBrawlbackSession(settings: ClientSettings, token: string): Promise<LogoutResult> {
  const response = await fetch(`${httpBase(settings.serverUrl)}/v1/accounts/session`, {
    method: "DELETE",
    headers: { authorization: `Bearer ${token}` },
  });
  const payload = (await response.json().catch(() => ({}))) as { logout_url?: unknown; error?: string };
  if (!response.ok) throw new Error(payload.error ?? "Could not end the server session");
  return typeof payload.logout_url === "string" && payload.logout_url.startsWith("https://")
    ? { logoutUrl: payload.logout_url }
    : {};
}

export async function getProfile(settings: ClientSettings, token: string): Promise<User> {
  const response = await fetch(`${httpBase(settings.serverUrl)}/v1/account/profile`, {
    headers: { authorization: `Bearer ${token}` },
  });
  const payload = (await response.json()) as { user?: User; error?: string };
  if (response.status === 401) throw new AuthenticationRequiredError(payload.error ?? "Session expired");
  if (!response.ok || !payload.user) throw new Error(payload.error ?? "Could not load profile");
  return payload.user;
}

export async function updateProfile(
  settings: ClientSettings,
  token: string,
  changes: { displayName?: string; countryCode?: string },
): Promise<User> {
  const body: { display_name?: string; country_code?: string } = {};
  if (changes.displayName !== undefined) body.display_name = changes.displayName;
  if (changes.countryCode !== undefined) body.country_code = changes.countryCode;
  const response = await fetch(`${httpBase(settings.serverUrl)}/v1/account/profile`, {
    method: "PATCH",
    headers: { authorization: `Bearer ${token}`, "content-type": "application/json" },
    body: JSON.stringify(body),
  });
  const payload = (await response.json()) as { user?: User; error?: string };
  if (response.status === 401) throw new AuthenticationRequiredError(payload.error ?? "Session expired");
  if (!response.ok || !payload.user) throw new Error(payload.error ?? "Could not update profile");
  return payload.user;
}

export async function connectSocket(
  settings: ClientSettings,
  token: string,
  onEvent: (event: ServerEvent) => void,
  onClosed: () => void,
): Promise<WebSocket> {
  const ticketResponse = await fetch(`${httpBase(settings.serverUrl)}/v1/ws-ticket`, {
    method: "POST",
    headers: { authorization: `Bearer ${token}` },
  });
  const ticketPayload = (await ticketResponse.json()) as { ticket?: string; error?: string };
  if (ticketResponse.status === 401)
    throw new AuthenticationRequiredError(ticketPayload.error ?? "Session expired");
  if (!ticketResponse.ok || !ticketPayload.ticket)
    throw new Error(ticketPayload.error ?? "Could not create a connection ticket");
  const url = new URL("/v1/ws", settings.serverUrl);
  url.searchParams.set("ticket", ticketPayload.ticket);
  const socket = new WebSocket(url);
  socket.onmessage = (message) => {
    let event: ServerEvent;
    try {
      event = parseServerEvent(JSON.parse(String(message.data)));
    } catch (reason) {
      const detail = reason instanceof Error ? reason.message : "Server sent an invalid message";
      onEvent({ type: "error", error: detail });
      return;
    }
    try {
      onEvent(event);
    } catch (reason) {
      console.error("Could not handle server event", event, reason);
      const detail = reason instanceof Error ? reason.message : String(reason);
      onEvent({ type: "error", error: `Could not handle ${event.type}: ${detail}` });
    }
  };
  socket.onclose = onClosed;
  socket.onerror = () => {
    onEvent({ type: "error", error: "Connection failed" });
    onClosed();
    socket.close();
  };
  return socket;
}
