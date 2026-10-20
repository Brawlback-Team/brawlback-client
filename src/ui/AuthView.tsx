import { useState } from "react";
import brawlbackLogo from "../assets/brawlback-logomark.svg";
import brawlbackFullLogo from "../assets/brawlback-full-logo.svg";
import type { AuthMode } from "../app-model";
import { AnimatedDots } from "./shared";

export function LoadingView() {
  return <LoginTransition fading={false} />;
}

export function LoginTransition({ fading }: { fading: boolean }) {
  return <div className={`login-transition${fading ? " fading" : ""}`} role="status" aria-label="Loading" aria-live="polite">
    <div className="login-transition-logo"><img src={brawlbackLogo} alt="" /></div>
  </div>;
}

export interface AuthViewProps {
  mode: AuthMode;
  error: string;
  onModeChange: (mode: AuthMode) => void;
  onSubmit: (mode: AuthMode) => Promise<void>;
  children?: React.ReactNode;
}

export function AuthView({ mode, error, onModeChange, onSubmit, children }: AuthViewProps) {
  const [submitting, setSubmitting] = useState(false);

  async function submit() {
    setSubmitting(true);
    try {
      await onSubmit(mode);
    } finally {
      setSubmitting(false);
    }
  }

  return <main className="auth-shell">
    <section className="brand-panel">
      <h1 className="brand-full-logo"><img src={brawlbackFullLogo} alt="Brawlback" /></h1>
      <p className="brand-deck">Rollback play for Wii and GameCube.</p>
    </section>
    <section className="auth-panel">
      <div key={mode} className={`auth-card auth-card-${mode}`}>
        <h2>{mode === "login" ? "Sign in" : "Join Brawlback"}</h2>
        <p>{mode === "login" ? "Continue securely in your browser." : "Create and verify your account in your browser."}</p>
        {error && <p className="error">{error}</p>}
        <button className="primary" type="button" disabled={submitting} onClick={() => void submit()}>{submitting ? <>Opening<AnimatedDots /></> : mode === "login" ? "Continue to sign in" : "Continue to registration"}</button>
        <button className="text-button" type="button" onClick={() => onModeChange(mode === "login" ? "register" : "login")}>
          {mode === "login" ? "Need an account? Register" : "Already registered? Sign in"}
        </button>
      </div>
    </section>
    {children}
  </main>;
}
