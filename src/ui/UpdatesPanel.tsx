import { useId } from "react";
import type { LauncherUpdateStatus, PreviousUpdate } from "../app-model";
import { Modal, ModalHeader, useClosingTransition } from "./dialogs/ModalBase";
import { ReleaseNotes } from "./ReleaseNotes";

export function UpdatesPanel({ status, previousResult, notes, busy, onInstall, onClose, onOpenLink }: {
  status: LauncherUpdateStatus; previousResult?: PreviousUpdate | null;
  /** Release notes for the version being downloaded, or else the one just installed. */
  notes?: { version: string; notes: string } | null; busy: boolean;
  onInstall: () => void; onClose: () => void; onOpenLink: (url: string) => void;
}) {
  const titleId = useId();
  const { closing, finish } = useClosingTransition();
  const close = () => finish(onClose);
  const labels = {
    idle: "Updates",
    checking: "Checking for client updates…",
    downloading: `Downloading client ${status.version}`,
    ready: `Client update ${status.version} ready`,
    installing: "Installing client update…",
    current: "Client is up to date",
    unavailable: "No updates available for this platform",
    error: "Client update check failed",
  };
  return <Modal className="updates-modal" labelledBy={titleId} closing={closing} onCancel={close} trapFocus>
    <ModalHeader title="Updates" titleId={titleId} onClose={close} closeLabel="Close updates" />
    <div className="updates-panel">
      {previousResult && <p role="status" className={previousResult.succeeded ? "update-result" : undefined}>{previousResult.message}</p>}
      <p role="status">{labels[status.phase]}</p>
      {status.phase === "downloading" && <progress aria-label="Client update download" max={status.total || 1} value={status.total ? status.downloaded : undefined} />}
      {status.message && <p role="status">{status.message}</p>}
      {notes && <ReleaseNotes key={notes.version} notes={notes.notes} title={`What's new in ${notes.version}`} onOpenLink={onOpenLink} />}
      {status.phase === "ready" && <p>The client update will install when you exit, or you can restart now.</p>}
      {status.phase === "ready" && <button disabled={busy} onClick={onInstall}>Restart to update</button>}
      {busy && status.phase === "ready" && <p>Finish the current activity to install.</p>}
    </div>
  </Modal>;
}
