import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import "@fontsource-variable/bricolage-grotesque";
import "@fontsource-variable/geist";
import "flag-icons/css/flag-icons.min.css";
import App from "./App";
import { DesignGallery } from "./ui/DesignGallery";
import "./theme/tokens.css";
import "./styles.css";

const savedTheme = localStorage.getItem("brawlback-theme");

const theme =
  savedTheme === "blurple" || savedTheme === "light" || savedTheme === "highContrast"
    ? savedTheme
    : "dark";

document.documentElement.dataset.theme = theme;
document.documentElement.style.colorScheme =
  theme === "light" ? "light" : "dark";

document.addEventListener("contextmenu", (event) => event.preventDefault());

createRoot(document.getElementById("root")!).render(
  <StrictMode>{import.meta.env.MODE === "design" ? <DesignGallery /> : <App />}</StrictMode>,
);