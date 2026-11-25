import { useEffect, useId, useMemo, useRef, useState, type FormEvent } from "react";
import BrawlbackFullLogo from "../assets/brawlback-full-logo.svg?react";
import {
  gameName,
  type ActiveView,
  type ChatLine,
  type GameId,
  type GameOption,
  type LaunchState,
  type ModerationCommand,
  type PlayerMenu,
  type QueueState,
  type ReplayEntry,
} from "../app-model";
import type { Availability, GameLobbyState, GameLobbySummary, IncomingChallenge, IncomingLobbyInvite, MatchFound, ModerationCapabilities, OutgoingChallenge, OutgoingLobbyInvite, PeerPingResult, PresenceStatus, User } from "../types";
import { Modal, ModalHeader } from "./dialogs/ModalBase";
import { AnimatedDots, CountryFlag, ErrorToast, GameSelector, Icon, LatencyOverrideControls, SettingsToggle, stockIcon, UserAvatar, ConnectionIcon } from "./shared";

export interface MainViewProps {
  user: User;
  connected: boolean;
  activeView: ActiveView;
  error: string;
  onlineCount: number;
  users: User[];
  filteredUsers: User[];
  playerFilter: string;
  chat: ChatLine[];
  chatEnabled: boolean;
  chatCoolingDown: boolean;
  moderation: ModerationCapabilities | null;
  queueState: QueueState;
  queueGame: GameId;
  partySize: 2 | 4;
  latencyOverrideEnabled: boolean;
  latencyOverrideDelay: number;
  latencyOverrideRollback: number;
  maximumMatchPingMs: number;
  match: MatchFound | null;
  launchState: LaunchState;
  offlineLaunchState: "idle" | "launching" | "running";
  gameLobbies: GameLobbySummary[];
  gameLobbyFilter: string;
  gameLobby: GameLobbyState | null;
  gameLobbyPassword?: string;
  incomingChallenge: IncomingChallenge | null;
  outgoingChallenge: OutgoingChallenge | null;
  incomingLobbyInvite: IncomingLobbyInvite | null;
  outgoingLobbyInvite: OutgoingLobbyInvite | null;
  playerMenu: PlayerMenu | null;
  challengeGame: GameId;
  replayFolders: string[];
  replayFolder: string;
  replayFilter: string;
  replays: ReplayEntry[];
  replayLoading: boolean;
  gameOptions: ReadonlyArray<GameOption>;
  isGameAvailable: (game: string) => boolean;
  onActiveViewChange: (view: ActiveView) => void;
  onPlayerFilterChange: (filter: string) => void;
  onPlayerMenuOpen: (player: User, x: number, y: number) => void;
  onSignOut: () => void;
  onOpenSettings: () => void;
  onOpenProfile: () => void;
  onAvailabilityChange: (availability: Availability) => void;
  onDismissError: () => void;
  onSendChat: (body: string) => boolean;
  onChatEnabledChange: (enabled: boolean) => boolean;
  onModeratePlayer: (player: User, command: ModerationCommand, durationSeconds: number, reason: string) => boolean;
  onDeleteChatMessage: (messageId: string) => boolean;
  onQueueGameChange: (game: GameId) => void;
  onPartySizeChange: (size: 2 | 4) => void;
  onLatencyOverrideChange: (override: { enabled: boolean; delay: number; rollback: number }) => void;
  onMaximumMatchPingChange: (pingMs: number) => void;
  onToggleQueue: () => void;
  onRetryLaunch: () => void;
  onLeaveMatch: () => void;
  onPlayOffline: () => void;
  onGameLobbyFilterChange: (filter: string) => void;
  onOpenCreateLobby: () => void;
  onJoinLobby: (lobby: GameLobbySummary) => void;
  onKickLobbyMember: (playerId: string) => void;
  onStartLobby: () => void;
  onLeaveLobby: () => void;
  onRespondToChallenge: (accept: boolean) => void;
  onRespondToLobbyInvite: (accept: boolean) => void;
  onInvitePlayerToLobby: (player: User) => void;
  onReplayFolderChange: (folder: string) => void;
  onReplayFilterChange: (filter: string) => void;
  onRefreshReplays: () => void;
  onPlayReplay: (replay: ReplayEntry) => void;
  onChallengeGameChange: (game: GameId) => void;
  onChallengePlayer: (player: User) => void;
  ownStatus: PresenceStatus;
}

