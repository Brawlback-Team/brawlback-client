import { useEffect, useRef, useState } from "react";
import type { DolphinSetupPhase, DolphinSetupProgress, DolphinSetupStatus } from "./app-model";
import { dolphinSetupStatus, installDolphin, selectDolphinArchive, subscribeDolphinSetupProgress, updateDolphin, installDolphinArchive } from "./services/native";

export function useDolphinSetup() {
  const [phase, setPhase] = useState<DolphinSetupPhase>("checking");
  const [progress, setProgress] = useState<DolphinSetupProgress>({ phase: "resolving", downloaded: 0, total: 0 });
  const [error, setError] = useState("");
  const [warning, setWarning] = useState("");
  const [updating, setUpdating] = useState(false);
  const [selecting, setSelecting] = useState(false);
  const [installation, setInstallation] = useState<DolphinSetupStatus | null>(null);
  const working = useRef(false);
  const operation = useRef(0);
  const mounted = useRef(false);

  useEffect(() => {
    mounted.current = true;
    let disposed = false;
    let unsubscribe: (() => void) | undefined;
    void (async () => {
      const stop = await subscribeDolphinSetupProgress((next) => {
        if (disposed || !working.current) return;
        setProgress(next);
        setPhase(next.phase);
      });
      if (disposed) { stop(); return; }
      unsubscribe = stop;
      const status = await dolphinSetupStatus();
      if (disposed) return;
      setInstallation(status);
      if (status.ready && status.updateMode === "latest") await run(true);
      else if (status.ready) setPhase("ready");
      else setPhase("prompt");
    })().catch((reason) => {
      if (!disposed) { setError(String(reason)); setPhase("error"); }
    });
    return () => { disposed = true; mounted.current = false; unsubscribe?.(); };
  }, []);

  useEffect(() => {
    const refresh = async () => {
      if (working.current || phase === "checking") return;
      const startedAt = operation.current;
      const status = await dolphinSetupStatus().catch(() => null);
      if (!status || !mounted.current || working.current || startedAt !== operation.current) return;
      setInstallation(status);
      setPhase(status.ready ? "ready" : "prompt");
    };
    window.addEventListener("focus", refresh);
    return () => window.removeEventListener("focus", refresh);
  }, [phase]);

  async function failed(reason: unknown, replacing = false) {
    // A failed switch must leave an existing working installation usable.
    const status = await dolphinSetupStatus().catch(() => null);
    if (!mounted.current) return;
    if (status) setInstallation(status);
    if (status?.ready) { setWarning(`${replacing ? "Dolphin was not changed. Your current installation was kept. " : ""}${String(reason)}`); setPhase("ready"); }
    else { setError(String(reason)); setPhase("error"); }
  }

  async function run(update: boolean, useLatest = false) {
    if (working.current) return;
    working.current = true;
    operation.current += 1;
    setUpdating(update);
    setError("");
    setWarning("");
    setProgress({ phase: "resolving", downloaded: 0, total: 0 });
    setPhase("resolving");
    try {
      const message = update ? await updateDolphin(useLatest) : await installDolphin();
      const status = await dolphinSetupStatus();
      if (!status.ready) throw new Error(status.problem || "Dolphin setup is incomplete. Select a Dolphin release ZIP or retry the download.");
      if (mounted.current) { setInstallation(status); setWarning(message || ""); setPhase("ready"); }
    } catch (reason) {
      await failed(reason, useLatest);
    } finally {
      working.current = false;
    }
  }

  async function chooseArchive() {
    if (working.current) return;
    working.current = true;
    operation.current += 1;
    setSelecting(true);
    try {
      const path = await selectDolphinArchive();
      if (!path || !mounted.current) return;
      setError("");
      setWarning("");
      setUpdating(false);
      setSelecting(false);
      setPhase("installing");
      const status = await installDolphinArchive(path);
      if (mounted.current) { setInstallation(status); setPhase("ready"); }
    } catch (reason) {
      await failed(reason, true);
    } finally {
      working.current = false;
      if (mounted.current) setSelecting(false);
    }
  }

  return { phase, progress, error, warning, updating, selecting, installation, chooseArchive, download: () => run(false), checkUpdate: () => run(true), useLatest: () => run(true, true), ready: phase === "ready" && Boolean(installation?.ready) };
}
