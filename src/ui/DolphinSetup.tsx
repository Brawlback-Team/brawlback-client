import BrawlbackFullLogo from "../assets/brawlback-full-logo.svg?react";
import type { DolphinSetupPhase, DolphinSetupProgress, DolphinSetupStatus } from "../app-model";
import { DolphinCard } from "./DolphinCard";
import { AnimatedDots } from "./shared";

interface Props {
  phase: DolphinSetupPhase;
  updating?: boolean;
  selecting?: boolean;
  downloadAvailable?: boolean;
  progress: DolphinSetupProgress;
  error: string;
  installation?: DolphinSetupStatus | null;
  onDownload: () => void;
  onChooseArchive: () => void;
}

export function DolphinSetup({ phase, progress, error, installation = null, updating = false, selecting = false, downloadAvailable = true, onDownload, onChooseArchive }: Props) {
  const busy = selecting || phase === "resolving" || phase === "downloading" || phase === "installing";
  const changing = installation?.ready && !updating;
  const stage = selecting ? "Choosing Dolphin ZIP" : phase === "resolving" ? updating ? "Checking for Dolphin updates" : "Finding the latest Dolphin release" : phase === "installing" ? "Setting up Dolphin" : "Downloading Dolphin";
  const percent = progress.total > 0 ? Math.min(100, Math.floor(progress.downloaded / progress.total * 100)) : null;
  const megabytes = (bytes: number) => (bytes / 1024 / 1024).toFixed(1);
  const canDownload = downloadAvailable || updating || phase === "error";

  return <main className="auth-shell">
    <section className="brand-panel">
      <h1 className="brand-full-logo"><BrawlbackFullLogo role="img" aria-label="Brawlback" /></h1>
      <p className="brand-deck">Rollback play for Wii and GameCube.</p>
    </section>
    <section className="auth-panel">
      <div className="auth-card dolphin-setup-card" aria-busy={busy}>
        <h2>{updating ? "Updating Dolphin" : changing ? "Changing Dolphin version" : canDownload ? "Download additional files" : "Set up Dolphin"}</h2>
        <p>{updating ? "Getting the latest Dolphin and support files ready. Your settings and saves will be kept." : changing ? "Installing the selected Dolphin build. Your settings and saves will be kept." : canDownload ? "Brawlback needs Dolphin and its support files to get started. We’ll download and set them up for you." : "No automatic Dolphin download is available for this platform yet. Select a Dolphin release ZIP to set up manually."}</p>
        <DolphinCard installation={installation} />
        {busy && <div className="dolphin-setup-progress" role="status" aria-live="polite">
          <span>{stage}<AnimatedDots /></span>
          <progress aria-label={stage} max={100} value={phase === "downloading" && percent !== null ? percent : undefined} />
          {phase === "downloading" && percent !== null && <small>{megabytes(progress.downloaded)} / {megabytes(progress.total)} MB · {percent}%</small>}
        </div>}
        {error && <p className="error" role="alert">{error}</p>}
        {canDownload && <button className="primary" type="button" disabled={busy} onClick={onDownload}>
          {busy ? <>Setting up<AnimatedDots /></> : phase === "error" ? "Retry download" : "Download"}
        </button>}
        <button className={canDownload ? undefined : "primary"} type="button" disabled={busy} onClick={onChooseArchive}>Setup Manually</button>
      </div>
    </section>
  </main>;
}
