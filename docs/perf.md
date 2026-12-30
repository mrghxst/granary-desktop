# Performance

Measured on the development machine: Windows 11 Pro 26200, Intel Core Ultra laptop with Intel Arc 140V
graphics, internal 2880×1800 panel at 60/120 Hz. Every number has a script or test command that reproduces it.

## Next to other desktop apps (3.11.0)

Captured on 2026-12-30, on mains power, with `scripts/compare-apps.py` (it describes the method). Medians; Granary is an
optimized build with the demo library (`CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS=true`), Emby Theater showed a real library.

| | Granary 3.11.0 | Nuvio 1.1.41 | Emby Theater 2.330.2 | mpv 0.40-dev | Edge 159 |
|---|---|---|---|---|---|
| Launch to the complete profile picker (5 runs) | **0.39 s** (0.37-0.44) | 3.12 s (2.85-3.53) | | | |
| Private working set on that page | **258 MiB** | 567 MiB | | | |
| Processor on that page | **0.06 %** | 1.75 % | | | |
| Private working set, Home (3 runs) | **409 MiB** | | 619 MiB | | |
| Processor, Home | **0.15 %** | | 0.53 % | | |
| Processor, 4K HDR10 HEVC film, full screen (3 runs) | 1.85 % | | | **1.60 %** | 3.37 % |
| Private working set during it | 1934 MiB | | | **485 MiB** | 666 MiB |

- Granary's memory during a film is its read-ahead (`options::demuxer_cache_mib`, by installed memory) plus the demo server
  in the same process.
- Film runs: Granary 1.57-2.23 %, mpv 1.57-1.69 %, Edge 3.04-3.37 %. The clip is `test-media/hdr10_hevc_main10_2160p.mkv`,
  looped to six minutes with `ffmpeg -stream_loop 5 -c copy` (`-tag:v hvc1` in an MP4 for Edge).
- mpv: `--no-config --hwdec=auto --fs --mute=yes`. Edge: `--user-data-dir=<temporary> --mute-audio --kiosk <file>`, 20 s
  before the sample. Granary: `GRANARY_MOCK_SERVER=1` with its own `APPDATA`, `hdrMode` `off` and `refresh` `never`.
- A first Edge run with a new browser profile measured 29 %; it is not counted, the figure is from settled runs.
- Start figures from windows that were covered by another window were thrown away; the script now keeps the window on top.

## Native client baseline (2.8.0)

Captured on 2026-12-20 against the release build of `granary-player` and the live `granary-native` process.

| Metric | Result | How |
|---|---|---|
| Seek-preview decode, HDR10 HEVC Main10 2160p (`current`) | **64.3 ms** median (40.2 ms min, 6 frames) | `cargo test -p granary-player --release --locked --test preview_bench -- --ignored --nocapture` |
| Seek-preview decode, HDR10 HEVC Main10 2160p (`slice threads 4`) | **60.6 ms** median (37.0 ms min, 6 frames) | same run |
| Seek-preview decode, HDR10 HEVC Main10 2160p (`demuxer=mkv`) | **61.3 ms** median (37.0 ms min, 6 frames) | same run |
| Seek-preview decode, HDR10 HEVC Main10 2160p (`no filter`) | **216.5 ms** median (194.0 ms min, 6 frames) | same run |
| Seek-preview decode, SDR H.264 1080p (`current`) | **28.8 ms** median (27.4 ms min, 6 frames) | same run |
| Seek-preview decode, SDR H.264 1080p (`demuxer=mkv`) | **28.3 ms** median (26.5 ms min, 6 frames) | same run |
| Seek-preview decode, SDR H.264 1080p (`no filter`) | **47.6 ms** median (46.0 ms min, 6 frames) | same run |
| Live native process footprint (active session, ~45 min uptime) | **498 MiB** working set / **1075.3 MiB** private, 1 process (70 threads) | `Get-Process granary-native` (PID 14692) |

### Measurement notes and limits
- **Cold-start hook:** the first screen calls `commands::app_ready()` once it shows its answer (Home, the profile picker, the sign-in form or the server list, also when the answer is an error; 3.8.0 and earlier logged it as soon as the empty window was shown, so their figures are not comparable), logging `ready cold_start_ms=…` so `scripts/measure-perf.ps1` works directly with `target/release/granary-native.exe`.
- **Fresh cold-start run deferred:** `scripts/measure-perf.ps1` requires Granary not to be running (single instance); it was not run during the 2.8.0 pass to leave the active desktop session (PID 14692) undisturbed. Run `./scripts/measure-perf.ps1 -Exe target/release/granary-native.exe -Runs 5` after closing Granary to record fresh idle startup and memory numbers.
- **UHD HDR presentation drops:** the short 2.5.0 SiloServer comparison is recorded in `docs/impeccable-2.5.md` (Automatic Fast profile: 0 presentation drops over 32.5 s). Longer 2–5 min live-server release playback and cross-monitor HDR transitions remain open in `MANUAL_TEST_CHECKLIST.md`.

```powershell
# Reproducible native checks
./scripts/measure-perf.ps1 -Exe target/release/granary-native.exe -Runs 5
cargo test -p granary-player --release --locked --test preview_bench -- --ignored --nocapture
```

