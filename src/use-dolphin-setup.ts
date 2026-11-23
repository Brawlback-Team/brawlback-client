import { useEffect, useRef, useState } from "react";
import type { DolphinSetupPhase, DolphinSetupProgress, DolphinSetupStatus } from "./app-model";
import {
  dolphinDownloadAvailable,
  dolphinSetupStatus,
  installDolphin,
  installDolphinArchive,
  selectDolphinArchive,
  subscribeDolphinSetupProgress,
  updateDolphin,
} from "./services/native";

export function useDolphinSetup(serverUrl: string, canCheckRemote: boolean) {
  const [phase, setPhase] = useState<DolphinSetupPhase>("checking");
  const [progress, setProgress] = useState<DolphinSetupProgress>({ phase: "resolving", downloaded: 0, total: 0 });
  const [error, setError] = useState("");
  const [warning, setWarning] = useState("");
  const [updating, setUpdating] = useState(false);
  const [selecting, setSelecting] = useState(false);
  const [downloadAvailable, setDownloadAvailable] = useState(false);
  const [installation, setInstallation] = useState<DolphinSetupStatus | null>(null);
  const working = useRef(false);
  const silentBackground = useRef(false);
  const startupChecked = useRef(false);
  const operation = useRef(0);
  const mounted = useRef(false);
  const serverUrlRef = useRef(serverUrl);
  serverUrlRef.current = serverUrl;

  useEffect(() => {
    mounted.current = true;
    let disposed = false;
    let unsubscribe: (() => void) | undefined;
    void (async () => {
      const stop = await subscribeDolphinSetupProgress((next) => {
        if (disposed || !working.current) return;
        // Background update checks stay invisible unless an actual platform download begins.
        if (silentBackground.current && next.phase === "resolving") return;
        setProgress(next);
        setPhase(next.phase);
      });
      if (disposed) { stop(); return; }
      unsubscribe = stop;
      const status = await dolphinSetupStatus();
      if (disposed) return;
      setInstallation(status);
      setPhase(status.ready ? "ready" : "prompt");
    })().catch((reason) => {
      if (!disposed) { setError(String(reason)); setPhase("error"); }
    });
    return () => { disposed = true; mounted.current = false; unsubscribe?.(); };
  }, []);

  useEffect(() => {
    if (!canCheckRemote || !installation || startupChecked.current) return;
    startupChecked.current = true;
    if (installation.updateMode === "portable") return;
    if (!installation.ready) {
      void dolphinDownloadAvailable(serverUrlRef.current)
        .then((available) => { if (mounted.current) setDownloadAvailable(available); })
        .catch(() => { if (mounted.current) setDownloadAvailable(false); });
      return;
    }
    if (installation.updateMode === "latest" && !import.meta.env.DEV) {
      void run(true, false, true);
    }
  }, [canCheckRemote, installation]);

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

  async function run(update: boolean, useLatest = false, silent = false) {
    if (working.current) return;
    working.current = true;
    silentBackground.current = silent;
    operation.current += 1;
    setUpdating(update);
    setError("");
    setWarning("");
    setProgress({ phase: "resolving", downloaded: 0, total: 0 });
    if (!silent) {
      setPhase("resolving");
    }
    try {
      const message = update
        ? await updateDolphin(useLatest, serverUrlRef.current)
        : await installDolphin(serverUrlRef.current);
      const status = await dolphinSetupStatus();
      if (!status.ready) throw new Error(status.problem || "Dolphin setup is incomplete. Select a Dolphin release ZIP or retry the download.");
      if (mounted.current) { setInstallation(status); setWarning(message || ""); setPhase("ready"); }
    } catch (reason) {
      await failed(reason, useLatest);
    } finally {
      working.current = false;
      silentBackground.current = false;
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

  return {
    phase,
    progress,
    error,
    warning,
    updating,
    selecting,
    downloadAvailable,
    installation,
    chooseArchive,
    download: () => run(false),
    useLatest: () => run(true, true),
    ready: phase === "ready" && Boolean(installation?.ready),
  };
}
