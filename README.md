<div align="center">

<img src="docs/images/header.webp" width="1280" alt="nuaro, a Windows player for your Silo library. 4K HDR, TV mode, Xbox controller">

<br>

[![Release](https://img.shields.io/github/v/release/mrghxst/granary-desktop?label=release&labelColor=1c1c20&color=6a6a77)](https://github.com/mrghxst/granary-desktop/releases/latest)
[![Released](https://img.shields.io/github/release-date/mrghxst/granary-desktop?label=released&labelColor=1c1c20&color=6a6a77)](CHANGELOG.md)
[![Checks](https://img.shields.io/github/actions/workflow/status/mrghxst/granary-desktop/ci.yml?branch=main&label=checks&labelColor=1c1c20)](https://github.com/mrghxst/granary-desktop/actions/workflows/ci.yml)
[![Website](https://img.shields.io/website?url=https%3A%2F%2Fmrghxst.github.io%2Fgranary-desktop%2F&label=website&labelColor=1c1c20)](https://mrghxst.github.io/granary-desktop/)
[![Last commit](https://img.shields.io/github/last-commit/mrghxst/granary-desktop?label=last%20commit&labelColor=1c1c20&color=6a6a77)](https://github.com/mrghxst/granary-desktop/commits/main)
[![Issues](https://img.shields.io/github/issues/mrghxst/granary-desktop?label=issues&labelColor=1c1c20&color=6a6a77)](https://github.com/mrghxst/granary-desktop/issues)
[![License](https://img.shields.io/github/license/mrghxst/granary-desktop?label=license&labelColor=1c1c20&color=6a6a77)](LICENSE)

![Windows 11 x64](https://img.shields.io/badge/Windows_11-x64-6a6a77?labelColor=1c1c20)
[![Download 48 MB](https://img.shields.io/badge/download-48_MB-6a6a77?labelColor=1c1c20)](https://github.com/mrghxst/granary-desktop/releases/latest)
[![Rust 1.99](https://img.shields.io/badge/Rust-1.99-6a6a77?labelColor=1c1c20&logo=rust&logoColor=ededf0)](rust-toolchain.toml)
[![Slint 1.19](https://img.shields.io/badge/Slint-1.19-6a6a77?labelColor=1c1c20)](https://slint.dev)
[![libmpv 0.42](https://img.shields.io/badge/libmpv-0.42-6a6a77?labelColor=1c1c20&logo=mpv&logoColor=ededf0)](THIRD_PARTY_NOTICES.md)
[![HDR10 and Dolby Vision](https://img.shields.io/badge/HDR-HDR10_%7C_Dolby_Vision-6a6a77?labelColor=1c1c20)](https://mrghxst.github.io/granary-desktop/docs/hdr-and-displays/)
[![Xbox controller](https://img.shields.io/badge/controller-Xbox-6a6a77?labelColor=1c1c20)](https://mrghxst.github.io/granary-desktop/docs/tv-and-controller/)
![Languages: English and German](https://img.shields.io/badge/languages-English_%7C_German-6a6a77?labelColor=1c1c20)
[![Telemetry: none](https://img.shields.io/badge/telemetry-none-6a6a77?labelColor=1c1c20)](https://mrghxst.github.io/granary-desktop/docs/faq/#does-it-phone-home)

**[Download](https://github.com/mrghxst/granary-desktop/releases/latest)** &nbsp;·&nbsp;
**[Website](https://mrghxst.github.io/granary-desktop/)** &nbsp;·&nbsp;
**[Documentation](https://mrghxst.github.io/granary-desktop/docs/)** &nbsp;·&nbsp;
**[Changelog](CHANGELOG.md)**

</div>

nuaro plays films, series, audiobooks and books from your own
[Silo](https://github.com/Silo-Server/silo-server) server. It is a native Windows 11 app for a desk with an HDR monitor
and for a PC connected to a TV.

> [!NOTE]
> nuaro used to be called Granary. Version 3.12 still has the old name and icon, and so has the installer file. Settings,
> sign-ins and updates keep working.

[![TV mode with large posters and one selected by the controller](site/public/screens/tv.webp)](site/public/screens/tv.webp)

## Features

### TV mode and Xbox controller

TV mode fills the screen and makes text and controls larger. You can browse, search and control a film without a mouse.
Press **A** on a text field and a keyboard opens on screen.

| Button | Browsing | Playing |
| --- | --- | --- |
| **A** / **B** | Select / back | Play or pause / stop |
| **X** / **Y** | Search / poster menu | Play or pause / subtitles |
| **LB** / **RB** | Page up / down | Back / forward a minute |
| **LT** / **RT** | Page up / down | Previous / next chapter |
| **View** | TV mode on or off | |

Remotes that send arrow keys work as well. [TV and controller guide](https://mrghxst.github.io/granary-desktop/docs/tv-and-controller/)

### Speed and size

nuaro is one native program with no browser inside. The installer is 48 MB.

| Measured with the app open | nuaro | Other app |
| --- | --- | --- |
| Launch to the profile picker | **0.4 s** | 3.1 s (Nuvio) |
| Memory on the profile picker | **258 MB** | 567 MB (Nuvio) |
| Memory on Home | **409 MB** | 619 MB (Emby Theater) |
| Processor on Home | **0.2%** | 0.5% (Emby Theater) |

Median of several runs with nuaro 3.11 on an Intel Core Ultra 7 laptop with 32 GB of memory, 30 December 2026. nuaro
showed its demo library and Emby Theater a larger, real one. During a film nuaro needs more memory than other players
because it loads far ahead. [Every figure and how it was measured](https://mrghxst.github.io/granary-desktop/docs/performance/)

### Picture and sound

- HDR films are adapted to the peak brightness of your monitor.
- nuaro can switch Windows HDR and the refresh rate for a film. Both are restored afterwards, even after a crash.
- TrueHD and DTS-HD can go unchanged to a receiver that decodes them.
- nuaro picks the mpv settings for your PC. Your own `mpv.conf` takes over any option you want.

[![A film playing directly, with chapter marks and the native controls](site/public/screens/player.webp)](site/public/screens/player.webp)

### Library and timeline

- Arrange the rows on Home, filter a library or jump to a letter.
- Hover over the timeline to see a scene before you jump. If your server has no pictures, nuaro makes them from the film
  while it plays directly, or gets them from [Seekr.tv](https://seekr.tv) with your own API key.
- Skip intros and credits, search long subtitle lists, or keep watching in a mini player.

| [![Home with a featured film and Continue Watching](site/public/screens/home.webp)](site/public/screens/home.webp) | [![Film page with audio, quality and subtitle selectors](site/public/screens/detail.webp)](site/public/screens/detail.webp) |
| --- | --- |
| [![Audiobook with its chapter list open](site/public/screens/audiobook.webp)](site/public/screens/audiobook.webp) | [![EPUB chapter in the sepia reading theme](site/public/screens/book.webp)](site/public/screens/book.webp) |

### Also included

- **[Watch Together](https://mrghxst.github.io/granary-desktop/docs/watch-together/).** Play, pause and seek stay in sync for everyone with the room code.
- **[Audiobooks and reading](https://mrghxst.github.io/granary-desktop/docs/audiobooks-and-reading/).** Chapters, speed and a sleep timer. A reader for EPUB, PDF and CBZ, with manga from right to left.
- **[Discovery](https://mrghxst.github.io/granary-desktop/docs/browsing/).** Recommendations, requests, a release calendar, watchlist and history, as far as your server allows them.
- **[Themes](https://mrghxst.github.io/granary-desktop/docs/themes/).** Eleven, including True Black for OLED screens.

The screenshots come from the app itself and show made-up films.

## Install

You need Windows 11 x64, a GPU that decodes video through Direct3D 11, and an account on a Silo server.

1. Download the setup EXE and its `.sha256` file from the
   [latest release](https://github.com/mrghxst/granary-desktop/releases/latest).
2. Compare the checksum in PowerShell:

   ```powershell
   Get-FileHash -Algorithm SHA256 .\Granary_3.12.0_x64-setup.exe
   ```

3. Run the installer. It needs no administrator rights. It is unsigned, so Windows warns about it and Smart App Control
   may block it. [What to do then](https://mrghxst.github.io/granary-desktop/docs/installation/)
4. Choose **Connect to a server**, enter the address, sign in and pick a profile. Windows Credential Manager keeps your
   session.

Updates download in the background and are checked against nuaro's signing key. They install when you choose
**Restart to update**.

## Keyboard

The defaults are close to mpv's. Press <kbd>?</kbd> or <kbd>F1</kbd> during a film to see them all.

| Keys | Action | Keys | Action |
| --- | --- | --- | --- |
| <kbd>Space</kbd> <kbd>K</kbd> | Play or pause | <kbd>F</kbd> | Fullscreen |
| <kbd>←</kbd> <kbd>→</kbd> | Seek | <kbd>↓</kbd> <kbd>↑</kbd> | Large seek |
| <kbd>PgDn</kbd> <kbd>PgUp</kbd> | Chapter | <kbd>9</kbd> <kbd>0</kbd> | Volume |
| <kbd>A</kbd> <kbd>V</kbd> | Audio track, subtitles | <kbd>I</kbd> | Statistics |
| <kbd>Shift</kbd>+<kbd>N</kbd> <kbd>P</kbd> | Next, previous episode | <kbd>Shift</kbd>+<kbd>T</kbd> | Mini player |

[All shortcuts](https://mrghxst.github.io/granary-desktop/docs/shortcuts/)

## Development

You need Visual Studio 2022 Build Tools with "Desktop development with C++", [rustup](https://rustup.rs), Node.js 24 with
corepack, and 7-Zip.

```powershell
corepack enable
pnpm install --frozen-lockfile
./scripts/fetch-libmpv.ps1           # pinned libmpv, SHA-256 checked
cargo run --locked -p granary-native # run the app
./scripts/verify.ps1                 # formatting, clippy, tests, licences, secret scan
./scripts/release-build.ps1          # installer
```

Set `$env:GRANARY_MOCK_SERVER = "1"` before a debug build to work without a server.
[Building from source](https://mrghxst.github.io/granary-desktop/docs/building/) covers test clips, screenshots and the
website.

```mermaid
flowchart LR
  silo[Silo server] -- API --> host[Rust host]
  silo -- media --> relay[Local relay]
  host --> ui[Slint interface]
  host --> relay --> mpv[libmpv]
  mpv --> video[Direct3D 11 video]
  ui --> window[One window]
  video --> window
```

| Path | Contents |
| --- | --- |
| [`apps/native`](apps/native) | Windows app, Slint interface, installer |
| [`crates/player`](crates/player) | libmpv wrapper, playback states, timeline previews |
| [`crates/display`](crates/display) | HDR, refresh rate, restoring the display |
| [`crates/silo-api`](crates/silo-api) | Typed server client, credential store, demo server |
| [`site`](site) | Website and documentation |

Design decisions are in [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) and [`docs/adr`](docs/adr). Every server call is listed
with its source in [`docs/research/silo-api.md`](docs/research/silo-api.md). Before a pull request, read
[`CONTRIBUTING.md`](CONTRIBUTING.md).

Almost all of the code was written by [Claude Code](https://claude.com/claude-code) from a written specification, under a
person's supervision. [How it was built](https://mrghxst.github.io/granary-desktop/docs/how-it-was-built/) describes the rules and
checks.

## Help

Start with the [troubleshooting guide](https://mrghxst.github.io/granary-desktop/docs/troubleshooting/). When you
[report a problem](https://github.com/mrghxst/granary-desktop/issues), include your GPU, your display and the nuaro
version, and check exported logs for private details first. Reports about Dolby Vision and receivers help the most, because
automated checks can't cover them.

## License

[AGPL-3.0-or-later](LICENSE). nuaro includes libmpv and FFmpeg. Versions, sources and other licences are in
[`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md).

<sub>Compatible with Silo. nuaro is an independent project. Silo is a trademark of Silo Media L.L.C., which does not sponsor
or endorse nuaro.</sub>
