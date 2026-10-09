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
