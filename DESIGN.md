# Design System — nuaro Native (`apps/native`)

## Aesthetic Direction

**Precision Cinema Minimalism** — uniting Silo's midnight-cinema dark palette with Dieter Rams' functional restraint ("less, but better") and Vercel's crisp hairline geometry, optical alignment, and zero-noise monochrome discipline.

- **Mode**: Operate (media browsing, settings, management) transitioning to Experience (title detail, video/audiobook playback, reading).
- **Principle**: Media artwork carries the color; the interface is calibrated neutral obsidian, razor-sharp 1px hairlines, and crisp high-contrast typography. Color appears only for semantic meaning, and only as a small dot or glyph (see Signals).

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
| `surface-raised` | `#2e2e36` | `#292932` | Artwork placeholders, the chosen chip, tab or day |
| `border` | `#3a3a44` | `#34343d` | Standard 1px hairline border |
| `border-subtle` | `#222229` | `#191920` | Quiet internal row dividers |
| `border-strong` | `#6a6a77` | `#6a6a77` | Hovered control border & emphasis hairlines, at least 3:1 on the background |
| `foreground` | `#ededf0` | `#ededf0` | Primary text (~15.5:1 on background) |
| `muted-foreground` | `#a4a4ae` | `#a4a4ae` | Secondary labels, metadata, hints (≥6.2:1) |
| `subtle-foreground` | `#9696a2` | `#9696a2` | Quiet captions, shortcuts, overlines (≥4.5:1) |
| `primary` | `#ededf0` | `#ededf0` | The one main action; the lit dot of a switch |
| `primary-foreground` | `#141417` | `#000000` | Text/icons on primary fill |
| `wordmark` | `#91919d` | `#91919d` | Understated grey-on-grey title-bar wordmark |

### Signals

| Colour | Tokens | Means |
|---|---|---|
| Green `#57cb95` | `success` | Direct Play, available |
| Blue `#4fbaf3` | `player-info` | Direct Stream |
| Amber `#dda944` | `waiting`, `rating` | Transcoding, pending, stars |
| Red `#f58c89` | `favorite`, `refused`, `error-text` | Favourite, declined, error |
| Deep red `#c13b42` | `destructive` | Fill of a button that deletes |

The first four are equally bright and equally strong. A check is off-white or grey, never green: its shape already says done. A signal is a dot or a glyph; its pill, line or banner stays neutral with a normal border and off-white text. The player uses the `player-*` tokens, which stay dark in light themes.

## Off-white and the Chosen State

- Off-white fill (`primary`) is the one main action on a screen: Play, Shuffle, Save.
- Chosen is a raised ground (`surface-raised`) plus one off-white part: the outline of a chip or round button, the text of a tab or day.
- A switch is a 44 × 24 px outline with a 16 px lamp: a hollow 2 px ring when off, a filled dot when on. Shape tells the state, so it holds in every theme.

- An index is a scale, like the one on a radio: the letter bar writes every fifth letter and draws a tick for the others, and shows all of them under the pointer or the focus. The chosen letter has the outline of a chosen button.

## The Line and its Dot

The icon is a grey line that ends in an off-white dot as wide as the line. The app uses it for one thing: where you are. Grey (`border-strong`) is behind you, the dot is here, and what is ahead is the same grey at 30 %, or the track on the player. The dot is never wider than its line, and there is one per line.

| Where | Component | Notes |
|---|---|---|
| Video and audiobook timeline, volume | `Track` (`player.slint`) | 9 px, 12 px in use. Intro and credits are barely lighter than the track, chapter ticks are cut into it. |
| Progress on a card or an episode's picture | `Bar` (`widgets.slint`) | 6 px, 8 px from the edges. Its grey is lighter (`#8e8e9a`) because it is thin and lies on artwork. On a page (`page: true`: an audiobook, a manga chapter) it has the colours of `LineStop`. |
| Loading a title | `LaunchScreen` | The same `Track` in the place the timeline will have, with the dot where playback starts. The dot breathes while it loads, and holds still with reduced motion. |
| A season, the chapters of an audiobook | `LineStop` (`widgets.slint`) | 8 px beside the rows, cut 2 px between them. No dot when nothing or everything is watched. |
| Welcome, sign-in, add a server | `LinePage` (`connect.slint`) | The icon's n with a 64 px line. Its dot opens into the main button once everything is filled in. Text grows upwards, so fields and button stay in place. |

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

Everything else with round ends uses half its height. In `apps/native/src/snapshots.rs`, `status_screens` draws the chosen, status and error states in every theme, and `line_screens` the line and its dot in the sizes, themes and languages where it could break.

## Current Row in a List

The current row (the sidebar's open page, the chapter playing now) has a `surface-hover` ground, a 1px border and a semibold title. Never a side bar or other extra marker; the line above stands beside the whole list and marks progress, not the row. Rows that all have a border use `border-strong` on the current one; build them with `RowSurface` (`widgets.slint`). On the player it uses the `player-row` tokens. Menu checks keep their own style.

## Motion & Stability Rules

- **Single pace**: `Theme.pace` (`160ms` standard, `0ms` when Windows Animation Effects are off via `SPI_GETCLIENTAREAANIMATION`).
- **No flicker on state change**: Models (especially Settings rows and Home sections) update in place rather than tearing down widget trees.
- **Nothing moves when it arrives**: a page of rows loads as empty cards in the places of the real ones (`RowsPlaceholder`). A spinner is for lists whose shape is unknown.
- **Tools appear on the row in use**: "Explore all" and the arrows of a poster row show while it is pointed at or has the focus, and always after touch. They keep their place, so nothing moves.
- **No hover jitter**: Poster captions remain stationary; only the poster frame lifts cleanly (`3px`) with a subtle hairline brighten. Horizontal drag-scroll tracks the pointer 1:1 with zero lag; chevron buttons page smoothly.
- **Clamped overlays**: Every popup (`Select`, `More`, `Contents`, `ContextMenu`) uses deterministic sizing and window-bound clamping (`WindowBounds`) so it never clips off the right or bottom edge—flipping upward when near the bottom of the viewport.
- **Seek hold**: Seeking holds the released position cleanly until playback settles so progress bars never snap back.