export function MainView(props: MainViewProps) {
  const visibleChallenge = props.incomingChallenge ?? props.outgoingChallenge;
  // A challenge needs an answer sooner, so it takes the banner slot over a lobby invite.
  const visibleInvite = visibleChallenge ? null : props.incomingLobbyInvite ?? props.outgoingLobbyInvite;
  return <main className="app-shell">
    {visibleChallenge && <ChallengeBanner challenge={visibleChallenge} incoming={Boolean(props.incomingChallenge)} gameOptions={props.gameOptions} available={props.isGameAvailable(visibleChallenge.game)} onRespond={props.onRespondToChallenge} />}
    {visibleInvite && <LobbyInviteBanner invite={visibleInvite} gameOptions={props.gameOptions} available={props.isGameAvailable(visibleInvite.lobby.game)} onRespond={props.onRespondToLobbyInvite} />}
    <Sidebar {...props} />
    {props.activeView === "lobby" ? <PlayView {...props} /> : <ReplayView {...props} />}
    {props.playerMenu && <PlayerChallengeMenu
      menu={props.playerMenu}
      livePlayer={props.users.find((player) => player.id === props.playerMenu?.player.id)}
      game={props.challengeGame}
      gameOptions={props.gameOptions}
      isGameAvailable={props.isGameAvailable}
      inLobby={Boolean(props.gameLobby)}
      gameLobby={props.gameLobby}
      onGameChange={props.onChallengeGameChange}
      onChallenge={props.onChallengePlayer}
      onInvite={props.onInvitePlayerToLobby}
      moderation={props.moderation}
      onModerate={props.onModeratePlayer}
    />}
  </main>;
}

/** The lobby the menu's player can be invited to: the one you're in, if it has room, they aren't in it, and they aren't away. */
function invitableLobby(lobby: GameLobbyState | null, player: User): GameLobbySummary | null {
  if (!lobby || lobby.members.length >= lobby.lobby.max_players) return null;
  if (player.availability === "away") return null;
  if (lobby.members.some((member) => member.id === player.id)) return null;
  return lobby.lobby;
}

function LobbyInviteBanner({ invite, gameOptions, available, onRespond }: { invite: IncomingLobbyInvite | OutgoingLobbyInvite; gameOptions: ReadonlyArray<GameOption>; available: boolean; onRespond: (accept: boolean) => void }) {
  const incoming = "from" in invite;
  const peer = incoming ? invite.from : invite.to;
  return (
    <div className={`challenge-banner${incoming ? "" : " outgoing"}`}>
      <UserAvatar user={peer} className="challenge-avatar" />
      <div>
        <strong>
          <CountryFlag code={peer.country_code} />
          {incoming
            ? <>{peer.display_name}<ConnectionIcon type={peer.connection_type} />{" invited you to a lobby"}</>
            : <>{"Lobby invite sent to "}{peer.display_name}<ConnectionIcon type={peer.connection_type} /></>}
        </strong>
        <span className="challenge-details">
          {invite.lobby.password_protected && <Icon name="lock" className="game-lobby-lock" />}
          {invite.lobby.name} · {invite.lobby.game_name || gameName(invite.lobby.game, gameOptions)}
        </span>
      </div>
      {incoming && <button className="challenge-decline" onClick={() => onRespond(false)}>Decline</button>}
      {incoming && <button className="challenge-accept" disabled={!available} onClick={() => onRespond(true)}>Join</button>}
      <div className="challenge-expiry" key={invite.invite_id} style={{ animationDuration: `${Math.max(0, Date.parse(invite.expires_at) - Date.now())}ms` }} />
    </div>
  );
}

function ChallengePing({ ping }: { ping?: PeerPingResult }) {
  if (!ping || ping.state === "measuring") return <span className="challenge-ping">Ping <AnimatedDots /></span>;
  if (ping.state === "unavailable" || ping.pingMs === undefined) return <span className="challenge-ping unavailable">Ping unavailable</span>;
  return <span className="challenge-ping">{ping.pingMs} ms{ping.lossPercent ? ` · ${ping.lossPercent}% loss` : ""}</span>;
}

function ChallengeBanner({ challenge, incoming, gameOptions, available, onRespond }: { challenge: IncomingChallenge | OutgoingChallenge; incoming: boolean; gameOptions: ReadonlyArray<GameOption>; available: boolean; onRespond: (accept: boolean) => void }) {
  const peer = "from" in challenge ? challenge.from : challenge.to;
  return <div className={`challenge-banner${incoming ? "" : " outgoing"}`}>
    <UserAvatar user={peer} className="challenge-avatar" />
    <div><strong><CountryFlag code={peer.country_code} />{incoming ? (<>{peer.display_name}<ConnectionIcon type={peer.connection_type} />{" challenged you"}</>) : (<>{"Challenge sent to "}{peer.display_name}<ConnectionIcon type={peer.connection_type} /></>)}</strong><span className="challenge-details">{gameName(challenge.game, gameOptions)}<ChallengePing ping={challenge.ping} /></span></div>
    {incoming && <button className="challenge-decline" onClick={() => onRespond(false)}>Decline</button>}
    {incoming && <button className="challenge-accept" disabled={!available} onClick={() => onRespond(true)}>Accept</button>}
    <div className="challenge-expiry" key={challenge.challenge_id} style={{ animationDuration: `${Math.max(0, Date.parse(challenge.expires_at) - Date.now())}ms` }} />
  </div>;
}

