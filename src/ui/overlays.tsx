import { useEffect, useRef, useState, type FormEvent } from "react";
import { createPortal } from "react-dom";
import type { ClientUpdate, ClientUpdatePhase, ClientUpdateProgress, CreateLobbySubmission, GameConfigExportProgress, DolphinGame, GameConfigCatalog, GameId, GameOption, SetupKind } from "../app-model";
import { defaultLobbyName, internalResolutionLabel, normalizeBrawlTag, setupFileName } from "../app-model";
import type { AspectRatio, BrawlControllerAction, ClientSettings, ControllerType, GameLobbySummary, VideoBackend } from "../types";
import type { User } from "../types";
import { countries } from "../countries";
import { AnimatedDots, GameSelector, Icon, LatencyOverrideControls, ThemeToggle, UserAvatar } from "./shared";
import { GameConfigSettings, type GameConfigCallbacks } from "./GameConfigSettings";

export function CreateLobbyDialog({ defaultGame, displayName, settings, games, isAvailable, onSubmit, onClose }: { defaultGame: GameId; displayName: string; settings: ClientSettings; games: ReadonlyArray<GameOption>; isAvailable: (game: string) => boolean; onSubmit: (submission: CreateLobbySubmission) => void; onClose: () => void }) {
  const [game, setGame] = useState<GameId>(defaultGame);
  const [overrideEnabled, setOverrideEnabled] = useState(settings.latencyOverrideEnabled);
  const [overrideDelay, setOverrideDelay] = useState(settings.latencyOverrideDelay);
  const [overrideRollback, setOverrideRollback] = useState(settings.latencyOverrideRollback);
  const [advancedOpen, setAdvancedOpen] = useState(false);
  const [closing, setClosing] = useState(false);
  const closeTimer = useRef<number | null>(null);

  useEffect(() => () => {
    if (closeTimer.current !== null) window.clearTimeout(closeTimer.current);
  }, []);

  function finish(action: () => void) {
    if (closing) return;
    setClosing(true);
    closeTimer.current = window.setTimeout(action, 180);
  }

  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const data = new FormData(event.currentTarget);
    const submission: CreateLobbySubmission = {
      name: String(data.get("name") ?? ""),
      game,
      maxPlayers: Number(data.get("maxPlayers")) as 2 | 3 | 4,
      password: String(data.get("password") ?? ""),
      latencyOverrideEnabled: overrideEnabled,
      latencyOverrideDelay: overrideDelay,
      latencyOverrideRollback: overrideRollback,
    };
    finish(() => onSubmit(submission));
  }
  return <div className={`modal-backdrop lobby-dialog-backdrop${closing ? " closing" : ""}`}><form className="modal game-lobby-dialog" onSubmit={submit}>
    <header><h2>Create lobby</h2><button type="button" className="modal-close" onClick={() => finish(onClose)} aria-label="Close"><Icon name="close" /></button></header>
    <label>Lobby name<input name="name" required maxLength={32} autoFocus defaultValue={defaultLobbyName(displayName)} placeholder="Lobby name" /></label>
    <label>Game<GameSelector value={game} onChange={setGame} isAvailable={isAvailable} options={games} /></label>
    <label>Maximum players<div className="native-selector"><select name="maxPlayers" defaultValue="4"><option value="2">2 players</option><option value="3">3 players</option><option value="4">4 players</option></select><Icon name="chevron-down" /></div></label>
    <label>Password <small className="optional-label">Optional</small><input name="password" type="password" maxLength={64} autoComplete="new-password" placeholder="Leave empty for public" /></label>
    <div className="game-lobby-advanced">
      <button type="button" className="matchmaking-disclosure" aria-expanded={advancedOpen} onClick={() => setAdvancedOpen((open) => !open)}><Icon name="chevron-right" />Advanced settings</button>
      {advancedOpen && <div className="matchmaking-foldout"><LatencyOverrideControls enabled={overrideEnabled} delay={overrideDelay} rollback={overrideRollback} onEnabledChange={setOverrideEnabled} onDelayChange={setOverrideDelay} onRollbackChange={setOverrideRollback} /></div>}
    </div>
    <button className="primary" type="submit" disabled={!isAvailable(game)}>Create lobby</button>
  </form></div>;
}

