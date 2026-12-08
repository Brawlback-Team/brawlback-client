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
  loadBrawlSd: () => Promise<string | null>;
  selectBrawlSd: () => Promise<string | null>;
  importBrawlSd: (path: string) => Promise<string>;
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

type SetupStepKind = SetupKind | "brawl-sd" | "other-games";

interface SetupStepSpec {
  kind: SetupStepKind;
  title: string;
  description: string;
  selectLabel: string;
}

const setupSteps: ReadonlyArray<SetupStepSpec> = [
  {
    kind: "brawl",
    title: "Choose your Brawl ISO",
    description: "Select your Super Smash Bros. Brawl ISO.",
    selectLabel: "or click to select an ISO",
  },
  {
    kind: "brawl-sd",
    title: "Choose a fresh Brawl SD card",
    description: "Select a fresh Brawl SD card image, such as vBrawl_V4.raw. You need this one, the Project+ SD card, or both.",
    selectLabel: "or click to select a fresh SD image",
  },
  {
    kind: "project-plus",
    title: "Choose a fresh Project+ SD card",
    description: "Select a fresh Project+ SD card image. You need this one, the Brawl SD card, or both.",
    selectLabel: "or click to select a fresh SD image",
  },
  {
    kind: "other-games",
    title: "Choose your other games folder",
    description: "Select the folder containing your other games.",
    selectLabel: "or click to select a folder",
  },
];

/** Which entry in setupSteps we're on. */
type SetupStep = number;
const lastStep: SetupStep = setupSteps.length - 1;

function InitialSetupWizard({
  settings,
  onChange,
  onClose,
  files,
}: GameSetupProps) {
  // The Brawl SD card isn't saved in settings, we have to go look for it on disk. So we wait
  // for that before picking which step to start on.
  const [brawlSdPath, setBrawlSdPath] = useState<string | null>(null);
  const [step, setStep] = useState<SetupStep | null>(null);
  const [transition, setTransition] = useState<{ from: SetupStep } | null>(
    null,
  );
  const [selecting, setSelecting] = useState(false);
  const [setupError, setSetupError] = useState("");
  const titleId = useId();
  const dropzone = useRef<HTMLButtonElement>(null);
  const kind = step === null ? null : setupSteps[step].kind;

  useEffect(() => {
    let current = true;
    const start = (installed: string) => {
      if (!current) return;
      setBrawlSdPath(installed);
      setStep(
        !settings.brawlIsoPath ? 0
          : !installed ? 1
            : !settings.projectPlusSdPath ? 2
              : 3,
      );
    };
    files.loadBrawlSd()
      .then((path) => start(path ?? ""))
      .catch(() => start(""));
    return () => { current = false; };
  }, []);

  function selectedPath(stepKind: SetupStepKind) {
    switch (stepKind) {
      case "brawl": return settings.brawlIsoPath;
      case "brawl-sd": return brawlSdPath ?? "";
      case "project-plus": return settings.projectPlusSdPath;
      case "other-games": return settings.otherGamesPath;
    }
  }

  /** Whether Next may leave this step without a file: only one of the two SD cards is needed. */
  function canLeaveEmpty(stepKind: SetupStepKind) {
    if (stepKind === "brawl-sd") return true; // The Project+ SD card comes next.
    if (stepKind === "project-plus") return Boolean(brawlSdPath);
    return false;
  }

  function goToStep(next: SetupStep) {
    if (step === null || next === step || transition) return;
    setSetupError("");
    if (window.matchMedia("(prefers-reduced-motion: reduce)").matches) {
      setStep(next);
      return;
    }
    setTransition({ from: step });
    setStep(next);
  }

  async function applyPath(path: string, alreadyValidated = false) {
    if (step === null || kind === null) return;
    setSelecting(true);
    setSetupError("");
    try {
      if (kind === "other-games") {
        onChange({ ...settings, otherGamesPath: path });
        return;
      }
      if (kind === "brawl-sd") {
        setBrawlSdPath(alreadyValidated ? path : await files.importBrawlSd(path));
      } else {
        const validated = alreadyValidated ? path : await files.validateFile(kind, path);
        onChange(kind === "brawl"
          ? { ...settings, brawlIsoPath: validated }
          : { ...settings, projectPlusSdPath: validated });
      }
      goToStep(step + 1);
    } catch (reason) {
      setSetupError(String(reason));
    } finally {
      setSelecting(false);
    }
  }

  async function browse() {
    if (kind === null) return;
    setSelecting(true);
    setSetupError("");
    try {
      const validated =
        kind === "other-games" ? await files.selectOtherGamesFolder()
          : kind === "brawl-sd" ? await files.selectBrawlSd()
            : await files.selectFile(kind);
      if (validated) await applyPath(validated, true);
    } catch (reason) {
      setSetupError(String(reason));
    } finally {
      setSelecting(false);
    }
  }

  useEffect(() => {
    if (kind === null) return;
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
    const spec = setupSteps[stageStep];
    const path = selectedPath(spec.kind);
    const emptyLabel =
      spec.kind === "other-games" ? "Drop a folder here" : "Drop a file here";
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
          <span className="setup-progress">Step {stageStep + 1} of {setupSteps.length}</span>
          <h2 id={outgoing ? undefined : titleId}>{spec.title}</h2>
        </header>
        <div className="setup-steps" aria-hidden="true">
          {setupSteps.map((marker, index) => (
            <span
              className={stageStep >= index ? "active" : ""}
              key={marker.kind}
            />
          ))}
        </div>
        <div className="setup-body">
          <p>{spec.description}</p>
          <button
            ref={outgoing ? undefined : dropzone}
            type="button"
            className={`setup-dropzone ${path ? "selected" : ""}`}
            disabled={busy}
            onClick={() => void browse()}
          >
            <span className="setup-drop-icon">
              <Icon name={path ? "check" : "plus"} />
            </span>
            <strong>
              {path ? (
                setupFileName(path)
              ) : selecting && !outgoing ? (
                <>
                  Checking
                  <AnimatedDots />
                </>
              ) : (
                emptyLabel
              )}
            </strong>
            <small>{path || spec.selectLabel}</small>
          </button>
          {!outgoing && setupError && (
            <p className="error" role="alert">
              {setupError}
            </p>
          )}
        </div>
        <footer className="setup-footer">
          {stageStep > 0 && (
            <button
              className="text-button"
              disabled={busy}
              onClick={() => goToStep(stageStep - 1)}
            >
              Back
            </button>
          )}
          {stageStep < lastStep && (
            <button className="text-button" disabled={busy} onClick={finish}>
              Skip setup
            </button>
          )}
          {stageStep < lastStep && (path || canLeaveEmpty(spec.kind)) && (
            <button
              className={path ? "primary" : "text-button"}
              disabled={busy}
              onClick={() => goToStep(stageStep + 1)}
            >
              {path ? "Next" : "Skip this step"}
            </button>
          )}
          {stageStep === lastStep && (
            <button className="primary" disabled={busy} onClick={finish}>
              Done
            </button>
          )}
        </footer>
      </div>
    );
  }

  if (step === null) return null;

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
