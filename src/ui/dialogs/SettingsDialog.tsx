import { useEffect, useId, useState } from "react";
import type { DolphinGame, GameConfigCatalog, SetupKind } from "../../app-model";
import { internalResolutionLabel, normalizeBrawlTag } from "../../app-model";
import type { AspectRatio, BrawlControllerAction, ClientSettings, ControllerType, User, VideoBackend } from "../../types";
import { countries } from "../../countries";
import { GameConfigSettings, type GameConfigCallbacks } from "../GameConfigSettings";
import { Modal, ModalHeader, useClosingTransition } from "./ModalBase";
import { ExportLogsDialog } from "./Overlays";
import type { SetupCallbacks } from "./SetupWizard";
import { AnimatedDots, Icon, SettingsToggle, ThemeToggle, UserAvatar, type IconName } from "../shared";

const clientVersion = __APP_VERSION__;

export type SettingsSection = "profile" | "netplay" | "controllers" | "graphics" | "game-files" | "configs" | "debug";

export interface GameConfigSettingsProps {
  catalog: GameConfigCatalog;
  dolphinGames: ReadonlyArray<DolphinGame>;
  callbacks: GameConfigCallbacks;
}

export interface ProfileChanges {
  displayName?: string;
  countryCode?: string;
}

export interface SettingsDialogProps {
  user: User;
  initialSection?: SettingsSection;
  settings: ClientSettings;
  onOpenClientDataFolder: () => Promise<void>;
  onOpenDolphinUserFolder: () => Promise<void>;
  onExportLogs: (includeDolphinLogs: boolean) => Promise<void>;
  onChange: (settings: ClientSettings) => void;
  onUpdateProfile: (changes: ProfileChanges) => Promise<void>;
  onOpenGravatar: () => Promise<void>;
  onClose: () => void;
  onConfigureDolphin: () => Promise<void>;
  onSelectOtherGamesFolder: () => Promise<string | null>;
  files: SetupCallbacks;
  gameConfigs: GameConfigSettingsProps;
}

type ToggleSetting = "saveReplays" | "enableInGameChat" | "enableDiscordRichPresence" | "disableProjectPlusMusic" | "enableDeepLogging" | "startFullscreen" | "enableNetplayReplays" | "enableRandomInputs" | "remoteRamMatch";

const settingsMenu: ReadonlyArray<readonly [SettingsSection, string, IconName]> = [
  ["netplay", "Netplay", "gamepad"],
  ["controllers", "Controllers", "gamepad"],
  ["graphics", "Graphics", "display"],
  ["game-files", "Game Files", "files"],
  ["configs", "Configs", "play"],
  ["debug", "Advanced", "debug"],
];