export function PasswordLobbyDialog({ lobby, onJoin, onClose }: { lobby: GameLobbySummary; onJoin: (password: string) => void; onClose: () => void }) {
  return <div className="modal-backdrop"><form className="modal game-lobby-dialog" onSubmit={(event) => {
    event.preventDefault();
    onJoin(String(new FormData(event.currentTarget).get("password") ?? ""));
  }}>
    <header><h2>{lobby.name}</h2><button type="button" className="modal-close" onClick={onClose} aria-label="Close"><Icon name="close" /></button></header>
    <label>Password<input name="password" type="password" required maxLength={64} autoFocus autoComplete="current-password" /></label>
    <button className="primary" type="submit">Join lobby</button>
  </form></div>;
}

function formatExportBytes(bytes: number): string {
  const units = ["B", "KB", "MB", "GB"];
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `${unit === 0 ? value : value.toFixed(1)} ${units[unit]}`;
}

/**
 * Covers the whole window while a config exports. Everything behind it is inert and keyboard
 * shortcuts are swallowed, so nothing changes the config or its files mid-export.
 */
export function ExportLock({ name, withFiles, progress, cancelling, onCancel }: { name: string; withFiles: boolean; progress?: GameConfigExportProgress; cancelling: boolean; onCancel?: () => void }) {
  const percent = progress && progress.total > 0 ? Math.min(100, Math.floor(progress.written * 100 / progress.total)) : undefined;
  const dialog = useRef<HTMLElement>(null);
  useEffect(() => {
    const root = document.getElementById("root");
    if (root) root.inert = true;
    // Keys still reach the overlay's own buttons, except Escape, which dialogs behind it listen for.
    const swallow = (event: KeyboardEvent) => {
      if (event.key !== "Escape" && dialog.current?.contains(event.target as Node)) return;
      event.preventDefault();
      event.stopImmediatePropagation();
    };
    window.addEventListener("keydown", swallow, true);
    return () => {
      if (root) root.inert = false;
      window.removeEventListener("keydown", swallow, true);
    };
  }, []);

  return createPortal(<div className="modal-backdrop export-lock-backdrop">
    <section ref={dialog} className="modal export-lock" role="alertdialog" aria-modal="true" aria-labelledby="export-lock-title" aria-describedby="export-lock-detail" aria-busy="true">
      <h2 id="export-lock-title">Exporting {name}<AnimatedDots /></h2>
      <p id="export-lock-detail">{withFiles
        ? "Copying the launcher, SD card, and save into a .zip. Large SD cards can take a minute."
        : "Writing the config file."}</p>
      {/* A plain .json export reports no progress, so its bar is indeterminate. */}
      <div className="update-download" aria-live="polite">
        <div><span>{progress ? `${formatExportBytes(progress.written)} of ${formatExportBytes(progress.total)}` : "Preparing"}</span>{percent !== undefined && <strong>{percent}%</strong>}</div>
        {progress
          ? <progress value={progress.written} max={Math.max(progress.total, 1)} aria-label={`Exporting: ${percent ?? 0}%`} />
          : <progress aria-label="Exporting" />}
      </div>
      {onCancel && <footer>
        <button type="button" className="secondary" disabled={cancelling} onClick={onCancel} autoFocus>{cancelling ? <>Cancelling<AnimatedDots /></> : "Cancel"}</button>
      </footer>}
    </section>
  </div>, document.body);
}

export function UpdateDialog({ update, currentVersion, phase, progress, error, onDownload }: { update: ClientUpdate; currentVersion: string; phase: ClientUpdatePhase; progress: ClientUpdateProgress; error?: string; onDownload: () => void }) {
  const percent = progress.total > 0 ? Math.min(100, Math.round(progress.downloaded * 100 / progress.total)) : 0;
  return <div className="modal-backdrop update-dialog-backdrop">
    <section className="modal update-dialog" role="dialog" aria-modal="true" aria-labelledby="update-dialog-title">
      <header>
        <div><span className="update-dialog-kicker">VERSION {currentVersion || "?"} → {update.version}</span><h2 id="update-dialog-title">New version available</h2></div>
      </header>
      <p>Update Brawlback to continue using matchmaking.</p>
      {error && <p className="error" role="alert">{error}</p>}
      {phase === "downloading" && <div className="update-download" aria-live="polite">
        <div><span>Downloading update</span><strong>{percent}%</strong></div>
        <progress value={progress.downloaded} max={Math.max(progress.total, 1)} aria-label={`Downloading update: ${percent}%`} />
      </div>}
      {phase === "installing" && <div className="update-installing" aria-live="polite">Installing update<AnimatedDots /></div>}
      {phase === "prompt" && <footer>
        <button type="button" className="primary" onClick={onDownload} autoFocus>{error ? "Try again" : "Download update"}</button>
      </footer>}
    </section>
  </div>;
}

