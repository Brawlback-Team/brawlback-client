import { useEffect, useMemo, useState } from "react";
import { createPortal } from "react-dom";
import { gameName, games, type GameId, type GameOption } from "../app-model";
import type { LatencyMode } from "../types";
import type { User } from "../types";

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

import type { MaterialSymbol } from "material-symbols";

export type IconName = MaterialSymbol | (string & {});

export function Icon({
  name,
  className,
  fill = true,
  style,
}: {
  name: IconName;
  className?: string;
  fill?: boolean;
  style?: React.CSSProperties;
}) {
  return (
    <span
      className={`icon material-symbols-sharp${fill ? " filled" : " outline"}${className ? ` ${className}` : ""}`}
      style={style}
      aria-hidden="true"
    >
      {name}
    </span>
  );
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

export function LatencySelector({ value, onChange, disabled = false }: { value: LatencyMode; onChange: (mode: LatencyMode) => void; disabled?: boolean }) {
  return <div className="native-selector"><select value={value} disabled={disabled} onChange={(event) => onChange(event.target.value as LatencyMode)}><option value="safe">Safe</option><option value="normal">Normal</option><option value="aggressive">Aggressive</option></select><Icon name="keyboard_arrow_down" /></div>;
}

export function LatencyOverrideControls({ enabled, delay, rollback, disabled = false, onEnabledChange, onDelayChange, onRollbackChange }: { enabled: boolean; delay: number; rollback: number; disabled?: boolean; onEnabledChange: (enabled: boolean) => void; onDelayChange: (delay: number) => void; onRollbackChange: (rollback: number) => void }) {
  return <div className="latency-override-row" aria-disabled={disabled}>
    <label className="settings-toggle latency-override-toggle"><span>Override</span><input type="checkbox" checked={enabled} disabled={disabled} onChange={(event) => onEnabledChange(event.target.checked)} /><span className="settings-toggle-track" aria-hidden="true"><span /></span></label>
    <label>Delay<div className="native-selector"><select disabled={disabled || !enabled} value={delay} onChange={(event) => onDelayChange(Number(event.target.value))}>{Array.from({ length: 11 }, (_, frames) => <option value={frames} key={frames}>{frames}f</option>)}</select><Icon name="keyboard_arrow_down" /></div></label>
    <label>Rollback<div className="native-selector"><select disabled={disabled || !enabled} value={rollback} onChange={(event) => onRollbackChange(Number(event.target.value))}>{Array.from({ length: 10 }, (_, index) => index + 1).map((frames) => <option value={frames} key={frames}>{frames}f</option>)}</select><Icon name="keyboard_arrow_down" /></div></label>
  </div>;
}

export function GameSelector({ value, onChange, disabled = false, isAvailable = () => true, options = games }: { value: GameId; onChange: (game: GameId) => void; disabled?: boolean; isAvailable?: (game: GameId) => boolean; options?: ReadonlyArray<GameOption> }) {
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const selected = options.find((game) => game.id === value) ?? options[0];
  const filteredOptions = useMemo(() => {
    const normalizedQuery = query.trim().toLocaleLowerCase();
    if (!normalizedQuery) return options;
    return options.filter((game) => `${game.name} ${game.id}`.toLocaleLowerCase().includes(normalizedQuery));
  }, [options, query]);

  useEffect(() => {
    if (!open) return;
    const closeOnEscape = (event: KeyboardEvent) => {
      if (event.key === "Escape") setOpen(false);
    };
    window.addEventListener("keydown", closeOnEscape);
    return () => window.removeEventListener("keydown", closeOnEscape);
  }, [open]);

  function openPicker() {
    setQuery("");
    setOpen(true);
  }

  function choose(game: GameId) {
    onChange(game);
    setOpen(false);
  }

  return <div className="game-selector">
    <button type="button" className="game-selector-trigger" disabled={disabled} aria-haspopup="dialog" aria-expanded={open} onClick={openPicker}>
      <span className="game-selector-current">{selected?.bannerDataUrl && <img src={selected.bannerDataUrl} alt="" />}<span className="game-selector-title">{selected?.name ?? value}</span></span><Icon name="chevron_right" />
    </button>
    {open && createPortal(<div className="modal-backdrop game-picker-backdrop" onPointerDown={(event) => { if (event.target === event.currentTarget) setOpen(false); }}>
      <section className="modal game-picker-dialog" role="dialog" aria-modal="true" aria-labelledby="game-picker-title">
        <header><h2 id="game-picker-title">Choose a game</h2><button type="button" className="modal-close" onClick={() => setOpen(false)} aria-label="Close game picker"><Icon name="close" /></button></header>
        <div className="game-picker-search"><Icon name="search" /><input autoFocus value={query} onChange={(event) => setQuery(event.target.value)} placeholder="Search games" aria-label="Search games" /></div>
        <div className="game-picker-list" role="listbox" aria-label="Games">
          {filteredOptions.length === 0 && <p className="game-picker-empty">No matching games</p>}
          {filteredOptions.map((game) => <button type="button" role="option" aria-selected={game.id === value} disabled={!isAvailable(game.id)} key={game.id} onClick={() => choose(game.id)}>
            <span className="game-picker-entry">{game.bannerDataUrl ? <img src={game.bannerDataUrl} alt="" /> : <span className="game-banner-placeholder" aria-hidden="true" />}<span><strong>{gameName(game.id, options)}</strong><small>{game.id}</small></span></span>
            {!isAvailable(game.id) ? <span className="game-selector-lock">Setup required</span> : game.id === value && <Icon name="check" className="game-selector-check" />}
          </button>)}
        </div>
      </section>
    </div>, document.body)}
  </div>;
}

export function ErrorToast({ message, onDismiss }: { message: string; onDismiss: () => void }) {
  if (!message) return null;
  return <div className="app-toast" role="alert">
    <span className="app-toast-icon"><Icon name="warning" /></span>
    <span>{message}</span>
    <button type="button" onClick={onDismiss} aria-label="Dismiss message"><Icon name="close" /></button>
  </div>;
}
