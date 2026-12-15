# Product

<!-- impeccable:product-schema 1 -->

## Platform

Native Windows 11 desktop (Rust, Slint, libmpv)

## Users

Self-hosted Silo media server users on Windows 11 who want a fast, lightweight native desktop client for watching 4K HDR/Dolby Vision movies and TV shows, listening to audiobooks, and reading ebooks/manga at their desk or on a home-theater display.

## Product Purpose

Granary delivers native desktop media playback and library browsing for Silo servers without browser codec, HDR, refresh-rate, or audio-passthrough limitations. Success means instant-feeling navigation, accurate HDR/SDR playback through libmpv (`gpu-next` on D3D11) with safe automatic display restore, and an ultra-minimal, modern interface that stays out of the way of the media.

## Positioning

Unlike watching Silo in a browser (or a heavy WebView wrapper), Granary is a single-process native Windows app (`apps/native`, Rust + Slint) paired with an in-process libmpv player that handles direct-play 4K HDR10/Dolby Vision, DXGI peak-brightness tone-mapping, optional HDR and refresh-rate switching with crash-safe restore, WASAPI exclusive/passthrough audio, and local/Seekr seek previews—all with zero telemetry and Windows Credential Manager token storage.

## Operating Context

- Primary surface: Native Windows 11 x64 desktop app in `apps/native` (Rust + Slint 1.19, Skia OpenGL renderer with software fallback, custom Win32 title bar with Snap Layouts, libmpv video window with transparent Slint controls overlay).
- Secondary surfaces: Public landing page and documentation site in `site/` (Next.js + Fumadocs static export); legacy Tauri/React app in `apps/desktop` kept temporarily for bundler config and legacy tests during the 2.0 native transition.
- Used on desktop monitors, high-refresh/VRR panels, OLED displays (where static chrome must fade during playback), and AV receivers.

## Capabilities and Constraints

- Browsing: Home with customizable rows, Libraries (Recommended/Library/Collections, A–Z rail, filters, sort, shuffle), Search, Watchlist/Favorites/History, Collections/Box Sets, Person, For You, Calendar, Requests, Notifications, Watch Together.
- Playback: Direct Play / Direct Stream / Transcode visibility and adaptive buffering step-down, seek previews (server trickplay, Seekr, or local decode), skip markers and marker editor, subtitle search/download/AI translate and styling, sleep timer, up next, ambient letterbox, theme music, per-series track memory.
- Audiobooks and Reading: Multi-part audiobook playback with chapter timelines and cross-part progress sync in the dedicated native audiobook player; native EPUB, CBZ, and PDF (`Windows.Data.Pdf`) reader.
- Constraints:
  - Must feel ultra minimal, modern, and lightweight—no heavy web bloat or unnecessary chrome.
  - Dark / true-black OLED-friendly theme; player controls and cursor fade out during playback.
  - Full keyboard control with layout-aware shortcuts.
  - Familiar to Silo users, while open to rethinking layouts beyond Silo's web app where it improves the desktop experience.
  - Signed in-app updates, no telemetry, tokens stored only in Windows Credential Manager.
  - English and German translations are supported in the codebase.

## Brand Commitments

- Name: **Granary** (wordmark in the custom title bar, bold, understated, no icon clutter).
- Voice: Plain, concise, direct English (no marketing slogans or filler).
- Existing brand assets: app icon (`apps/native/granary.ico`, `site/public/icon.svg`), Plus Jakarta Sans font (`apps/native/ui/fonts`), Lucide icons (`apps/native/ui/icons`).

## Evidence on Hand

- Product overview, feature list, and mock screenshots: `README.md`, `site/public/screens/`.
- Architecture decisions and native UI rationale: `docs/adr/0001-ui-strategy.md` through `docs/adr/0017-native-slint-ui.md`, `docs/research/native-ui.md`, `PROGRESS.md`.
- Note: Mock screenshots use generated artwork and fictional titles; do not fabricate user testimonials, ratings, or real-world performance claims beyond documented measurements in `docs/perf.md` and `docs/research/native-ui.md`.

## Product Principles

1. **Media first, chrome recedes**: Keep the interface ultra minimal and modern so artwork, video, and reading take center stage.
2. **Native speed and restraint**: Stay lightweight and responsive like a real desktop application, never like a web page in a frame.
3. **Display-safe playback**: Respect OLED screens, HDR calibration, refresh rates, and always restore display state cleanly.
4. **Keyboard-first usability**: Every core browsing and playback flow works smoothly with keyboard shortcuts as well as mouse.
5. **Respect user familiarity without being trapped by it**: Honor Silo's mental model while improving desktop ergonomics where warranted.

## Accessibility & Inclusion

- Full keyboard navigation and focus visibility across browsing, menus, and player controls.
- Layout-aware keyboard shortcuts (e.g., German keyboard layouts).
- Respects Windows reduced-motion preferences and provides high-contrast dark surfaces suitable for OLED viewing.
