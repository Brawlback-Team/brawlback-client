# Brawlback client design system

## Direction

Brawlback is a modern-minimal desktop utility, not a marketing site. Its visual model is a competitive-play workbench: persistent player navigation on the left, the active social or replay workspace in the center, and match controls on the right. Information is separated with rules, spacing, and type hierarchy rather than containers nested inside rounded containers.

- Genre: modern-minimal desktop application
- Tone: precise, fast, technical, and restrained
- Structural family: Workbench for the main client, Split Intake for authentication/setup, Data Index for replays, and Inspector for settings
- Accent policy: turquoise is reserved for availability, selection, focus, and the single primary action in a view
- Shape policy: square surfaces, 2px controls, 4px overlays; circles only for avatars, status dots, toggles, and icon-only playback controls
- Enrichment: none; the product UI itself is the visual content

## Foundations

All implementation tokens live in `src/theme/tokens.css`. Components consume semantic names and must not introduce raw colors or font families.

### Color

| Role | Token | Value |
|---|---|---|
| Base | `--color-paper` | `oklch(13% 0.014 190)` |
| Raised base | `--color-paper-2` | `oklch(16% 0.016 190)` |
| Selected base | `--color-paper-3` | `oklch(20% 0.018 190)` |
| Primary ink | `--color-ink` | `oklch(96% 0.012 175)` |
| Secondary ink | `--color-ink-2` | `oklch(82% 0.018 180)` |
| Muted ink | `--color-muted` | `oklch(68% 0.022 190)` |
| Rule | `--color-rule` | `oklch(28% 0.022 190)` |
| Accent | `--color-accent` | `oklch(82% 0.16 166)` |
| Accent ink | `--color-accent-ink` | `oklch(16% 0.035 170)` |
| Danger | `--color-danger` | `oklch(72% 0.17 22)` |

### Typography

- Major headings and the wordmark: Bricolage Grotesque Variable
- Interface, controls, metadata, and running text: Geist Variable
- Bricolage Grotesque is intentionally limited to major headings and the brand; it must not appear on buttons, labels, rows, or dense controls
- Headings use roman weight, tight tracking, and sentence case
- Uppercase is reserved for compact directory metadata
- Numeric data uses tabular figures

### Spacing and shape

The spacing scale is based on 4px: 4, 8, 12, 16, 24, 32, 48, and 72px. Do not add one-off spacing values. Main application surfaces have no radius. Inputs use 2px, overlays use 4px, and only naturally circular controls use the pill radius.

## Component rules

- Use the shared `Icon` component in `src/ui/shared.tsx`; do not mix icon libraries or use emoji as controls.
- Use rows and dividers for players, lobbies, files, and replay records. Do not turn records into floating cards.
- A view gets one filled primary action. Secondary actions are outlined or text-only.
- Every interactive element needs default, hover, focus-visible, active, and disabled treatment.
- Inputs and adjacent buttons share a 44px minimum height. Focus uses an immediate 2px outline and never changes border width.
- Errors appear in the shared floating alert, not below unrelated controls.
- Overlays may use the sole elevated shadow. Application panels remain flat.
- Motion is limited to state communication: loading dots, toast entrance, challenge expiry, and selector disclosure. Reduced-motion disables it.

## View patterns

### Authentication and setup

Use the Split Intake composition: product statement on the left, task form on the right. Keep instructions literal and short. File paths must truncate within their bounds.

### Lobby

Keep the three-column Workbench. The player rail and chat scroll independently. Matchmaking controls stay in the upper right and lobby discovery below it. Do not wrap either group in a decorative card.

### Replays

Use a directory rail and a compact data index. Character portraits are metadata, not decorative hero imagery. Filenames and paths truncate before pushing actions out of bounds.

### Settings

Use an Inspector layout: a plain vertical navigation list and a single content plane. Rows contain a label, current value, and explicit change action. Never represent every setting as a button or tile.

## Tailwind bridge

Tailwind v4 is available for future designer work. Existing semantic tokens are exposed through the `@theme inline` block in `src/styles.css`. Prefer utilities such as `bg-bb-paper`, `text-bb-ink`, `border-bb-rule`, and `font-ui`; add new semantic bridges there rather than using arbitrary values.

## Token exports

### CSS custom properties

```css
:root {
  --color-paper: oklch(13% 0.014 190);
  --color-ink: oklch(96% 0.012 175);
  --color-muted: oklch(68% 0.022 190);
  --color-rule: oklch(28% 0.022 190);
  --color-accent: oklch(82% 0.16 166);
  --color-accent-ink: oklch(16% 0.035 170);
  --font-display: "Bricolage Grotesque Variable", sans-serif;
  --font-body: "Geist Variable", sans-serif;
}
```

### Tailwind v4

```css
@theme inline {
  --color-bb-paper: var(--color-paper);
  --color-bb-ink: var(--color-ink);
  --color-bb-muted: var(--color-muted);
  --color-bb-rule: var(--color-rule);
  --color-bb-accent: var(--color-accent);
  --font-heading: var(--font-display);
  --font-ui: var(--font-body);
}
```

### DTCG JSON

```json
{
  "color": {
    "paper": { "$type": "color", "$value": "oklch(13% 0.014 190)" },
    "ink": { "$type": "color", "$value": "oklch(96% 0.012 175)" },
    "muted": { "$type": "color", "$value": "oklch(68% 0.022 190)" },
    "rule": { "$type": "color", "$value": "oklch(28% 0.022 190)" },
    "accent": { "$type": "color", "$value": "oklch(82% 0.16 166)" }
  },
  "radius": {
    "surface": { "$type": "dimension", "$value": "0px" },
    "control": { "$type": "dimension", "$value": "2px" },
    "overlay": { "$type": "dimension", "$value": "4px" }
  }
}
```

### shadcn-compatible variables

```css
:root {
  --background: 13% 0.014 190;
  --foreground: 96% 0.012 175;
  --card: 16% 0.016 190;
  --card-foreground: 96% 0.012 175;
  --primary: 82% 0.16 166;
  --primary-foreground: 16% 0.035 170;
  --muted: 20% 0.018 190;
  --muted-foreground: 68% 0.022 190;
  --border: 28% 0.022 190;
  --ring: 88% 0.18 166;
  --radius: 0.125rem;
}
```
