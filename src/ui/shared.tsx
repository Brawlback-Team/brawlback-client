import { useState } from "react";
import { gameName, games, type GameId, type GameOption } from "../app-model";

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
  | "files"
  | "folder"
  | "gamepad"
  | "lock"
  | "play"
  | "plus"
  | "search"
  | "settings";

export function Icon({ name, className }: { name: IconName; className?: string }) {
  const paths: Record<IconName, React.ReactNode> = {
    alert: <><path d="M12 3 2.8 19h18.4L12 3Z"/><path d="M12 8v5"/><path d="M12 16.5h.01"/></>,
    check: <path d="m5 12 4 4L19 6"/>,
    "chevron-down": <path d="m6 9 6 6 6-6"/>,
    "chevron-right": <path d="m9 6 6 6-6 6"/>,
    close: <path d="M6 6l12 12M18 6 6 18"/>,
    files: <><path d="M7 3h7l4 4v14H7z"/><path d="M14 3v5h5"/><path d="M4 7v14h10"/></>,
    folder: <path d="M3 6h7l2 2h9v11H3z"/>,
    gamepad: <><path d="M7 8h10a4 4 0 0 1 3.8 5.2l-1.1 3.4a2.5 2.5 0 0 1-4.1 1l-1.7-1.6h-3.8l-1.7 1.6a2.5 2.5 0 0 1-4.1-1l-1.1-3.4A4 4 0 0 1 7 8Z"/><path d="M7 12v4M5 14h4M16.5 12.5h.01M18.5 14.5h.01"/></>,
    lock: <><rect x="5" y="10" width="14" height="10"/><path d="M8 10V7a4 4 0 0 1 8 0v3"/></>,
    play: <path d="m9 6 9 6-9 6V6Z"/>,
    plus: <path d="M12 5v14M5 12h14"/>,
    search: <><circle cx="11" cy="11" r="6"/><path d="m16 16 4 4"/></>,
    settings: <><circle cx="12" cy="12" r="3"/><path d="M19 13.5v-3l-2-.7a7 7 0 0 0-.8-1.8l.9-1.9L15 4l-1.9.9a7 7 0 0 0-2.2 0L9 4 6.9 6.1 7.8 8a7 7 0 0 0-.8 1.8l-2 .7v3l2 .7a7 7 0 0 0 .8 1.8l-.9 1.9L9 20l1.9-.9a7 7 0 0 0 2.2 0l1.9.9 2.1-2.1-.9-1.9a7 7 0 0 0 .8-1.8l2-.7Z"/></>,
  };

  return <svg className={className} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.75" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">{paths[name]}</svg>;
}

export function AnimatedDots() {
  return <span className="animated-dots" aria-label="loading"><span>.</span><span>.</span><span>.</span></span>;
}

export function GameSelector({ value, onChange, disabled = false, isAvailable = () => true, options = games }: { value: GameId; onChange: (game: GameId) => void; disabled?: boolean; isAvailable?: (game: GameId) => boolean; options?: ReadonlyArray<GameOption> }) {
  const [open, setOpen] = useState(false);
  const selected = options.find((game) => game.id === value) ?? options[0];

  return <div className={`game-selector ${open ? "open" : ""}`}>
    <button type="button" className="game-selector-trigger" disabled={disabled} aria-haspopup="listbox" aria-expanded={open} onClick={() => setOpen((current) => !current)}>
      <span>{selected?.name ?? value}</span><Icon name="chevron-down" />
    </button>
    {open && <div className="game-selector-options" role="listbox" aria-label="Game">
      {options.map((game) => <button type="button" role="option" aria-selected={game.id === value} disabled={!isAvailable(game.id)} key={game.id} onClick={() => { onChange(game.id); setOpen(false); }}>
        <span>{gameName(game.id, options)}</span>{!isAvailable(game.id) ? <span className="game-selector-lock">Setup required</span> : game.id === value && <Icon name="check" className="game-selector-check" />}
      </button>)}
    </div>}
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
