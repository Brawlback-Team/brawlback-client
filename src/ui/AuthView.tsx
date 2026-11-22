import { useState } from "react";
import BrawlbackLogo from "../assets/brawlback-logomark.svg?react";
import BrawlbackFullLogo from "../assets/brawlback-full-logo.svg?react";
import type { AuthMode } from "../app-model";
import { AnimatedDots } from "./shared";

export function LoadingView() {
  return <LoginTransition fading={false} />;
}

export function LoginTransition({ fading }: { fading: boolean }) {
  return <div className={`login-transition${fading ? " fading" : ""}`} role="status" aria-label="Loading" aria-live="polite">
    <div className="login-transition-logo"><BrawlbackLogo aria-hidden="true" /></div>
  </div>;
}

export interface AuthViewProps {
  mode: AuthMode;
  error: string;
  onModeChange: (mode: AuthMode) => void;
  onSubmit: (mode: AuthMode, displayName?: string) => Promise<void>;
  children?: React.ReactNode;
  dolphinCard?: React.ReactNode;
  updatesButton?: React.ReactNode;
}

export function AuthView({ mode, error, onModeChange, onSubmit, children, dolphinCard, updatesButton }: AuthViewProps) {
  const [submitting, setSubmitting] = useState(false);
  const [displayName, setDisplayName] = useState("");

  async function submit() {
    setSubmitting(true);
    try {
      await onSubmit(mode, mode === "register" ? displayName.trim() : undefined);
    } finally {
      setSubmitting(false);
    }
  }

  return <main className="auth-shell">
    <section className="brand-panel">
      <h1 className="brand-full-logo"><BrawlbackFullLogo role="img" aria-label="Brawlback" /></h1>
      <p className="brand-deck">Rollback play for Wii and GameCube.</p>
      {dolphinCard}
      {updatesButton}
    </section>
    <section className="auth-panel">
      <div key={mode} className={`auth-card auth-card-${mode}`}>
        <h2>{mode === "login" ? "Sign in" : "Join Brawlback"}</h2>
        <p>{mode === "login" ? "Continue securely in your browser." : "Create and verify your account in your browser."}</p>
        {mode === "register" && <label>Display name<input value={displayName} maxLength={32} autoComplete="nickname" onChange={(event) => setDisplayName(event.target.value)} /></label>}
        {error && <p className="error">{error}</p>}
        <button className="primary" type="button" disabled={submitting || (mode === "register" && !displayName.trim())} onClick={() => void submit()}>{submitting ? <>Opening<AnimatedDots /></> : mode === "login" ? "Continue to sign in" : "Continue to registration"}</button>
        <button className="text-button" type="button" onClick={() => onModeChange(mode === "login" ? "register" : "login")}>
          {mode === "login" ? "Need an account? Register" : "Already registered? Sign in"}
        </button>
      </div>
    </section>
    {children}
  </main>;
}
