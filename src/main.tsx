import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import "@fontsource-variable/bricolage-grotesque";
import "@fontsource-variable/geist";
import "flag-icons/css/flag-icons.min.css";
import App from "./App";
import { DesignGallery } from "./ui/DesignGallery";
import "./theme/tokens.css";
import "./styles.css";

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

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    {import.meta.env.MODE === "design" ? <DesignGallery /> : <App />}
  </StrictMode>,
);