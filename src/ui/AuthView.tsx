import { useState, type FormEvent } from "react";
import brawlbackLogoAnimated from "../assets/brawlback-logomark-animated.svg";
import brawlbackFullLogo from "../assets/brawlback-full-logo.svg";
import type { AuthMode, AuthSubmission } from "../app-model";
import { AnimatedDots } from "./shared";

export function LoadingView() {
  return <LoginTransition fading={false} />;
}

export function LoginTransition({ fading }: { fading: boolean }) {
  return <div className={`login-transition${fading ? " fading" : ""}`} role="status" aria-label="Loading" aria-live="polite">
    <div className="login-transition-logo"><img src={brawlbackLogoAnimated} alt="Connecting..." /></div>
  </div>;
}

export interface AuthViewProps {
  mode: AuthMode;
  error: string;
  onModeChange: (mode: AuthMode) => void;
  onSubmit: (submission: AuthSubmission) => Promise<void>;
  children?: React.ReactNode;
}

export function AuthView({ mode, error, onModeChange, onSubmit, children }: AuthViewProps) {
  const [submitting, setSubmitting] = useState(false);

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const data = new FormData(event.currentTarget);
    setSubmitting(true);
    try {
      await onSubmit({
        displayName: mode === "register" ? String(data.get("displayName") ?? "") : undefined,
        email: mode === "register" ? String(data.get("email") ?? "") : undefined,
        username: String(data.get("username") ?? ""),
        password: String(data.get("password") ?? ""),
        confirmPassword: mode === "register" ? String(data.get("confirmPassword") ?? "") : undefined,
      });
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
      <form key={mode} className={`auth-card auth-card-${mode}`} onSubmit={submit}>
        <h2>{mode === "login" ? "Sign in" : "Join Brawlback"}</h2>
        {mode === "register" && <label>Display name<input name="displayName" autoComplete="nickname" required maxLength={32} /></label>}
        {mode === "register" && <label>Email<input name="email" type="email" autoComplete="email" required maxLength={254} /></label>}
        <label>Username<input name="username" autoComplete="username" required minLength={3} maxLength={24} /></label>
        <label>Password<input name="password" type="password" autoComplete={mode === "login" ? "current-password" : "new-password"} required minLength={10} maxLength={128} /></label>
        {mode === "register" && <label>Confirm password<input name="confirmPassword" type="password" autoComplete="new-password" required minLength={10} maxLength={128} /></label>}
        {error && <p className="error">{error}</p>}
        <button className="primary" type="submit" disabled={submitting}>{submitting ? <>Working<AnimatedDots /></> : mode === "login" ? "Sign in" : "Create account"}</button>
        <button className="text-button" type="button" onClick={() => onModeChange(mode === "login" ? "register" : "login")}>
          {mode === "login" ? "Need an account? Register" : "Already registered? Sign in"}
        </button>
      </form>
    </section>
    {children}
  </main>;
}
