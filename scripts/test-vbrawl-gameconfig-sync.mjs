import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";

if (process.platform !== "win32") {
  console.log("vBrawl GameConfig synchronization test skipped on this platform.");
  process.exit(0);
}

const script = fileURLToPath(new URL("./test-vbrawl-gameconfig-sync.ps1", import.meta.url));
const shell = process.env.SystemRoot
  ? `${process.env.SystemRoot}\\System32\\WindowsPowerShell\\v1.0\\powershell.exe`
  : "powershell.exe";
delete process.env.PSModulePath;
const result = spawnSync(
  shell,
  ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", script],
  { stdio: "inherit" },
);

if (result.error) throw result.error;
process.exit(result.status ?? 1);
