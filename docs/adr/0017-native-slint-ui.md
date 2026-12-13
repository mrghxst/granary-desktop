# ADR-0017: Native UI in Slint, replacing the WebView2 UI

- Status: Accepted (migration in progress)
- Date: 2026-12-13
- Inputs:
  - `docs/research/native-ui.md` (a1047fb): Slint vs egui vs the WebView2 UI; Slint recommended.
  - Owner request (2026-12-13): rebuild every screen in Slint, keep all features, filters and search; the sidebar's
    bottom items fixed while the libraries scroll; a home row title opens its "explore all" page as in Silo; the title
    bar shows only "Granary" in bold, grey on grey, no icon; lightweight and minimal.
  - Silo `internal/apiv2/catalog_items.go@db2ac8d8` L33-36: `listCatalogItems` takes `source=section` with
    `section_id` and `scope` (`home`/`library`); the web app's `buildSectionCatalogHref`
    (`web/src/pages/catalogSearchParams.ts@db2ac8d8` L334) uses it for a row's full list.

## Decision

- A new crate `apps/native` (`granary-native`) builds the app with Slint 1.19 (winit backend, Skia OpenGL renderer,
  software renderer as fallback). UI in `apps/native/ui/*.slint`, compiled at build time.
- The host modules of the Tauri app (silo, catalog, playback, settings, update, books, together, seekr, …) are
  copied unchanged behind `src/shim.rs`, a small stand-in for the Tauri APIs they used (managed state, events,
  async runtime, window). Logic stays identical; only the UI layer is new.
- Window: one Win32 main window with a custom title bar (`WM_NCCALCSIZE`/`WM_NCHITTEST`, Snap Layouts on the
  maximise button). The mpv video child window sits over the UI while playing; the player controls are a separate
  see-through Slint window owned by the main window.
- Artwork goes through the existing artwork cache and is decoded and scaled once per size into a memory LRU.
- Navigation is a history in Rust with each page's scroll position; results for a page already left are dropped.
- The in-app updater keeps the same feed and minisign key, without tauri-plugin-updater.
- `apps/desktop` stays until every screen is ported and checked, then is removed with the packaging switch.

## Consequences

- No WebView2 process tree: lower memory and start time (to be measured against docs/perf.md).
- The reader (EPUB/PDF/CBZ) needs a native renderer; until then it stays in the WebView build.
- Icons: lucide SVGs (ISC) in `apps/native/ui/icons`; font: Plus Jakarta Sans TTF (OFL-1.1) in `apps/native/ui/fonts`.
