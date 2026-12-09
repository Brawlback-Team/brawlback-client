// Starts the debug client that `npm run tauri:debug` just built. Anything after `--` on the npm
// command line gets passed along, so `npm run tauri:debug -- --test-server-url ...` still works.
import { spawn } from "node:child_process";
import { existsSync } from "node:fs";
import { fileURLToPath } from "node:url";

const name = process.platform === "win32" ? "brawlback-client.exe" : "brawlback-client";
const executable = fileURLToPath(new URL(`../src-tauri/target/debug/${name}`, import.meta.url));

if (!existsSync(executable)) {
  console.error(`No debug client at ${executable}. Did the build fail?`);
  process.exit(1);
}

const child = spawn(executable, process.argv.slice(2), { stdio: "inherit" });
child.on("exit", (code) => process.exit(code ?? 0));
