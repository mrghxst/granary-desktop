<div align="center">

<img src="site/public/icon.svg" width="88" height="88" alt="Granary icon">

# Granary

A Windows desktop app for self-hosted media servers, compatible with
[Silo](https://github.com/Silo-Server/silo-server). It plays video through mpv, so HDR looks right on your monitor,
and it puts every display setting it changes back when you stop.

[![Platform](https://img.shields.io/badge/Windows%2011-x64-000?style=flat-square&labelColor=000)](#install)
[![License](https://img.shields.io/badge/license-AGPL--3.0--or--later-000?style=flat-square&labelColor=000)](LICENSE)
[![Built with Tauri](https://img.shields.io/badge/Tauri%202-Rust%20%2B%20React-000?style=flat-square&labelColor=000)](docs/ARCHITECTURE.md)
[![Player](https://img.shields.io/badge/libmpv-gpu--next%20%C2%B7%20D3D11-000?style=flat-square&labelColor=000)](docs/adr/0002-player-integration.md)

[Website](https://mrghxst.github.io/granary-desktop/) ·
[Docs](https://mrghxst.github.io/granary-desktop/docs/) ·
[Releases](https://github.com/mrghxst/granary-desktop/releases) ·
[Changelog](CHANGELOG.md)

<br>

<img src="site/public/screens/detail.webp" alt="A movie page in Granary: backdrop, logo, resume button, audio and subtitle languages, cast" width="900">

</div>

## Why I made it

Granary started as a personal project: I use Silo at home and wanted a better way to watch on my Windows PC. In a
browser, the web app is limited to the codecs and HDR support the browser has. It cannot change the monitor's HDR
mode or refresh rate, and it cannot send audio to a receiver. Granary keeps the look of the web app and hands
playback to mpv.

For playback, that means:

- 4K HDR10 and Dolby Vision remuxes play directly, with hardware decoding.
- libplacebo tone-maps HDR to your monitor's real peak brightness, which Windows reports through DXGI. You can adjust
  it per monitor, and it also works when Windows HDR is always on.
- Switching HDR and matching the refresh rate are optional. Every change is undone when you stop, and if the app
  crashes, at the next start.
- It works with high refresh rates and VRR monitors.
- Controls and the cursor fade out during playback, so nothing static stays on an OLED screen.
- For receivers there is exclusive mode and passthrough for AC-3, E-AC-3, TrueHD, DTS and DTS-HD. Both are off by
  default.

## Features

### Browsing

- Home rows from the server. You can hide, show and reorder them for your profile.
- Libraries with Recommended, Library and Collections tabs, an A to Z rail, filters, sorting and shuffle.
- For You, Calendar, Requests and Notifications, plus Watchlist, Favorites, History and Collections.
- Detail pages with cast and crew, box sets, extras, ratings and the language of every track.
- A right-click menu on every card, search with type filters, and optional 4K, HDR and Atmos tags on posters.

### Playback

- mpv's `gpu-next` renderer on D3D11 with hardware decoding, at a rendering quality that suits your GPU.
- A chip shows whether a title plays as Direct Play, Direct Stream or Transcoding, and why.
- You can pick a lower quality. If a slow connection keeps buffering, Granary can lower it for you, and you can undo
  that.
- Seek-bar previews from the server's trickplay images, from [Seekr](https://seekr.tv) with your own API key, or from
  frames decoded locally from the file. You choose the order.
- Skip intro, recap and credits, chapters, next episode, a sleep timer and "Are you still watching?".
- Track menus sorted by language, subtitle search, translation and styling, playback statistics, a mini player and
  media keys.
- Watch Together: start or join a Watch Party and stay in sync with the room.

### Audiobooks and reading

- An audiobook plays as one timeline across all its parts, with chapters, 30-second skips, speed up to 3× and a sleep
  timer.
- A reader for EPUB, PDF and CBZ, with page colours, text size and right-to-left reading for manga.
- Your place is saved on the server, so your other apps pick it up.

### Display and audio

- HDR policy, peak brightness and black level per monitor, and a Dolby Vision switch.
- Refresh-rate matching, skipped on VRR monitors.
- Optional RTX and Intel Video Super Resolution, and RTX Video HDR.
- Output device, channel layout, exclusive mode and passthrough.

### Everything else

- Sign-ins are stored in Windows Credential Manager. The UI never sees a token.
- English and German, full keyboard control with shortcuts that follow your keyboard layout, and a true-black theme.
- The artwork cache has a size limit. When the server is unreachable a banner says so, and pages reload once it is
  back. Logs have tokens removed. If you want, you can add your own `mpv.conf`.
- No telemetry. Updates are signed, download in the background and install only when you click Restart to update.

<div align="center">
<img src="site/public/screens/player.webp" alt="The player: Direct Play chip, seek bar and controls over the video" width="894">
<img src="site/public/screens/home.webp" alt="Home with a featured banner and continue watching" width="440">
<img src="site/public/screens/library.webp" alt="Library with tabs, poster tags and an A to Z rail" width="440">
<img src="site/public/screens/series.webp" alt="A series page with seasons and episodes" width="440">
<img src="site/public/screens/audiobook.webp" alt="The audiobook player with its chapter list" width="440">
<img src="site/public/screens/detail-audio.webp" alt="Choosing the audio language on a movie page" width="440">
<img src="site/public/screens/settings.webp" alt="Streaming quality and player settings" width="440">
<br>
<sub>The films, books and people are made up; their artwork was generated for these screenshots.</sub>
</div>

## Install

You need Windows 11 x64 with an AVX2 CPU (Intel Haswell, AMD Zen or later), a GPU with D3D11 video decoding, and the
WebView2 runtime. WebView2 comes with Windows 11, and the installer downloads it if it is missing.

1. Download `Granary_<version>_x64-setup.exe` and its `.sha256` from the
   [releases page](https://github.com/mrghxst/granary-desktop/releases) and check the hash:
   ```powershell
   Get-FileHash -Algorithm SHA256 .\Granary_<version>_x64-setup.exe
   ```
2. Run the installer. It installs for your user only and needs no administrator rights. The build is not code-signed
   ([`docs/signing.md`](docs/signing.md)), so SmartScreen warns you: choose More info, then Run anyway.
3. Start Granary, add your server address and sign in.

After that, Granary updates itself. New versions download in the background, are checked against Granary's signing
key, and install when you click Restart to update (in the sidebar or on the About page). You can turn this off in
Settings → General. Versions up to 0.6.1 have no updater, so they need the next installer once.

To uninstall, use Settings → Apps → Granary in Windows. Tick "Delete the application data" to also remove settings,
logs and the shader cache.

> Status: public beta, and the installer is not code-signed. I use Granary with my own server, but it has not been
> tried on many displays and receivers yet. OLED desktop monitors, VRR, Dolby Vision remuxes and bitstream passthrough
> still need more hands-on testing; see [`MANUAL_TEST_CHECKLIST.md`](MANUAL_TEST_CHECKLIST.md).
> [Bug reports are welcome](https://github.com/mrghxst/granary-desktop/issues). Please attach the file from About →
> Export logs (tokens and passwords are already removed). If Windows' Smart App Control is on, it blocks unsigned apps,
> including this one.

## Keyboard

The defaults are close to mpv's. Press `?` or F1 while a video plays to see them all.

| Keys              | Action                  | Keys            | Action                         |
| ----------------- | ----------------------- | --------------- | ------------------------------ |
| Space, k          | Play / pause            | f, double-click | Fullscreen                     |
| ← / →             | Seek                    | ↓ / ↑           | Large seek                     |
| PageDown / PageUp | Chapter                 | 9 / 0           | Volume                         |
| a / v             | Audio track / subtitles | i               | Statistics                     |
| N / P             | Next / previous episode | T               | Mini player                    |
| q                 | Stop                    | Esc             | Leave fullscreen / close menus |

The [docs](https://mrghxst.github.io/granary-desktop/docs/shortcuts/) list every shortcut, including the ones for
audiobooks and the reader.

## Build from source

You need Windows 11 x64, Visual Studio 2022 Build Tools ("Desktop development with C++"),
[rustup](https://rustup.rs) (the toolchain is pinned in `rust-toolchain.toml`), Node.js 24 with corepack, and 7-Zip.
ffmpeg is optional and only used to make test media.

```powershell
corepack enable
pnpm install --frozen-lockfile
./scripts/fetch-libmpv.ps1          # pinned libmpv, SHA-256 verified, into vendor-bin/
./scripts/verify.ps1                # fmt, clippy -D warnings, tests, typecheck, lint, vitest, build, secret scan
pnpm --filter desktop tauri dev     # run the app
./scripts/release-build.ps1         # NSIS installer in target/release/bundle/nsis/
```

Debug builds include a mock server, so you can run the app without a real one. Set `GRANARY_MOCK_SERVER=1`, sign in as
`alice` / `pw` (Kids PIN `1234`), and run `./scripts/gen-test-media.ps1` for clips you can play.
`scripts/site-screens.mjs` takes the screenshots above from the mock.

The website and docs are in [`site/`](site) (a Next.js static export with Fumadocs):

```powershell
cd site; pnpm install; pnpm dev
```

[`CONTRIBUTING.md`](CONTRIBUTING.md) describes the workflow and rules.

## Architecture

```
┌──────────────────────── Granary main window (Tauri 2) ────────────────────────┐
│  WebView2 (React UI, transparent while playing)    ← controls, menus, library │
│  ─────────────────────────────────────────────────────────────────────────────│
│  GranaryVideo child window  ← libmpv renders here (gpu-next, D3D11 swapchain) │
└───────────────────────────────────────────────────────────────────────────────┘
        ▲ typed Tauri commands / events (no tokens)
┌───────┴────────────── Rust host (apps/desktop/src-tauri) ─────────────────────┐
│ silo.rs / catalog.rs ── crates/silo-api ── HTTPS ──► media server             │
│ playback/ host · controller · relay (127.0.0.1) ── crates/player ── libmpv    │
│ crates/display ── HDR / refresh / DXGI luminance / restore marker             │
│ settings · redacting logs · About                                             │
└───────────────────────────────────────────────────────────────────────────────┘
```

| Path                                 | What                                                              |
| ------------------------------------ | ----------------------------------------------------------------- |
| [`apps/desktop`](apps/desktop)       | Tauri app: React UI (`src/`) and Rust host (`src-tauri/`)         |
| [`crates/player`](crates/player)     | libmpv wrapper, option layering, state machine, seek previews     |
| [`crates/display`](crates/display)   | HDR, SDR white, refresh rate, DXGI luminance, restore marker      |
| [`crates/silo-api`](crates/silo-api) | Typed server client, credential store, events socket, mock server |
| [`site`](site)                       | Website and documentation                                         |

[`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) and the decision records in [`docs/adr/`](docs/adr) go into more
detail. Every server call Granary makes is listed with its upstream source in
[`docs/research/silo-api.md`](docs/research/silo-api.md).

## How it was built

Almost all of Granary's code was written by [Claude Code](https://claude.com/claude-code), an AI coding tool, working
from a written specification under a human's supervision. The working files are in the repository:

- [`CLAUDE.md`](CLAUDE.md), the agent's standing instructions and rules.
- [`PROGRESS.md`](PROGRESS.md), with phases, decisions, blockers and a log of every step.
- [`docs/adr/`](docs/adr), the architecture decision records.
- [`docs/reviews/`](docs/reviews), a review of each phase and how every finding was resolved.
- [`docs/evidence/`](docs/evidence), the measurements and test runs behind each phase.

Each step had to pass `scripts/verify.ps1` before it was committed. The
[website](https://mrghxst.github.io/granary-desktop/docs/how-it-was-built/) has more about the process.

## More docs

- [`MANUAL_TEST_CHECKLIST.md`](MANUAL_TEST_CHECKLIST.md): checks that need a person, real displays or a real server.
- [`docs/security.md`](docs/security.md): the security review, remaining risks and dependency audits.
- [`docs/perf.md`](docs/perf.md): start time, memory use and time to the first frame.
- [`docs/signing.md`](docs/signing.md): why the installer is unsigned, and notes on signing options.

## License

[GNU Affero General Public License v3.0 or later](LICENSE). Granary bundles libmpv (a GPL-3.0-or-later build) and
FFmpeg. Their versions and source links, and the other third-party licences, are in
[`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md). The About screen links to the exact source commit of each build.

<sub>Granary is an independent project and is not affiliated with or endorsed by Silo Media L.L.C. "Silo" is their
trademark; Granary is compatible with Silo and nothing more.</sub>