function Sidebar(props: MainViewProps) {
  const visibleUsers = props.filteredUsers.filter((player) => player.id !== props.user.id);

  return <aside className="sidebar">
    <div className="compact-brand">
      <BrawlbackFullLogo className="compact-brand-logo" role="img" aria-label="Brawlback" />
    </div>
    <nav className="main-nav" aria-label="Main views">
      <button className={props.activeView === "lobby" ? "active" : ""} onClick={() => props.onActiveViewChange("lobby")}><Icon name="gamepad" />Play</button>
      <button className={props.activeView === "replays" ? "active" : ""} onClick={() => props.onActiveViewChange("replays")}><Icon name="files" />Replays</button>
    </nav>
    {props.activeView === "lobby" ? <section className="player-list" aria-label="Online players">
      <div className="player-list-heading"><span>PLAYERS</span><strong>{props.onlineCount} online</strong></div>
      <div className="player-filter">
        <Icon name="search" />
        <input value={props.playerFilter} onChange={(event) => props.onPlayerFilterChange(event.target.value)} placeholder="Find a player..." aria-label="Filter players by name" />
        {props.playerFilter && <button onClick={() => props.onPlayerFilterChange("")} aria-label="Clear player filter"><Icon name="close" /></button>}
      </div>
      <div className="player-list-scroll">
        {visibleUsers.length === 0 && <p className="player-filter-empty">{props.playerFilter ? "No matching players" : "No other players online"}</p>}
        {visibleUsers.map((player) => <div className={`player-row${challengeBlockReason(player) ? " away" : ""}`} key={player.id} onContextMenu={(event) => {
          event.preventDefault();
          props.onPlayerMenuOpen(player, event.clientX, event.clientY);
        }}>
          <UserAvatar user={player} />
          <div><strong><CountryFlag code={player.country_code} />{player.display_name}<ConnectionIcon type={player.connection_type} /></strong><PresenceLabel player={player} /></div>
        </div>)}
      </div>
    </section> : <section className="replay-folders" aria-label="Replay folders">
      <div className="player-list-heading"><span>REPLAY FOLDERS</span><strong>{props.replayFolders.length}</strong></div>
      <div className="replay-folder-list">
        {props.replayFolders.length === 0 && <p className="player-filter-empty">No replay folders</p>}
        {props.replayFolders.map((folder) => <button className={folder === props.replayFolder ? "active" : ""} key={folder} onClick={() => props.onReplayFolderChange(folder)}><Icon name="folder" />{folder}</button>)}
      </div>
    </section>}
    <div className="profile">
      <div className="profile-status">
        <label className={`profile-availability ${props.connected ? props.ownStatus.availability : "offline"}`} title={
          props.connected
            ? props.ownStatus.availability === "online"
              ? "Available for matches"
              : "Do not disturb blocks incoming challenges"
            : undefined
        }>
          <span className="sr-only">Availability</span>
          <select value={props.connected ? props.ownStatus.availability : "offline"} disabled={!props.connected} onChange={(event) => props.onAvailabilityChange(event.target.value as Availability)}>
            {!props.connected && <option value="offline">Offline</option>}
            <option value="online">Online</option>
            <option value="away">Do not disturb</option>
          </select>
          <Icon name="chevron-down" />
        </label>
      </div>
      <div className="profile-player">
        <button type="button" className="profile-avatar-button" onClick={props.onOpenProfile} aria-label="Open profile settings" title="Profile settings"><UserAvatar user={props.user} /></button>
        <div className="profile-player-copy">
          <strong><CountryFlag code={props.user.country_code} />{props.user.display_name}</strong>
          <small>You</small>
        </div>
        <button className="profile-settings" onClick={props.onOpenSettings} aria-label="Settings" title="Settings">
          <Icon name="settings" />
        </button>
      </div>
      <div className="profile-undercontainer">
        <div className="profile-actions">
          <button className="profile-exit" onClick={props.onSignOut}>Sign out</button>
        </div>
      </div>
    </div>
  </aside>;
}