export interface SetupCallbacks {
  selectFile: (kind: SetupKind) => Promise<string | null>;
  selectOtherGamesFolder: () => Promise<string | null>;
  validateFile: (kind: SetupKind, path: string) => Promise<string>;
  subscribeFileDrop: (onPath: (path: string) => void) => Promise<() => void>;
}

export function GameSetup({ settings, onChange, onClose, files }: { settings: ClientSettings; onChange: (settings: ClientSettings) => void; onClose: () => void; files: SetupCallbacks }) {
  return <InitialSetupWizard settings={settings} onChange={onChange} onClose={onClose} files={files} />;
}

function InitialSetupWizard({ settings, onChange, onClose, files }: { settings: ClientSettings; onChange: (settings: ClientSettings) => void; onClose: () => void; files: SetupCallbacks }) {
  type SetupStep = 1 | 2 | 3;
  const [step, setStep] = useState<SetupStep>(() => !settings.brawlIsoPath ? 1 : !settings.projectPlusSdPath ? 2 : 3);
  const [transition, setTransition] = useState<{ from: SetupStep } | null>(null);
  const [selecting, setSelecting] = useState(false);
  const [setupError, setSetupError] = useState("");
  const kind = step === 1 ? "brawl" : step === 2 ? "project-plus" : "other-games";

  function goToStep(next: SetupStep) {
    if (next === step || transition) return;
    setSetupError("");
    if (window.matchMedia("(prefers-reduced-motion: reduce)").matches) {
      setStep(next);
      return;
    }
    setTransition({ from: step });
    setStep(next);
  }

  async function applyPath(path: string, alreadyValidated = false) {
    setSelecting(true);
    setSetupError("");
    try {
      const validated = kind === "other-games" || alreadyValidated ? path : await files.validateFile(kind, path);
      if (kind === "brawl") {
        onChange({ ...settings, brawlIsoPath: validated });
        goToStep(2);
      } else if (kind === "project-plus") {
        onChange({ ...settings, projectPlusSdPath: validated });
        goToStep(3);
      } else {
        onChange({ ...settings, otherGamesPath: validated });
      }
    } catch (reason) {
      setSetupError(String(reason));
    } finally {
      setSelecting(false);
    }
  }

  async function browse() {
    setSelecting(true);
    setSetupError("");
    try {
      const validated = kind === "other-games" ? await files.selectOtherGamesFolder() : await files.selectFile(kind);
      if (validated) await applyPath(validated, true);
    } catch (reason) {
      setSetupError(String(reason));
    } finally {
      setSelecting(false);
    }
  }

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    void files.subscribeFileDrop((path) => void applyPath(path)).then((stop) => { unlisten = stop; });
    return () => unlisten?.();
  }, [kind, settings]);

  function finish() {
    onChange({ ...settings, setupComplete: true });
    onClose();
  }

  function renderStep(stageStep: SetupStep, outgoing = false) {
    const selectedPath = stageStep === 1 ? settings.brawlIsoPath : stageStep === 2 ? settings.projectPlusSdPath : settings.otherGamesPath;
    const title = stageStep === 1 ? "Choose your Brawl ISO" : stageStep === 2 ? "Choose your Project+ SD card" : "Choose your other games folder";
    const description = stageStep === 1 ? "Select your Super Smash Bros. Brawl ISO." : stageStep === 2 ? "Select your Project+ SD card image." : "Select the folder containing your other games.";
    const emptyLabel = stageStep === 3 ? "Drop a folder here" : "Drop a file here";
    const selectLabel = stageStep === 1 ? "or click to select an ISO" : stageStep === 2 ? "or click to select an SD image" : "or click to select a folder";
    const busy = selecting || transition !== null || outgoing;
    const motionClass = !transition ? "" : outgoing ? " setup-stage-exit" : " setup-stage-enter";

    return <div
      className={`setup-stage${motionClass}`}
      aria-hidden={outgoing || undefined}
      key={stageStep}
      onAnimationEnd={(event) => {
        if (!outgoing && transition && event.currentTarget === event.target) setTransition(null);
      }}
    >
      <header className="setup-header"><span className="setup-progress">Step {stageStep} of 3</span><h2>{title}</h2></header>
      <div className="setup-steps" aria-hidden="true">{([1, 2, 3] as const).map((marker) => <span className={stageStep >= marker ? "active" : ""} key={marker} />)}</div>
      <div className="setup-body">
        <p>{description}</p>
        <button type="button" className={`setup-dropzone ${selectedPath ? "selected" : ""}`} disabled={busy} onClick={() => void browse()}>
          <span className="setup-drop-icon"><Icon name={selectedPath ? "check" : "plus"} /></span>
          <strong>{selectedPath ? setupFileName(selectedPath) : selecting && !outgoing ? <>Checking<AnimatedDots /></> : emptyLabel}</strong>
          <small>{selectedPath || selectLabel}</small>
        </button>
        {!outgoing && setupError && <p className="error" role="alert">{setupError}</p>}
      </div>
      <footer className="setup-footer">
        {stageStep > 1 && <button className="text-button" disabled={busy} onClick={() => goToStep((stageStep - 1) as SetupStep)}>Back</button>}
        {stageStep < 3 && <button className="text-button" disabled={busy} onClick={finish}>Skip</button>}
        {stageStep < 3 && selectedPath && <button className="primary" disabled={busy} onClick={() => goToStep((stageStep + 1) as SetupStep)}>Next</button>}
        {stageStep === 3 && <button className="primary" disabled={busy} onClick={finish}>Done</button>}
      </footer>
    </div>;
  }

  return <div className="modal-backdrop setup-backdrop"><section className="setup-modal setup-wizard">
    <div className="setup-stage-viewport" aria-live="polite">
      {transition && renderStep(transition.from, true)}
      {renderStep(step)}
    </div>
  </section></div>;
}

