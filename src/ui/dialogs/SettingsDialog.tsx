import { useEffect, useId, useRef, useState } from "react";
import type { DolphinGame, GameConfigCatalog, SetupKind } from "../../app-model";
import {
  ANTI_ALIASING_CHOICES,
  AUDIO_BACKEND_CHOICES,
  antiAliasingChoice,
  dolphinSettingLockReason,
  internalResolutionLabel,
  normalizeBrawlTag,
  ON_SCREEN_DISPLAY_TOGGLES,
  TEXTURE_FILTERING_CHOICES,
  textureFilteringChoice,
} from "../../app-model";
import type { AntiAliasing, AspectRatio, AudioBackend, BrawlControllerAction, ClientSettings, ControllerType, OnScreenDisplayToggle, ShaderCompilationMode, TextureFiltering, User, VideoBackend } from "../../types";
import { countries } from "../../countries";
import { GameConfigSettings, type GameConfigCallbacks } from "../GameConfigSettings";
import { Modal, ModalHeader, useClosingTransition } from "./ModalBase";
import type { SetupCallbacks } from "./SetupWizard";
import { AnimatedDots, Icon, SettingsToggle, ThemeToggle, UserAvatar, VolumeSlider, type IconName } from "../shared";

export type SettingsSection = "profile" | "netplay" | "controllers" | "graphics" | "on-screen-display" | "game-files" | "configs" | "debug";
type SettingsPane = "general" | "enhancements" | "advanced";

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
  onChange: (settings: ClientSettings) => void;
  onUpdateProfile: (changes: ProfileChanges) => Promise<void>;
  onOpenGravatar: () => Promise<void>;
  onClose: () => void;
  onConfigureDolphin: () => Promise<void>;
  dolphinConfigureOpen: boolean;
  dolphinGameRunning: boolean;
  onInternalResolutionChange: (scale: number) => Promise<void>;
  onStartFullscreenChange: (startFullscreen: boolean) => Promise<void>;
  onVideoBackendChange: (videoBackend: VideoBackend) => Promise<void>;
  onAspectRatioChange: (aspectRatio: AspectRatio) => Promise<void>;
  onShaderCompilationModeChange: (mode: ShaderCompilationMode) => Promise<void>;
  onWaitForShadersChange: (waitForShaders: boolean) => Promise<void>;
  onLoadCustomTexturesChange: (loadCustomTextures: boolean) => Promise<void>;
  onAntiAliasingChange: (antiAliasing: AntiAliasing) => Promise<void>;
  onTextureFilteringChange: (textureFiltering: TextureFiltering) => Promise<void>;
  onPostProcessingShaderChange: (shader: string) => Promise<void>;
  loadPostProcessingShaders: () => Promise<string[]>;
  onOnScreenDisplayChange: (toggle: OnScreenDisplayToggle, enabled: boolean) => Promise<void>;
  onVolumeChange: (volume: number) => Promise<void>;
  onAudioBackendChange: (audioBackend: AudioBackend) => Promise<void>;
  /** Refused while Dolphin is open. */
  onResetAllSettings: () => Promise<void>;
  onSelectOtherGamesFolder: () => Promise<string | null>;
  files: SetupCallbacks;
  gameConfigs: GameConfigSettingsProps;
}

type ToggleSetting = "saveReplays" | "disableProjectPlusMusic" | "enableDeepLogging" | "enableNetplayReplays" | "enableRandomInputs" | "remoteRamMatch";

const settingsMenu: ReadonlyArray<readonly [SettingsSection, string, IconName]> = [
  ["netplay", "Netplay", "gamepad"],
  ["controllers", "Controllers", "gamepad"],
  ["graphics", "Graphics", "display"],
  ["on-screen-display", "On-Screen Display", "overlay"],
  ["game-files", "Game Files", "files"],
  ["configs", "Configs", "play"],
  ["debug", "Debug", "debug"],
];

// Sections split into panes. Selecting the section opens its first pane and lists the rest under it.
const settingsPanes: Partial<Record<SettingsSection, ReadonlyArray<readonly [SettingsPane, string]>>> = {
  graphics: [
    ["general", "General"],
    ["enhancements", "Enhancements"],
    ["advanced", "Advanced"],
  ],
};