function PlayView(props: MainViewProps) {
  const chatFeedRef = useRef<HTMLDivElement>(null);
  const [messageMenu, setMessageMenu] = useState<{ messageId: string; x: number; y: number } | null>(null);
  const [chatSettingsOpen, setChatSettingsOpen] = useState(false);
  const [chatHidden, setChatHidden] = useState(() => {
    try {
      return window.localStorage.getItem("brawlback.global-chat-hidden") === "true";
    } catch {
      return false;
    }
  });
  const latestChatKey = props.chat[props.chat.length - 1]?.key;

  useEffect(() => {
    const feed = chatFeedRef.current;
    if (feed) feed.scrollTop = feed.scrollHeight;
  }, [latestChatKey]);

  useEffect(() => {
    if (!messageMenu) return;
    const closeMenu = () => setMessageMenu(null);
    window.addEventListener("pointerdown", closeMenu);
    window.addEventListener("blur", closeMenu);
    return () => {
      window.removeEventListener("pointerdown", closeMenu);
      window.removeEventListener("blur", closeMenu);
    };
  }, [messageMenu]);

  useEffect(() => {
    if (!props.chatEnabled || chatHidden) setMessageMenu(null);
  }, [props.chatEnabled, chatHidden]);

  function changeChatHidden(hidden: boolean) {
    setChatHidden(hidden);
    try {
      window.localStorage.setItem("brawlback.global-chat-hidden", String(hidden));
    } catch {
      // The preference still applies for this session when storage is unavailable.
    }
  }

  return <>
    <section className="lobby">
      <header>
        <div className="lobby-title">
          <h2>Global lobby</h2>
          {!props.chatEnabled && <span className="chat-disabled-label" role="status">Chat disabled</span>}
          <button type="button" className="icon-button chat-management-button" aria-label="Chat settings" title="Chat settings" aria-haspopup="dialog" onClick={() => setChatSettingsOpen(true)}><Icon name="settings" /></button>
        </div>
        <span className="status-line">{props.onlineCount} online</span>
      </header>
      <ErrorToast message={props.error} onDismiss={props.onDismissError} />
      <div className="chat-feed" ref={chatFeedRef} onScroll={() => setMessageMenu(null)}>
        {chatHidden
          ? <div className="empty"><strong>Chat hidden</strong><span>Open chat settings to show messages.</span></div>
          : !props.chatEnabled
          ? <div className="empty chat-disabled-empty"><Icon name="lock" /><strong>Chat is disabled</strong><span>A moderator has disabled global chat.</span></div>
          : props.chat.length === 0 && <div className="empty"><strong>No messages yet</strong><span>Say hello while you wait for a match.</span></div>}
        {!chatHidden && props.chatEnabled && props.chat.map((line) => {
          const canDelete = Boolean(props.moderation?.delete_messages && line.messageId && line.authorId !== props.user.id);
          return <div
            className={`message ${line.system ? "system" : ""}`}
            key={line.key}
            tabIndex={canDelete ? 0 : undefined}
            aria-haspopup={canDelete ? "menu" : undefined}
            onContextMenu={canDelete ? (event) => {
              event.preventDefault();
              event.stopPropagation();
              const bounds = event.currentTarget.getBoundingClientRect();
              const requestedX = event.clientX || bounds.left + 16;
              const requestedY = event.clientY || bounds.top + 16;
              setMessageMenu({
                messageId: line.messageId!,
                x: Math.max(8, Math.min(requestedX, window.innerWidth - 184)),
                y: Math.max(8, Math.min(requestedY, window.innerHeight - 52)),
              });
            } : undefined}
          >
            <strong>{line.author}</strong><span>{line.body}</span>
          </div>;
        })}
      </div>
      {messageMenu && <div
        className="message-context-menu"
        role="menu"
        style={{ left: messageMenu.x, top: messageMenu.y }}
        onPointerDown={(event) => event.stopPropagation()}
      >
        <button type="button" role="menuitem" data-autofocus onClick={() => {
          props.onDeleteChatMessage(messageMenu.messageId);
          setMessageMenu(null);
        }}>Delete message</button>
      </div>}
      {!chatHidden && <ChatComposer enabled={props.chatEnabled} coolingDown={props.chatCoolingDown} onSend={props.onSendChat} />}
      {chatSettingsOpen && <GlobalChatDialog hidden={chatHidden} canManage={Boolean(props.moderation?.manage_chat)} enabled={props.chatEnabled} onClose={() => setChatSettingsOpen(false)} onHiddenChange={changeChatHidden} onEnabledChange={(enabled) => {
        if (props.onChatEnabledChange(enabled)) setChatSettingsOpen(false);
      }} />}
    </section>
    <MatchPanel {...props} />
  </>;
}

function ChatComposer({ enabled, coolingDown, onSend }: { enabled: boolean; coolingDown: boolean; onSend: (body: string) => boolean }) {
  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!enabled || coolingDown) return;
    const input = event.currentTarget.elements.namedItem("message") as HTMLInputElement;
    const body = input.value.trim();
    if (body && onSend(body)) input.value = "";
  }
  return <form className="chat-compose" onSubmit={submit}><input name="message" aria-label="Lobby message" placeholder={enabled ? "Message the lobby" : "Chat is currently disabled"} maxLength={100} autoComplete="off" disabled={!enabled} /><button type="submit" className="primary" disabled={!enabled || coolingDown}>{!enabled ? "Disabled" : coolingDown ? "Wait" : "Send"}</button></form>;
}

function GlobalChatDialog({ hidden, canManage, enabled, onClose, onHiddenChange, onEnabledChange }: { hidden: boolean; canManage: boolean; enabled: boolean; onClose: () => void; onHiddenChange: (hidden: boolean) => void; onEnabledChange: (enabled: boolean) => void }) {
  const titleId = useId();
  return <Modal className="global-chat-dialog" labelledBy={titleId} trapFocus onCancel={onClose}>
    <ModalHeader title="Global chat" titleId={titleId} onClose={onClose} />
    <SettingsToggle label="Hide Chat" checked={hidden} onChange={onHiddenChange} />
    {canManage && <div className="global-chat-moderation">
      <div className="global-chat-state"><span>Lobby chat</span><strong>{enabled ? "Enabled" : "Disabled"}</strong></div>
      {enabled && <p>Disabling chat permanently clears its message history.</p>}
      <button type="button" className={enabled ? "danger" : "primary"} onClick={() => onEnabledChange(!enabled)}>{enabled ? "Disable and clear chat" : "Enable chat"}</button>
    </div>}
  </Modal>;
}

