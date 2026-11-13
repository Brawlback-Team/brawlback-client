import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";
import svgr from "vite-plugin-svgr";
import { version } from "./package.json";

export default defineConfig({
  plugins: [react(), tailwindcss(), svgr()],
  define: {
    __APP_VERSION__: JSON.stringify(version),
  },
  clearScreen: false,
  server: {
    host: "127.0.0.1",
    port: 1420,
    strictPort: true,
    // On Windows the watcher holds every folder it watches open, which blocks renaming them, so
    // it must stay out of src-tauri, where the dev build installs game configs into target/debug.
    watch: { ignored: ["**/src-tauri/**"] },
  },
});