export function SettingsDialog({
  user,
  initialSection = "netplay",
  settings,
  onChange,
  onUpdateProfile,
  onOpenGravatar,
  onClose,
  onConfigureDolphin,
  dolphinConfigureOpen,
  dolphinGameRunning,
  onInternalResolutionChange,
  onStartFullscreenChange,
  onVideoBackendChange,
  onAspectRatioChange,
  onShaderCompilationModeChange,
  onWaitForShadersChange,
  onLoadCustomTexturesChange,
  onAntiAliasingChange,
  onTextureFilteringChange,
  onPostProcessingShaderChange,
  loadPostProcessingShaders,
  onOnScreenDisplayChange,
  onVolumeChange,
  onAudioBackendChange,
  onResetAllSettings,
  onSelectOtherGamesFolder,
  files,
  gameConfigs,
}: SettingsDialogProps) {
  const internalResolutionLock = dolphinSettingLockReason("internalResolution", { configureOpen: dolphinConfigureOpen, gameRunning: dolphinGameRunning });
  const startFullscreenLock = dolphinSettingLockReason("startFullscreen", { configureOpen: dolphinConfigureOpen, gameRunning: dolphinGameRunning });
  const videoBackendLock = dolphinSettingLockReason("videoBackend", { configureOpen: dolphinConfigureOpen, gameRunning: dolphinGameRunning });
  const aspectRatioLock = dolphinSettingLockReason("aspectRatio", { configureOpen: dolphinConfigureOpen, gameRunning: dolphinGameRunning });
  const shaderCompilationModeLock = dolphinSettingLockReason("shaderCompilationMode", { configureOpen: dolphinConfigureOpen, gameRunning: dolphinGameRunning });
  const waitForShadersLock = dolphinSettingLockReason("waitForShadersBeforeStarting", { configureOpen: dolphinConfigureOpen, gameRunning: dolphinGameRunning });
  // The controller type and tag share one lock, since Dolphin reads both when a game starts.
  const controllerLock = dolphinSettingLockReason("controllerType", { configureOpen: dolphinConfigureOpen, gameRunning: dolphinGameRunning });
  const loadCustomTexturesLock = dolphinSettingLockReason("loadCustomTextures", { configureOpen: dolphinConfigureOpen, gameRunning: dolphinGameRunning });
  const antiAliasingLock = dolphinSettingLockReason("antiAliasing", { configureOpen: dolphinConfigureOpen, gameRunning: dolphinGameRunning });
  const textureFilteringLock = dolphinSettingLockReason("textureFiltering", { configureOpen: dolphinConfigureOpen, gameRunning: dolphinGameRunning });
  const postProcessingLock = dolphinSettingLockReason("postProcessingShader", { configureOpen: dolphinConfigureOpen, gameRunning: dolphinGameRunning });
  const audioBackendLock = dolphinSettingLockReason("audioBackend", { configureOpen: dolphinConfigureOpen, gameRunning: dolphinGameRunning });
  // Reset writes every Dolphin-synced setting, so it waits until Dolphin is closed.
  const resetLock = dolphinConfigureOpen ? "Close Dolphin to reset settings"
    : dolphinGameRunning ? "Can't reset settings during a game" : "";
  const [confirmingReset, setConfirmingReset] = useState(false);
  const [resetting, setResetting] = useState(false);
  const [section, setSection] = useState<SettingsSection>(initialSection);
  const [pane, setPane] = useState<SettingsPane>("general");
  const [postProcessingShaders, setPostProcessingShaders] = useState<string[]>([]);
  const showingEnhancements = section === "graphics" && pane === "enhancements";

  // Reloaded each time the pane opens, since shaders can be added to Dolphin's folders at any time.
  // Read through a ref so a loader recreated on every render does not reload in a loop.
  const loadPostProcessingShadersRef = useRef(loadPostProcessingShaders);
  loadPostProcessingShadersRef.current = loadPostProcessingShaders;
  useEffect(() => {
    if (!showingEnhancements) return;
    let current = true;
    loadPostProcessingShadersRef.current()
      .then((shaders) => { if (current) setPostProcessingShaders(shaders); })
      .catch((reason) => { if (current) setActionError(String(reason)); });
    return () => { current = false; };
  }, [showingEnhancements]);
  const [actionError, setActionError] = useState("");
  const [openingDolphin, setOpeningDolphin] = useState(false);
  const [selecting, setSelecting] = useState<SetupKind | "other-games" | null>(null);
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

  async function changeInternalResolution(scale: number) {
    setActionError("");
    try { await onInternalResolutionChange(scale); }
    catch (reason) { setActionError(String(reason)); }
  }

  async function changeStartFullscreen(startFullscreen: boolean) {
    setActionError("");
    try { await onStartFullscreenChange(startFullscreen); }
    catch (reason) { setActionError(String(reason)); }
  }

  async function changeVideoBackend(videoBackend: VideoBackend) {
    setActionError("");
    try { await onVideoBackendChange(videoBackend); }
    catch (reason) { setActionError(String(reason)); }
  }

  async function changeAspectRatio(aspectRatio: AspectRatio) {
    setActionError("");
    try { await onAspectRatioChange(aspectRatio); }
    catch (reason) { setActionError(String(reason)); }
  }

  async function changeShaderCompilationMode(mode: ShaderCompilationMode) {
    setActionError("");
    try { await onShaderCompilationModeChange(mode); }
    catch (reason) { setActionError(String(reason)); }
  }

  async function changeWaitForShaders(waitForShaders: boolean) {
    setActionError("");
    try { await onWaitForShadersChange(waitForShaders); }
    catch (reason) { setActionError(String(reason)); }
  }

  async function changeLoadCustomTextures(loadCustomTextures: boolean) {
    setActionError("");
    try { await onLoadCustomTexturesChange(loadCustomTextures); }
    catch (reason) { setActionError(String(reason)); }
  }

  async function changeVolume(volume: number) {
    setActionError("");
    try { await onVolumeChange(volume); }
    catch (reason) { setActionError(String(reason)); throw reason; }
  }

  async function changeAudioBackend(audioBackend: AudioBackend) {
    setActionError("");
    try { await onAudioBackendChange(audioBackend); }
    catch (reason) { setActionError(String(reason)); }
  }

  async function resetAll() {
    setActionError("");
    setResetting(true);
    try { await onResetAllSettings(); }
    catch (reason) { setActionError(String(reason)); }
    finally {
      setResetting(false);
      setConfirmingReset(false);
    }
  }

  async function changeOnScreenDisplay(toggle: OnScreenDisplayToggle, enabled: boolean) {
    setActionError("");
    try { await onOnScreenDisplayChange(toggle, enabled); }
    catch (reason) { setActionError(String(reason)); }
  }

  async function changeAntiAliasing(antiAliasing: AntiAliasing) {
    setActionError("");
    try { await onAntiAliasingChange(antiAliasing); }
    catch (reason) { setActionError(String(reason)); }
  }

  async function changeTextureFiltering(textureFiltering: TextureFiltering) {
    setActionError("");
    try { await onTextureFilteringChange(textureFiltering); }
    catch (reason) { setActionError(String(reason)); }
  }

  async function changePostProcessingShader(shader: string) {
    setActionError("");
    try { await onPostProcessingShaderChange(shader); }
    catch (reason) { setActionError(String(reason)); }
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

  function addGameFile(path: string) {
    const alreadyAdded = settings.extraGameFiles.some((file) => file.toLocaleLowerCase() === path.toLocaleLowerCase());
    if (!alreadyAdded) onChange({ ...settings, extraGameFiles: [...settings.extraGameFiles, path] });
  }

  function removeGameFile(path: string) {
    onChange({ ...settings, extraGameFiles: settings.extraGameFiles.filter((candidate) => candidate !== path) });
  }

  function menuItem(item: SettingsSection, label: string, icon: IconName) {
    const active = section === item;
    const panes = settingsPanes[item];
    if (!panes) {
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
      <li className={active ? "open" : ""} key={item}>
        <a
          href={`#settings-${item}`}
          aria-expanded={active}
          onClick={(event) => {
            event.preventDefault();
            setActionError("");
            setSection(item);
            setPane(panes[0][0]);
          }}
        >
          <Icon name={icon} className="settings-menu-icon" />
          <strong>{label}</strong>
          <Icon name="chevron-down" className="settings-menu-caret" />
        </a>
        {active && (
          <ul className="settings-submenu">
            {panes.map(([paneItem, paneLabel]) => (
              <li className={pane === paneItem ? "active" : ""} key={paneItem}>
                <a
                  href={`#settings-${item}-${paneItem}`}
                  aria-current={pane === paneItem ? "page" : undefined}
                  onClick={(event) => {
                    event.preventDefault();
                    setActionError("");
                    setPane(paneItem);
                  }}
                >
                  {paneLabel}
                </a>
              </li>
            ))}
          </ul>
        )}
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
        <section className="settings-page" key={settingsPanes[section] ? `${section}-${pane}` : section}>
          {section === "profile" ? (
            <ProfileSettings user={user} onUpdate={onUpdateProfile} onOpenGravatar={onOpenGravatar} onError={setActionError} />
          ) : section === "netplay" ? (
            <>
              <div><h3>Netplay</h3></div>
              <button className="settings-action" disabled={openingDolphin} onClick={() => void configure()}>
                <Icon name="settings" className="settings-action-icon" />
                <span><strong>{openingDolphin ? <>Opening<AnimatedDots /></> : "Configure Dolphin"}</strong></span>
                <Icon name="chevron-right" className="settings-action-arrow" />
              </button>
              {toggle("Save replays", "saveReplays")}
              {toggle("Disable Music (Brawl/P+)", "disableProjectPlusMusic")}
              {toggle("Enable Deep Logging", "enableDeepLogging")}
              <label className="settings-select">
                <span>
                  <strong>Audio backend</strong>
                  {audioBackendLock && <small>{audioBackendLock}</small>}
                </span>
                <span className="native-selector">
                  <select value={settings.audioBackend} disabled={Boolean(audioBackendLock)} onChange={(event) => void changeAudioBackend(event.target.value as AudioBackend)}>
                    {AUDIO_BACKEND_CHOICES.map(([backend, label]) => <option value={backend} key={backend}>{label}</option>)}
                  </select>
                  <Icon name="chevron-down" />
                </span>
              </label>
              <div className="settings-select settings-volume">
                <span><strong>Volume</strong></span>
                <VolumeSlider value={settings.volume} onCommit={changeVolume} />
              </div>
            </>
          ) : section === "controllers" ? (
            <>
              <div><h3>Controllers</h3></div>
              <label className="settings-select">
                <span>
                  <strong>Controller type</strong>
                  {controllerLock && <small>{controllerLock}</small>}
                </span>
                <span className="native-selector">
                  <select value={settings.controllerType} disabled={Boolean(controllerLock)}
                    onChange = {
                        (event) => onChange(
                          { ...settings, controllerType: event.target.value as ControllerType }
                        )
                      }>
                    <option value="gamecube">GameCube</option>
                    <option value="wiimote">Wii Remote</option>
                  </select>
                  <Icon name="chevron-down" />
                </span>
              </label>
              <ControllerTagSettings user={user} settings={settings} lockReason={controllerLock} onChange={onChange} />
            </>
          ) : section === "graphics" && pane === "enhancements" ? (
            <>
              <div><h3>Enhancements</h3></div>
              <label className="settings-select">
                <span>
                  <strong>Internal resolution</strong>
                  {internalResolutionLock && <small>{internalResolutionLock}</small>}
                </span>
                <span className="native-selector">
                  <select value={settings.internalResolution} disabled={Boolean(internalResolutionLock)} onChange={(event) => void changeInternalResolution(Number(event.target.value))}>
                    {Array.from({ length: 13 }, (_, scale) => scale).map((scale) => (
                      <option value={scale} key={scale}>{internalResolutionLabel(scale)}</option>
                    ))}
                  </select>
                  <Icon name="chevron-down" />
                </span>
              </label>
              <label className="settings-select">
                <span>
                  <strong>Anti-aliasing</strong>
                  {antiAliasingLock && <small>{antiAliasingLock}</small>}
                </span>
                <span className="native-selector">
                  <select value={antiAliasingChoice(settings.antiAliasing)} disabled={Boolean(antiAliasingLock)} onChange={(event) => void changeAntiAliasing(ANTI_ALIASING_CHOICES[Number(event.target.value)][0])}>
                    {ANTI_ALIASING_CHOICES.map(([, label], index) => <option value={index} key={label}>{label}</option>)}
                  </select>
                  <Icon name="chevron-down" />
                </span>
              </label>
              <label className="settings-select">
                <span>
                  <strong>Texture filtering</strong>
                  {textureFilteringLock && <small>{textureFilteringLock}</small>}
                </span>
                <span className="native-selector">
                  <select value={textureFilteringChoice(settings.textureFiltering)} disabled={Boolean(textureFilteringLock)} onChange={(event) => void changeTextureFiltering(TEXTURE_FILTERING_CHOICES[Number(event.target.value)][0])}>
                    {TEXTURE_FILTERING_CHOICES.map(([, label], index) => <option value={index} key={label}>{label}</option>)}
                  </select>
                  <Icon name="chevron-down" />
                </span>
              </label>
              <label className="settings-select">
                <span>
                  <strong>Post-processing effect</strong>
                  {postProcessingLock && <small>{postProcessingLock}</small>}
                </span>
                <span className="native-selector">
                  <select value={settings.postProcessingShader} disabled={Boolean(postProcessingLock)} onChange={(event) => void changePostProcessingShader(event.target.value)}>
                    <option value="">None</option>
                    {/* Kept while the list loads, or if its file has since been removed. */}
                    {settings.postProcessingShader && !postProcessingShaders.includes(settings.postProcessingShader) && (
                      <option value={settings.postProcessingShader}>{settings.postProcessingShader}</option>
                    )}
                    {postProcessingShaders.map((shader) => <option value={shader} key={shader}>{shader}</option>)}
                  </select>
                  <Icon name="chevron-down" />
                </span>
              </label>
            </>
          ) : section === "graphics" && pane === "advanced" ? (
            <>
              <div><h3>Advanced</h3></div>
              <SettingsToggle label="Load custom textures" description={loadCustomTexturesLock} checked={settings.loadCustomTextures} disabled={Boolean(loadCustomTexturesLock)} onChange={(checked) => void changeLoadCustomTextures(checked)} />
            </>
          ) : section === "on-screen-display" ? (
            <>
              <div><h3>On-Screen Display</h3></div>
              {ON_SCREEN_DISPLAY_TOGGLES.map(([toggle, label]) => {
                const lock = dolphinSettingLockReason(toggle, {
                  configureOpen: dolphinConfigureOpen,
                  gameRunning: dolphinGameRunning
                });
                return <SettingsToggle
                  key={toggle}
                  label={label}
                  description={lock}
                  checked={settings[toggle]}
                  disabled={Boolean(lock)}
                  onChange={(checked) => void changeOnScreenDisplay(toggle, checked)} />;
              })}
            </>
          ) : section === "graphics" ? (
            <>
              <div><h3>General</h3></div>
              <SettingsToggle label="Start in full screen" description={startFullscreenLock} checked={settings.startFullscreen} disabled={Boolean(startFullscreenLock)} onChange={(checked) => void changeStartFullscreen(checked)} />
              <label className="settings-select">
                <span>
                  <strong>Video backend</strong>
                  {videoBackendLock && <small>{videoBackendLock}</small>}
                </span>
                <span className="native-selector">
                  <select value={settings.videoBackend} disabled={Boolean(videoBackendLock)} onChange={(event) => void changeVideoBackend(event.target.value as VideoBackend)}>
                    <option value="D3D">Direct3D 11</option>
                    <option value="D3D12">Direct3D 12</option>
                    <option value="Vulkan">Vulkan</option>
                    <option value="OGL">OpenGL</option>
                  </select>
                  <Icon name="chevron-down" />
                </span>
              </label>
              <label className="settings-select">
                <span>
                  <strong>Aspect ratio</strong>
                  {aspectRatioLock && <small>{aspectRatioLock}</small>}
                </span>
                <span className="native-selector">
                  <select value={settings.aspectRatio} disabled={Boolean(aspectRatioLock)} onChange={(event) => void changeAspectRatio(Number(event.target.value) as AspectRatio)}>
                    <option value={0}>Auto</option>
                    <option value={1}>16:9</option>
                    <option value={2}>4:3</option>
                    <option value={3}>Stretch</option>
                    <option value={4}>Project+ (19:15)</option>
                    <option value={5}>Project+ Widescreen (69:40)</option>
                  </select>
                  <Icon name="chevron-down" />
                </span>
              </label>
              <label className="settings-select">
                <span>
                  <strong>Shaders</strong>
                  {shaderCompilationModeLock && <small>{shaderCompilationModeLock}</small>}
                </span>
                <span className="native-selector">
                  <select value={settings.shaderCompilationMode} disabled={Boolean(shaderCompilationModeLock)} onChange={(event) => void changeShaderCompilationMode(Number(event.target.value) as ShaderCompilationMode)}>
                    <option value={0}>Specialized</option>
                    <option value={1}>Exclusive Ubershaders</option>
                    <option value={2}>Hybrid Ubershaders</option>
                    <option value={3}>Skip Drawing</option>
                  </select>
                  <Icon name="chevron-down" />
                </span>
              </label>
              <SettingsToggle label="Compile shaders before starting" description={waitForShadersLock} checked={settings.waitForShadersBeforeStarting} disabled={Boolean(waitForShadersLock)} onChange={(checked) => void changeWaitForShaders(checked)} />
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
                label="Project+ SD card"
                path={settings.projectPlusSdPath}
                placeholder="No Project+ SD card selected"
                busy={selecting === "project-plus"}
                onChange={() => void selectGameFile("project-plus")}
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
              <div><h3>Debug</h3></div>
              {toggle("Enable Netplay Replays", "enableNetplayReplays")}
              {toggle("Enable Random Inputs", "enableRandomInputs")}
              {toggle("Remote RAM Match", "remoteRamMatch")}
              <div className="settings-select settings-reset">
                <span>
                  <strong>Reset all settings</strong>
                  <small>{resetLock || (confirmingReset ? "Reset every setting to its default?" : "Keeps your game files and folders")}</small>
                </span>
                {confirmingReset && !resetLock ? (
                  <span className="settings-reset-actions">
                    <button type="button" className="text-button" disabled={resetting} onClick={() => setConfirmingReset(false)}>Cancel</button>
                    <button type="button" className="danger" disabled={resetting} onClick={() => void resetAll()}>
                      {resetting ? <>Resetting<AnimatedDots /></> : "Reset"}
                    </button>
                  </span>
                ) : (
                  <button type="button" className="danger" disabled={Boolean(resetLock)} onClick={() => setConfirmingReset(true)}>Reset</button>
                )}
              </div>
            </>
          )}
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
  /** Why the tag cannot be changed right now, or "" when it can. */
  lockReason: string;
  onChange: (settings: ClientSettings) => void;
}

function ControllerTagSettings({ user, settings, lockReason, onChange }: ControllerTagSettingsProps) {
  const profile = settings.controllerTagProfile;
  // Wii Remotes map their buttons differently, which the tag's layout does not cover. The saved tag
  // is kept for when the player switches back to GameCube.
  const wiimote = settings.controllerType === "wiimote";
  const enabled = profile.enabled && !wiimote;
  const update = (changes: Partial<ControllerTagProfile>) => onChange({
    ...settings,
    controllerTagProfile: { ...profile, ...changes },
  });

  function enable(checked: boolean) {
    update({ enabled: checked, tag: profile.tag || normalizeBrawlTag(user.display_name || user.username) });
  }

  return (
    <div className="controller-tag-settings">
      <SettingsToggle
        label="Enable Custom Controller Tag"
        description={wiimote ? "Not available with a Wii Remote" : lockReason}
        checked={enabled}
        disabled={wiimote || Boolean(lockReason)}
        onChange={enable}
      />
      {enabled && (
        <fieldset className="controller-tag-editor" disabled={Boolean(lockReason)}>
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
            <MappingToggle label="Rumble" checked={profile.rumble} onChange={(rumble) => update({ rumble })} />
            <MappingToggle label="Tap jump" checked={profile.tapJump} onChange={(tapJump) => update({ tapJump })} />
          </div>
        </fieldset>
      )}
    </div>
  );
}

interface MappingToggleProps {
  label: string;
  checked: boolean;
  onChange: (checked: boolean) => void;
}

/** A switch sized to sit in the mapping grid beside the button selects. */
function MappingToggle({ label, checked, onChange }: MappingToggleProps) {
  return (
    <label className="controller-mapping-row controller-mapping-toggle">
      <span>{label}</span>
      <input type="checkbox" checked={checked} onChange={(event) => onChange(event.target.checked)} />
      <span className="settings-toggle-track" aria-hidden="true"><span /></span>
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