function MatchPanel(props: MainViewProps) {
  const [latencyOpen, setLatencyOpen] = useState(false);
  const offlineActive = props.offlineLaunchState !== "idle";
  const unavailableDuringGame = Boolean(props.match) || offlineActive || ["connecting", "launching", "started"].includes(props.launchState);
  const queueActive = props.queueState === "verifying" || props.queueState === "searching" || props.queueState === "checking";
  const latencyDisabled = queueActive || Boolean(props.gameLobby);
  const [tab, setTab] = useState<"netplay" | "offline">("netplay");
  // A match or joined lobby needs the player's attention, so it keeps Netplay showing.
  const showNetplay = tab === "netplay" || Boolean(props.match) || Boolean(props.gameLobby);
  // The Offline tab shows each config's offline launcher banner, falling back to its netplay one.
  const offlineGameOptions = useMemo(
    () => props.gameOptions.map((option) => option.offlineBannerDataUrl ? { ...option, bannerDataUrl: option.offlineBannerDataUrl } : option),
    [props.gameOptions],
  );
  return <aside className="match-panel">
    <div className="main-nav match-panel-tabs" role="tablist" aria-label="Play mode">
      <button type="button" role="tab" aria-selected={showNetplay} className={showNetplay ? "active" : ""} onClick={() => setTab("netplay")}><Icon name="globe" />Netplay</button>
      <button type="button" role="tab" aria-selected={!showNetplay} className={showNetplay ? "" : "active"} disabled={Boolean(props.match) || Boolean(props.gameLobby)} onClick={() => setTab("offline")}><Icon name="play" />Offline</button>
    </div>
    {showNetplay ? <>
      <section className="matchmaking-section">
        <h2>{props.launchState === "launching" ? <>Starting game<AnimatedDots /></> : props.launchState === "connecting" ? <>Connecting<AnimatedDots /></> : props.launchState === "started" ? "Game started" : props.queueState === "matched" ? "Match ready" : props.queueState === "checking" ? <>Checking connection<AnimatedDots /></> : props.queueState === "verifying" ? <>Verifying game files<AnimatedDots /></> : props.queueState === "searching" ? <>Searching<AnimatedDots /></> : "Matchmaking & Lobbies"}</h2>
        {!props.match ? <>
          <label>Game<GameSelector value={props.queueGame} onChange={props.onQueueGameChange} disabled={queueActive || Boolean(props.gameLobby)} isAvailable={props.isGameAvailable} options={props.gameOptions} /></label>
          <label>Players<div className="native-selector"><select value={props.partySize} disabled={queueActive || Boolean(props.gameLobby)} onChange={(event) => props.onPartySizeChange(Number(event.target.value) as 2 | 4)}><option value={2}>2 players</option><option value={4}>4 players</option></select><Icon name="chevron-down" /></div></label>
          <button type="button" className="matchmaking-disclosure" disabled={latencyDisabled} aria-expanded={latencyOpen} onClick={() => setLatencyOpen((open) => !open)}><Icon name="chevron-right" />Advanced settings</button>
          {latencyOpen && <div className="matchmaking-foldout">
            <label className="matchmaking-ping-limit">Maximum ping<div className="native-selector"><select disabled={latencyDisabled} value={props.maximumMatchPingMs} onChange={(event) => props.onMaximumMatchPingChange(Number(event.target.value))}>{[75, 100, 125, 150, 175, 200, 250, 300].map((ping) => <option value={ping} key={ping}>{ping} ms</option>)}</select><Icon name="chevron-down" /></div></label>
            <LatencyOverrideControls enabled={props.latencyOverrideEnabled} delay={props.latencyOverrideDelay} rollback={props.latencyOverrideRollback} disabled={latencyDisabled} onEnabledChange={(enabled) => props.onLatencyOverrideChange({ enabled, delay: props.latencyOverrideDelay, rollback: props.latencyOverrideRollback })} onDelayChange={(delay) => props.onLatencyOverrideChange({ enabled: props.latencyOverrideEnabled, delay, rollback: props.latencyOverrideRollback })} onRollbackChange={(rollback) => props.onLatencyOverrideChange({ enabled: props.latencyOverrideEnabled, delay: props.latencyOverrideDelay, rollback })} />
          </div>}
          <button
            className={queueActive ? "danger large" : "primary large"}
            disabled={Boolean(props.gameLobby) || offlineActive}
            onClick={props.onToggleQueue}
          >{queueActive ? "Cancel search" : props.isGameAvailable(props.queueGame) ? "Find match" : "Game files missing"}</button>
        </> : <>
          <div className="roster">{props.match.players.map((player) => <div key={player.player_id}><span>P{player.seat}</span><strong>{player.display_name}</strong></div>)}</div>
          {props.launchState === "launching" && <p className="hint">Opening the game<AnimatedDots /></p>}
          {props.launchState === "connecting" && <p className="hint">Connecting to the other players<AnimatedDots /></p>}
          {props.launchState === "started" && <p className="hint">The game is running in Dolphin.</p>}
          {props.launchState === "failed" && <div className="match-launch-actions">
            <button className="primary large" onClick={props.onRetryLaunch}>Retry launch</button>
            <button className="danger large" onClick={props.onLeaveMatch}>Leave match</button>
          </div>}
        </>}
      </section>
      <section className="game-lobbies-section">
        <div className="game-lobbies-heading">
          {props.gameLobby ? (
            <div className="game-lobbies-title">
              <strong>
                {props.gameLobby.lobby.password_protected && <Icon name="lock" className="game-lobby-lock" />}
                Custom Lobby
              </strong>
              <div className="game-lobbies-subtitle">
                <small title={props.gameLobby.lobby.name}>{props.gameLobby.lobby.name}</small>
                {props.gameLobby.lobby.password_protected && props.user.id === props.gameLobby.host_id && props.gameLobbyPassword && (
                  <CopyPasswordButton password={props.gameLobbyPassword} />
                )}
              </div>
            </div>
          ) : (
            <>
              <strong>Open lobbies</strong>
              <button
                type="button"
                disabled={queueActive || unavailableDuringGame}
                title={queueActive ? "Leave matchmaking first" : unavailableDuringGame ? "Unavailable while in game" : "Create lobby"}
                onClick={props.onOpenCreateLobby}
              >
                <Icon name="plus" />
                Create
              </button>
            </>
          )}
        </div>
        {props.gameLobby ? <JoinedLobby lobby={props.gameLobby} gameOptions={props.gameOptions} user={props.user} onKick={props.onKickLobbyMember} onStart={props.onStartLobby} onLeave={props.onLeaveLobby} /> : <LobbyDirectory lobbies={props.gameLobbies} gameOptions={props.gameOptions} filter={props.gameLobbyFilter} isGameAvailable={props.isGameAvailable} onFilterChange={props.onGameLobbyFilterChange} onJoin={props.onJoinLobby} />}
      </section>
    </> : <section className="matchmaking-section" role="tabpanel" aria-label="Offline">
      <h2>Play offline</h2>
      <label>Game<GameSelector value={props.queueGame} onChange={props.onQueueGameChange} disabled={queueActive || unavailableDuringGame} isAvailable={props.isGameAvailable} options={offlineGameOptions} /></label>
      <button
        className="primary large"
        disabled={queueActive || unavailableDuringGame}
        onClick={props.onPlayOffline}
      >{props.offlineLaunchState === "launching" ? <>Starting offline game<AnimatedDots /></> : props.offlineLaunchState === "running" ? "Offline game running" : props.isGameAvailable(props.queueGame) ? "Play offline" : "Game files missing"}</button>
    </section>}
  </aside>;
}

