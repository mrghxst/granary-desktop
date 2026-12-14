# Design System — Granary Native (`apps/native`)

## Aesthetic Direction

**Precision Cinema Minimalism** — uniting Silo's midnight-cinema dark palette with Dieter Rams' functional restraint ("less, but better") and Vercel's crisp hairline geometry, optical alignment, and zero-noise monochrome discipline.

- **Mode**: Operate (media browsing, settings, management) transitioning to Experience (title detail, video/audiobook playback, reading).
- **Principle**: Media artwork carries the color; the interface is calibrated neutral obsidian, razor-sharp 1px hairlines, and crisp high-contrast typography. Color appears only for semantic meaning (Direct Play green, Direct Stream cyan, Transcoding/warning amber, Destructive red, Favorite rose, Rating gold).

## Color Tokens (`apps/native/ui/theme.slint`)

Two dark palettes: **Midnight Cinema** (default) and **True Black (OLED)**.

| Token | Midnight Cinema | True Black (OLED) | Role |
|---|---|---|---|
| `sidebar` | `#0d0d10` | `#000000` | Navigation chrome rail |
| `background` | `#121215` | `#000000` | Primary canvas |
| `card` / `surface` | `#18181c` | `#0d0d10` | Elevated containers, inputs, grouped settings |
| `popover` | `#16161a` | `#0a0a0c` | Floating menus, dropdowns, toasts |
| `surface-hover` | `#212127` | `#17171b` | Interactive hover & active subtle ground |
| `surface-raised` | `#27272e` | `#1f1f25` | Artwork placeholders, switch tracks, raised pills |
| `border` | `#26262d` | `#1f1f25` | Standard 1px hairline border |
| `border-subtle` | `#1e1e24` | `#16161b` | Quiet internal row dividers |
| `border-strong` | `#3a3a44` | `#32323c` | Hovered control border & emphasis hairlines |
| `foreground` | `#ededf0` | `#ededf0` | Primary text (~15.5:1 on background) |
| `muted-foreground` | `#9a9aa6` | `#9a9aa6` | Secondary labels, metadata, hints (≥6.2:1) |
| `subtle-foreground` | `#747480` | `#747480` | Quiet captions, shortcuts, overlines (≥4.5:1) |
| `primary` | `#ededf0` | `#ededf0` | Primary actions, active selections |
| `primary-foreground` | `#111114` | `#000000` | Text/icons on primary fill |
| `wordmark` | `#3c3c45` | `#3c3c45` | Understated grey-on-grey title-bar wordmark |

Semantic accents: `success` (`#34d399`), `waiting` (`#fbbf24`), `refused` / `destructive` (`#ef4444`), `error-text` (`#fca5a5`), `favorite` (`#f43f5e`), `rating` (`#fcd34d`).

## Typography

Single typeface: **Plus Jakarta Sans** (self-hosted Latin + Latin-Ext in `apps/native/ui/fonts/`). Monospace (`Consolas`) reserved strictly for logs, stats, room codes, and numeric timestamps where alignment matters.

- **Scale**:
  - `text-xs`: `12px` — metadata, hints, badges, timestamps
  - `text-sm`: `13px` — UI controls, sidebar items, settings labels, card titles
  - `text-base`: `14px` — body copy, overviews, primary buttons
  - `text-lg`: `18px` — section headings, row titles, card headers (`font-weight: 600–700`, tracking `-0.2px`)
  - `text-xl`: `20px` — sub-headings (`tracking: -0.3px`)
  - `text-2xl`: `24px` — dialog/panel titles (`tracking: -0.5px`)
  - `text-3xl`: `30px` — page titles (`font-weight: 700`, tracking `-0.7px`)
  - `text-5xl`: `44px` — hero display titles (`font-weight: 700–800`, tracking `-1.2px`)
- **Measure**: Prose blocks (`overview`, `about`, settings cards) capped at `640px–760px`.

## Spacing & Radius Grammar

4px base grid; generous outer breathing room, tight internal groups.

- `radius-lg`: `14px` — hero banners, major cards, panels, settings group cards, player floating menus
- `radius`: `10px` — poster cards, episode cards, alert banners, profile tiles
- `radius-sm`: `8px` — buttons, inputs, popups, sidebar rows, segmented containers
- `radius-xs`: `6px` — menu items, small badges, inline pills

## Motion & Stability Rules

- **Single pace**: `Theme.pace` (`150ms` standard, `0ms` when Windows Animation Effects are off via `SPI_GETCLIENTAREAANIMATION`).
- **No flicker on state change**: Models (especially Settings rows and Home sections) update in place rather than tearing down widget trees.
- **No hover jitter**: Poster captions remain stationary; only the poster frame lifts cleanly (`3px`) with a subtle hairline brighten. Horizontal drag-scroll tracks the pointer 1:1 with zero lag; chevron buttons page smoothly.
- **Clamped overlays**: Every popup (`Select`, `More`, `Contents`, `ContextMenu`) uses deterministic sizing and window-bound clamping (`WindowBounds`) so it never clips off the right or bottom edge—flipping upward when near the bottom of the viewport.
- **Seek hold**: Seeking holds the released position cleanly until playback settles so progress bars never snap back.
