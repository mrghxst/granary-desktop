# PROGRESS
Last updated: 2026-11-08 | Current phase: done | Last commit: 6a14e97 before the Gate 10 commit (each Log line names its commit)

## Phases
- [x] 0 Preflight & private repo — DONE (commit a0e7d04) — gate: gh repo view visibility=PRIVATE, skeleton pushed, PROGRESS.md + CLAUDE.md present
- [x] 1 Research & ADRs — DONE — gate: 5 research docs with Sources, ADR-0001..0006, reviewer docs/reviews/phase-1.md PASS WITH FINDINGS, all 6 medium + 15 low resolved
- [x] 2 Risk spike: mpv + overlay + HDR — DONE (commit 9a1a87e) — gate: self-test 16/16 (SDR, video-sync=audio), HDR round-trip exit 0, restore-safety scenarios pass, reviewer docs/reviews/phase-2.md PASS WITH FINDINGS, 2 high + 5 medium + 8 low resolved
- [x] 3 Scaffold, CI, project skills — DONE (commit 508e26c) — gate: verify.ps1 exit 0 (11 steps), tauri dev launches (libmpv api 2.6, single-instance, owner-checked restore), CI green, reviewer docs/reviews/phase-3.md FAIL → 4 high + 6 medium + 8 low resolved
- [x] 4 Silo connectivity & auth — DONE (commit 6573af4 + review fixes) — gate: verify.ps1 exit 0, CI green, contract tests vs OAS subset @6791aac, mocked add → login → PIN → libraries flow (live test blocked: no .env.local), reviewer docs/reviews/phase-4.md FAIL → 1 high + 2 medium + 2 low resolved
- [x] 5 UI (web-app parity) — DONE (commit bd2369b + review fixes) — gate: verify.ps1 exit 0, CI green, vitest flow + host E2E test, ui-evidence.mjs 13/13 checks with 14 screenshots (docs/evidence/phase-5), reviewer docs/reviews/phase-5.md PASS WITH FINDINGS → 5 medium + 3 low resolved
- [x] 6 Native playback & progress sync — DONE — gate: verify.ps1 exit 0 (11 steps), playback evidence 17/17 (docs/evidence/phase-6, mock server + ffmpeg clips, d3d11va), progress/stop/recovery controller tests, reviewer docs/reviews/phase-6.md PASS WITH FINDINGS → 5 medium + 6 low resolved (L1–L3, L7–L9), L4–L6/L10 deferred below
- [x] 7 Display & audio (auto-HDR, refresh match, passthrough) — DONE — gate: verify.ps1 exit 0, display crate 36 + app 56 tests (mode selection, restore, leftover marker, refused HDR, live retune), display_roundtrip exit 0 (mains: HDR + refresh; battery: HDR refusal + refresh), output-evidence 17/17 (mains and battery runs), MANUAL_TEST_CHECKLIST A.1–A.15 / B.1–B.6, reviewer docs/reviews/phase-7.md PASS WITH FINDINGS → 7 medium + L1/L3/L6/L7 resolved, L2/L4/L5/L8 deferred below
- [x] 8 Polish — DONE — gate: verify.ps1 exit 0 (11 steps, vitest 47), docs/perf.md (cold start 778 ms median, idle 455 MiB / 7 processes, TTFF 1.46 s SDR / 1.61 s HDR10 4K), native-keys evidence 3/3 (German layout), reviewer docs/reviews/phase-8.md PASS WITH FINDINGS → 2 medium + L1/L5/L6 resolved, other lows re-targeted or accepted below
- [x] 9 Packaging & release workflow — DONE — gate: local installer (release-build.ps1) and CI installer (release run 42428189010 on dd9b7a8, draft release v0.1.0-dev, isDraft=true, SHA-256 a78a23e5…091d verified), install-test.ps1 PASSED on the CI asset (docs/evidence/phase-9/install-test-ci.txt), CI green, reviewer docs/reviews/phase-9.md FAIL → H1 + M1 + M2 + L1–L5 resolved
- [x] 10 Final verification & handoff — DONE — gate: clean clone of dd9b7a8 (pnpm install --frozen-lockfile, fetch-libmpv, verify.ps1 12 steps, release build) all exit 0 (docs/evidence/phase-10/clean-clone.txt), reviewer docs/reviews/final.md PASS WITH FINDINGS → M1 + L1–L5 resolved, security review docs/security.md (cargo audit 0 vulnerabilities, pnpm audit clean), docs complete, CI green, FINAL REPORT printed