function LobbyDirectory({ lobbies, gameOptions, filter, isGameAvailable, onFilterChange, onJoin }: { lobbies: GameLobbySummary[]; gameOptions: ReadonlyArray<GameOption>; filter: string; isGameAvailable: (game: string) => boolean; onFilterChange: (filter: string) => void; onJoin: (lobby: GameLobbySummary) => void }) {
  const [roster, setRoster] = useState<LobbyRoster | null>(null);

  // Rosters are only sent for open lobbies; private ones keep showing just the player count.
  function showRoster(lobby: GameLobbySummary, row: HTMLElement) {
    if (lobby.password_protected || !lobby.members?.length) return;
    const rect = row.getBoundingClientRect();
    setRoster({ lobbyName: lobby.name, members: lobby.members, distanceFromViewportRight: window.innerWidth - rect.left + 8, top: rect.top });
  }

  return <><div className="game-lobby-filter"><Icon name="search" /><input value={filter} onChange={(event) => onFilterChange(event.target.value)} placeholder="Find a lobby..." aria-label="Filter lobbies by name or game" />{filter && <button type="button" onClick={() => onFilterChange("")} aria-label="Clear lobby filter"><Icon name="close" /></button>}</div><div className="game-lobby-list">
    {lobbies.length === 0 && <p className="game-lobby-empty">No open lobbies</p>}
    {lobbies.map((lobby) => <div
      className="game-lobby-row"
      key={lobby.id}
      onMouseEnter={(event) => showRoster(lobby, event.currentTarget)}
      onMouseLeave={() => setRoster(null)}
      onFocus={(event) => showRoster(lobby, event.currentTarget)}
      onBlur={() => setRoster(null)}
    ><div><strong>{lobby.password_protected && <Icon name="lock" className="game-lobby-lock" />}{lobby.name}</strong><small>{lobby.game_name || gameName(lobby.game, gameOptions)} · {lobby.players}/{lobby.max_players}</small></div><button disabled={lobby.players >= lobby.max_players || !isGameAvailable(lobby.game)} onClick={() => onJoin(lobby)}>Join</button></div>)}
  </div>{roster && <LobbyRosterPopover roster={roster} />}</>;
}

