import { useId } from "react";
import type { LauncherUpdateStatus } from "../app-model";
import { Modal, ModalHeader, useClosingTransition } from "./dialogs/ModalBase";
import { Icon } from "./shared";

export function UpdatesButton({ available = false, onOpen }: { available?: boolean; onOpen: () => void }) {
  return <button type="button" className={`profile-settings updates-button${available ? " update-available" : ""}`} aria-label="Updates" aria-haspopup="dialog" title={available ? "Updates — client update ready" : "Updates"} onClick={onOpen}>
    <Icon name="updates" />
  </button>;
}

export function UpdatesPanel({ status, dolphinWarning, previousResult, busy, onCheck, onInstall, onClose }: {
  status: LauncherUpdateStatus; dolphinWarning: string; previousResult?: string | null; busy: boolean;
  onCheck: () => void; onInstall: () => void; onClose: () => void;
}) {
  const titleId = useId();
  const { closing, finish } = useClosingTransition();
  const close = () => finish(onClose);
  const working = ["checking", "downloading", "installing"].includes(status.phase);
  const labels = { idle: "Updates", checking: "Checking for client updates…", downloading: `Downloading client ${status.version}`, ready: `Client update ${status.version} ready`, installing: "Installing client update…", current: "Client is up to date", error: "Client update check failed" };
  return <Modal className="updates-modal" labelledBy={titleId} closing={closing} onCancel={close} trapFocus>
    <ModalHeader title="Updates" titleId={titleId} onClose={close} closeLabel="Close updates" />
    <div className="updates-panel">
      <p role="status">{dolphinWarning && (status.phase === "idle" || status.phase === "current") ? "Dolphin update unavailable" : labels[status.phase]}</p>
      {status.phase === "downloading" && <progress aria-label="Client update download" max={status.total || 1} value={status.total ? status.downloaded : undefined} />}
      {previousResult && <p role="status">{previousResult}</p>}
      {status.message && <p role="status">{status.message}</p>}
      {dolphinWarning && <p role="status">{dolphinWarning}</p>}
      {status.phase === "ready" && <p>The client update will install when you exit, or you can restart now.</p>}
      <button disabled={working || busy} onClick={onCheck}>Check for updates</button>
      {status.phase === "ready" && <button disabled={busy} onClick={onInstall}>Restart to update</button>}
      {busy && status.phase === "ready" && <p>Finish the current activity to install.</p>}
    </div>
  </Modal>;
}