## Current step
After 2.0.0-beta.2 (2026-12-14, owner's request "port the audiobook player screen ... check every screen"): the
audiobook player screen (`BookView` in `ui/player.slint`, `book_*` in `src/player.rs`) is ported and checked in mock
mode on screen: cover, chapter chip, next chapter across parts, chapter list pick across parts, speed 1.5× with the
remaining times scaled. Every sidebar page, servers, profiles, title pages, search and Settings were looked at in
mock mode; fixes: poster tags stacked, shortcut-list arrows, square audiobook cover, chapter row bar, centred profile
avatars, wider server list. Not checked on screen: the marker editor (popup rows only take real mouse input in the
background), theme music, sleep timer menu choices, mini player while a book plays.

After 2.0.0-beta.1 (2026-12-14, owner's request "port the remaining screens"): subtitle search/download/translate
and style panels (`subtitle_tools.rs`), theme music (`theme_music.rs`, second audio-only libmpv), marker editor
(`pages/markers.rs`), trailers and extras row, launch artwork and ambient letterbox (`seek_preview::ambient`)
are ported. Unit-tested; not checked on screen (synthetic mouse input on the test machine left frames stale and
popup clicks unreliable, also on the released build).

2.0.0-beta.1 (2026-12-14, owner's request "Finish, then release"): the native Slint app (`apps/native`) replaces the
WebView app in the installer. `scripts/release-build.ps1` builds `granary-native` and packages it with `tauri bundle`
under the old installer (same install folder, registry keys, hooks, updater switches and signing key), so installed
0.8.x apps update in place; WebView2 is no longer installed. Ported since the list below: every page, player menus and
shortcuts, up next, sleep timer, streaming quality menu, home rows editor, audiobooks (parts, chapters, book
progress), German translation (`apps/native/translations`, Settings → Language), seek previews (Seekr, else local
frames; `src/seek_preview.rs`). Still not in the native app: ambient letterbox, subtitle search/appearance/translation, marker editor, trailers/extras, theme
music, launch screen artwork, a dedicated audiobook player screen (books play in the video player). `apps/desktop`
stays for the bundler config and its tests until those are ported.
Earlier (ADR-0017, 2026-12-13, owner's request): rebuilding every screen in Slint in `apps/native`, next to the
Tauri app until parity. Done: shell (title bar, fixed-bottom sidebar), servers, add server, sign-in, profiles, home
with rows; row titles open "explore all" (`source=section`); explore, library grid (sort, filters, A–Z, shuffle),
lists and search; title page (hero, track/version/quality choices, flags, rating, episodes, cast, box set, similar);
player controls window (seek, skip, volume, audio/subtitle menus, fullscreen, previous/next, autoplay next episode).
Next: person, collections, calendar, requests, notifications, recommendations, watch party, settings, about,
audiobooks/reader; then packaging and removing `apps/desktop`. Not yet ported (were in the WebView player/title page,
must come back before parity): seek previews, quality menu and buffering prompt in the player, subtitle search/
appearance/translation, sleep timer and "Are you still watching?", up-next card, ambient letterbox, Watch Together,
markers editor, trailers/extras, theme music, per-series track memory, launch screen artwork.
0.5.0 (2026-11-17): feature roadmap R1 to R10 done and released as a public pre-release. Next: whatever the owner picks from the open items below.
Unreleased (2026-11-18): streaming quality and transcoding made visible (play-method chip, quality menu with reasons, per-computer Settings → Streaming quality, item-page quality choice, lowering quality when buffering per the server's design; ADR-0014), and audiobook covers and book page in the web's layout. Not cut as a version.
0.2 web-app parity round (user list of 8 items): detail page + player, library tabs/infinite scroll/A–Z rail/monochrome icon/poster tags, seek previews done; next for files without trickplay, README + Pages site.
All phases DONE (0.1.0); 0.1.1 fixes the hidden video under the overlay; 0.2.0 adds web-app parity features, local seek previews and the website. Remaining human steps: see "Blocked / needs human" and MANUAL_TEST_CHECKLIST.md.

### Feature roadmap (owner's choice, 2026-11-16)
Ported from the Silo web app, in this order; each step starts with its endpoints in `docs/research/silo-api.md`.
- [x] R1 Favorites, Watchlist and History pages (`list/:source`, catalog read with `source`; checked on the owner's server 2026-11-16)
- [x] R2 Collections pages, box-set pages, read side (2026-11-16). Open: collection editor; box sets as cards in library browsing and search (`searchCatalogBoxSets`); contract fixtures for the new operations
- [x] R3 Calendar (`calendar`, `getCalendar` by week with Following, Trending, Everything; checked on the owner's server 2026-11-17). Open: per-library filter
- [x] R4 Recommendations pages ("For You": `getDiscover` rows, taste summary, a page per row; checked on the owner's server 2026-11-17). Open: row titles are the server's English labels
- [x] R5 Requests (discover rows, search, request a title, own requests with withdraw; read side checked on the owner's server 2026-11-17, creating and withdrawing only against the mock). Open: title detail, season choice, follow, browse by genre/network/studio, see-all pages, more than 50 own requests
- [x] R6 Notifications (inbox page, unread badge in the sidebar, mark read; reading checked on the owner's server 2026-11-17, marking read only against the mock). Open: day groups and grouping a series' episodes, muting a series, more than 100 entries, desktop toasts
- [x] R7 Theme music on title pages (done: setting, Web Audio playback, docs §4.1g; no title on the test server has a theme, grant path checked live via 404 only); customise home screen (done: "Edit home rows" on the home page, docs §4.1h; read checked live, saving checked with contract and component tests only)
- [x] R8 Player: sleep timer, "still watching", subtitle appearance, subtitle search and translation, ambient
  letterbox, marker editing, Watch Together
  - [x] R8a sleep timer and "Are you still watching?" (client only; countdown and the end-of-file gate checked live in mock mode, the card itself only by code review)
  - [x] R8b subtitle appearance (server effective value + device override, mpv options; checked live in mock mode, the rendered look not inspected)
  - [x] R8c subtitle search, download and AI translation (status and search checked live read-only: 3 providers, 40 results; download and plan refresh checked in mock mode; auto-select of the new track and translation polling only by tests)
  - [x] R8d ambient letterbox (opt-in setting; bands placed from mpv's display aspect, drawn from the current seek preview; checked in mock mode with local previews: 40 px bands drawn in a 1646×1006 window; server trickplay and Seekr sources only by type checks)
  - [x] R8e marker editing (item page; permission and the stored markers read live read-only: admin on the primary profile, IntroDB segments listed; saving checked in mock mode and by the contract test, not against the real server)
  - [x] R8f Watch Together, scoped (host-pick party from a title page, join by code, synced play/pause/seek, readiness, clock offset; HTTP operations by contract test, the room socket by a local socket test, join/start/refusal/leave in mock mode, which has no room socket. Not checked against a real room: rooms are writes on the owner's server. Open: vote rooms and suggestions, staged lobby, shared picker, invite links, policy switch, source fallback, buffering frames)
- [x] R9 Audiobook player (book timeline across parts, chapters, speed, skips, sleep timer, book position via `syncProgress`; parts, chapters and metadata read live read-only from the owner's Audiobooks library; playing, chapter jumps across parts, speed and the next part checked in mock mode; not played on the owner's server since that writes progress. Open: author/series/narrator browsing, smart rewind, a mini player while browsing)
- [x] R10 Ebook and manga reader (ADR-0013: EPUB, PDF via pdfjs-dist, CBZ; manga chapters by volume with next chapter and right-to-left; progress via `getEbookProgress`/`saveEbookProgress` as `fraction:` locations. Contract test for progress and file bytes; host archive tests; EPUB parsing and sanitiser tests; open, contents, scroll, restore, PDF paging, comic paging, RTL and next chapter checked in mock mode with generated books. Not checked against a real server: the owner's server has no ebook or manga library. Open: CBR, FB2, unconverted MOBI, paginated EPUB columns, CSS fonts, annotations, reader-config sync, CFI-exact positions)

Not wanted: the web app's extra settings and account pages, taste-seed onboarding. Seek previews stay an app
feature: the owner does not want server trickplay generated for the libraries.
Releases: tags are published by the workflow as public pre-releases; no drafts (2026-11-16).

## Decisions (link ADRs)
- [ADR-0001](docs/adr/0001-ui-strategy.md) UI: own React UI with Silo design tokens (option C).
- [ADR-0002](docs/adr/0002-player-integration.md) Player: in-process libmpv (libmpv2-sys 4.0.1) via `wid`.
- [ADR-0003](docs/adr/0003-window-overlay-architecture.md) Window: single Tauri window, video child HWND under WebView2; fallback owned overlay.
- [ADR-0004](docs/adr/0004-http-auth-token-storage.md) Rust-side HTTP, tokens in Credential Manager, origin-scoped credentials.
- [ADR-0005](docs/adr/0005-packaging-licensing-updates.md) shinchiro v3 libmpv pinned + private mirror, NSIS per-user, no auto-update.
- [ADR-0006](docs/adr/0006-display-refresh-hdr-restore-policy.md) Refresh/HDR policy and restore marker.
- [ADR-0007](docs/adr/0007-workspace-toolchain-ci.md) Workspaces, frontend toolchain (TS 6.0.3 for typescript-eslint), Rust 1.99.1 pin, CI/release workflows.
- [ADR-0008](docs/adr/0008-native-playback-pipeline.md) Playback: loopback media relay (no credentials in mpv), one controller per attempt, single-task player host, overlay hiding, up-next anchoring, events socket.
- [ADR-0009](docs/adr/0009-seek-previews.md) Seek previews without server trickplay: second headless libmpv handle on the relay URL (direct play only), keyframe seek + screenshot, lavfi tone-mapping for HDR; AIOStreams' approach researched (container index + libavcodec), not used because our FFmpeg is static.
- [ADR-0010](docs/adr/0010-artwork-cache.md) Bounded on-disk artwork cache (300 MiB, LRU, Continue Watching art kept, weekly revalidation, offline fallback).
- [ADR-0011](docs/adr/0011-seekr-previews.md) Seek-preview source chain server → Seekr → local (reorderable, each switchable); Seekr key in Credential Manager, sheets proxied by the host.
- [ADR-0012](docs/adr/0012-rendering-quality-and-gpu-video-processing.md) Per-title rendering options: quality levels (auto = balanced on UMA GPUs, high = mpv as configured, max = high-quality profile), opt-in d3d11vpp RTX/Intel VSR and RTX HDR for SDR, Dolby Vision switch (P7/P8 base layer).
- [ADR-0013](docs/adr/0013-reader.md) Ebook and manga reader.
- [ADR-0017](docs/adr/0017-native-slint-ui.md) Native UI in Slint replacing the WebView2 UI (in progress).
- [ADR-0015](docs/adr/0015-in-app-updates.md) In-app updates: tauri-plugin-updater, minisign key outside the repo, feed on GitHub Pages from the newest release's latest.json, Restart to update.
- [ADR-0016](docs/adr/0016-collected-text-subtitles.md) Embedded text subtitles collected from the relayed stream and shown from memory on a switch; mpv's read-ahead is kept.
- [ADR-0014](docs/adr/0014-streaming-quality-and-buffering.md) Streaming quality: play-method chip and explained quality menu, settings at `profile_device`, buffering controller in the UI (66 conformance vectors), host keeps the step-down estimate.
- pnpm 12.18.0 via corepack shim installed to `%APPDATA%\npm` (corepack enable into Program Files needs admin).
- Toolchain (Phase 0): git 2.53.0, node v24.18.0, pnpm 12.18.0, rustc 1.99.1 (host x86_64-pc-windows-msvc),
  VS Build Tools 2022 17.14 (MSVC 14.44.35207, Windows SDK 10.0.26100), gh 2.103.3, 7-Zip 26.01, ffmpeg 8.1.2,
  WebView2 157.0.4341.42. No gitleaks/PresentMon/pwsh 7/python (Store stub only) on the host.
- gh CLI is not logged in; gh calls use the existing Git Credential Manager GitHub credential via a per-command
  `GH_TOKEN` (never printed or stored). Commits use repo-local identity `mrghxst <mrghxst@users.noreply.github.com>`.
- No `claude` CLI on PATH (desktop app), so code-intelligence plugins could not be installed; built-in skills
  (code-review, security-review, simplify, run) are used instead.

## Blocked / needs human
- In-app updates (ADR-0015): secrets set 2026-11-18; the owner keeps a backup of `.secrets/updater.key` and its password.
- Code signing: not planned (owner, 2026-12-02: too expensive, and free programs want much larger projects). Installers stay unsigned; SHA-256 files and the updater key check releases.
- No `.env.local` present: no live Silo server credentials, no TEST_MEDIA_DIR, no DISPLAY_NOTES. Live tests will be
  skipped/mocked; synthetic ffmpeg fixtures used instead. Gate 4 live login/library listing is therefore recorded as
  blocked, with mocked coverage (contract tests against the OAS subset, wiremock HTTP tests, MockSiloApi session and
  UI flow tests). To run it later: create `.env.local` (SILO_URL, SILO_USERNAME, SILO_PASSWORD), then
  `cargo test -p granary-silo-api --test live -- --ignored`.
- Gate 6 "real library item" playback is not applicable without `.env.local` (prompt: "if credentials exist"); real
  playback evidence uses the ffmpeg test clips served by the in-process mock (direct play, `hwdec-current=d3d11va`,
  progress acknowledged). Live checks are listed in MANUAL_TEST_CHECKLIST.md (Native playback).
- Test machine is a laptop (Intel Arc 140V, one HDR-capable internal panel 60/120 Hz): multi-monitor, VRR, OLED
  desktop monitor and AV-receiver checks go to MANUAL_TEST_CHECKLIST.md. PresentMon not installed (independent flip
  cannot be measured automatically).
- (Resolved 2026-11-18) libmpv dependency source set: published as release `libmpv-source-20261106` (ADR-0005 amendment); only curl's exact commit is not recoverable.
- Tag `v0.1.0` (and its draft release) points to 1257c5f, from before the Gate 9 review fixes. Moving a pushed tag was
  refused by the session's safety policy, so the final build is the draft release `v0.1.0-dev`, built from main by the
  release workflow (workflow_dispatch). Before publishing 0.1.0: delete the old draft, then move the tag to the
  final commit:
  `git tag -f -a v0.1.0 -m "Granary 0.1.0" <sha>`, then `git push -f origin v0.1.0`. The release workflow then
  rebuilds the draft.

## Known issues
- Seek previews (ADR-0009) of Dolby Vision profile 5 files have wrong colours (libavfilter does not reshape DV); previews only, playback is unaffected.
- One `cargo test --workspace` run inside verify.ps1 exited 101 on 2026-11-07 (right after `cargo fmt`); it was not
  reproduced in 7 later runs (5 × cargo test, 2 × verify.ps1). Watch for a flaky test; CI runs the same suite.
- Phase 7 accepted risk (review L7): `WM_ENDSESSION` (log-off/shutdown during playback) is not handled; the marker
  repairs HDR/refresh at the next start, so a switched monitor can stay in HDR until Granary runs again.
- Phase 7 review lows deferred: L2 reuse key is the content, not the decision (HDR10 → HDR10+ episode re-switches);
  L4 fractional-rate switching unverified on hardware (no 59.94 mode on this panel), applied path not logged, marker has
  no resolution (ADR restore wording); L5 Settings shows the SDR-state DXGI peak while HDR is off, out-of-range numbers
  dropped silently; L8 small items (exclusive-mode failure notice, `from_mpv` fallback, test-only `holding()`).
- Phase 6 (from phase-2 review L2/L4): production video module drives all Win32 window calls from the UI thread and
  handles `WM_SYSKEYDOWN`/`WM_SETCURSOR`; idle-cursor auto-hide (H1 rule) and key-wake re-verified in an unlocked session.
- Phase 7: independent flip with the overlay hidden (ADR-0003 fallback trigger), overlay-hidden pacing, packets 15/16 and
  rational `SetDisplayConfig` refresh switching, explicit `hdr-reference-white` from packet 11 (ADR-0006 M3/M5).
- Unattended GUI tests can hit the Windows lock screen; input checks then skip by design (seen in 3 runs).
- TypeScript 7 migration deferred until typescript-eslint supports it (ADR-0007).
- pnpm minimumReleaseAgeExclude: i18next@26.7.2 (current at time of use; ADR-0007).
- Phase 4 review lows deferred: L1 double resume after restart (single-flight per Session only), L4 specific login
  403 codes, L5 show Retry-After, L6 show redirect target origin, L7 "enter http://" hint on TLS failure without
  scheme, L8 unused getCurrentUser / servers_activate surface, L9 Profiles back button / aria-pressed / live region /
  Remove confirmation (Phase 5 shell + Phase 8 polish), L10 Rust-side auth://revoked emit test, L11 request_origin
  mismatch as warning tone + ADR note.
- Phase 5 review lows: L7 done in Phase 8, L11 (ContextMenu refocus) fixed at Gate 8, L3 done in Phase 6.
  L8 IPC/capability-level test (`ipc-contract.test.ts`) and L12 artwork hosts limited to the server origin or public
  https hosts: fixed in the Phase 10 security review (docs/security.md).
  Accepted for 0.1 (Gate 8 review M2): L1 ItemGrid key omits serverId (a server switch remounts the route anyway);
  L2 sub-loader errors skip needsReauth (the session refreshes tokens itself; a revoked session is caught by the item
  load and the next navigation); L4 video_with_episodes without getCatalogSearchCapabilities (the server ignores an
  unsupported filter); L6 unserialised settings saves / seekStep options / preferSdh unused / unreadable settings read
  as defaults (single window, saves are tiny and last-write-wins is the intended result).
- Design A with window `backgroundColor #141417` (spike used `#00000000`; phase-3 review L2): playback works with
  it in the Phase 6 evidence; the pre-first-frame look on a slow stream is a manual check (MANUAL_TEST_CHECKLIST.md).
- Events socket against the in-process mock is unreachable by design (backoff warnings in the dev log).
- Next/previous episode across a season boundary: fixed at Gate 8 (`episodesAround`, listSeasons +
  listSeasonEpisodes; specials never cross; still no next-up endpoint upstream, silo-api.md open question 9).
- Phase 6 review lows: L6 (US layout for keys from the video window) fixed at Gate 8 (ToUnicode layout character).
  Accepted for 0.1 (Gate 8 review M2): L4 more controller tests (installation_changed retry, seek_reanchor, stop
  retry reusing stop_id, 409 not retried, BackendGone, shutdown mid-attempt; the paths exist and are exercised by the
  evidence runs); L5 evidence tightening (instant-EOF resume in the mock, auto-hide by CSS opacity, hwdec `.some()`);
  L10 duplicate sidecar on re-selecting the same external subtitle, events back-off reset on every connect,
  `Ended` while an up-next start is in flight (rare, harmless: mpv ignores the duplicate, the next start wins).
- Phase 8 review lows: L1, L5, L6 fixed at Gate 8; L4 relay-route token redaction and L9 About source link with the
  build commit fixed in Phases 9/10. Accepted for 0.1: L2 About shows CARGO_PKG_VERSION
  (verify.ps1 fails when it differs from the bundle version); L3 standalone /about and /settings have no back link
  (reached from the start screen only; a back link is a 0.2 item); L7 loading texts without role="status"; L8 log export to %USERPROFILE%\Downloads
  rather than the known folder; L10 onboarding shown when the server list fails to load.
- Track change on remux/transcode plans (`track_change` replan) is covered by controller tests against the mock only;
  the mock answers every plan as direct play, so a live transcode check is in MANUAL_TEST_CHECKLIST.md.

## Log (newest first, one line per completed step)
- 2026-12-14: native screens restyled to match the WebView build (audiobook page, cast groups, episode cards, library tabs, segmented tabs, list pages, settings rows); verify.ps1 OK.
- 2026-12-13 Native UI step 2 (ADR-0017): grid pages (explore all, library with sort/filters/A–Z/shuffle, lists, search), title page, player controls window over the video, play-start rules ported to Rust (`play.rs`, 9 tests) and episode neighbours for previous/next/autoplay; artwork arriving from a background task now repaints. Rams: hidden player bars take no focus, resume text contrast, favourite and rating colours as theme tokens; letter rail kept at 22px (mouse-first, as the web app). verify.ps1 exit 0, 151 native tests. Checked in mock mode: home and profile flow; not checked: title page and playback in the running app (test window was in front, input paused), the owner's server.
- 2026-12-13 Native UI step 1 (ADR-0017): `apps/native` Slint app with the Tauri host modules behind a shim; custom title bar (wordmark, Back, search, Snap Layouts), sidebar with fixed bottom group, servers, add server, sign-in, profiles, home rows with "explore all" links (`source=section`, `section_id`, `scope` added to the catalog query). Checked in mock mode: start, sign-in flow, profile pick, home rows and artwork; verify.ps1 exit 0, 139 native tests. Rams: wordmark contrast kept (owner's grey-on-grey), badge and tag sizes and the close-button colour fixed. Not checked: the owner's server, playback in the new window.
- 2026-12-07 Subtitles: embedded text subtitles (SRT, ASS/SSA) are collected from the relayed Matroska stream and shown from memory on a switch, so mpv no longer drops and re-downloads its read-ahead (ADR-0016); parser, relay, controller and real-libmpv tests. Rams findings of 2026-12-02: 5 fixed, 1 false alarm. Not checked: real server with segmnt, PGS (unchanged). Released as 0.8.1 (tag v0.8.1 at the owner's request).
- 2026-12-13 Research: native UI test (spikes/native-ui, docs/research/native-ui.md) at the owner's request. Slint 1.19 and egui 0.38 against today's WebView2 UI on the Arc 140V laptop: first screen 565 ms -> ~300 ms (GPU) / 140 ms (Slint software), private memory 443 MB in 7 processes -> 214-259 MB / 63 MB in 1; both hold 60 fps scrolling; HDR film (PQ/BT.2020) with see-through controls works in both (egui only with glow). No rewrite decided.
- 2026-12-13 UI feels like an app: no browser context menu, no interface text selection, no image/link dragging, WebView2 browser accelerator keys off in release builds (webview2-com, already in the tree), hover effects paused while scrolling, poster quality tags without backdrop blur (they trailed the poster while scrolling). Released as 0.8.3 (tag v0.8.3 at the owner's request, marked latest).
- 2026-12-09 UI: Back button on the standalone Settings and About pages (before a server is chosen); reduced-motion guard on the Back pill (Rams). Released as 0.8.2 (tag v0.8.2 at the owner's request).
- 2026-12-02 Docs: the other 16 site docs pages rewritten in plain English (bold lead-ins and closers removed, bold kept for UI names; search types corrected to include audiobooks, ebooks and manga). Site typecheck and build pass.
- 2026-12-02 Texts: README, website home page, site metadata, pipeline steps and docs introduction rewritten in plain English (slogans, bold lead-ins and the stats strip removed); AI-built, beta, unsigned and trademark notes kept. Site typecheck and build pass.
- 2026-12-02 Review fixes: all 5 findings of docs/reviews/2026-12-02-review.md (status table there): display marker keeps only failed displays everywhere, per-account answers forgotten on session change, socket reconnect backoff, credential-key id checks, merged hooks. Not checked: real server, real crash with an unplugged monitor. Released as 0.8.0 (tag v0.8.0 at the owner's request).
- 2026-12-01 Audit fixes: all 20 findings and 6 smaller points of docs/reviews/2026-12-01-audit.md (status table there): player state, sleep timer, tracks and output after a stream change, library address, lists, seek bar, shortcuts, messages; 24 deliberate breaks, each caught by a test; most UI fixes tried in mock mode. Not checked: real server, HDR screen. Released as 0.7.8 (tag v0.7.8 at the owner's request).
- 2026-11-30 Audit fixes: all 24 findings of docs/reviews/2026-11-30-audit.md (status table there): book reader, player start/stop, display restore at exit, release workflow order, sockets, settings files; spikes/ removed; 16 findings checked by breaking the fix and seeing its test fail, reader/launch/seek bar tried in mock mode; verify.ps1 exit 0. Released as 0.7.7 (tag v0.7.7 at the owner's request).
- 2026-11-30 0.7.6: seek bars hold the released position until the player reports it (useSeekHold; measured in the mock app: 50-195 ms of the old position before, none after); tag v0.7.6 at the owner's request.
- 2026-11-30 0.7.5: Next.js 16.4.6 on the site, url 2.5.9 and cookie 0.18.3 (RUSTSEC), current docs; tag v0.7.5 at the owner's request.
- 2026-11-30 docs for the public beta: README, site docs (new pages: streaming quality, audiobooks and reading, watch together), landing page, new screenshots from the mock server with generated artwork (scripts/gen-mock-art.py, scripts/site-screens.mjs), bug report form. No version cut.
- 2026-11-30 0.7.4: volume control in the audiobook player; a reused mpv core keeps its shown volume and mute (regression test); tag v0.7.4 at the owner's request.
- 2026-11-22 0.7.1: redesigned audiobook player, no automatic full screen for audiobooks; first release delivered through the in-app updater; tag v0.7.1 at the owner's request.
- 2026-11-28 0.7.2: a slow first second no longer lowers quality to a transcode; tag v0.7.2 at the owner's request.
- 2026-11-28 0.7.3: picture subtitles (PGS/DVD/DVB) show the line on screen right after a track switch; tag v0.7.3 at the owner's request.
- 2026-11-18 0.7.0: first version with in-app updates (ADR-0015) and the libmpv source release; tag v0.7.0 at the owner's request.
- 2026-11-18 libmpv corresponding source: manifest of 83 repositories + 4 tarballs + recipe (exact commits from recipe pins and 77 nightly build logs, cross-checked), packer script and workflow publishing release libmpv-source-20261106; curl commit not recoverable (documented). Updater secrets set on GitHub at the owner's request.
- 2026-11-18 In-app updates (ADR-0015): updater plugin, Restart to update in the sidebar and About, setting, release workflow signs and attaches latest.json, pages serves the feed; dev build against a local signed test feed found, downloaded and verified 9.9.9 (install step not run on this PC to keep the owner's installed app); verify.ps1 green. Needs the owner: GitHub secrets TAURI_SIGNING_PRIVATE_KEY(_PASSWORD) from .secrets/ and a backup of the key. Signing guide rewritten (docs/signing.md).
- 2026-11-18 0.6.1: MP3 audiobook parts direct-play (caps containers), early-EOF guard, launch backdrop with reduced motion, calendar band, seek bar ends, parallel start, sidebar groups; tested on the owner's server (Towers of Midnight parts 1-2 direct play, part change, progress restored); tag v0.6.1 at the owner's request.
- 2026-11-18 0.6.0: streaming quality and audiobook pages; version bump and tag v0.6.0 at the owner's request.
- 2026-11-18 Streaming quality (ADR-0014) and audiobook pages: verify.ps1 green; play-method chip, quality menu, pick, buffering lowering (19 Mbps file over an 8 Mbps throttled mock link: lowered to a 720p transcode with Undo), settings and learned-limit reset checked in mock mode; audiobook library cards and book page checked in mock mode. Not checked against the owner's server: playing writes progress there (needs the owner's go-ahead); settings reads there are covered by the contract test only.
- 2026-11-18 Streaming quality on the owner's server (with the owner's go-ahead to play): settings and connection read (buffering mode and `buffering_quality_v1` present); a 4K Dolby Vision film resumed as Direct Play (77 Mbps, `client_managed_dynamic_range`), switched to 1080p High (`server_transcode_hls`, `quality_fixed_rung`, 10 Mbps, playing on) and back to Auto (Direct Play), and started at 720p from the item page (720p Medium transcode). Fixed from that run: Direct Play with a client-managed range no longer reads as a server conversion; the tone-mapping warning is not repeated; the audiobook page no longer overflows sideways, collapses long descriptions and keeps its sticky column below Back. Audiobook pages read live (series, narrators, publisher, rails filled); card authors need a newer server build (theirs is c010e90f, 2026-11-06; upstream added them 2026-11-15). Buffering-driven lowering not forced on the real server (its link is fast; checked in mock mode).
- 2026-11-17 0.5.0: roadmap R1 to R10 complete; sidebar order as in the web app; version bump and tag v0.5.0 at the owner's request, published as a public pre-release by release.yml.
- 2026-11-16 R2 read side: Collections page (own, shared, server by library), collection pages via `listCatalogItems` `source=user_collection|library_collection`, box-set page and the box-set row on film pages; verify.ps1 green; vitest for the filled pages. On the owner's server only the empty state could be seen (no collections, no box set for the films tried).
- 2026-11-16 R1: Watchlist, Favorites and History pages (sidebar "Your lists"), `listCatalogItems` with `source`, mock honours the sources; verify.ps1 green; seen on the owner's server in the dev build (favorites 3, history 21, watchlist empty). History entries cannot be removed yet (`POST /api/v2/history/remove` not ported).
- 2026-11-16 0.4.8 published as a pre-release at the owner's request; release.yml publishes tags as public pre-releases from now on (manual runs stay drafts); CLAUDE.md rule 4 updated; feature roadmap R1 to R10 recorded.
- 2026-11-16 Seek previews benchmarked on the owner's server in five variants (kept connections, no aborts, no background fill, all, current): no difference beyond noise; a 700 KB keyframe costs about 1 s of server time (ADR-0009 revision 8). Code unchanged. Server trickplay is off for the owner's libraries (off by default upstream).
- 2026-11-16 After 0.4.8: preview tile loading line removed; row drag moves in the pointer move (no frame of delay). Upstream re-read: AIOStreams thumbnailer unchanged since 87dee2c; its reader keeps connections open (ureq agent), reads exact ranges and never aborts, and has no background fill. Not yet ported, needs a benchmark against the owner's server.
- 2026-11-16 0.4.8: version bump and tag for the paced seek previews and the row, poster and hover changes (draft release built by release.yml).
- 2026-11-16 Seek previews paced for slow links (ADR-0009 revision 8: 2 downloads, hover first, give up left ones, hedge, numbered requests, early-stop reads, controls stay on the bar); row drag once per frame; hero poster follows the text height; one hover look and play badge. verify.ps1 green. Checked in the dev build: home, movie page, series page. Not measured: release build audio underruns during preview traffic.
- 2026-11-11 0.4.7: version bump and tag for the 4K preview decode (draft release built by release.yml).
- 2026-11-11 Previews, 4K (unreleased, ADR-0009 rev. 7): cause found with a disc-like clip (4 slices, no wavefronts, 1-4 MB keyframes): FFmpeg decodes the slices serially, 155-520 ms per keyframe. New `hevc.rs` (own implementation from H.265 syntax) splits a keyframe into one picture per slice; `StripPool` decodes them on up to 4 handles; 65-140 ms. First split keyframe verified against the whole decode; fixture `crates/player/tests/fixtures/hevc_slices.mkv`. First read sized from byte rate. Stats overlay rows `preview*`. verify.ps1 OK. Not measured: real server (download time), real disc remux.
- 2026-11-11 0.4.6: release published (latest) at the owner's request. The 0.4.5 draft stays unpublished.
- 2026-11-11 0.4.6: item page hero shows the poster beside the title from `lg` up (Item.tsx Hero; checked in the mock-mode dev build), version bump and tag.
- 2026-11-11 Previews (unreleased): second decoder on demand (`second_decoder`, `Thumbnailer::for_index`), bandwidth yields to playback (`Room` Tight/Normal/Plenty from the player buffer; Tight = one keyframe at a time, no neighbours), background fill from 10 s or a full buffer (`demuxer-cache-idle`), reopen 15 s after a failed open. Startup resumes the last server and profile (`startup.opened`, `goResume`, Profiles auto-select; PIN profiles preselected). verify.ps1 OK. Not tried in the running app or on a slow link.
- 2026-11-11 0.4.5: version bump and tag for the speed/health pass (draft release built by release.yml).
- 2026-11-11 Speed/health pass (unreleased): previews — neighbour prefetch (take_near: ±1/+2 spots once the wanted frame is made, ≤2 in flight), slice-threaded decode (4K HEVC 105 → 85 ms median, preview_bench), page cache bounded to 300 frames, host always told the pointer spot, session closed at stop, fixed-size tile; Home — in-memory rows cache per server (stale-while-revalidate, forgotten on session/profile change); UI tokens `--duration`/`--ease`, global focus ring, button borders. Measured locally only (fetch 2 ms from disk; network share not measured); not checked against the real server.
- 2026-11-09 0.4.4: release published (latest) at the owner's request.
- 2026-11-09 0.4.3: release published (latest) at the owner's request.
- 2026-11-09 0.4.3: preview scheduler rework (newest request wins, 3 fetchers + 1 renderer, frames pushed via player://preview, one adaptive range read per keyframe, undimmed stand-ins; ADR-0009 rev 5); external subtitles prefetched and added from memory (sub-add hex://); demuxer cache from installed RAM; rendering quality, RTX/Intel VSR, RTX HDR, Dolby Vision switch (ADR-0012); stale preview command permissions fixed. Unit, libmpv integration and GPU filter tests green on Intel Arc 140V; previews not checked against the real server; RTX paths not run (no NVIDIA GPU here).
- 2026-11-09 0.4.4: fixes for 0.4.3 user report. Slow/failing starts on large files: sidecar prefetch also fetched embedded tracks (server extracts them from the whole file); now external/downloaded only, after the first frame, never blocking FileLoaded. Media client HTTP/1.1 only (no shared h2 connection between stream, previews, subtitles). Previews: keyframe read at its own offset when deep in the cluster, block-only size learning, stale hover decodes dropped, warm fill waits for 20 s cache (ADR-0009 rev 6). force-window=yes keeps the black VO between titles (desktop showed through the transparent window; libmpv test video_output_stays_between_titles). Skip/next prompts pop up for 8 s with hidden controls. Not checked against the real server.
- 2026-11-08 0.4.2: version bump, tag v0.4.2; release published (latest) at the owner's request.
- 2026-11-08 0.4.2 fixes (0fe187c + this commit): embedded subtitle switch seeks exactly in place (mpv refresh seek dropped the read-ahead and waited for cache-pause-wait); audio switch keeps the open AO via temporary gapless-audio=yes when the track loses nothing (WASAPI mix format); local previews in software from memory (mpv_stream_cb_add_ro, screenshot-raw, jpeg-encoder) 0.12 s vs 0.86 s per 4K HDR frame, parallel keyframe fetch, 3 requests in flight (ADR-0009 rev 4); FFmpeg reconnect_on_http_error 408/429/5xx; docs/research/reference-clients.md (AIOStreams, Nuvio, Stremio). Unit and libmpv integration tests green; not checked against the real server.
- 2026-11-08 0.4.1: version bump, tag v0.4.1; release published (latest) at the owner's request.
- 2026-11-08 0.4.1 fixes: card context menu portalled to <body> (root cause of the broken page: fixed menu inside a transformed, overflow-clipped card), menu actions Play / from beginning / watched / unwatched / remove from Continue Watching or Next Up (dismissHomeItem); bounded artwork cache (ADR-0010); Seekr preview provider and reorderable source chain (ADR-0011). Unit tests green; Seekr not exercised against the live API (no key in this environment).
- 2026-11-08 Post-0.4 fixes: subtitle index mapping catalog→protocol ordinal (externals first; root cause of wrong-language start subtitles), forced_only mode, unmatched embedded subtitle → sid=no; audio-switch sync watchdog (resync when audio-pts/avsync drift >0.35 s after the switch, 2 retries); spinner kept over hidden controls; overlay forced visible during launch (next-episode see-through); seek previews revision 3 (cache-only nearest frame, exact with priority, paced coarse-to-fine background grid, ADR-0009); fixed-size clamped preview tile; search type filters. Unit and integration tests green; not checked against the real server.
- 2026-11-08 0.4.0 public beta: version bump, site screenshots + pointer-tilt hero, tag v0.4.0; release published at the owner's request, old drafts/pre-releases removed (libmpv mirror draft kept, the release workflow downloads from it).
- 2026-11-08 0.4 fixes: audio switch pauses, switches, exact-seeks and resumes on PlaybackRestart (no display-resample speed-up); external subtitles deduped; bigger demuxer cache + cache-pause-wait; seek previews from the Matroska keyframe index (granary_player::mkv + range, single-frame files decoded locally, cache per keyframe, ADR-0009 revision 2, integration test asserts index mode); detail hero redesign (no side poster, blurred poster fallback, fixed logo slot, aligned credits); searchable long filter facets; Back moved into the Shell for item/person routes, scroll restore via ResizeObserver; mock-mode dev builds skip single-instance and display repair. Verified in the running app against the mock server.
- 2026-11-08 0.3.0: per-series audio/subtitle memory (lib/trackMemory.ts, matched by description), epilogue-aware credits (isFinalCredits, Skip credits + Next episode, Next button after a cancelled countdown), icon play mark moved to the kernel centroid; version bump, tag v0.3.0 for the draft release.
- 2026-11-08 UI and player fix round (14 owner reports): poster back on detail pages, menus above the cast row, Back button + scroll restore, drag-scroll rows, themed scrollbars + docked A–Z rail, web-app card hover, 9 more library filters via catalog `groups` rules (allowlisted host-side), player menus restyled and auto-close, per-context fullscreen memory, launch screen with poster until frames advance, audio switch resync (exact seek), seek previews at 30 s+ steps with a settle delay (ADR-0009 revised), new icon. verify.ps1 green before commit.
- 2026-11-08 Repo made public at the owner's request (full-history secret scan clean, commit emails noreply only); GitHub Pages enabled (workflow source), `pages` run build+deploy green, https://mrghxst.github.io/granary-desktop/ checked live (landing, docs, search index, images). Draft releases stay unpublished.
- 2026-11-08 0.2.0: version bump (package.json, Cargo.toml, CHANGELOG), verify.ps1 12/12 green, tag v0.2.0 pushed so the release workflow builds the draft release.
- 2026-11-08 0.2 step 4: website + docs in site/ (Next 16 static export, Fumadocs 16, own pnpm workspace; landing with scroll animations, 14 docs pages, static search), `pages` workflow, README rewrite. Site typecheck + build OK, checked in the browser (landing, docs, search index, basePath assets). Pages not enabled (private repo, see Blocked).
- 2026-11-08 0.2 step 3: seek-bar previews for direct-played files without trickplay (ADR-0009): granary_player::thumbs (vo=null handle, keyframe seek, screenshot-to-file, zscale+tonemap for PQ/HLG), player_preview command with 2 s bucket cache, overlay hook with one request in flight, setting player.seekPreviews (default on). Integration test against the pinned DLL (SDR+HDR JPEGs); in the running app: open 242 ms, new frame ~50 ms, cached 4 ms.
- 2026-11-08 0.2 step 2: library tabs (Recommended rows, Library grid, Collections), infinite scroll (IntersectionObserver, button fallback), A–Z rail (namePrefix), genre/decade filters, sort popover, shuffle; poster quality tags setting (poster_tags, default off); monochrome icon regenerated with tauri icon. Verified in the running app against the mock server; verify.ps1 12/12.
- 2026-11-08 0.2 step 1: 16 new OAS operations (flags, rating, person, library sections/collections, similar, filters) in silo-api with contract tests (14/14), docs/research/silo-api.md §13 + endpoint table; detail page redesign, person route, language-first track pickers (detail + player), launch screen until first frame, open_trailer command (YouTube key only). Verified in the running app against the mock server (screenshots not committed).
- 2026-11-08 Fix 0.1.1 (user report on 0.1.0): video hidden while the overlay is shown. Cause: `WS_CLIPSIBLINGS` on the video child clipped it under the full-client WRY container. Removed it; on-screen pixel check (scripts/overlay-pixels.ps1) added to playback-evidence (shown 0 → 5 colour families, hidden 5); ADR-0003 Amendment 1; evidence docs/evidence/overlay-fix (19/19). Draft release v0.1.1 from 3436cac, CI asset SHA-256 6b45f2f2…5f5b verified; install-test not run because the user has 0.1.0 installed (manual upgrade).
- 2026-11-08 Gate 10 PASSED: clean-clone build of dd9b7a8 green, final review resolved, every phase DONE, FINAL REPORT printed.
- 2026-11-08 Gate 9 PASSED: CI installer from dd9b7a8 (draft v0.1.0-dev) SHA-256 verified and install-tested (install-location key written, then removed; the install-test registry path is fixed), CI green, phase-9 review resolved.
- 2026-11-08 Final review (docs/reviews/final.md, PASS WITH FINDINGS): M1 release.yml split into libmpv / installer (read-only, no persisted credentials) / draft jobs; L1 draft target and notes follow re-runs; L2 display repair before anything that can fail at startup; L3 doc corrections; L4 this header and log; L5 README states what is untested. Clean clone found a parallel-test race in crates/player/tests/libmpv_options.rs (DLL copy once per process).
- 2026-11-08 Phase 10 (1c10c83, d1336dd, 950ca33): security review in docs/security.md (CSP, capabilities, IPC contract test, artwork host check, relay token and command-error redaction, cargo audit 0 vulnerabilities, pnpm audit clean), ARCHITECTURE.md, CONTRIBUTING.md, README rewrite, CHANGELOG 0.1.0.
- 2026-11-08 Gate 9 review fixes (5f563ae): H1 bundled THIRD_PARTY_LICENSES.txt (gen-licenses.mjs, verify step), M2 uninstall removes the HKCU product key, L1 forced host options, L2 test, L3 dirty build marker, L5 install-test robustness.
- 2026-11-07 Phase 9 (309d2af, 1257c5f): bundled + user mpv.conf, NSIS uninstall data hook, install-test.ps1, docs/signing.md, About build commit; tag v0.1.0 pushed, draft release built by release.yml.
- 2026-11-07 Gate 8: review M1 (retry tick on `online` + Retry button, ServerHome clears its error), M2 (ToUnicode layout characters from the video window, ContextMenu focus, next/previous episode across seasons, deferred items re-targeted), L1/L5/L6; verify.ps1 exit 0; GATE 8 PASSED.
- 2026-11-07 Phase 8: docs/perf.md, `scripts/measure-ttff.mjs`, persistent libplacebo shader cache (TTFF −12 %/−22 %), release-build TTFF checklist item; verify.ps1 exit 0.
- 2026-11-07 Gate 7 PASSED: review M1 (delivered range from `effective_recipe`, HDR declared when switchable), M2 (exit restores before the server stop), M3 (leftover marker entries kept), M4 (`panic = "abort"`), M5 (policy in reuse key, live retune), M6 (5 s HDR wait, refused switch remembered per power state, monitor move off the host task), M7 (checklist HDR10+/near-black/windowed+fullscreen); L1, L3, L6, L7; verify.ps1 exit 0, round trip + evidence 17/17 on battery.
- 2026-11-07 Phase 8 (part): About, log viewer, onboarding, offline banner, a11y lint, perf measurement (median ready 778 ms, idle 455 MiB working set over 7 processes).
- 2026-11-07 Gate 6 PASSED: review M1 (resume position from the requested start until playback), M2 (progress from a spawned task, one in flight; Stop unloads mpv first, server stop bounded to 4 s then background), M3 (`track_change` replan on non-direct plans), M4 (mini player lifts min size, positions by actual size, keeps geometry until restored), M5 (player error codes + notices translated en/de); L1 ADR-0008 amendment, L2 connectEventsSocket in §13 + subset (30 ops), L3, L7, L8, L9; verify.ps1 exit 0.
- 2026-11-07 Phase 7: output policy applied before the first frame (HDR/refresh/tone mapping/audio), idle grace + restore, settings UI, mock clip facts, evidence 17/17 + round trip exit 0.
- 2026-11-07 Phase 6: player overlay (keyboard map, menus, stats, trickplay, up next, media keys), events socket live refresh, precise seeks + unpause on reused core, per-session hwdec log, ADR-0008, playback evidence 17/17 (`scripts/playback-evidence.mjs`); verify.ps1 exit 0.
- 2026-11-07 Gate 5: review fixes M1–M5 (web-app subtitle/resume/version rules, raster-only sandboxed artwork scheme + navigation guard, streamed 16 MiB cap, UI evidence via WebView2 DevTools), L5/L9/L10; verify.ps1 exit 0.
- 2026-11-06 Phase 5: UI web-app parity screens, catalog commands + mock catalog, granary-img scheme, settings store, contract tests for 6 new operations, vitest browse → details → play flow + host-side E2E test; verify.ps1 exit 0.
- 2026-11-06 Gate 4: review fixes (H1 credential never follows a server id to a new origin, M1 account-level calls without profile headers, M2 re-login ends previous session, L2, L3); verify.ps1 exit 0.
- 2026-11-06 Phase 4: silo-api crate (9 OAS ops, contract tests vs OAS subset, TLS + wiremock tests, live test `#[ignore]`), Tauri commands, connect UI + vitest flow; verify.ps1 exit 0.
- 2026-11-06 Phase 3 DONE: scaffold, verify.ps1, CI (libmpv cache job + verify job), release workflow (drafts only), skills, ADR-0007; review H1–H4/M1–M6/L1–L8 resolved.
- 2026-11-06 Phase 2 DONE: spike (Design A works), review H1/H2/M1–M5/L1–L8 resolved, evidence in docs/spikes/evidence/.
- 2026-11-06 Phase 1 DONE: R1–R5 research (subagents), ADR-0001..0006, reviewer pass + fixes, libmpv pinned/fetched (sha256 verified), fixtures generated.
- 2026-11-06 Phase 0 DONE: tools installed (winget rustup/gh/VS Build Tools), repo PRIVATE, skeleton pushed (a0e7d04), obsolete branch claude/blissful-planck-27cqsw deleted at owner's request.
- 2026-11-06 Phase 0: skeleton files created (.gitignore, .gitattributes, LICENSE from gnu.org, .env.example, README, CLAUDE.md, PROGRESS.md, docs/).
