import { useEffect, useRef } from "react";
import { createPortal } from "react-dom";
import type { ClientUpdate, ClientUpdatePhase, ClientUpdateProgress, GameConfigExportProgress } from "../../app-model";
import { Modal } from "./ModalBase";
import { useModalDialog } from "./useModalDialog"; // Focus Trap
import { AnimatedDots } from "../shared";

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

export interface ExportLockProps {
  name: string;
  withFiles: boolean;
  progress?: GameConfigExportProgress;
  cancelling: boolean;
  onCancel?: () => void;
}

/**
 * Covers the whole window while a config exports. Everything behind it is inert and keyboard
 * shortcuts are swallowed, so nothing changes the config or its files mid-export.
 */
export function ExportLock({
  name,
  withFiles,
  progress,
  cancelling,
  onCancel,
}: ExportLockProps) {
  const percent =
    progress && progress.total > 0
      ? Math.min(100, Math.floor((progress.written * 100) / progress.total))
      : undefined;
  const backdrop = useRef<HTMLDialogElement>(null);
  const dialog = useRef<HTMLElement>(null);
  // A native modal, so it stacks above a focus-trapping dialog such as Settings. It has no
  // onCancel, so Escape never closes it.
  useModalDialog(backdrop, true);
  useEffect(() => {
    // Keys still reach the overlay's own buttons, except Escape, which dialogs behind it listen for.
    const swallow = (event: KeyboardEvent) => {
      if (
        event.key !== "Escape" &&
        dialog.current?.contains(event.target as Node)
      )
        return;
      event.preventDefault();
      event.stopImmediatePropagation();
    };
    window.addEventListener("keydown", swallow, true);
    return () => {
      window.removeEventListener("keydown", swallow, true);
    };
  }, []);

  return createPortal(
    <dialog ref={backdrop} className="modal-backdrop export-lock-backdrop">
      <section
        ref={dialog}
        className="modal export-lock"
        role="alertdialog"
        aria-modal="true"
        aria-labelledby="export-lock-title"
        aria-describedby="export-lock-detail"
        aria-busy="true"
      >
        <h2 id="export-lock-title">
          Exporting {name}
          <AnimatedDots />
        </h2>
        <p id="export-lock-detail">
          {withFiles
            ? "Copying the launcher, SD card, and save into a .zip. Large SD cards can take a minute."
            : "Writing the config file."}
        </p>
        {/* A plain .json export reports no progress, so its bar is indeterminate. */}
        <div className="update-download" aria-live="polite">
          <div>
            <span>
              {progress
                ? `${formatExportBytes(progress.written)} of ${formatExportBytes(progress.total)}`
                : "Preparing"}
            </span>
            {percent !== undefined && <strong>{percent}%</strong>}
          </div>
          {progress ? (
            <progress
              value={progress.written}
              max={Math.max(progress.total, 1)}
              aria-label={`Exporting: ${percent ?? 0}%`}
            />
          ) : (
            <progress aria-label="Exporting" />
          )}
        </div>
        {onCancel && (
          <footer>
            <button
              type="button"
              className="secondary"
              disabled={cancelling}
              onClick={onCancel}
              data-autofocus
            >
              {cancelling ? (
                <>
                  Cancelling
                  <AnimatedDots />
                </>
              ) : (
                "Cancel"
              )}
            </button>
          </footer>
        )}
      </section>
    </dialog>,
    document.body,
  );
}

export interface UpdateDialogProps {
  update: ClientUpdate;
  currentVersion: string;
  phase: ClientUpdatePhase;
  progress: ClientUpdateProgress;
  error?: string;
  onDownload: () => void;
}

export function UpdateDialog({
  update,
  currentVersion,
  phase,
  progress,
  error,
  onDownload,
}: UpdateDialogProps) {
  const percent =
    progress.total > 0
      ? Math.min(100, Math.round((progress.downloaded * 100) / progress.total))
      : 0;

  return (
    <Modal
      className="update-dialog"
      backdropClassName="update-dialog-backdrop"
      labelledBy="update-dialog-title"
      trapFocus
    >
      <header>
        <div>
          <span className="update-dialog-kicker">
            VERSION {currentVersion || "?"} → {update.version}
          </span>
          <h2 id="update-dialog-title">New version available</h2>
        </div>
      </header>
      <p>Update Brawlback to continue using matchmaking.</p>
      {error && (
        <p className="error" role="alert">
          {error}
        </p>
      )}
      {phase === "downloading" && (
        <div className="update-download" aria-live="polite">
          <div>
            <span>Downloading update</span>
            <strong>{percent}%</strong>
          </div>
          <progress
            value={progress.downloaded}
            max={Math.max(progress.total, 1)}
            aria-label={`Downloading update: ${percent}%`}
          />
        </div>
      )}
      {phase === "installing" && (
        <div className="update-installing" aria-live="polite">
          Installing update
          <AnimatedDots />
        </div>
      )}
      {phase === "prompt" && (
        <footer>
          <button
            type="button"
            className="primary"
            onClick={onDownload}
            autoFocus
            data-autofocus
          >
            {error ? "Try again" : "Download update"}
          </button>
        </footer>
      )}
    </Modal>
  );
}
