# UI boundary

Files in this directory are the designer-owned presentation layer. They receive typed data and
callbacks and must not import `@tauri-apps/*`, `api.ts`, or open WebSockets.

- `AuthView.tsx`: loading, login, and registration.
- `MainView.tsx`: authenticated Play and Replays screens.
- `dialogs/`: modal dialogs.
  - `Modal.tsx`: shared backdrop, panel, header, and close transition. Build new dialogs on it.
  - `SettingsDialog.tsx`: settings sections, controller tags, and profile.
  - `SetupWizard.tsx`: first-run game file setup.
  - `LobbyDialogs.tsx`: create-lobby and password-protected lobby dialogs.
  - `overlays.tsx`: client update and export-lock dialogs.
- `shared.tsx`: selectors, loading indicators, errors, and stock-icon lookup.
- `DesignGallery.tsx`: server-free fixtures for visual work.

Run `npm run design` to open the fixture gallery. Use its bottom-right selector to inspect the
screen and overlay states. Change structure and styling here; preserve component prop contracts so
the controller in `../App.tsx` remains unaffected.

Backend/native boundaries:

- `../App.tsx`: live session state and action orchestration.
- `../api.ts`: HTTP and WebSocket transport.
- `../services/native.ts`: Tauri commands, events, file dialogs, and drag/drop.
- `../app-model.ts`: shared frontend view models and constants.
- `../theme/tokens.css`: global design tokens.
- `../styles.css`: current presentation rules.
