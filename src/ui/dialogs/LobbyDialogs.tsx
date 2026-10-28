import { useId, useState, type FormEvent } from "react";
import type { CreateLobbySubmission, GameId, GameOption } from "../../app-model";
import { defaultLobbyName } from "../../app-model";
import type { ClientSettings, GameLobbySummary } from "../../types";
import { Modal, ModalHeader, useClosingTransition } from "./ModalBase";
import { GameSelector, Icon, LatencyOverrideControls } from "../shared";

export interface CreateLobbyDialogProps {
  defaultGame: GameId;
  displayName: string;
  settings: ClientSettings;
  games: ReadonlyArray<GameOption>;
  isAvailable: (game: string) => boolean;
  onSubmit: (submission: CreateLobbySubmission) => void;
  onClose: () => void;
}

export function CreateLobbyDialog({
  defaultGame,
  displayName,
  settings,
  games,
  isAvailable,
  onSubmit,
  onClose,
}: CreateLobbyDialogProps) {
  const [game, setGame] = useState<GameId>(defaultGame);
  const [overrideEnabled, setOverrideEnabled] = useState(settings.latencyOverrideEnabled);
  const [overrideDelay, setOverrideDelay] = useState(settings.latencyOverrideDelay);
  const [overrideRollback, setOverrideRollback] = useState(settings.latencyOverrideRollback);
  const [advancedOpen, setAdvancedOpen] = useState(false);
  const { closing, finish } = useClosingTransition();
  const titleId = useId();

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

  return (
    <Modal
      className="game-lobby-dialog"
      backdropClassName="lobby-dialog-backdrop"
      closing={closing}
      labelledBy={titleId}
      onSubmit={submit}
      trapFocus
      onCancel={() => finish(onClose)}
    >
      <ModalHeader
        title="Create lobby"
        titleId={titleId}
        onClose={() => finish(onClose)}
      />
      <label>
        Lobby name
        <input
          name="name"
          required
          maxLength={32}
          data-autofocus
          defaultValue={defaultLobbyName(displayName)}
          placeholder="Lobby name"
        />
      </label>
      <label>
        Game
        <GameSelector
          value={game}
          onChange={setGame}
          isAvailable={isAvailable}
          options={games}
        />
      </label>
      <label>
        Maximum players
        <div className="native-selector">
          <select name="maxPlayers" defaultValue="4">
            <option value="2">2 players</option>
            <option value="3">3 players</option>
            <option value="4">4 players</option>
          </select>
          <Icon name="chevron-down" />
        </div>
      </label>
      <label>
        Password <small className="optional-label">Optional</small>
        <input
          name="password"
          type="password"
          maxLength={64}
          autoComplete="new-password"
          placeholder="Leave empty for public"
        />
      </label>
      <div className="game-lobby-advanced">
        <button
          type="button"
          className="matchmaking-disclosure"
          aria-expanded={advancedOpen}
          onClick={() => setAdvancedOpen((open) => !open)}
        >
          <Icon name="chevron-right" />
          Advanced settings
        </button>
        {advancedOpen && (
          <div className="matchmaking-foldout">
            <LatencyOverrideControls
              enabled={overrideEnabled}
              delay={overrideDelay}
              rollback={overrideRollback}
              onEnabledChange={setOverrideEnabled}
              onDelayChange={setOverrideDelay}
              onRollbackChange={setOverrideRollback}
            />
          </div>
        )}
      </div>
      <button className="primary" type="submit" disabled={!isAvailable(game)}>
        Create lobby
      </button>
    </Modal>
  );
}

export interface PasswordLobbyDialogProps {
  lobby: GameLobbySummary;
  onJoin: (password: string) => void;
  onClose: () => void;
}

export function PasswordLobbyDialog({
  lobby,
  onJoin,
  onClose,
}: PasswordLobbyDialogProps) {
  const titleId = useId();

  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    onJoin(String(new FormData(event.currentTarget).get("password") ?? ""));
  }

  return (
    <Modal className="game-lobby-dialog" labelledBy={titleId} onSubmit={submit} trapFocus onCancel={onClose}>
      <ModalHeader title={lobby.name} titleId={titleId} onClose={onClose} />
      <label>
        Password
        <input
          name="password"
          type="password"
          required
          maxLength={64}
          data-autofocus
          autoComplete="current-password"
        />
      </label>
      <button className="primary" type="submit">
        Join lobby
      </button>
    </Modal>
  );
}
