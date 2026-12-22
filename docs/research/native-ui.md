# Native UI instead of WebView2: Slint vs egui vs today (test of 2026-12-13)

Question from the owner: would a rewrite of the interface without WebView2 make Granary start faster, use less memory
and feel like a real app, and does Slint do this without too many workarounds?

Method: two small test apps in `spikes/native-ui/` (deleted since; in the Git history up to v2.4.0), one in Slint 1.19.1 and one in egui
(eframe 0.38.0). Both show the same screen: a custom title bar with search, a sidebar, a hero banner and six rows of
30 posters with a hover zoom. Both play the 4K HDR10 test film with Granary's real player code (`granary-player`,
`options::layered`) and see-through player controls on top. They share the same Windows code (`common/`), so any
difference comes from the toolkit. Today's app is the installed Granary 0.8.1.

Machine: Lenovo laptop, Intel Arc 140V (shared memory), built-in 2880×1800 panel at 60 Hz, HDR-capable, Windows 11.
Every number is the median of 5 runs (`measure.ps1`), except where noted.

## Results

### Start-up and memory (home screen, a few seconds after the first frame)

| App | First screen | Private memory | Processes |
|---|---|---|---|
| **Today: Granary 0.8.1 (WebView2)** | 565 ms | 443 MB | 7 |
| Slint, Skia on OpenGL | 301 ms | 259 MB | 1 |
| Slint, Skia (default backend) | 406–432 ms | 214 MB | 1 |
| Slint, FemtoVG (OpenGL) | 470 ms | 344 MB | 1 |
| Slint, software renderer | 140 ms | 63 MB | 1 |
| egui, OpenGL (glow) | 210 ms | 204 MB | 1 |
| egui, wgpu | 331 ms | 305 MB | 1 |
| ZapFast (egui, your running instance, for scale) | not measured | 154 MB | 1 |

"First screen" is the time from starting the process until the app has drawn its first full frame (for Granary: the
`ready` log line, when the first screen is interactive).

Where today's memory goes: WebView2's GPU process 255 MB, its page process 65 MB, its main process 35 MB, two helper
processes 19 MB, Granary itself 64 MB. On this Intel laptop **every GPU-drawn window pays roughly 150–250 MB of
graphics-driver memory** (it shows up as private memory because the GPU shares system RAM). That is why the GPU
renderers of Slint and egui are 200–350 MB too, and why only the software renderer gets far below.

### Scrolling (window maximised, 2880×1800, poster rows scroll up and down for 6 s)

| App | Frames per second | CPU (one core) |
|---|---|---|
| Slint, Skia | 60 (display maximum) | 17–18 % |
| Slint, FemtoVG | 60 | 18–21 % |
| Slint, software | ~60 | ~55 % (one run) |
| egui, glow | 60 | 18–19 % |
| egui, wgpu | 60 | 14–16 % |

Three repeats each; the log shows "52" for Slint because Slint does not redraw during the 1 s pause before the test
(it only draws when something changes), so 312 frames over 6 s of scrolling = 60 fps. Two early Slint/Skia runs
showed 35 fps at 86 % CPU; six later runs did not repeat that.

### HDR playback with see-through controls

| | Slint | egui |
|---|---|---|
| Film plays (d3d11va, gpu-next) | yes | yes |
| HDR reaches the display (PQ, BT.2020, 1266 nits) | yes | yes |
| Controls see-through over the picture | yes (Skia) | only with the OpenGL renderer (glow); wgpu draws them on black |
| Controls fade out after 3 s, come back on mouse move | yes | yes |

How it works in both: mpv draws into its own child window (as today), and the controls are a second, see-through
window owned by the main window and kept exactly over it. Windows HDR was switched on for the film and back off after,
with Granary's own display code, as the app does today.

## What needed extra work

The same for both toolkits (shared `common/`, about 250 lines; Granary already has most of it for WebView2):

- **Professional title bar** (about 145 lines of Windows code): drag, double-click to maximise, Aero Snap,
  **Snap Layouts** when hovering the maximise button, the Alt+Space menu, resize edges, the Windows 11 shadow and
  rounded corners. Slint's `WindowMoveArea` only moves the window; the rest needs Windows hit-testing either way
  (or the small third-party crate `slint-borderless`).
- **Controls window over the video** (about 60 lines): owned tool window, follows moves and resizes, hides from the
  taskbar and Alt+Tab, dragging it moves the main window.

Slint only:

- The default Skia backend first tries Vulkan, fails ("Unsupported WGPU backend") and falls back, which costs about
  100 ms at start. Choosing `skia-opengl` fixes it (301 ms instead of 406 ms).
- A hidden extra window kept the app alive after the main window closed: one line (`on_close_requested` →
  `quit_event_loop`).
- Its own per-frame drawing hook does not run with Skia on Windows; the test uses winit's redraw event instead (only
  matters for measuring).

egui only:

- The default wgpu renderer cannot make a see-through window on Windows, so the controls hid the film; it needs the
  OpenGL renderer (glow).
- Everything is painted by hand: rounded poster images, shadows, gradients and hover animations are code, not
  properties. No handle for extra windows: the test finds the controls window by its title.
- Screen readers see 4 elements in the egui window against 32 in Slint (Slint exposes its elements through
  AccessKit; egui's hand-painted widgets have no labels unless each is added).
- Windows' own fonts have to be loaded by hand (the default font is not Segoe UI); the ▶ character came out as a
  colour emoji.

## Size of the code and the program

- Slint test: 392 lines of `.slint` layout + 284 lines of Rust. egui test: 424 lines of Rust for the same screen.
  Slint's layout reads like the current React screens (elements, properties, animations); egui is immediate-mode
  drawing code.
- Program size: Slint 26 MB (with all three renderers; one renderer is smaller), egui 16.5 MB. Today's installer is
  41 MB, most of it libmpv.

## What this means

- **Real gain against today:** first screen about **2× faster** with a GPU renderer (565 → about 300 ms), and
  **4× faster** with Slint's software renderer (140 ms). Memory **about half** (443 → 214–259 MB) with a GPU
  renderer, **7× less** with the software renderer (63 MB). One process instead of seven. No browser parts to switch
  off (right-click menu, text selection, F5, zoom).
- **Slint vs egui:** the same speed once running (both hold 60 fps), and egui starts about 100 ms faster on GPU.
  Slint wins on what makes an app look and feel professional: declarative layout and animation, rounded and clipped
  images, real accessibility, see-through windows with its default renderer, and code that looks like the screens we
  have now. egui is what ZapFast uses and can look good, but every polished detail is hand-drawn code.
- **Nothing blocked Slint.** The workarounds were Windows code that any toolkit needs for this design (title bar,
  controls window), plus two one-line fixes.

## Not checked

- A real server, real artwork and all 28 screens; startup grows with the real app (also today's).
- Memory during playback (mpv dominates it and is the same in every option).
- A high-refresh or external HDR monitor (only the laptop's 60 Hz panel), an NVIDIA or AMD GPU, keyboard focus and
  text input with an input method, and the software renderer at 4K or 120 Hz.
- Cold start right after a reboot (all runs were warm).
