import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import "@fontsource-variable/bricolage-grotesque";
import "@fontsource-variable/geist";
import "@sableclient/twemoji-font";
import "flag-icons/css/flag-icons.min.css";
import "material-symbols/sharp.css";
import App from "./App";
import { DesignGallery } from "./ui/DesignGallery";
import "./theme/tokens.css";
import "./styles.css";

createRoot(document.getElementById("root")!).render(
  <StrictMode>{import.meta.env.MODE === "design" ? <DesignGallery /> : <App />}</StrictMode>,
);
