import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";

if (process.platform !== "win32") {
  console.log("vBrawl GameConfig synchronization test skipped on this platform.");
  process.exit(0);
}

const script = fileURLToPath(new URL("./test-vbrawl-gameconfig-sync.ps1", import.meta.url));
const result = spawnSync(
  "powershell.exe",
  ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", script],
  { stdio: "inherit" },
);

if (result.error) throw result.error;
process.exit(result.status ?? 1);
