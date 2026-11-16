import { useEffect, useMemo, useRef, useState, type CSSProperties, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { useModalDialog } from "./dialogs/useModalDialog";
import { gameConfigTypeLabels, gameName, type GameConfigType, type GameId, type GameOption } from "../app-model";
import type { User } from "../types";
import WifiIcon from "../assets/wifi-icon.svg?react";
import EthernetIcon from "../assets/ethernet-icon.svg?react";

const stockIconModules = import.meta.glob("../assets/stock-icons/*.png", {
  eager: true,
  query: "?url",
  import: "default",
}) as Record<string, string>;
const stockIcons = Object.fromEntries(Object.entries(stockIconModules).map(([path, url]) => [path.slice(path.lastIndexOf("/") + 1, -4), url]));
const stockIconAliases: Record<string, string> = {
  "King Dedede": "DeDeDe",
  "R.O.B.": "ROB",
};

export function stockIcon(character: string): string | undefined {
  return stockIcons[stockIconAliases[character] ?? character];
}

export type IconName =
  | "alert"
  | "check"
  | "chevron-down"
  | "chevron-right"
  | "close"
  | "copy"
  | "debug"
  | "display"
  | "files"
  | "folder"
  | "gamepad"
  | "globe"
  | "lock"
  | "overlay"
  | "play"
  | "plus"
  | "search"
  | "settings"
  | "user"
  | "volume"
  | "volume-off";

export function Icon({ name, className }: { name: IconName; className?: string }) {
  const paths: Record<IconName, React.ReactNode> = {
    alert: <><path d="M12 3 2.8 19h18.4L12 3Z"/><path d="M12 8v5"/><path d="M12 16.5h.01"/></>,
    check: <path d="m5 12 4 4L19 6"/>,
    "chevron-down": <path d="m6 9 6 6 6-6"/>,
    "chevron-right": <path d="m9 6 6 6-6 6"/>,
    close: <path d="M6 6l12 12M18 6 6 18"/>,
    copy: <><rect x="9" y="9" width="11" height="11" rx="1"/><path d="M15 9V5a1 1 0 0 0-1-1H5a1 1 0 0 0-1 1v9a1 1 0 0 0 1 1h4"/></>,
    debug: <><path d="M9 9h6v8a3 3 0 0 1-6 0V9Z"/><path d="M10 9V7a2 2 0 0 1 4 0v2M6 13h3M15 13h3M7 8l2 2M17 8l-2 2M7 18l2-2M17 18l-2-2"/></>,
    display: <><rect x="3" y="4" width="18" height="13" rx="1"/><path d="M8 21h8M12 17v4"/></>,
    files: <><path d="M7 3h7l4 4v14H7z"/><path d="M14 3v5h5"/><path d="M4 7v14h10"/></>,
    folder: <path d="M3 6h7l2 2h9v11H3z"/>,
    gamepad: <><path d="M7 8h10a4 4 0 0 1 3.8 5.2l-1.1 3.4a2.5 2.5 0 0 1-4.1 1l-1.7-1.6h-3.8l-1.7 1.6a2.5 2.5 0 0 1-4.1-1l-1.1-3.4A4 4 0 0 1 7 8Z"/><path d="M7 12v4M5 14h4M16.5 12.5h.01M18.5 14.5h.01"/></>,
    globe: <><circle cx="12" cy="12" r="9"/><path d="M3 12h18"/><path d="M12 3a14 14 0 0 1 0 18 14 14 0 0 1 0-18Z"/></>,
    lock: <><rect x="5" y="10" width="14" height="10"/><path d="M8 10V7a4 4 0 0 1 8 0v3"/></>,
    overlay: <><rect x="3" y="4" width="18" height="16" rx="1"/><path d="M6 8h5M6 11h3"/></>,
    play: <path d="m9 6 9 6-9 6V6Z"/>,
    plus: <path d="M12 5v14M5 12h14"/>,
    search: <><circle cx="11" cy="11" r="6"/><path d="m16 16 4 4"/></>,
    settings: <><circle cx="12" cy="12" r="3"/><path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 .6 1.65 1.65 0 0 0-.4 1.08V21a2 2 0 1 1-4 0v-.09a1.65 1.65 0 0 0-1.08-1.5 1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09a1.65 1.65 0 0 0 1.5-1.08 1.65 1.65 0 0 0-.33-1.82l-.06-.06A2 2 0 1 1 7.03 4.3l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.5 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9c.25.61.84 1 1.5 1H21a2 2 0 1 1 0 4h-.09c-.66 0-1.25.39-1.5 1Z"/></>,
    user: <><circle cx="12" cy="8" r="4"/><path d="M4 21a8 8 0 0 1 16 0"/></>,
    volume: <><path d="M4 9h4l5-4v14l-5-4H4z"/><path d="M16.5 9a4 4 0 0 1 0 6M19 6.5a7.5 7.5 0 0 1 0 11"/></>,
    "volume-off": <><path d="M4 9h4l5-4v14l-5-4H4z"/><path d="m17 10 4 4M21 10l-4 4"/></>,
  };

  return <svg className={className} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.75" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">{paths[name]}</svg>;
}

interface VolumeSliderProps {
  value: number;
  /** Applies the volume. Called at most every 120 ms while dragging, then once on release. */
  onCommit: (volume: number) => Promise<void>;
  autoFocus?: boolean;
}

/** Dolphin's 0 to 100 percent volume. Shows the dragged value until release, so a slower report of
 * an earlier value cannot pull the thumb back. */
export function VolumeSlider({ value, onCommit, autoFocus }: VolumeSliderProps) {
  const [draft, setDraft] = useState<number | null>(null);
  const timer = useRef<number | undefined>(undefined);
  const shown = draft ?? value;
  function commit(volume: number) {
    window.clearTimeout(timer.current);
    timer.current = undefined;
    void onCommit(volume).catch(() => setDraft(null));
  }
  return <span className="volume-slider">
    <input
      type="range"
      min={0}
      max={100}
      step={1}
      value={shown}
      autoFocus={autoFocus}
      aria-label="Volume"
      aria-valuetext={`${shown}%`}
      style={{ "--volume": `${shown}%` } as CSSProperties}
      onChange={(event) => {
        const volume = Number(event.target.value);
        setDraft(volume);
        window.clearTimeout(timer.current);
        timer.current = window.setTimeout(() => commit(volume), 120);
      }}
      onPointerUp={() => { if (draft !== null) commit(draft); }}
      onBlur={() => setDraft(null)}
    />
    <output>{shown}%</output>
  </span>;
}

export function AnimatedDots() {
  return <span className="animated-dots" aria-label="loading"><span>.</span><span>.</span><span>.</span></span>;
}

export function UserAvatar({ user, className = "player-avatar", children }: { user: User; className?: string; children?: React.ReactNode }) {
  const [failed, setFailed] = useState(false);
  useEffect(() => setFailed(false), [user.avatar_url]);
  return <div className={className}>
    {user.avatar_url && !failed
      ? <img src={user.avatar_url} alt="" referrerPolicy="no-referrer" onError={() => setFailed(true)} />
      : <span aria-hidden="true">{user.display_name.slice(0, 1).toUpperCase()}</span>}
    {children}
  </div>;
}

export function CountryFlag({ code }: { code?: string }) {
  const normalizedCode = code?.trim().toLowerCase();
  if (!normalizedCode || !/^[a-z]{2}$/.test(normalizedCode)) return null;
  return <span className={`country-flag fi fi-${normalizedCode}`} aria-label={code} role="img" />;
}

export interface SettingsToggleProps {
  label: string;
  description?: string;
  checked: boolean;
  disabled?: boolean;
  onChange: (checked: boolean) => void;
}

export function SettingsToggle({ label, description, checked, disabled = false, onChange }: SettingsToggleProps) {
  return (
    <label className="settings-toggle">
      <span>
        <strong>{label}</strong>
        {description && <small>{description}</small>}
      </span>
      <input type="checkbox" checked={checked} disabled={disabled} onChange = {
        (event) => onChange(event.target.checked)
      } />
      <span className="settings-toggle-track" aria-hidden="true"><span /></span>
    </label>
  );
}

type ConnectionType = "wifi" | "ethernet" | null | undefined;

export function ConnectionIcon({ type }: { type: ConnectionType }) {
  if (!type) return null;
  const IconComponent = type === "wifi" ? WifiIcon : EthernetIcon;
  const label = type === "wifi" ? "Wi-Fi" : "Ethernet";
  return (
    <span className={`connection-icon connection-icon-${type}`} title={label} role="img" aria-label={`${label} connection`} ><IconComponent aria-hidden="true" focusable="false" /></span>
  );
}

export function LatencyOverrideControls({ enabled, delay, rollback, disabled = false, onEnabledChange, onDelayChange, onRollbackChange }: { enabled: boolean; delay: number; rollback: number; disabled?: boolean; onEnabledChange: (enabled: boolean) => void; onDelayChange: (delay: number) => void; onRollbackChange: (rollback: number) => void }) {
  return <div className="latency-override-row" aria-disabled={disabled}>
    <label className="settings-toggle latency-override-toggle"><span>Override</span><input type="checkbox" checked={enabled} disabled={disabled} onChange={(event) => onEnabledChange(event.target.checked)} /><span className="settings-toggle-track" aria-hidden="true"><span /></span></label>
    <label>Delay<div className="native-selector"><select disabled={disabled || !enabled} value={delay} onChange={(event) => onDelayChange(Number(event.target.value))}>{Array.from({ length: 11 }, (_, frames) => <option value={frames} key={frames}>{frames}f</option>)}</select><Icon name="chevron-down" /></div></label>
    <label>Rollback<div className="native-selector"><select disabled={disabled || !enabled} value={rollback} onChange={(event) => onRollbackChange(Number(event.target.value))}>{Array.from({ length: 10 }, (_, index) => index + 1).map((frames) => <option value={frames} key={frames}>{frames}f</option>)}</select><Icon name="chevron-down" /></div></label>
  </div>;
}

const gameCategoryTabs: ReadonlyArray<readonly [GameConfigType, string]> = [["brawl_mod", "Brawl mods"], ["game", "Games"]];

export function GameSelector({ value, onChange, disabled = false, isAvailable = () => true, options = [] }: { value: GameId; onChange: (game: GameId) => void; disabled?: boolean; isAvailable?: (game: GameId) => boolean; options?: ReadonlyArray<GameOption> }) {
  const [open, setOpen] = useState(false);
  // Opened from a focus-trapping dialog, the picker must be a modal too, or it would sit behind
  // that dialog's top layer and be inert.
  const [nested, setNested] = useState(false);
  const trigger = useRef<HTMLButtonElement>(null);
  const pickerDialog = useRef<HTMLDialogElement>(null);
  useModalDialog(pickerDialog, open && nested, () => setOpen(false));
  const [query, setQuery] = useState("");
  // Brawl mods are what most players queue for; the choice is kept while this selector is shown.
  const [category, setCategory] = useState<GameConfigType>("brawl_mod");
  const selected = options.find((game) => game.id === value) ?? options[0];
  const categorized = options.some((game) => game.category);
  const matchingOptions = useMemo(() => {
    const normalizedQuery = query.trim().toLocaleLowerCase();
    if (!normalizedQuery) return options;
    return options.filter((game) => `${game.name} ${game.id}`.toLocaleLowerCase().includes(normalizedQuery));
  }, [options, query]);
  const matchCount = (type: GameConfigType) => matchingOptions.filter((game) => (game.category ?? "game") === type).length;
  const filteredOptions = categorized
    ? matchingOptions.filter((game) => (game.category ?? "game") === category)
    : matchingOptions;
  const otherCategory = gameCategoryTabs.find(([type]) => type !== category)!;

  useEffect(() => {
    if (!open || nested) return;
    const closeOnEscape = (event: KeyboardEvent) => {
      if (event.key === "Escape") setOpen(false);
    };
    window.addEventListener("keydown", closeOnEscape);
    return () => window.removeEventListener("keydown", closeOnEscape);
  }, [open, nested]);

  function openPicker() {
    setQuery("");
    setNested(Boolean(trigger.current?.closest("dialog:modal")));
    setOpen(true);
  }

  function backdrop(children: ReactNode) {
    const props = {
      className: "modal-backdrop game-picker-backdrop",
      onPointerDown: (event: React.PointerEvent) => {
        if (event.target === event.currentTarget) setOpen(false);
      },
    };
    return nested ? (
      <dialog ref={pickerDialog} {...props}>
        {children}
      </dialog>
    ) : (
      <div {...props}>{children}</div>
    );
  }

  function choose(game: GameId) {
    onChange(game);
    setOpen(false);
  }

  return <div className="game-selector">
    <button ref={trigger} type="button" className="game-selector-trigger" disabled={disabled} aria-haspopup="dialog" aria-expanded={open} onClick={openPicker}>
      <span className="game-selector-current">{selected?.bannerDataUrl && <img src={selected.bannerDataUrl} alt="" />}<span className="game-selector-title">{selected?.name ?? value}</span></span><Icon name="chevron-right" />
    </button>
    {open && createPortal(backdrop(
      <section className="modal game-picker-dialog" role="dialog" aria-modal="true" aria-labelledby="game-picker-title">
        <header><h2 id="game-picker-title">Choose a game</h2><button type="button" className="modal-close" onClick={() => setOpen(false)} aria-label="Close game picker"><Icon name="close" /></button></header>
        <div className="game-picker-controls">
          <div className="game-picker-search">
            <Icon name="search" />
            <input autoFocus data-autofocus value={query} onChange={
                (event) => setQuery(event.target.value)
              }
              placeholder="Search games" aria-label="Search games" />
          </div>
          {categorized && <div className="game-picker-filter" role="tablist" aria-label="Game type">
            {gameCategoryTabs.map(([type, label]) => <button type="button" role="tab" aria-selected={category === type} key={type} onClick={() => setCategory(type)}>
              {label}<span className="game-picker-count">{matchCount(type)}</span>
            </button>)}
          </div>}
        </div>
        <div className="game-picker-list" role="listbox" aria-label={categorized ? gameCategoryTabs.find(([type]) => type === category)![1] : "Games"}>
          {filteredOptions.length === 0 && <p className="game-picker-empty">
            {categorized ? `No matching ${gameCategoryTabs.find(([type]) => type === category)![1].toLocaleLowerCase()}` : "No matching games"}
            {categorized && matchCount(otherCategory[0]) > 0 && <button type="button" className="text-button" onClick={() => setCategory(otherCategory[0])}>Show {matchCount(otherCategory[0])} in {otherCategory[1]}</button>}
          </p>}
          {filteredOptions.map((game) => <button type="button" role="option" aria-selected={game.id === value} disabled={!isAvailable(game.id)} key={game.id} onClick={() => choose(game.id)}>
            <span className="game-picker-entry">{game.bannerDataUrl ? <img src={game.bannerDataUrl} alt="" /> : <span className="game-banner-placeholder" aria-hidden="true" />}<span><strong>{gameName(game.id, options)}</strong><small>{game.category ? `${gameConfigTypeLabels[game.category]} · ${game.id}` : game.id}</small></span></span>
            {!isAvailable(game.id) ? <span className="game-selector-lock">Setup required</span> : game.id === value && <Icon name="check" className="game-selector-check" />}
          </button>)}
        </div>
      </section>
    ), document.body)}
  </div>;
}

export function ErrorToast({ message, onDismiss }: { message: string; onDismiss: () => void }) {
  if (!message) return null;
  return <div className="app-toast" role="alert">
    <span className="app-toast-icon"><Icon name="alert" /></span>
    <span>{message}</span>
    <button type="button" onClick={onDismiss} aria-label="Dismiss message"><Icon name="close" /></button>
  </div>;
}

type Theme = "system" | "dark" | "blurple" | "light" | "highContrast";

const validThemes: Theme[] = [
  "system",
  "dark",
  "blurple",
  "light",
  "highContrast",
];

export function ThemeToggle() {
  const [theme, setTheme] = useState<Theme>(() => {
    const savedTheme = localStorage.getItem("brawlback-theme");

    return savedTheme && validThemes.includes(savedTheme as Theme)
      ? (savedTheme as Theme)
      : "system";
  });

  useEffect(() => {
    const media = window.matchMedia("(prefers-color-scheme: dark)");

    const applyTheme = () => {
      const resolvedTheme =
        theme === "system"
          ? media.matches
            ? "dark"
            : "light"
          : theme;

      document.documentElement.dataset.theme = resolvedTheme;
      document.documentElement.style.colorScheme =
        resolvedTheme === "light" ? "light" : "dark";
    };

    localStorage.setItem("brawlback-theme", theme);

    applyTheme();

    media.addEventListener("change", applyTheme);

    return () => {
      media.removeEventListener("change", applyTheme);
    };
  }, [theme]);

  return (
    <label className="settings-theme-select">
      <span>Theme</span>
      <select
        value={theme}
        onChange={(event) => setTheme(event.target.value as Theme)}
        aria-label="Choose color theme"
      >
        <option value="system">System</option>
        <option value="dark">Dark</option>
        <option value="blurple">Blurple</option>
        <option value="light">Light</option>
        <option value="highContrast">High Contrast</option>
      </select>
    </label>
  );
}