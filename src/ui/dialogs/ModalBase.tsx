import { useEffect, useRef, useState, type FormEvent, type ReactNode } from "react";
import { Icon } from "../shared";
import { useModalDialog } from "./useModalDialog";

/** Matches `--dur-short`, the fade-out transition on `.closing` backdrops in styles.css. */
const closeAnimationMs = 180;

/**
 * Delays an action until the dialog's exit animation has played. `closing` drives the
 * backdrop's `.closing` class; repeated calls while closing are ignored.
 */
export function useClosingTransition() {
  const [closing, setClosing] = useState(false);
  const timer = useRef<number | null>(null);

  useEffect(() => () => {
    if (timer.current !== null) window.clearTimeout(timer.current);
  }, []);

  function finish(action: () => void) {
    if (closing) return;
    setClosing(true);
    timer.current = window.setTimeout(action, closeAnimationMs);
  }

  return { closing, finish };
}

export interface ModalProps {
  className?: string;
  /** Replaces the default `modal` class, for panels with their own base style. */
  panelClassName?: string;
  backdropClassName?: string;
  closing?: boolean;
  role?: "dialog" | "alertdialog";
  labelledBy?: string;
  /** Renders the panel as a form. */
  onSubmit?: (event: FormEvent<HTMLFormElement>) => void;
  /** Blocks tabbing to widgets outside of the modal */
  trapFocus?: boolean;
  onCancel?: () => void;
  children: ReactNode;
}

/** Backdrop and panel shared by every dialog. */
export function Modal({
  className,
  panelClassName = "modal",
  backdropClassName,
  closing = false,
  role = "dialog",
  labelledBy,
  onSubmit,
  trapFocus = false,
  onCancel,
  children,
}: ModalProps) {
  const dialog = useRef<HTMLDialogElement>(null);
  useModalDialog(dialog, trapFocus, onCancel);
  const backdrop = ["modal-backdrop", backdropClassName, closing && "closing"].filter(Boolean).join(" ");
  const panel = {
    className: [panelClassName, className].filter(Boolean).join(" "),
    role,
    "aria-modal": true,
    "aria-labelledby": labelledBy,
  };

  const content = onSubmit
    ? <form {...panel} onSubmit={onSubmit}>{children}</form>
    : <section {...panel}>{children}</section>;

  return trapFocus
    ? <dialog ref={dialog} className={backdrop}>{content}</dialog>
    : <div className={backdrop}>{content}</div>;
}

export interface ModalHeaderProps {
  title: ReactNode;
  titleId?: string;
  /** Shows a close button when set. */
  onClose?: () => void;
  closeLabel?: string;
}

/** Title row with an optional close button. */
export function ModalHeader({ title, titleId, onClose, closeLabel = "Close" }: ModalHeaderProps) {
  return (
    <header>
      <h2 id={titleId}>{title}</h2>
      {onClose && (
        <button type="button" className="modal-close" onClick={onClose} aria-label={closeLabel}>
          <Icon name="close" />
        </button>
      )}
    </header>
  );
}