## Historical baseline (Phase 8, retired WebView2 client)

Raw results remain in `docs/evidence/phase-8/`.

## Results

| Metric | Target | Result | How |
|---|---|---|---|
| Cold start to the first interactive screen | < ~2 s | **778 ms** median wall clock (566–913 ms over 5 runs); host's own `cold_start_ms` median 721 ms | `scripts/measure-perf.ps1 -Exe target/release/granary.exe -Runs 5` → `perf.json` |
| Idle memory, after 30 s on the home screen | — | **455 MiB** working set / **227 MiB** private bytes over 7 processes; `granary.exe` itself is 58 MiB | same run |
| Time to first frame, SDR H.264 1080p25 | — | **1463 ms** median (first play 1648 ms) | `scripts/measure-ttff.mjs` (5 runs per clip) → `ttff.json` |
| Time to first frame, HDR10 HEVC Main10 2160p23.976 | — | **1607 ms** median (first play 2160 ms) | same run |

### Definitions
- **Cold start:** the wall-clock column runs from launching the process to the `ready cold_start_ms=…` log line
  (`measure-perf.ps1`). The host number inside that line starts at the host's `run()`, so it leaves out process
  creation and DLL loading. The UI signals ready once the first screen (home or onboarding) has rendered and accepts
  input. Cold start and idle memory were measured on the `9bdbb5c` tree; later Phase 8 commits only touched playback.
- **Time to first frame:** from the play request reaching the host to mpv's first `playback-restart`. It includes
  plan negotiation with the server, the loopback relay, `loadfile`, demuxer probing and decoder/renderer start.
  - The host logs it as `first frame time_to_first_frame_ms=…`.
  - It also logs `file loaded since_play_ms=…`; the TTFF median for that step was 210–250 ms.
- The TTFF run uses the debug build against the in-process mock server, because release builds have no mock. Two
  settings isolate the player: HDR mode "off" and refresh "never". Display switching is a separate cost (below).
- The machine was on battery during the TTFF runs; the power state during the cold-start runs was not recorded.
- The HDR10 clip was also played with HDR mode "off", so its number is SDR output of an HDR source (tone mapping on
  the GPU). With HDR on, add the display switch below.
- Idle memory is measured on the start screen, a best case; a library page with artwork holds more.

## Display switching (part of the first frame when it happens)
Granary changes the display before `loadfile`, so the first frame is already in the final mode (ADR-0006). These
costs come on top of TTFF only when a switch is needed. The next episode within 10 s reuses the state, so it pays
nothing.

| Switch | Cost | Evidence |
|---|---|---|
| HDR on, refresh change and 1.5 s luminance settle (mains power) | 3.2 s | `docs/evidence/phase-7/display-roundtrip.txt` (`APPLIED in 3166 ms`) |
| HDR refused on battery: packet-16 poll, then 5 s read-back wait | 6.8 s, **once per run and power state** (later titles skip the attempt) | `docs/evidence/phase-7/display-roundtrip-battery.txt` |
| Restore at exit / after the idle grace | 0.1–1.6 s | both round-trip files |

## Hotspots and what was done
1. **Shader compilation on every playback (fixed).** With `config=no`, mpv had no cache directory. libplacebo
   therefore compiled its D3D11 shaders again on every `loadfile`, after the renderer was torn down at the previous
   stop.
   - Fix: `gpu-shader-cache-dir=%LOCALAPPDATA%\Granary\shader-cache`.
   - Effect on the TTFF median: SDR 1663 → 1463 ms (−12 %), HDR10 2160p 2070 → 1607 ms (−22 %).
   - The first play after installation still compiles: 1648 / 2160 ms.
   - Before/after data: `ttff-before-shader-cache.json`, `ttff.json`.
2. **HDR wait on battery (bounded, Gate 7 review M6).** Windows refuses HDR on battery, but the API call still
   succeeds. The wait was cut from 10 s to 5 s, and a refused switch is not tried again in the same power state.
3. **Cold start: no change needed.** At 0.78 s it is well under the 2 s budget. The frontend is a single 440 kB JS
   chunk; route splitting would save little at this size and would add a loading state to every first navigation.
4. **Idle memory: dominated by WebView2.** Six of the seven processes belong to WebView2 (browser, GPU, network,
   storage, utility, renderer), which is the cost of ADR-0001/0003. The Rust host is 58 MiB. `libmpv-2.dll` is loaded at start (the
   start-up probe reads its version), but the mpv instance, its decoder and renderer are only created at the first
   playback.

## Remaining time to first frame
Roughly 1.2 s of the remaining TTFF falls between mpv choosing the decoder (`Using hardware decoding (d3d11va)`) and
the first `playback-restart`. That window is renderer and swapchain setup for the child window, audio-output start
and the first decoded frame. The figure is read from the log timestamps of single runs, not a separate measurement.
Keeping the VO alive between files (`force-window`) could remove part of it. It would
also leave a black mpv surface behind the UI while idle, and it changes the overlay design (ADR-0003). So it is not
done for 0.1. Release-build numbers against a real server go in `MANUAL_TEST_CHECKLIST.md` (Polish).
