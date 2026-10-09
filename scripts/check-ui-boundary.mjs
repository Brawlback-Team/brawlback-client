import { readdirSync, readFileSync } from "node:fs";
import { extname, join, relative } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("../src/ui/", import.meta.url));
const forbidden = [
  [/@tauri-apps\//, "Tauri import"],
  [/from\s+["'][^"']*\/services\//, "native service import"],
  [/from\s+["'][^"']*\/api["']/, "network API import"],
  [/\bWebSocket\b/, "WebSocket access"],
  [/\bfetch\s*\(/, "fetch access"],
  [/\binvoke\s*\(/, "Tauri invoke access"],
];

function sourceFiles(directory) {
  return readdirSync(directory, { withFileTypes: true }).flatMap((entry) => {
    const path = join(directory, entry.name);
    if (entry.isDirectory()) return sourceFiles(path);
    return [".ts", ".tsx"].includes(extname(entry.name)) ? [path] : [];
  });
}

const violations = [];
for (const path of sourceFiles(root)) {
  const source = readFileSync(path, "utf8");
  for (const [pattern, description] of forbidden) {
    if (pattern.test(source))
      violations.push(`${relative(root, path)}: ${description}`);
  }
}

if (violations.length > 0) {
  console.error("UI boundary violations:\n" + violations.map((value) => `- ${value}`).join("\n"));
  process.exit(1);
}

console.log("UI boundary is clean.");
