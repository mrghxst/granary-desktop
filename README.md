<div align="center">

<img src="site/public/icon.svg" width="72" height="72" alt="">

# Granary

**A native Windows 11 player for your [Silo](https://github.com/Silo-Server/silo-server) library.**

Watch films in 4K HDR at your desk or on the TV, with a mouse, a keyboard or an Xbox controller.

Built with Rust, Slint and libmpv. Free and open source, with no telemetry.

[**Download for Windows**](https://github.com/mrghxst/granary-desktop/releases/latest) · [Interactive tour](https://mrghxst.github.io/granary-desktop/#tour) · [Documentation](https://mrghxst.github.io/granary-desktop/docs/) · [Changelog](CHANGELOG.md)

[![Granary Home showing a featured film, Continue Watching and a link to explore the full row](site/public/screens/home.webp)](site/public/screens/home.webp)

</div>

## What it does best

- **HDR that fits your monitor.** Granary adapts HDR films to the peak brightness of the monitor you are watching on. It can switch Windows HDR and the refresh rate for a film and restores both afterwards.
- **Controller and TV mode.** Browse, search your library and control a film with an Xbox-style controller. TV mode fills the screen and makes text and controls larger.
- **Quick to open.** One native program with no browser inside. On the test laptop it was ready 0.4 seconds after launch and used about 2% of the processor for a 4K HDR film. It needs more memory than other players during a film because it loads far ahead. [All figures and how they were measured](https://mrghxst.github.io/granary-desktop/docs/performance/)
- **Previews on the timeline.** If your server has no pictures, Granary makes them from the film during Direct Play, or gets them from Seekr.tv with your own API key.
- **Your own mpv.conf.** Granary picks the settings for you. If you know mpv, your own file takes over any picture, sound or buffering option.

Watch Together, audiobooks, an EPUB, PDF and CBZ reader, requests and a release calendar are built in too.

## Install

You need **Windows 11 x64**, a GPU with Direct3D 11 video decoding and access to a Silo server. Granary is a client. Your server supplies the media.

1. Get the **x64 setup EXE** and matching **.sha256** file from the [latest release](https://github.com/mrghxst/granary-desktop/releases/latest). Compare the checksum in PowerShell using the actual filename.

   ```powershell
   Get-FileHash -Algorithm SHA256 .\Granary_3.11.0_x64-setup.exe
   ```

2. Run the per-user installer. No administrator rights are needed. The installer is **unsigned**. Windows may warn about it, and Smart App Control may block it. See [installation and signing](https://mrghxst.github.io/granary-desktop/docs/installation/).
3. Choose **Connect to a server**, enter its address, sign in and select your profile. Use HTTPS when available. Sessions are stored in Windows Credential Manager.

**Updates** download in the background and are verified with Granary’s signing key. Select **Restart to update** when ready. Choose **Stable** or **Beta** in Settings → General, or disable automatic downloads. Local Settings and About are available before sign-in.

To uninstall, open Windows Settings → Apps → Installed apps → Granary. Choose the data removal option if you also want to clear local settings, logs and caches.

## Explore the app

| [![Movies with filters, Shuffle and the alphabet rail](site/public/screens/library.webp)](site/public/screens/library.webp) | [![Movie details with audio, quality and subtitle selectors](site/public/screens/detail.webp)](site/public/screens/detail.webp) |
| --- | --- |
| **Browse your library** · Filter, sort, shuffle or jump to a letter. Explore full Home rows and switch between recommendations, titles and collections. | **Choose how to play** · Check the available editions, audio and subtitle tracks. Watch YouTube trailers in Granary, with a browser fallback. Right-click an episode to play it or mark it watched. |

**Edit home rows** saves changes to your Silo profile. **Reload from Silo** discards unsaved edits and previews library rows in sidebar order. Custom rows keep their slots. Choose **Save** to apply the order to your Silo profile. Continue Watching resumes directly. Right-click for details and other actions.

Find recommendations, requests, upcoming releases, notifications, favorites, watchlists and history in the sidebar. Availability follows your server and profile permissions.

### On the TV

[![TV mode with large posters and one selected by the controller](site/public/screens/tv.webp)](site/public/screens/tv.webp)

Turn on **TV mode** in Settings → General, or press **View** on the controller. **A** selects, **B** goes back, **X** searches and **Y** opens a poster's menu. While a film plays, the shoulder buttons jump a minute and the triggers a chapter. Remotes that send arrow keys work too. [All buttons](https://mrghxst.github.io/granary-desktop/docs/tv-and-controller/)

### Find a scene with [Seekr.tv](https://seekr.tv)

Hover over the timeline to see a scene before you jump. Granary shows the previews your Silo server has made. If it has none, Granary can fetch ready-made thumbnails for matching films and episodes.

In **Settings → Player**, turn on seek-bar previews, save your **Seekr API key** and put **Seekr** above **Generate locally**. Leave local previews enabled for Direct Play files without a match. Granary stores the key in Windows Credential Manager. [Setup and what gets shared](https://mrghxst.github.io/granary-desktop/docs/playback/#seek-previews)

### Playback

[![Paper Satellites playing directly with chapter markers, elapsed time and the native player controls](site/public/screens/player.webp)](site/public/screens/player.webp)

- **Video** · libmpv renders through libplacebo’s `gpu-next` on Direct3D 11. Hardware decoding, HDR10 and Dolby Vision support depend on the file, GPU and display.
- **Displays** · Adjust tone mapping per monitor, optionally switch HDR and match the refresh rate. Granary records display changes so it can restore the desktop after playback or recover on the next launch.
- **Audio** · Choose the output device and speaker layout. Enable WASAPI exclusive mode or passthrough for compatible receivers, including TrueHD and DTS-HD.
- **Streaming** · Inspect Direct Play, Direct Stream and transcoding decisions. Set bitrate limits or let Granary reduce quality after repeated buffering.
- **Navigation** · Skip intros and credits, change speed, switch episodes or use the mini player.
- **Watch Together** · Start or join a room and keep playback in sync.

| [![Filtering subtitle tracks during playback](site/public/screens/subtitles.webp)](site/public/screens/subtitles.webp) | [![General settings including automatic downloads and the update channel](site/public/screens/settings.webp)](site/public/screens/settings.webp) |
| --- | --- |
| **Subtitles** · Search long track lists, style captions and use server-provided downloads or translation when available. | **Preferences** · Search settings, choose English or German and pick from [11 themes](https://mrghxst.github.io/granary-desktop/docs/themes/), including True Black, Nord and Catppuccin Latte. |

### Audiobooks and reading

| [![The Quiet Orchard with its chapter selector open](site/public/screens/audiobook.webp)](site/public/screens/audiobook.webp) | [![The Last Ferry in the sepia EPUB reader](site/public/screens/book.webp)](site/public/screens/book.webp) |
| --- | --- |
| **Listen** · Navigate a single timeline across files. Jump between chapters, change narration speed or set a sleep timer. | **Read** · Open EPUB, PDF and CBZ titles. Follow EPUB links, open footnotes in place or read manga right to left. |

Progress syncs to your server. Select any screenshot to open it at full size. These previews use the native interface with fictional titles and original illustrations. Video stills sit behind the native controls.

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
./scripts/verify.ps1                # fmt, clippy -D warnings, tests, licenses, release tags, secret scan
cargo run -p granary-native         # run the native app
./scripts/release-build.ps1         # NSIS installer in target/release/bundle/nsis/
```

For the built-in demo server, set `$env:GRANARY_MOCK_SERVER = "1"` before starting a debug build. It signs in automatically. Use `1234` for the Kids profile. Generate test clips with `./scripts/gen-test-media.ps1`.

To [rebuild the screenshots](https://mrghxst.github.io/granary-desktop/docs/building/#native-screenshots) on Windows, install Pillow, NumPy and FFmpeg, then run:

```powershell
py scripts/gen-mock-art.py target/site-art
node scripts/site-screens.mjs
```

The website and docs are in [`site/`](site) (a Next.js static export with Fumadocs):

```powershell
cd site; pnpm install; pnpm dev
```

[`CONTRIBUTING.md`](CONTRIBUTING.md) describes the workflow and rules.

## Architecture

Granary 3 runs a native Slint interface. The Rust host manages authentication and routes media through a local relay to libmpv. The player renders on its own video surface with a transparent controls overlay.

| Path                                 | What                                                              |
| ------------------------------------ | ----------------------------------------------------------------- |
| [`apps/native`](apps/native)         | Granary 3 native Windows app and Slint interface                  |
| `apps/native/windows` | Windows installer template and hooks |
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

The full check suite runs on GitHub after every push, and a version is only released when every check passes. The
[website](https://mrghxst.github.io/granary-desktop/docs/how-it-was-built/) has more about the process.

## Troubleshooting

Start with the [troubleshooting guide](https://mrghxst.github.io/granary-desktop/docs/troubleshooting/). For playback issues, press **i** to inspect decoding and dropped frames. Include your GPU, display, playback mode and Granary version when [reporting a bug](https://github.com/mrghxst/granary-desktop/issues). Review exported logs for private information before sharing them. Real-world testing on OLED, VRR, Dolby Vision and receiver setups is especially helpful.

## More docs

- [`MANUAL_TEST_CHECKLIST.md`](MANUAL_TEST_CHECKLIST.md): checks that need a person, real displays or a real server.
- [`docs/security.md`](docs/security.md): the security review, remaining risks and dependency audits.
- [`docs/perf.md`](docs/perf.md): start time, memory and processor use, also next to other desktop apps.
- [`docs/signing.md`](docs/signing.md): why the installer is unsigned, and notes on signing options.

## License

[GNU Affero General Public License v3.0 or later](LICENSE). Granary bundles libmpv (a GPL-3.0-or-later build) and
FFmpeg. Their versions and source links, and the other third-party licences, are in
[`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md). The About screen links to the exact source commit of each build.

<sub>Granary is an independent project and is not affiliated with or endorsed by Silo Media L.L.C. "Silo" is their
trademark; Granary is compatible with Silo and nothing more.</sub>
