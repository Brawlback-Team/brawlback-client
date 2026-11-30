import { useEffect, useId, useRef, useState } from "react";
import type { SetupKind } from "../../app-model";
import { setupFileName } from "../../app-model";
import type { ClientSettings } from "../../types";
import { Modal } from "./ModalBase";
import { AnimatedDots, Icon } from "../shared";

export interface SetupCallbacks {
  selectFile: (kind: SetupKind) => Promise<string | null>;
  selectOtherGamesFolder: () => Promise<string | null>;
  validateFile: (kind: SetupKind, path: string) => Promise<string>;
  subscribeFileDrop: (onPath: (path: string) => void) => Promise<() => void>;
}

export interface GameSetupProps {
  settings: ClientSettings;
  onChange: (settings: ClientSettings) => void;
  onClose: () => void;
  files: SetupCallbacks;
}

export function GameSetup(props: GameSetupProps) {
  return <InitialSetupWizard {...props} />;
}

type SetupStep = 1 | 2 | 3;

function InitialSetupWizard({
  settings,
  onChange,
  onClose,
  files,
}: GameSetupProps) {
  const [step, setStep] = useState<SetupStep>(() =>
    !settings.brawlIsoPath ? 1 : !settings.projectPlusSdPath ? 2 : 3,
  );
  const [transition, setTransition] = useState<{ from: SetupStep } | null>(
    null,
  );
  const [selecting, setSelecting] = useState(false);
  const [setupError, setSetupError] = useState("");
  const titleId = useId();
  const dropzone = useRef<HTMLButtonElement>(null);
  const kind =
    step === 1 ? "brawl" : step === 2 ? "project-plus" : "other-games";

  function goToStep(next: SetupStep) {
    if (next === step || transition) return;
    setSetupError("");
    if (window.matchMedia("(prefers-reduced-motion: reduce)").matches) {
      setStep(next);
      return;
    }
    setTransition({ from: step });
    setStep(next);
  }

  async function applyPath(path: string, alreadyValidated = false) {
    setSelecting(true);
    setSetupError("");
    try {
      const validated =
        kind === "other-games" || alreadyValidated
          ? path
          : await files.validateFile(kind, path);
      if (kind === "brawl") {
        onChange({ ...settings, brawlIsoPath: validated });
        goToStep(2);
      } else if (kind === "project-plus") {
        onChange({ ...settings, projectPlusSdPath: validated });
        goToStep(3);
      } else {
        onChange({ ...settings, otherGamesPath: validated });
      }
    } catch (reason) {
      setSetupError(String(reason));
    } finally {
      setSelecting(false);
    }
  }

  async function browse() {
    setSelecting(true);
    setSetupError("");
    try {
      const validated =
        kind === "other-games"
          ? await files.selectOtherGamesFolder()
          : await files.selectFile(kind);
      if (validated) await applyPath(validated, true);
    } catch (reason) {
      setSetupError(String(reason));
    } finally {
      setSelecting(false);
    }
  }

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    void files
      .subscribeFileDrop((path) => void applyPath(path))
      .then((stop) => {
        unlisten = stop;
      });
    return () => unlisten?.();
  }, [kind, settings]);

  // The button that changed steps leaves with the outgoing stage, so focus the new stage's drop
  // zone once it has animated in. It is disabled until then.
  useEffect(() => {
    if (!transition) dropzone.current?.focus();
  }, [step, transition]);

  function finish() {
    onChange({ ...settings, setupComplete: true });
    onClose();
  }

  function renderStep(stageStep: SetupStep, outgoing = false) {
    const selectedPath =
      stageStep === 1
        ? settings.brawlIsoPath
        : stageStep === 2
          ? settings.projectPlusSdPath
          : settings.otherGamesPath;
    const title =
      stageStep === 1
        ? "Choose your Brawl ISO"
        : stageStep === 2
          ? "Choose a fresh Project+ SD card"
          : "Choose your other games folder";
    const description =
      stageStep === 1
        ? "Select your Super Smash Bros. Brawl ISO."
        : stageStep === 2
          ? "Select a fresh Project+ SD card image."
          : "Select the folder containing your other games.";
    const emptyLabel =
      stageStep === 3 ? "Drop a folder here" : "Drop a file here";
    const selectLabel =
      stageStep === 1
        ? "or click to select an ISO"
        : stageStep === 2
          ? "or click to select a fresh SD image"
          : "or click to select a folder";
    const busy = selecting || transition !== null || outgoing;
    const motionClass = !transition
      ? ""
      : outgoing
        ? " setup-stage-exit"
        : " setup-stage-enter";

    return (
      <div
        className={`setup-stage${motionClass}`}
        aria-hidden={outgoing || undefined}
        key={stageStep}
        onAnimationEnd={(event) => {
          if (!outgoing && transition && event.currentTarget === event.target)
            setTransition(null);
        }}
      >
        <header className="setup-header">
          <span className="setup-progress">Step {stageStep} of 3</span>
          <h2 id={outgoing ? undefined : titleId}>{title}</h2>
        </header>
        <div className="setup-steps" aria-hidden="true">
          {([1, 2, 3] as const).map((marker) => (
            <span
              className={stageStep >= marker ? "active" : ""}
              key={marker}
            />
          ))}
        </div>
        <div className="setup-body">
          <p>{description}</p>
          <button
            ref={outgoing ? undefined : dropzone}
            type="button"
            className={`setup-dropzone ${selectedPath ? "selected" : ""}`}
            disabled={busy}
            onClick={() => void browse()}
          >
            <span className="setup-drop-icon">
              <Icon name={selectedPath ? "check" : "plus"} />
            </span>
            <strong>
              {selectedPath ? (
                setupFileName(selectedPath)
              ) : selecting && !outgoing ? (
                <>
                  Checking
                  <AnimatedDots />
                </>
              ) : (
                emptyLabel
              )}
            </strong>
            <small>{selectedPath || selectLabel}</small>
          </button>
          {!outgoing && setupError && (
            <p className="error" role="alert">
              {setupError}
            </p>
          )}
        </div>
        <footer className="setup-footer">
          {stageStep > 1 && (
            <button
              className="text-button"
              disabled={busy}
              onClick={() => goToStep((stageStep - 1) as SetupStep)}
            >
              Back
            </button>
          )}
          {stageStep < 3 && (
            <button className="text-button" disabled={busy} onClick={finish}>
              Skip
            </button>
          )}
          {stageStep < 3 && selectedPath && (
            <button
              className="primary"
              disabled={busy}
              onClick={() => goToStep((stageStep + 1) as SetupStep)}
            >
              Next
            </button>
          )}
          {stageStep === 3 && (
            <button className="primary" disabled={busy} onClick={finish}>
              Done
            </button>
          )}
        </footer>
      </div>
    );
  }

  return (
    <Modal
      backdropClassName="setup-backdrop"
      panelClassName="setup-modal"
      className="setup-wizard"
      labelledBy={titleId}
      trapFocus
    >
      <div className="setup-stage-viewport" aria-live="polite">
        {transition && renderStep(transition.from, true)}
        {renderStep(step)}
      </div>
    </Modal>
  );
}
