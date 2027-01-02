# Design System — Granary Native (`apps/native`)

## Aesthetic Direction

**Precision Cinema Minimalism** — uniting Silo's midnight-cinema dark palette with Dieter Rams' functional restraint ("less, but better") and Vercel's crisp hairline geometry, optical alignment, and zero-noise monochrome discipline.

- **Mode**: Operate (media browsing, settings, management) transitioning to Experience (title detail, video/audiobook playback, reading).
- **Principle**: Media artwork carries the color; the interface is calibrated neutral obsidian, razor-sharp 1px hairlines, and crisp high-contrast typography. Color appears only for semantic meaning (Direct Play green, Direct Stream cyan, Transcoding/warning amber, Destructive red, Favorite rose, Rating gold).

The icon, the website and the README follow the same direction. The `design` skill (`.claude/skills/design/`) says how.

## Color Tokens (`apps/native/ui/theme.slint`)

**Midnight Cinema** is the default and **True Black (OLED)** its OLED variant; both are listed below. The other themes, dark and light, fill the same tokens and live in `apps/native/src/themes.rs`.

| Token | Midnight Cinema | True Black (OLED) | Role |
|---|---|---|---|
| `sidebar` | `#0f0f12` | `#000000` | Navigation chrome rail |
| `background` | `#141417` | `#000000` | Primary canvas |
| `card` / `surface` | `#1c1c20` | `#111114` | Elevated containers, inputs, grouped settings |
| `popover` | `#1a1a1f` | `#0e0e11` | Floating menus, dropdowns, toasts |
| `surface-hover` | `#26262d` | `#202027` | Interactive hover & active subtle ground |
| `surface-raised` | `#2e2e36` | `#292932` | Artwork placeholders, switch tracks, raised pills |
| `border` | `#3a3a44` | `#34343d` | Standard 1px hairline border |
| `border-subtle` | `#222229` | `#191920` | Quiet internal row dividers |
| `border-strong` | `#5b5b68` | `#51515d` | Hovered control border & emphasis hairlines |
| `foreground` | `#ededf0` | `#ededf0` | Primary text (~15.5:1 on background) |
| `muted-foreground` | `#a4a4ae` | `#a4a4ae` | Secondary labels, metadata, hints (≥6.2:1) |
| `subtle-foreground` | `#9696a2` | `#9696a2` | Quiet captions, shortcuts, overlines (≥4.5:1) |
| `primary` | `#ededf0` | `#ededf0` | Primary actions, active selections |
| `primary-foreground` | `#141417` | `#000000` | Text/icons on primary fill |
| `wordmark` | `#91919d` | `#91919d` | Understated grey-on-grey title-bar wordmark |

Semantic accents: `success` (`#34d399`), `waiting` (`#fbbf24`), `refused` (`#f87171`), `destructive` (`#cd323a`), `error-text` (`#fca5a5`), `favorite` (`#f43f5e`), `rating` (`#fcd34d`).

## Typography

Single typeface: **Plus Jakarta Sans** (self-hosted Latin + Latin-Ext in `apps/native/ui/fonts/`). Monospace (`Consolas`) reserved strictly for logs, stats, room codes, and numeric timestamps where alignment matters.

- **Scale**:
  - `text-xs`: `12px` — metadata, hints, badges, timestamps
  - `text-sm`: `13.5px` — UI controls, sidebar items, settings labels, card titles
  - `text-base`: `14.5px` — body copy, overviews, primary buttons
  - `text-lg`: `18px` — section headings, row titles, card headers (`font-weight: 600–700`, tracking `-0.2px`)
  - `text-xl`: `20px` — sub-headings (`tracking: -0.3px`)
  - `text-2xl`: `24px` — dialog/panel titles (`tracking: -0.5px`)
  - `text-3xl`: `30px` — page titles (`font-weight: 700`, tracking `-0.7px`)
  - `text-5xl`: `44px` — hero display titles (`font-weight: 700–800`, tracking `-1.2px`)
- **Measure**: Prose blocks (`overview`, `about`, settings cards) capped at `640px–760px`.

## Spacing & Radius Grammar

4px base grid; generous outer breathing room, tight internal groups.

- `radius-lg`: `14px` — hero banners, major cards, panels, settings group cards, player floating menus
- `radius`: `12px` — poster cards, episode cards, alert banners, profile tiles
- `radius-sm`: `8px` — buttons, inputs, popups, sidebar rows, segmented containers
- `radius-xs`: `6px` — menu items, small badges, inline pills

## Current Row in a List

The current row (the sidebar's open page, the chapter playing now) has a `surface-hover` ground, a 1px border and a semibold title. Never a side bar or other extra marker. Rows that all have a border use `border-strong` on the current one; build them with `RowSurface` (`widgets.slint`). On the player it uses the `player-row` tokens, which stay dark in light themes. Tabs, chips and menu checks keep their own styles.

## Motion & Stability Rules

- **Single pace**: `Theme.pace` (`160ms` standard, `0ms` when Windows Animation Effects are off via `SPI_GETCLIENTAREAANIMATION`).
- **No flicker on state change**: Models (especially Settings rows and Home sections) update in place rather than tearing down widget trees.
- **No hover jitter**: Poster captions remain stationary; only the poster frame lifts cleanly (`3px`) with a subtle hairline brighten. Horizontal drag-scroll tracks the pointer 1:1 with zero lag; chevron buttons page smoothly.
- **Clamped overlays**: Every popup (`Select`, `More`, `Contents`, `ContextMenu`) uses deterministic sizing and window-bound clamping (`WindowBounds`) so it never clips off the right or bottom edge—flipping upward when near the bottom of the viewport.
- **Seek hold**: Seeking holds the released position cleanly until playback settles so progress bars never snap back.
