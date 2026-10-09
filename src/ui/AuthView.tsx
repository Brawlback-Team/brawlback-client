import { useState, type FormEvent } from "react";
import brawlbackLogo from "../assets/brawlback-logo.png";
import type { AuthMode, AuthSubmission } from "../app-model";
import { AnimatedDots } from "./shared";

export function LoadingView() {
  return <main className="loading-shell"><div className="brand-logo brand-logo-large"><img src={brawlbackLogo} alt="Brawlback" /></div><p>Loading local profile<AnimatedDots /></p></main>;
}

export interface AuthViewProps {
  mode: AuthMode;
  error: string;
  onModeChange: (mode: AuthMode) => void;
  onSubmit: (submission: AuthSubmission) => Promise<void>;
  onOpenSettings: () => void;
  children?: React.ReactNode;
}

export function AuthView({ mode, error, onModeChange, onSubmit, onOpenSettings, children }: AuthViewProps) {
  const [submitting, setSubmitting] = useState(false);

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const data = new FormData(event.currentTarget);
    setSubmitting(true);
    try {
      await onSubmit({
        displayName: mode === "register" ? String(data.get("displayName") ?? "") : undefined,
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
      <div className="brand-logo brand-logo-large"><img src={brawlbackLogo} alt="Brawlback" /></div>
      <div><p className="eyebrow">WII/GC ROLLBACK NETPLAY</p><h1>Brawlback</h1></div>
    </section>
    <section className="auth-panel">
      <button className="icon-button settings-button" onClick={onOpenSettings} aria-label="Settings">⚙</button>
      <form className="auth-card" onSubmit={submit}>
        <p className="eyebrow">{mode === "login" ? "WELCOME BACK" : "CREATE ACCOUNT"}</p>
        <h2>{mode === "login" ? "Sign in" : "Join Brawlback"}</h2>
        {mode === "register" && <label>Display name<input name="displayName" autoComplete="nickname" required maxLength={32} /></label>}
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