interface LobbyRoster {
  lobbyName: string;
  members: User[];
  distanceFromViewportRight: number;
  top: number;
}

function LobbyRosterPopover({ roster }: { roster: LobbyRoster }) {
  return (
    <div className="game-lobby-roster" role="tooltip" style={{ right: roster.distanceFromViewportRight, top: roster.top }}>
      <p>IN {roster.lobbyName.toUpperCase()}</p>
      {roster.members.map((member) => (
        <div key={member.id}>
          <UserAvatar user={member} className="game-lobby-roster-avatar" />
          <strong>
            <CountryFlag code={member.country_code} />
            {member.display_name}
          </strong>
          <ConnectionIcon type={member.connection_type} />
        </div>
      ))}
    </div>
  );
}

function CopyPasswordButton({ password }: { password: string }) {
  const [copied, setCopied] = useState(false);
  useEffect(() => {
    if (!copied) return;
    const timer = window.setTimeout(() => setCopied(false), 1500);
    return () => window.clearTimeout(timer);
  }, [copied]);

  async function copy() {
    try {
      await navigator.clipboard.writeText(password);
      setCopied(true);
    } catch {
      setCopied(false);
    }
  }

  return (
    <button type="button" className="game-lobby-copy-password" title="Copy lobby password" onClick={copy}>
      <Icon name={copied ? "check" : "copy"} />
      {copied ? "Copied" : "Copy password"}
    </button>
  );
}

function JoinedLobby({ lobby, gameOptions, user, onKick, onStart, onLeave }: { lobby: GameLobbyState; gameOptions: ReadonlyArray<GameOption>; user: User; onKick: (playerId: string) => void; onStart: () => void; onLeave: () => void }) {
  return <><div className="game-lobby-meta"><span>{lobby.lobby.game_name || gameName(lobby.lobby.game, gameOptions)}</span><span>{lobby.members.length}/{lobby.lobby.max_players}</span></div><div className="game-lobby-members">
    {lobby.members.map((member, index) => <div key={member.id}><span>P{index + 1}</span><UserAvatar user={member} className="game-lobby-avatar" /><strong><CountryFlag code={member.country_code} />{member.display_name}<ConnectionIcon type={member.connection_type} /></strong>{member.id === lobby.host_id && <small>Host</small>}{user.id === lobby.host_id && member.id !== user.id && <button type="button" onClick={() => onKick(member.id)}>Kick</button>}</div>)}
  </div>{user.id === lobby.host_id && <button className="primary game-lobby-start" onClick={onStart}>Start session</button>}<button className="game-lobby-leave" onClick={onLeave}>{user.id === lobby.host_id ? "Close lobby" : "Leave lobby"}</button></>;
}

function replayTitle(replay: ReplayEntry) {
  if (replay.playerNames.length > 0) return replay.playerNames.join(" VS ");
  if (replay.playerCount < 2) return "1 Player";
  return `${replay.playerCount} Players`;
}

function replaySize(size: number) {
  if (size >= 1024 * 1024) return `${(size / (1024 * 1024)).toFixed(1)} MB`;
  return `${(size / 1024).toFixed(1)} KB`;
}

function ReplayView(props: MainViewProps) {
  return <section className="replay-library">
    <header><h2>Replays</h2><button className="replay-refresh" disabled={props.replayLoading} onClick={props.onRefreshReplays}>{props.replayLoading ? <>Refreshing<AnimatedDots /></> : "Refresh"}</button></header>
    <ErrorToast message={props.error} onDismiss={props.onDismissError} />
    <div className="replay-toolbar"><strong>{props.replayFolder || "All replays"}</strong><input value={props.replayFilter} onChange={(event) => props.onReplayFilterChange(event.target.value)} placeholder="Search replays" aria-label="Search replays" /></div>
    <div className="replay-list">
      {props.replays.length === 0 && <div className="empty"><strong>No replays here</strong><span>Completed matches will appear automatically.</span></div>}
      {props.replays.map((replay) => <article className="replay-row" key={replay.path}>
        <div className="replay-game">{gameName(replay.gameKey, props.gameOptions)}</div>
        <div className="replay-characters" aria-label={replayTitle(replay)}>{replay.characters.map((character, index) => { const icon = stockIcon(character); return icon ? <img src={icon} alt={character} title={character} key={`${character}-${index}`} /> : null; })}</div>
        <div className="replay-details"><strong title={replayTitle(replay)}>{replayTitle(replay)}</strong><span>{new Date(replay.recordedAt ?? replay.modifiedMs).toLocaleString()} - {replaySize(replay.size)}</span></div>
        <button aria-label={`Play ${replay.fileName}`} disabled={!props.isGameAvailable(replay.gameKey)} onClick={() => props.onPlayReplay(replay)}><Icon name="play" /></button>
      </article>)}
    </div>
    <footer><span>{props.replays.length} replay{props.replays.length === 1 ? "" : "s"}</span><span>Replays are stored beside Brawlback.</span></footer>
  </section>;
}

