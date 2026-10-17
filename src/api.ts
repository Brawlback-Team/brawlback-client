import type { ClientUpdate } from "./app-model";
import type { ClientSettings, ServerEvent, User } from "./types";

export interface AuthResult {
  token: string;
  user: User;
}

export class AuthenticationRequiredError extends Error {}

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
    currentVersion,
    downloadUrl: new URL(manifest.downloadUrl, `${base}/`).toString(),
  };
}

export async function authenticate(
  settings: ClientSettings,
  route: "login" | "register",
  body: Record<string, string>,
): Promise<AuthResult> {
  const response = await fetch(`${httpBase(settings.serverUrl)}/v1/accounts/${route}`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(body),
  });
  const payload = (await response.json()) as AuthResult & { error?: string };
  if (!response.ok) throw new Error(payload.error ?? "Authentication failed");
  return payload;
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
  changes: { countryCode?: string; email?: string },
): Promise<User> {
  const body: { country_code?: string; email?: string } = {};
  if (changes.countryCode !== undefined) body.country_code = changes.countryCode;
  if (changes.email !== undefined) body.email = changes.email;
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
      event = JSON.parse(String(message.data)) as ServerEvent;
    } catch {
      onEvent({ type: "error", error: "Server sent an invalid message" });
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