export type SettingsSection = "profile" | "netplay" | "controllers" | "graphics" | "game-files" | "configs" | "debug";

export interface GameConfigSettingsProps {
  catalog: GameConfigCatalog;
  dolphinGames: ReadonlyArray<DolphinGame>;
  callbacks: GameConfigCallbacks;
}

export function SettingsDialog({ user, initialSection = "netplay", settings, onChange, onUpdateProfile, onOpenGravatar, onClose, onConfigureDolphin, onSelectOtherGamesFolder, files, gameConfigs }: { user: User; initialSection?: SettingsSection; settings: ClientSettings; onChange: (settings: ClientSettings) => void; onUpdateProfile: (changes: { displayName?: string; countryCode?: string }) => Promise<void>; onOpenGravatar: () => Promise<void>; onClose: () => void; onConfigureDolphin: () => Promise<void>; onSelectOtherGamesFolder: () => Promise<string | null>; files: SetupCallbacks; gameConfigs: GameConfigSettingsProps }) {
  const [section, setSection] = useState<SettingsSection>(initialSection);
  const [actionError, setActionError] = useState("");
  const [openingDolphin, setOpeningDolphin] = useState(false);
  const [selecting, setSelecting] = useState<SetupKind | "other-games" | null>(null);
  const [closing, setClosing] = useState(false);
  const closeTimer = useRef<number | null>(null);

  useEffect(() => () => {
    if (closeTimer.current !== null) window.clearTimeout(closeTimer.current);
  }, []);

  function close() {
    if (closing) return;
    setClosing(true);
    closeTimer.current = window.setTimeout(onClose, 180);
  }

  async function configure() {
    setActionError("");
    setOpeningDolphin(true);
    try { await onConfigureDolphin(); }
    catch (reason) { setActionError(String(reason)); }
    finally { setOpeningDolphin(false); }
  }

  async function selectGameFile(kind: SetupKind) {
    setActionError("");
    setSelecting(kind);
    try {
      const selected = await files.selectFile(kind);
      if (selected) onChange(kind === "brawl" ? { ...settings, brawlIsoPath: selected } : { ...settings, projectPlusSdPath: selected });
    } catch (reason) {
      setActionError(String(reason));
    } finally {
      setSelecting(null);
    }
  }

  async function selectGamesFolder() {
    setActionError("");
    setSelecting("other-games");
    try {
      const selected = await onSelectOtherGamesFolder();
      if (selected) onChange({ ...settings, otherGamesPath: selected });
    } catch (reason) {
      setActionError(String(reason));
    } finally {
      setSelecting(null);
    }
  }

  return <div className={`modal-backdrop settings-backdrop${closing ? " closing" : ""}`}><section className="modal settings-modal">
    <header><h2>Settings</h2><button className="modal-close" aria-label="Close settings" onClick={close}><Icon name="close" /></button></header>
    <div className="settings-layout">
      <nav className="settings-menu" aria-label="Settings sections"><p className="settings-menu-heading">SETTINGS</p><ul className="settings-menu-list">
        <li className={section === "netplay" ? "active" : ""}><a href="#settings-netplay" aria-current={section === "netplay" ? "page" : undefined} onClick={(event) => { event.preventDefault(); setActionError(""); setSection("netplay"); }}><Icon name="gamepad" className="settings-menu-icon" /><strong>Netplay</strong></a></li>
        <li className={section === "controllers" ? "active" : ""}><a href="#settings-controllers" aria-current={section === "controllers" ? "page" : undefined} onClick={(event) => { event.preventDefault(); setActionError(""); setSection("controllers"); }}><Icon name="gamepad" className="settings-menu-icon" /><strong>Controllers</strong></a></li>
        <li className={section === "graphics" ? "active" : ""}><a href="#settings-graphics" aria-current={section === "graphics" ? "page" : undefined} onClick={(event) => { event.preventDefault(); setActionError(""); setSection("graphics"); }}><Icon name="display" className="settings-menu-icon" /><strong>Graphics</strong></a></li>
        <li className={section === "game-files" ? "active" : ""}><a href="#settings-game-files" aria-current={section === "game-files" ? "page" : undefined} onClick={(event) => { event.preventDefault(); setActionError(""); setSection("game-files"); }}><Icon name="files" className="settings-menu-icon" /><strong>Game Files</strong></a></li>
        <li className={section === "configs" ? "active" : ""}><a href="#settings-configs" aria-current={section === "configs" ? "page" : undefined} onClick={(event) => { event.preventDefault(); setActionError(""); setSection("configs"); }}><Icon name="play" className="settings-menu-icon" /><strong>Configs</strong></a></li>
        <li className={section === "debug" ? "active" : ""}><a href="#settings-debug" aria-current={section === "debug" ? "page" : undefined} onClick={(event) => { event.preventDefault(); setActionError(""); setSection("debug"); }}><Icon name="debug" className="settings-menu-icon" /><strong>Debug</strong></a></li>
      </ul><ul className="settings-menu-list settings-menu-profile">
        <li className={section === "profile" ? "active" : ""}><a href="#settings-profile" aria-current={section === "profile" ? "page" : undefined} onClick={(event) => { event.preventDefault(); setActionError(""); setSection("profile"); }}><Icon name="user" className="settings-menu-icon" /><strong>Profile</strong></a></li>
      </ul></nav>
      <section className="settings-page" key={section}>
        {section === "profile" ? <ProfileSettings user={user} onUpdate={onUpdateProfile} onOpenGravatar={onOpenGravatar} onError={setActionError} /> : section === "netplay" ? <>
          <div><h3>Netplay</h3></div>
          <button className="settings-action" disabled={openingDolphin} onClick={() => void configure()}><Icon name="settings" className="settings-action-icon" /><span><strong>{openingDolphin ? <>Opening<AnimatedDots /></> : "Configure Dolphin"}</strong></span><Icon name="chevron-right" className="settings-action-arrow" /></button>
          <label className="settings-toggle"><span><strong>Save replays</strong></span><input type="checkbox" checked={settings.saveReplays} onChange={(event) => onChange({ ...settings, saveReplays: event.target.checked })} /><span className="settings-toggle-track" aria-hidden="true"><span /></span></label>
          <label className="settings-toggle"><span><strong>Disable Music (Brawl/P+)</strong></span><input type="checkbox" checked={settings.disableProjectPlusMusic} onChange={(event) => onChange({ ...settings, disableProjectPlusMusic: event.target.checked })} /><span className="settings-toggle-track" aria-hidden="true"><span /></span></label>
          <label className="settings-toggle"><span><strong>Enable Deep Logging</strong></span><input type="checkbox" checked={settings.enableDeepLogging} onChange={(event) => onChange({ ...settings, enableDeepLogging: event.target.checked })} /><span className="settings-toggle-track" aria-hidden="true"><span /></span></label>
        </> : section === "controllers" ? <>
          <div><h3>Controllers</h3></div>
          <label className="settings-select"><span><strong>Controller type</strong></span><span className="native-selector"><select value={settings.controllerType} onChange={(event) => onChange({ ...settings, controllerType: event.target.value as ControllerType })}><option value="gamecube">GameCube</option><option value="wiimote">Wii Remote</option></select><Icon name="chevron-down" /></span></label>
          <ControllerTagSettings user={user} settings={settings} onChange={onChange} />
        </> : section === "graphics" ? <>
          <div><h3>Graphics</h3></div>
          <label className="settings-toggle"><span><strong>Start in full screen</strong></span><input type="checkbox" checked={settings.startFullscreen} onChange={(event) => onChange({ ...settings, startFullscreen: event.target.checked })} /><span className="settings-toggle-track" aria-hidden="true"><span /></span></label>
          <label className="settings-select"><span><strong>Video backend</strong></span><span className="native-selector"><select value={settings.videoBackend} onChange={(event) => onChange({ ...settings, videoBackend: event.target.value as VideoBackend })}><option value="D3D">Direct3D 11</option><option value="D3D12">Direct3D 12</option><option value="Vulkan">Vulkan</option><option value="OGL">OpenGL</option></select><Icon name="chevron-down" /></span></label>
          <label className="settings-select"><span><strong>Enhancements resolution</strong></span><span className="native-selector"><select value={settings.internalResolution} onChange={(event) => onChange({ ...settings, internalResolution: Number(event.target.value) })}>{Array.from({ length: 12 }, (_, index) => index + 1).map((scale) => <option value={scale} key={scale}>{internalResolutionLabel(scale)}</option>)}</select><Icon name="chevron-down" /></span></label>
          <label className="settings-select"><span><strong>Aspect ratio</strong></span><span className="native-selector"><select value={settings.aspectRatio} onChange={(event) => onChange({ ...settings, aspectRatio: Number(event.target.value) as AspectRatio })}><option value={0}>Auto</option><option value={1}>16:9</option><option value={2}>4:3</option><option value={3}>Stretch</option><option value={4}>Project+ (19:15)</option><option value={5}>Project+ Widescreen (69:40)</option></select><Icon name="chevron-down" /></span></label>
        </> : section === "game-files" ? <>
          <div><h3>Game Files</h3></div>
          <SettingsPathRow label="Brawl ISO" path={settings.brawlIsoPath} placeholder="No Brawl ISO selected" busy={selecting === "brawl"} onChange={() => void selectGameFile("brawl")} />
          <SettingsPathRow label="Project+ SD card" path={settings.projectPlusSdPath} placeholder="No Project+ SD card selected" busy={selecting === "project-plus"} onChange={() => void selectGameFile("project-plus")} />
          <SettingsPathRow label="Other games folder" path={settings.otherGamesPath} placeholder="No additional games folder selected" busy={selecting === "other-games"} onChange={() => void selectGamesFolder()} />
          {settings.extraGameFiles.length > 0 && <div className="settings-file-row">
            <strong>Added game discs</strong>
            {settings.extraGameFiles.map((file) => <div className="settings-file-value" key={file}>
              <span title={file}>{file}</span>
              <button type="button" onClick={() => onChange({ ...settings, extraGameFiles: settings.extraGameFiles.filter((candidate) => candidate !== file) })}>Remove</button>
            </div>)}
          </div>}
        </> : section === "configs" ? <GameConfigSettings catalog={gameConfigs.catalog} dolphinGames={gameConfigs.dolphinGames} callbacks={gameConfigs.callbacks} settings={settings} onAddGameFile={(path) => {
          if (!settings.extraGameFiles.some((file) => file.toLocaleLowerCase() === path.toLocaleLowerCase())) onChange({ ...settings, extraGameFiles: [...settings.extraGameFiles, path] });
        }} /> : <>
          <div><h3>Debug</h3></div>
          <label className="settings-toggle"><span><strong>Enable Netplay Replays</strong></span><input type="checkbox" checked={settings.enableNetplayReplays} onChange={(event) => onChange({ ...settings, enableNetplayReplays: event.target.checked })} /><span className="settings-toggle-track" aria-hidden="true"><span /></span></label>
          <label className="settings-toggle"><span><strong>Enable Random Inputs</strong></span><input type="checkbox" checked={settings.enableRandomInputs} onChange={(event) => onChange({ ...settings, enableRandomInputs: event.target.checked })} /><span className="settings-toggle-track" aria-hidden="true"><span /></span></label>
          <label className="settings-toggle"><span><strong>Remote RAM Match</strong></span><input type="checkbox" checked={settings.remoteRamMatch} onChange={(event) => onChange({ ...settings, remoteRamMatch: event.target.checked })} /><span className="settings-toggle-track" aria-hidden="true"><span /></span></label>
        </>}
        {actionError && <p className="error">{actionError}</p>}
      </section>
    </div>
    <footer className="settings-footer"><button className="primary" onClick={close}>Done</button></footer>
  </section></div>;
}

