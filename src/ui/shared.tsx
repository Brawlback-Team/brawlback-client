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

export function AnimatedDots() {
  return <span className="animated-dots" aria-label="loading"><span>.</span><span>.</span><span>.</span></span>;
}

export function GameSelector({ value, onChange, disabled = false, isAvailable = () => true, options = games }: { value: GameId; onChange: (game: GameId) => void; disabled?: boolean; isAvailable?: (game: GameId) => boolean; options?: ReadonlyArray<GameOption> }) {
  const [open, setOpen] = useState(false);
  const selected = options.find((game) => game.id === value) ?? options[0];

  return <div className={`game-selector ${open ? "open" : ""}`}>
    <button type="button" className="game-selector-trigger" disabled={disabled} aria-haspopup="listbox" aria-expanded={open} onClick={() => setOpen((current) => !current)}>
      <span>{selected?.name ?? value}</span><svg viewBox="0 0 20 20" aria-hidden="true"><path d="m6 8 4 4 4-4"/></svg>
    </button>
    {open && <div className="game-selector-options" role="listbox" aria-label="Game">
      {options.map((game) => <button type="button" role="option" aria-selected={game.id === value} disabled={!isAvailable(game.id)} key={game.id} onClick={() => { onChange(game.id); setOpen(false); }}>
        <span>{gameName(game.id, options)}</span>{!isAvailable(game.id) ? <span className="game-selector-lock">Setup required</span> : game.id === value && <span className="game-selector-check">✓</span>}
      </button>)}
    </div>}
  </div>;
}

export function ErrorToast({ message, onDismiss }: { message: string; onDismiss: () => void }) {
  if (!message) return null;
  return <div className="app-toast" role="alert">
    <span className="app-toast-icon" aria-hidden="true">!</span>
    <span>{message}</span>
    <button type="button" onClick={onDismiss} aria-label="Dismiss message">×</button>
  </div>;
}
