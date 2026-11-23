import { useId } from "react";
import type { LauncherUpdateStatus } from "../app-model";
import { Modal, ModalHeader, useClosingTransition } from "./dialogs/ModalBase";

export function UpdatesPanel({ status, dolphinWarning, previousResult, busy, onInstall, onClose }: {
  status: LauncherUpdateStatus; dolphinWarning: string; previousResult?: string | null; busy: boolean;
  onInstall: () => void; onClose: () => void;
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
      <p role="status">{dolphinWarning && (status.phase === "idle" || status.phase === "current" || status.phase === "unavailable") ? "Dolphin update unavailable" : labels[status.phase]}</p>
      {status.phase === "downloading" && <progress aria-label="Client update download" max={status.total || 1} value={status.total ? status.downloaded : undefined} />}
      {previousResult && <p role="status">{previousResult}</p>}
      {status.message && <p role="status">{status.message}</p>}
      {dolphinWarning && <p role="status">{dolphinWarning}</p>}
      {status.phase === "ready" && <p>The client update will install when you exit, or you can restart now.</p>}
      {status.phase === "ready" && <button disabled={busy} onClick={onInstall}>Restart to update</button>}
      {busy && status.phase === "ready" && <p>Finish the current activity to install.</p>}
    </div>
  </Modal>;
}