/** Why a player can't be challenged right now, or null when they can. Mirrors the server's checks. */
export function challengeBlockReason(player: User): string | null {
  if (player.activity === "in_game") return "In a game";
  if (player.activity === "in_lobby") return "In a lobby";
  if (player.availability === "away") return "Do not disturb";
  return null;
}

function PresenceLabel({ player }: { player: User }) {
  const dnd = player.availability === "away";
  if (player.activity === "in_game") return <small className="presence-label in-game">In game{dnd ? " · Do not disturb" : ""}</small>;
  if (player.activity === "in_lobby") return <small className="presence-label in-lobby">In lobby{dnd ? " · Do not disturb" : ""}</small>;
  if (dnd) return <small className="presence-label muted">Do not disturb</small>;
  return null;
}

function PlayerChallengeMenu({ menu, livePlayer, game, gameOptions, isGameAvailable, inLobby, gameLobby, moderation, onGameChange, onChallenge, onInvite, onModerate }: { menu: PlayerMenu; livePlayer?: User; game: GameId; gameOptions: ReadonlyArray<GameOption>; isGameAvailable: (game: string) => boolean; inLobby: boolean; gameLobby: GameLobbyState | null; moderation: ModerationCapabilities | null; onGameChange: (game: GameId) => void; onChallenge: (player: User) => void; onInvite: (player: User) => void; onModerate: (player: User, command: ModerationCommand, durationSeconds: number, reason: string) => boolean }) {
  const [moderationOpen, setModerationOpen] = useState(false);
  // The menu keeps a snapshot from when it opened; prefer the live directory entry for status.
  const player = livePlayer ?? menu.player;
  const blocked = challengeBlockReason(player);
  const inviteLobby = invitableLobby(gameLobby, player);
  return <div className="player-context-menu" style={{ left: menu.x, top: menu.y }} onPointerDown={(event) => event.stopPropagation()}>
    <p>CHALLENGE {player.display_name.toUpperCase()}<ConnectionIcon type={player.connection_type} /></p>
    <label>Game<GameSelector value={game} onChange={onGameChange} disabled={Boolean(blocked)} isAvailable={isGameAvailable} options={gameOptions} /></label>
    {blocked && <small className="player-context-menu-note">{blocked}</small>}
    {/* Like Find match, challenges are off while you are in a custom lobby. */}
    <button className="primary" disabled={Boolean(blocked) || inLobby || !isGameAvailable(game)} title={inLobby ? "Leave your lobby to send a challenge" : undefined} onClick={() => onChallenge(player)}>Send challenge</button>
    {inviteLobby && (
      <button className="player-menu-invite" title={`Invite to ${inviteLobby.name}`} onClick={() => onInvite(player)}>
        Invite to lobby
      </button>
    )}
    {moderation && (moderation.mute_users || moderation.ban_users) && <>
      <button type="button" className="player-menu-moderate" aria-haspopup="dialog" onClick={() => setModerationOpen(true)}>Moderate player</button>
      {moderationOpen && <ModerationDialog player={player} capabilities={moderation} onClose={() => setModerationOpen(false)} onModerate={onModerate} />}
    </>}
  </div>;
}

function ModerationDialog({ player, capabilities, onClose, onModerate }: { player: User; capabilities: ModerationCapabilities; onClose: () => void; onModerate: (player: User, command: ModerationCommand, durationSeconds: number, reason: string) => boolean }) {
  const titleId = useId();
  const [command, setCommand] = useState<ModerationCommand>(capabilities.mute_users ? "mute" : "ban");
  const [durationSeconds, setDurationSeconds] = useState(3600);
  const appliesSanction = command === "mute" || command === "ban";

  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const reason = String(new FormData(event.currentTarget).get("reason") ?? "").trim();
    onModerate(player, command, durationSeconds, reason);
  }

  return <Modal className="moderation-dialog" labelledBy={titleId} onSubmit={submit} trapFocus onCancel={onClose}>
    <ModalHeader title={`Moderate ${player.display_name}`} titleId={titleId} onClose={onClose} />
    <label>Action<div className="native-selector"><select value={command} data-autofocus onChange={(event) => setCommand(event.target.value as ModerationCommand)}>
      {capabilities.mute_users && <><option value="mute">Mute</option><option value="unmute">Remove mute</option></>}
      {capabilities.ban_users && <><option value="ban">Ban</option><option value="unban">Remove ban</option></>}
    </select><Icon name="chevron-down" /></div></label>
    {appliesSanction && <label>Duration<div className="native-selector"><select value={durationSeconds} onChange={(event) => setDurationSeconds(Number(event.target.value))}>
      <option value={3600}>1 hour</option><option value={86400}>1 day</option><option value={604800}>1 week</option>
    </select><Icon name="chevron-down" /></div></label>}
    <label>Reason<input name="reason" maxLength={200} required={appliesSanction} autoComplete="off" /></label>
    <button type="submit" className={command === "ban" ? "danger" : "primary"}>Apply</button>
  </Modal>;
}
