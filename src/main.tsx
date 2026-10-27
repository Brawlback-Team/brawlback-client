import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import "@fontsource-variable/bricolage-grotesque";
import "@fontsource-variable/geist";
import "flag-icons/css/flag-icons.min.css";
import App from "./App";
import { DesignGallery } from "./ui/DesignGallery";
import "./theme/tokens.css";
import "./styles.css";

// Check if in dev mode or not
const bInDevMode = import.meta.env.DEV;

type Theme = "system" | "dark" | "blurple" | "light" | "highContrast";

const validThemes: Theme[] = [
  "system",
  "dark",
  "blurple",
  "light",
  "highContrast",
];

const savedTheme = localStorage.getItem("brawlback-theme");
const theme: Theme =
  savedTheme && validThemes.includes(savedTheme as Theme)
    ? (savedTheme as Theme)
    : "system";

const darkMode = window.matchMedia("(prefers-color-scheme: dark)");

function applyTheme(preference: Theme) {
  const resolvedTheme =
    preference === "system"
      ? darkMode.matches
        ? "dark"
        : "light"
      : preference;

  document.documentElement.dataset.theme = resolvedTheme;
  document.documentElement.style.colorScheme =
    resolvedTheme === "light" ? "light" : "dark";
}

applyTheme(theme);

darkMode.addEventListener("change", () => {
  const currentPreference =
    localStorage.getItem("brawlback-theme") ?? "system";

  if (currentPreference === "system") {
    applyTheme("system");
  }
});

document.addEventListener("contextmenu", (event) =>
  event.preventDefault(),
);

// Block keyboard shortcuts for things you don't necessarily want
const blockedWindowsShortcuts = new Set(["p", "j", "f", "g"]);
const blockedWindowsFunctionKeys = new Set(["f3"]);

// only add refresh if not in dev mode
if (!bInDevMode) {
  blockedWindowsShortcuts.add("r");
  blockedWindowsFunctionKeys.add("f5");
}

document.addEventListener("keydown", (evt) => {
  const key = evt.key.toLowerCase();
  // Nuke windows print, downloads, find, focus and refresh
  if ((evt.ctrlKey || evt.metaKey) && blockedWindowsShortcuts.has(key)) {
    evt.preventDefault();
  }
  // Nuke find, refresh
  if (blockedWindowsFunctionKeys.has(key)) {
    evt.preventDefault();
  }
}, { capture: true }
);

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    {import.meta.env.MODE === "design" ? <DesignGallery /> : <App />}
  </StrictMode>,
);