export function SettingsDialog({
  user,
  initialSection = "netplay",
  settings,
  onOpenClientDataFolder,
  onOpenDolphinUserFolder,
  onExportLogs,
  onChange,
  onUpdateProfile,
  onOpenGravatar,
  onClose,
  onConfigureDolphin,
  onSelectOtherGamesFolder,
  files,
  gameConfigs,
}: SettingsDialogProps) {
  const [section, setSection] = useState<SettingsSection>(initialSection);
  const [actionError, setActionError] = useState("");
  const [openingDolphin, setOpeningDolphin] = useState(false);
  const [openingClientData, setOpeningClientData] = useState(false);
  const [openingUserFolder, setOpeningUserFolder] = useState(false);
  const [selecting, setSelecting] = useState<SetupKind | "brawl-sd" | "other-games" | null>(null);
  const [brawlSdPath, setBrawlSdPath] = useState("");
  const [exportingLogs, setExportingLogs] = useState(false);
  const [exportLogsOpen, setExportLogsOpen] = useState(false);
  const { closing, finish } = useClosingTransition();
  const titleId = useId();
  const close = () => finish(onClose);

  const toggle = (label: string, key: ToggleSetting) => (
    <SettingsToggle label={label} checked={settings[key]} onChange={(checked) => onChange({ ...settings, [key]: checked })} />
  );

  async function configure() {
    setActionError("");
    setOpeningDolphin(true);
    try { await onConfigureDolphin(); }
    catch (reason) { setActionError(String(reason)); }
    finally { setOpeningDolphin(false); }
  }

  async function openUserFolder() {
    setActionError("");
    setOpeningUserFolder(true);
    try { await onOpenDolphinUserFolder(); }
    catch (reason) { setActionError(String(reason)); }
    finally { setOpeningUserFolder(false); }
  }

  async function openClientData() {
    setActionError("");
    setOpeningClientData(true);
    try { await onOpenClientDataFolder(); }
    catch (reason) { setActionError(String(reason)); }
    finally { setOpeningClientData(false); }
  }

  async function exportLogs(includeDolphinLogs: boolean) {
    setExportLogsOpen(false);
    setActionError("");
    setExportingLogs(true);
    try { await onExportLogs(includeDolphinLogs); }
    catch (reason) { setActionError(String(reason)); }
    finally { setExportingLogs(false); }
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

  useEffect(() => {
    if (section !== "game-files") return;
    let current = true;
    files.loadBrawlSd()
      .then((path) => { if (current) setBrawlSdPath(path ?? ""); })
      .catch((reason) => { if (current) setActionError(String(reason)); });
    return () => { current = false; };
  }, [section]);

  async function importBrawlSd() {
    setActionError("");
    setSelecting("brawl-sd");
    try {
      const installed = await files.selectBrawlSd();
      if (installed) setBrawlSdPath(installed);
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

  function addGameFile(path: string) {
    const alreadyAdded = settings.extraGameFiles.some((file) => file.toLocaleLowerCase() === path.toLocaleLowerCase());
    if (!alreadyAdded) onChange({ ...settings, extraGameFiles: [...settings.extraGameFiles, path] });
  }

  function removeGameFile(path: string) {
    onChange({ ...settings, extraGameFiles: settings.extraGameFiles.filter((candidate) => candidate !== path) });
  }

  function menuItem(item: SettingsSection, label: string, icon: IconName) {
    const active = section === item;
    return (
      <li className={active ? "active" : ""} key={item}>
        <a
          href={`#settings-${item}`}
          aria-current={active ? "page" : undefined}
          onClick={(event) => {
            event.preventDefault();
            setActionError("");
            setSection(item);
          }}
        >
          <Icon name={icon} className="settings-menu-icon" />
          <strong>{label}</strong>
        </a>
      </li>
    );
  }

  return (
    <Modal
      className="settings-modal"
      backdropClassName="settings-backdrop"
      closing={closing}
      labelledBy={titleId}
      trapFocus
      onCancel={close}
    >
      <ModalHeader title="Settings" titleId={titleId} onClose={close} closeLabel="Close settings" />
      <div className="settings-layout">
        <nav className="settings-menu" aria-label="Settings sections">
          <p className="settings-menu-heading">SETTINGS</p>
          <ul className="settings-menu-list">
            {settingsMenu.map(([item, label, icon]) => menuItem(item, label, icon))}
          </ul>
          <ul className="settings-menu-list settings-menu-profile">
            {menuItem("profile", "Profile", "user")}
          </ul>
        </nav>
        <section className="settings-page" key={section}>
          {section === "profile" ? (
            <ProfileSettings user={user} onUpdate={onUpdateProfile} onOpenGravatar={onOpenGravatar} onError={setActionError} />
          ) : section === "netplay" ? (
            <>
              <div><h3>Netplay</h3></div>
              {toggle("Save replays", "saveReplays")}
              {toggle("Enable in-game chat", "enableInGameChat")}
              {toggle("Discord Rich Presence", "enableDiscordRichPresence")}
              {toggle("Disable Music (Brawl/P+)", "disableProjectPlusMusic")}
            </>
          ) : section === "controllers" ? (
            <>
              <div><h3>Controllers</h3></div>
              <button className="settings-action" disabled={openingDolphin} onClick={() => void configure()}>
                <Icon name="dolphin" className="settings-action-icon" />
                <span><strong>{openingDolphin ? <>Opening<AnimatedDots /></> : "Configure Dolphin"}</strong></span>
                <Icon name="chevron-right" className="settings-action-arrow" />
              </button>
              <label className="settings-select">
                <span><strong>Controller type</strong></span>
                <span className="native-selector">
                  <select value={settings.controllerType} onChange={(event) => onChange({ ...settings, controllerType: event.target.value as ControllerType })}>
                    <option value="gamecube">GameCube</option>
                    <option value="wiimote">Wii Remote</option>
                  </select>
                  <Icon name="chevron-down" />
                </span>
              </label>
              <ControllerTagSettings user={user} settings={settings} onChange={onChange} />
            </>
          ) : section === "graphics" ? (
            <>
              <div><h3>Graphics</h3></div>
              {toggle("Start in full screen", "startFullscreen")}
              <label className="settings-select">
                <span><strong>Video backend</strong></span>
                <span className="native-selector">
                  <select value={settings.videoBackend} onChange={(event) => onChange({ ...settings, videoBackend: event.target.value as VideoBackend })}>
                    <option value="D3D">Direct3D 11</option>
                    <option value="D3D12">Direct3D 12</option>
                    <option value="Vulkan">Vulkan</option>
                    <option value="OGL">OpenGL</option>
                  </select>
                  <Icon name="chevron-down" />
                </span>
              </label>
              <label className="settings-select">
                <span><strong>Enhancements resolution</strong></span>
                <span className="native-selector">
                  <select value={settings.internalResolution} onChange={(event) => onChange({ ...settings, internalResolution: Number(event.target.value) })}>
                    {Array.from({ length: 12 }, (_, index) => index + 1).map((scale) => (
                      <option value={scale} key={scale}>{internalResolutionLabel(scale)}</option>
                    ))}
                  </select>
                  <Icon name="chevron-down" />
                </span>
              </label>
              <label className="settings-select">
                <span><strong>Aspect ratio</strong></span>
                <span className="native-selector">
                  <select value={settings.aspectRatio} onChange={(event) => onChange({ ...settings, aspectRatio: Number(event.target.value) as AspectRatio })}>
                    <option value={0}>Auto</option>
                    <option value={1}>16:9</option>
                    <option value={2}>4:3</option>
                    <option value={3}>Stretch</option>
                    <option value={4}>Brawl (19:15)</option>
                    <option value={5}>Brawl Widescreen (69:40)</option>
                  </select>
                  <Icon name="chevron-down" />
                </span>
              </label>
            </>
          ) : section === "game-files" ? (
            <>
              <div><h3>Game Files</h3></div>
              <SettingsPathRow
                label="Brawl ISO"
                path={settings.brawlIsoPath}
                placeholder="No Brawl ISO selected"
                busy={selecting === "brawl"}
                onChange={() => void selectGameFile("brawl")}
              />
              <SettingsPathRow
                label="Fresh Project+ SD card"
                path={settings.projectPlusSdPath}
                placeholder="No fresh Project+ SD card selected"
                busy={selecting === "project-plus"}
                onChange={() => void selectGameFile("project-plus")}
              />
              <SettingsPathRow
                label="Fresh Brawl SD card"
                path={brawlSdPath}
                placeholder="No Brawl SD card installed"
                busy={selecting === "brawl-sd"}
                onChange={() => void importBrawlSd()}
              />
              <SettingsPathRow
                label="Other games folder"
                path={settings.otherGamesPath}
                placeholder="No additional games folder selected"
                busy={selecting === "other-games"}
                onChange={() => void selectGamesFolder()}
              />
              {settings.extraGameFiles.length > 0 && (
                <div className="settings-file-row">
                  <strong>Added game discs</strong>
                  {settings.extraGameFiles.map((file) => (
                    <div className="settings-file-value" key={file}>
                      <span title={file}>{file}</span>
                      <button type="button" onClick={() => removeGameFile(file)}>Remove</button>
                    </div>
                  ))}
                </div>
              )}
            </>
          ) : section === "configs" ? (
            <GameConfigSettings
              catalog={gameConfigs.catalog}
              dolphinGames={gameConfigs.dolphinGames}
              callbacks={gameConfigs.callbacks}
              settings={settings}
              onAddGameFile={addGameFile}
            />
          ) : (
            <>
              <div><h3>Advanced</h3></div>
              {toggle("Enable Deep Logging", "enableDeepLogging")}
              {toggle("Enable Netplay Replays", "enableNetplayReplays")}
              {toggle("Enable Random Inputs", "enableRandomInputs")}
              {toggle("Remote RAM Match", "remoteRamMatch")}
              <button className="settings-action" disabled={openingUserFolder} onClick={() => void openUserFolder()}>
                <Icon name="folder" className="settings-action-icon" />
                <span>
                  <strong>{openingUserFolder ? <>Opening<AnimatedDots /></> : "Open Dolphin User Folder"}</strong>
                  <small>Dolphin's config files, logs and saves</small>
                </span>
                <Icon name="chevron-right" className="settings-action-arrow" />
              </button>
              <button className="settings-action" disabled={openingClientData} onClick={() => void openClientData()}>
                <Icon name="folder" className="settings-action-icon" />
                <span>
                  <strong>{openingClientData ? <>Opening<AnimatedDots /></> : "Open Launcher Data Folder"}</strong>
                  <small>Launcher settings and Brawlback replays</small>
                </span>
                <Icon name="chevron-right" className="settings-action-arrow" />
              </button>
              <button className="settings-action" disabled={exportingLogs} onClick={() => setExportLogsOpen(true)}>
                <Icon name="files" className="settings-action-icon" />
                <span>
                  <strong>{exportingLogs ? <>Exporting<AnimatedDots /></> : "Export Logs"}</strong>
                  <small>Save the client and Dolphin logs to one text file for bug reports</small>
                </span>
                <Icon name="chevron-right" className="settings-action-arrow" />
              </button>
              <div className="settings-debug-meta">
                <small>Client v{clientVersion}</small>
              </div>
            </>
          )}
          {exportLogsOpen && <ExportLogsDialog onConfirm={(includeDolphinLogs) => void exportLogs(includeDolphinLogs)} onClose={() => setExportLogsOpen(false)} />}
          {actionError && <p className="error">{actionError}</p>}
        </section>
      </div>
      <footer className="settings-footer">
        <button className="primary" onClick={close}>Done</button>
      </footer>
    </Modal>
  );
}

const controllerButtonActions: ReadonlyArray<readonly [BrawlControllerAction, string]> = [
  [0, "Attack"], [1, "Special"], [2, "Jump"], [3, "Shield"], [4, "Grab"],
  [10, "Up taunt"], [11, "Side taunt"], [12, "Down taunt"], [14, "None"],
];

const controllerCStickActions: ReadonlyArray<readonly [BrawlControllerAction, string]> = [
  [0, "Attack"], [1, "Special"], [2, "Jump"], [3, "Shield"], [4, "Grab"],
  [10, "Taunt"], [11, "Charge"], [12, "Tilt"], [5, "Smash"], [14, "None"],
];

type ControllerTagProfile = ClientSettings["controllerTagProfile"];
type ControllerBinding = keyof Pick<ControllerTagProfile, "l" | "r" | "z" | "tauntUp" | "tauntSide" | "tauntDown" | "a" | "b" | "cStick" | "y" | "x">;

const controllerBindings: ReadonlyArray<readonly [ControllerBinding, string]> = [
  ["l", "L"], ["r", "R"], ["z", "Z"], ["tauntUp", "Up taunt"],
  ["tauntSide", "Side taunt"], ["tauntDown", "Down taunt"], ["a", "A"],
  ["b", "B"], ["cStick", "C-stick"], ["y", "Y"], ["x", "X"],
];

interface ControllerTagSettingsProps {
  user: User;
  settings: ClientSettings;
  onChange: (settings: ClientSettings) => void;
}

function ControllerTagSettings({ user, settings, onChange }: ControllerTagSettingsProps) {
  const profile = settings.controllerTagProfile;
  const update = (changes: Partial<ControllerTagProfile>) => onChange({
    ...settings,
    controllerTagProfile: { ...profile, ...changes },
  });

  function enable(enabled: boolean) {
    update({ enabled, tag: profile.tag || normalizeBrawlTag(user.display_name || user.username) });
  }

  return (
    <div className="controller-tag-settings">
      <SettingsToggle label="Enable Custom Controller Tag" checked={profile.enabled} onChange={enable} />
      {profile.enabled && (
        <div className="controller-tag-editor">
          <label className="controller-tag-name">
            <span>Tag</span>
            <input value={profile.tag} maxLength={5} autoCapitalize="none" spellCheck={false} onChange={(event) => update({ tag: normalizeBrawlTag(event.target.value) })} />
          </label>
          <div className="controller-mapping-grid">
            {controllerBindings.map(([key, label]) => {
              const actions = key === "cStick" ? controllerCStickActions : controllerButtonActions;
              return (
                <label className="controller-mapping-row" key={key}>
                  <span>{label}</span>
                  <span className="native-selector">
                    <select value={profile[key]} onChange={(event) => update({ [key]: Number(event.target.value) as BrawlControllerAction })}>
                      {actions.map(([value, name]) => <option value={value} key={value}>{name}</option>)}
                    </select>
                    <Icon name="chevron-down" />
                  </span>
                </label>
              );
            })}
            <EnabledSelect label="Rumble" value={profile.rumble} onChange={(rumble) => update({ rumble })} />
            <EnabledSelect label="Tap jump" value={profile.tapJump} onChange={(tapJump) => update({ tapJump })} />
          </div>
        </div>
      )}
    </div>
  );
}

interface EnabledSelectProps {
  label: string;
  value: boolean;
  onChange: (value: boolean) => void;
}

function EnabledSelect({ label, value, onChange }: EnabledSelectProps) {
  return (
    <label className="controller-mapping-row">
      <span>{label}</span>
      <span className="native-selector">
        <select value={value ? "enabled" : "disabled"} onChange={(event) => onChange(event.target.value === "enabled")}>
          <option value="enabled">Enabled</option>
          <option value="disabled">Disabled</option>
        </select>
        <Icon name="chevron-down" />
      </span>
    </label>
  );
}

interface ProfileSettingsProps {
  user: User;
  onUpdate: (changes: ProfileChanges) => Promise<void>;
  onOpenGravatar: () => Promise<void>;
  onError: (error: string) => void;
}

function ProfileSettings({ user, onUpdate, onOpenGravatar, onError }: ProfileSettingsProps) {
  const [displayName, setDisplayName] = useState(user.display_name);
  const [countryCode, setCountryCode] = useState(user.country_code ?? "");
  const [saving, setSaving] = useState(false);
  const [saved, setSaved] = useState(false);
  const unchanged = displayName.trim() === user.display_name && countryCode === (user.country_code ?? "");

  useEffect(() => setDisplayName(user.display_name), [user.display_name]);
  useEffect(() => setCountryCode(user.country_code ?? ""), [user.country_code]);

  async function save() {
    setSaving(true);
    setSaved(false);
    onError("");
    try {
      const changes: ProfileChanges = {};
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

  return (
    <>
      <div className="settings-profile-heading">
        <button type="button" className="settings-profile-avatar-link" aria-label="Open Gravatar profile" title="Manage profile picture on Gravatar" onClick={() => void openGravatar()}>
          <UserAvatar user={user} className="settings-profile-avatar" />
        </button>
        <div><h3>Profile</h3></div>
      </div>
      <div className="settings-profile-fields">
        <label>
          Display name
          <input value={displayName} maxLength={32} onChange={(event) => { setDisplayName(event.target.value); setSaved(false); }} />
        </label>
        <label>
          Email
          <input type="email" value={user.email ?? ""} readOnly />
        </label>
        <label>
          Country
          <div className="native-selector">
            <select value={countryCode} onChange={(event) => { setCountryCode(event.target.value); setSaved(false); }}>
              <option value="">Not set</option>
              {countries.map((country) => <option value={country.code} key={country.code}>{country.name}</option>)}
            </select>
            <Icon name="chevron-down" />
          </div>
        </label>
      </div>
      <div className="settings-profile-save">
        <button className="primary" disabled={saving || !displayName.trim() || unchanged} onClick={() => void save()}>
          {saving ? <>Saving<AnimatedDots /></> : saved ? "Saved" : "Save profile"}
        </button>
      </div>
      <div className="settings-profile-theme"><ThemeToggle /></div>
    </>
  );
}

interface SettingsPathRowProps {
  label: string;
  path: string;
  placeholder: string;
  busy: boolean;
  onChange: () => void;
}

function SettingsPathRow({ label, path, placeholder, busy, onChange }: SettingsPathRowProps) {
  return (
    <div className="settings-file-row">
      <strong>{label}</strong>
      <div className="settings-file-value">
        <span title={path}>{path || placeholder}</span>
        <button type="button" disabled={busy} onClick={onChange}>
          {busy ? <>Selecting<AnimatedDots /></> : "Change"}
        </button>
      </div>
    </div>
  );
}