const controllerButtonActions: ReadonlyArray<readonly [BrawlControllerAction, string]> = [
  [0, "Attack"], [1, "Special"], [2, "Jump"], [3, "Shield"], [4, "Grab"],
  [10, "Up taunt"], [11, "Side taunt"], [12, "Down taunt"], [14, "None"],
];

const controllerCStickActions: ReadonlyArray<readonly [BrawlControllerAction, string]> = [
  [0, "Attack"], [1, "Special"], [2, "Jump"], [3, "Shield"], [4, "Grab"],
  [10, "Taunt"], [11, "Charge"], [12, "Tilt"], [5, "Smash"], [14, "None"],
];

const controllerBindings: ReadonlyArray<readonly [keyof Pick<ClientSettings["controllerTagProfile"], "l" | "r" | "z" | "tauntUp" | "tauntSide" | "tauntDown" | "a" | "b" | "cStick" | "y" | "x">, string]> = [
  ["l", "L"], ["r", "R"], ["z", "Z"], ["tauntUp", "Up taunt"],
  ["tauntSide", "Side taunt"], ["tauntDown", "Down taunt"], ["a", "A"],
  ["b", "B"], ["cStick", "C-stick"], ["y", "Y"], ["x", "X"],
];

function ControllerTagSettings({ user, settings, onChange }: { user: User; settings: ClientSettings; onChange: (settings: ClientSettings) => void }) {
  const profile = settings.controllerTagProfile;
  const update = (changes: Partial<ClientSettings["controllerTagProfile"]>) => onChange({
    ...settings,
    controllerTagProfile: { ...profile, ...changes },
  });

  return <div className="controller-tag-settings">
    <label className="settings-toggle"><span><strong>Enable Custom Controller Tag</strong></span><input type="checkbox" checked={profile.enabled} onChange={(event) => update({ enabled: event.target.checked, tag: profile.tag || normalizeBrawlTag(user.display_name || user.username) })} /><span className="settings-toggle-track" aria-hidden="true"><span /></span></label>
    {profile.enabled && <div className="controller-tag-editor">
      <label className="controller-tag-name"><span>Tag</span><input value={profile.tag} maxLength={5} autoCapitalize="none" spellCheck={false} onChange={(event) => update({ tag: normalizeBrawlTag(event.target.value) })} /></label>
      <div className="controller-mapping-grid">
        {controllerBindings.map(([key, label]) => {
          const actions = key === "cStick" ? controllerCStickActions : controllerButtonActions;
          return <label className="controller-mapping-row" key={key}><span>{label}</span><span className="native-selector"><select value={profile[key]} onChange={(event) => update({ [key]: Number(event.target.value) as BrawlControllerAction })}>{actions.map(([value, name]) => <option value={value} key={value}>{name}</option>)}</select><Icon name="chevron-down" /></span></label>;
        })}
        <label className="controller-mapping-row"><span>Rumble</span><span className="native-selector"><select value={profile.rumble ? "enabled" : "disabled"} onChange={(event) => update({ rumble: event.target.value === "enabled" })}><option value="enabled">Enabled</option><option value="disabled">Disabled</option></select><Icon name="chevron-down" /></span></label>
        <label className="controller-mapping-row"><span>Tap jump</span><span className="native-selector"><select value={profile.tapJump ? "enabled" : "disabled"} onChange={(event) => update({ tapJump: event.target.value === "enabled" })}><option value="enabled">Enabled</option><option value="disabled">Disabled</option></select><Icon name="chevron-down" /></span></label>
      </div>
    </div>}
  </div>;
}

