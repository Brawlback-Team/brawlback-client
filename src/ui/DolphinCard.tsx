import type { DolphinSetupStatus } from "../app-model";
import { Icon } from "./shared";

export interface DolphinCardProps {
  installation: DolphinSetupStatus | null;
  busy?: boolean;
  downloadAvailable?: boolean;
  onChangeVersion?: () => void;
  onUseLatest?: () => void;
  onDownload?: () => void;
}

export function DolphinCard({ installation, busy = false, downloadAvailable = true, onChangeVersion, onUseLatest, onDownload }: DolphinCardProps) {
  const ready = installation?.ready;
  const manual = installation?.updateMode === "manual";
  const version = ready ? installation.version ?? "Version unknown" : installation?.problem ? "Unavailable" : "Not installed";
  const warning = installation?.problem || (ready && !installation.version ? "Dolphin’s version couldn’t be detected. You can still use it." : !ready ? "Set up Dolphin to continue." : "");
  return <section className="dolphin-card" aria-label="Dolphin installation">
    <div className="dolphin-card-heading">
      <Icon name="gamepad" />
      <strong>Dolphin - <span className={warning ? "dolphin-version warning" : "dolphin-version"} title={version} aria-label={`Dolphin version: ${version}`}>{version}</span></strong>
    </div>
    {installation?.applicationPath && <input className="dolphin-application-path" aria-label="Dolphin application" readOnly value={installation.applicationPath} title={installation.applicationPath} onFocus={(event) => event.currentTarget.select()} />}
    {ready && <small>{manual ? "Manually selected · Auto-updates paused" : installation.updateMode === "portable" ? "Portable installation" : "Latest stable · Auto-updates on"}</small>}
    {warning && <p className="dolphin-warning" role="status"><Icon name="alert" /><span>{warning}</span></p>}
    {(onChangeVersion || (downloadAvailable && onDownload)) && installation?.updateMode !== "portable" && <div className="dolphin-card-actions">
      {!ready && downloadAvailable && onDownload && <button type="button" disabled={busy} onClick={onDownload}>Download</button>}
      {onChangeVersion && <button type="button" disabled={busy} onClick={onChangeVersion}>{ready ? "Change Version" : "Setup Manually"}</button>}
      {ready && manual && onUseLatest && <button type="button" disabled={busy} onClick={onUseLatest}>Use Latest Stable</button>}
    </div>}
  </section>;
}
