import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import "@fontsource-variable/bricolage-grotesque";
import "@fontsource-variable/geist";
import "flag-icons/css/flag-icons.min.css";
import App from "./App";
import { DesignGallery } from "./ui/DesignGallery";
import "./theme/tokens.css";
import "./styles.css";

const theme =
  localStorage.getItem("brawlback-theme") === "light"
    ? "light"
    : "dark";

document.documentElement.dataset.theme = theme;
document.documentElement.style.colorScheme = theme;

document.addEventListener("contextmenu", (event) => event.preventDefault());

createRoot(document.getElementById("root")!).render(
  <StrictMode>{import.meta.env.MODE === "design" ? <DesignGallery /> : <App />}</StrictMode>,
);
