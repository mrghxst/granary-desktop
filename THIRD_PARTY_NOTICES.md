# Third-party notices

Granary is licensed under the GNU Affero General Public License v3.0 or later (see `LICENSE`).
Granary is an independent project, compatible with Silo media servers; it is not made or endorsed by Silo Media.
This file lists third-party components shipped in, or copied into, Granary builds. It is updated with every libmpv
pin bump (ADR-0005) and every change of bundled components.

## libmpv (bundled as `libmpv-2.dll`)

- Build: shinchiro/mpv-winbuild-cmake release `20261210`, asset `mpv-dev-x86_64-20261210-git-afd386480c.7z`,
  SHA-256 `9f7cb0c52e4e1297aa5ab2e33fe59273b81646a8d93b9361042d8d4c875d3af5`
  (https://github.com/shinchiro/mpv-winbuild-cmake/releases/tag/20261210). Built with `--enable-gpl --enable-version3`:
  the DLL as a whole is **GPL-3.0-or-later**, which combines with Granary's AGPL-3.0-or-later (GPLv3/AGPLv3 §13).
- mpv `v0.42.0-269-gafd386480` — source: https://github.com/mpv-player/mpv/commit/afd386480c (GPL-2.0-or-later /
  LGPL-2.1-or-later parts; GPL in this build).
- FFmpeg `N-129782-ga08586ab6` — source: https://github.com/FFmpeg/FFmpeg/commit/a08586ab6 (GPL in this build).
  This software uses code of FFmpeg (https://ffmpeg.org) licensed under the GPLv3 and its source can be obtained
  from the link above.
- libplacebo `v7.387.0-254-gbd81996-dirty` (commit bd81996 plus the build recipe's patches) — source:
  https://code.videolan.org/videolan/libplacebo/-/commit/bd81996 (LGPL-2.1-or-later); patches in the recipe commit below.
- Build recipe: https://github.com/shinchiro/mpv-winbuild-cmake/commit/75033c1e5b207aee88d0c44a5839331ba64dfb5d,
  workflow run 48435676886 (`mpv_clang.yml`).
- **Complete corresponding source** of this build: the release
  [`libmpv-source-20261210`](https://github.com/mrghxst/granary-desktop/releases/tag/libmpv-source-20261210) holds every
  statically linked library (libass, freetype, harfbuzz, dav1d, zlib-ng, openssl, x264, x265 and about 80 more) at the
  commit the build used, the downloaded release tarballs, the recipe with its patches and `libmpv-sources.json`, which
  records how each commit was determined (`scripts/libmpv-sources.json`). One exception: the recipe never updates
  curl, so its exact commit is not recorded anywhere; the DLL reports `8.22.0-DEV` and the bundle contains the last
  curl master commit that matches (details in the manifest).

## Design tokens and font

- The "midnight-cinema" colour, radius and font tokens in `apps/native/ui` are taken from
  `silo-server/web/src/app.css` (commit 6791aac), Copyright (c) Silo contributors, AGPL-3.0-or-later,
  https://github.com/Silo-Server/silo-server. No Silo brand assets (logo, wordmark, icons) are used.
- Plus Jakarta Sans (variable), via `@fontsource-variable/plus-jakarta-sans` 5.3.0 — SIL Open Font License 1.1,
  Copyright 2020 The Plus Jakarta Sans Project Authors (https://github.com/tokotype/PlusJakartaSans).
  The native build (`apps/native/ui/fonts`) carries the same font converted to TTF (latin and latin-ext subsets).
- Lucide icons (`apps/native/ui/icons/*.svg`, from lucide-static) — ISC License, Copyright (c) for portions of
  Lucide are held by Cole Bemis 2013-2022 as part of Feather (MIT); all other copyright (c) Lucide Contributors
  2022 (https://lucide.dev/license).

## Application frameworks and libraries

Rust crates (see `Cargo.lock` for exact versions; licences MIT and/or Apache-2.0 unless noted):
Slint 1.19 (GPL-3.0-only, Copyright (c) SixtyFPS GmbH, https://github.com/slint-ui/slint), Skia (BSD-3-Clause, Copyright (c)
2011 Google Inc., https://github.com/rust-skia/skia, through `skia-safe` and `skia-bindings`, MIT), `winit`, `image`,
`roxmltree`, `raw-window-handle`, `sys-locale`, `minisign-verify`, `base64`, `semver`, `windows` (Microsoft), `libmpv2-sys` (LGPL-2.1), `serde`, `serde_json`, `thiserror`, `tracing`, `tracing-subscriber`,
`tracing-appender`, `tokio`, `reqwest` (with `rustls`, `rustls-platform-verifier`, `aws-lc-rs`: Apache-2.0 / ISC / MIT;
`aws-lc-sys` also OpenSSL-style licences), `keyring-core` and `windows-native-keyring-store`, `url`, `uuid`,
`async-trait`, `bytes`, `futures-core`, `futures-util`, `hyper`, `hyper-util`, `http-body-util` (loopback media relay),
`tokio-tungstenite` (events socket, MIT), `rustls`,
`zip` (reader archives, MIT) with `flate2` (MIT/Apache-2.0) and `zlib-rs` (Zlib).
`jpeg-encoder` (local seek previews; MIT OR Apache-2.0, plus the IJG licence): this software is based in part on
the work of the Independent JPEG Group.
Test-only (not shipped): `wiremock`, `rcgen`, `tokio-rustls`.

The Windows PDF renderer is supplied by Windows. Tauri is used for packaging only; the installer script
`apps/native/windows/installer.nsi` is adapted from its NSIS template (MIT OR Apache-2.0, Copyright (c) 2019-2024 Tauri
Programme within The Commons Conservancy, https://github.com/tauri-apps/tauri).

`msvcp140.dll`, `vcruntime140.dll` and `vcruntime140_1.dll` are the unmodified Microsoft Visual C++ runtime, installed next
to `granary.exe` under the Visual Studio redistribution terms
(https://learn.microsoft.com/visualstudio/releases/2022/redistribution). They are a system library in the sense of the GPL
and not part of Granary's source.

Full licence texts: `THIRD_PARTY_LICENSES.txt`, installed next to `granary.exe`. It contains the GPL-3.0 text for
libmpv/FFmpeg, the LGPL-2.1 text, and the published licence files of every Rust crate linked into the Windows binary
and the bundled font and icon licences. It is generated by
`scripts/gen-licenses.mjs` from `cargo metadata` and `licenses/`, and `scripts/verify.ps1` fails when it is out
of date. Libraries statically linked into the shinchiro libmpv build (libass, FreeType, HarfBuzz, libplacebo, …) are
covered by the build's GPL-3.0 licence; their individual notices are in the corresponding source linked above.

## Silo API contract excerpt (tests only, not shipped)

`crates/silo-api/tests/fixtures/openapi-subset.json` is an excerpt (46 operations, 135 schemas) of
`silo-server/contracts/api/v2/openapi.json` at commit 6791aac, Copyright (c) Silo contributors, AGPL-3.0-or-later,
https://github.com/Silo-Server/silo-server. The `upstream_*.json` fixtures are copied verbatim from
`silo-server/contracts/api/v2/fixtures/` at the same commit (same copyright and licence). The other fixtures next to it
are hand-written or generated, sanitized examples.
