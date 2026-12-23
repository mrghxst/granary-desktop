# Granary architecture

Granary is a Windows 11 x64 desktop client for the self-hosted Silo media server. The desktop app uses Rust and Slint. [Native desktop](#native-desktop) describes the current application. The Next.js documentation site builds independently.

## Decision records

[ADR 0017](adr/0017-native-slint-ui.md) replaces the original React and WebView2 interface. Earlier decisions record the design at the time.

| ADR | Decision |
| --- | --- |
| [0001](adr/0001-ui-strategy.md) | Historical React UI on Silo's design tokens (midnight-cinema, Plus Jakarta Sans, Tailwind 4; Radix was planned but the 0.1 menus are own components) |
| [0002](adr/0002-player-integration.md) | In-process libmpv via `libmpv2-sys`, own safe layer, option layering |
| [0003](adr/0003-window-overlay-architecture.md) | Historical video child window under a transparent WebView2 in one main window |
| [0004](adr/0004-http-auth-token-storage.md) | Rust-side HTTP/WebSocket, tokens in Windows Credential Manager, credential scoping |
| [0005](adr/0005-packaging-licensing-updates.md) | Pinned libmpv, AGPL, NSIS per-user installer |
| [0006](adr/0006-display-refresh-hdr-restore-policy.md) | HDR/refresh policy per monitor, restore marker |
| [0007](adr/0007-workspace-toolchain-ci.md) | Cargo/pnpm workspaces, pinned toolchain, CI |
| [0008](adr/0008-native-playback-pipeline.md) | Loopback relay, per-attempt controller, single-task player host |
| [0009](adr/0009-seek-previews.md) | Seek-bar previews: Matroska keyframe index, headless libmpv handle |
| [0010](adr/0010-artwork-cache.md) | Bounded on-disk artwork cache |
| [0011](adr/0011-seekr-previews.md) | Seek-preview source chain with optional Seekr |
| [0012](adr/0012-rendering-quality-and-gpu-video-processing.md) | Rendering quality, GPU video processing, Dolby Vision switch |
| [0013](adr/0013-reader.md) | Ebook and manga reader |
| [0014](adr/0014-streaming-quality-and-buffering.md) | Streaming quality, lowering quality when buffering |
| [0015](adr/0015-in-app-updates.md) | In-app updates with "Restart to update" |

## Native desktop

Run `cargo run --locked -p granary-native` after fetching libmpv. [ADR 0017](adr/0017-native-slint-ui.md)
describes the move from WebView2. Historical reviews and earlier ADRs describe the version they tested.

- **Window and pages**. In `apps/native/src`, `main.rs` and `app.rs` initialize Slint, settings, navigation and the playback host. Slint components live in `apps/native/ui`. Tokio performs requests off the UI thread. Page generations discard stale responses.
- **Library**. The typed client in `crates/silo-api` supplies the catalog. The browse grid pages through cursors. A server refresh replaces the loaded range in place. The reader owns its document until navigation closes it.
- **TV and controllers**. `pad.rs` reads Xbox-style controllers, `tv.rs` turns buttons into key presses and holds TV mode, `spatial.rs` moves the focus to the nearest control ([ADR 0018](adr/0018-tv-mode-and-controllers.md)).
- **Playback**. The player UI delegates commands to the playback host and controller. `crates/player` wraps libmpv. A native overlay shows controls above video. The display session in `crates/display` journals HDR and refresh changes before applying them and restores them on exit or crash recovery.
- **Shutdown**. Normal quit and restart for updates flush pending saves, leave Watch Party and stop the host with bounded waits.
- **Distribution**. `scripts/release-build.ps1` builds the native executable. The Tauri CLI reads `apps/native/tauri.conf.json` and `apps/native/windows` solely to package NSIS. The public site builds separately from `site/`.

## Persistent data

| Location | Contents |
| --- | --- |
| `%APPDATA%\Granary\` | `settings.json`, `servers.json` (no secrets), `device.json`, optional `mpv.conf` |
| `%LOCALAPPDATA%\Granary\` | install folder (per-user NSIS), `logs\` (daily, 7 kept, redacted), `shader-cache\`, `display-restore.json` while a display change is active |
| Windows Credential Manager | Refresh token per account and optional Seekr API key |

## Testing

Run `./scripts/verify.ps1` for CI checks and `cargo test -p granary-native native_page_snapshots -- --ignored` for the software-rendered interaction fixtures. See [CONTRIBUTING.md](../CONTRIBUTING.md) for live testing.