function ProfileSettings({ user, onUpdate, onOpenGravatar, onError }: { user: User; onUpdate: (changes: { displayName?: string; countryCode?: string }) => Promise<void>; onOpenGravatar: () => Promise<void>; onError: (error: string) => void }) {
  const [displayName, setDisplayName] = useState(user.display_name);
  const [countryCode, setCountryCode] = useState(user.country_code ?? "");
  const [saving, setSaving] = useState(false);
  const [saved, setSaved] = useState(false);

  useEffect(() => setDisplayName(user.display_name), [user.display_name]);
  useEffect(() => setCountryCode(user.country_code ?? ""), [user.country_code]);

  async function save() {
    setSaving(true);
    setSaved(false);
    onError("");
    try {
      const changes: { displayName?: string; countryCode?: string } = {};
      if (displayName.trim() !== user.display_name) changes.displayName = displayName.trim();
      if (countryCode !== (user.country_code ?? "")) changes.countryCode = countryCode;
      await onUpdate(changes);
      setSaved(true);
    } catch (reason) {
      onError(reason instanceof Error ? reason.message : String(reason));
    } finally {
      setSaving(false);
    }
  }

  async function openGravatar() {
    onError("");
    try {
      await onOpenGravatar();
    } catch (reason) {
      onError(reason instanceof Error ? reason.message : "Could not open Gravatar");
    }
  }

  return <>
    <div className="settings-profile-heading"><button type="button" className="settings-profile-avatar-link" aria-label="Open Gravatar profile" title="Manage profile picture on Gravatar" onClick={() => void openGravatar()}><UserAvatar user={user} className="settings-profile-avatar" /></button><div><h3>Profile</h3></div></div>
    <div className="settings-profile-fields">
      <label>Display name<input value={displayName} maxLength={32} onChange={(event) => { setDisplayName(event.target.value); setSaved(false); }} /></label>
      <label>Email<input type="email" value={user.email ?? ""} readOnly /></label>
      <label>Country<div className="native-selector"><select value={countryCode} onChange={(event) => { setCountryCode(event.target.value); setSaved(false); }}><option value="">Not set</option>{countries.map((country) => <option value={country.code} key={country.code}>{country.name}</option>)}</select><Icon name="chevron-down" /></div></label>
    </div>
    <div className="settings-profile-save"><button className="primary" disabled={saving || !displayName.trim() || (displayName.trim() === user.display_name && countryCode === (user.country_code ?? ""))} onClick={() => void save()}>{saving ? <>Saving<AnimatedDots /></> : saved ? "Saved" : "Save profile"}</button></div>
    <div className="settings-profile-theme"><ThemeToggle /></div>
  </>;
}

function SettingsPathRow({ label, path, placeholder, busy, onChange }: { label: string; path: string; placeholder: string; busy: boolean; onChange: () => void }) {
  return <div className="settings-file-row">
    <strong>{label}</strong>
    <div className="settings-file-value"><span title={path}>{path || placeholder}</span><button type="button" disabled={busy} onClick={onChange}>{busy ? <>Selecting<AnimatedDots /></> : "Change"}</button></div>
  </div>;
}
