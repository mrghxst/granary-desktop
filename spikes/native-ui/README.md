# Native UI test (Slint vs egui)

Throwaway test for the question "native UI instead of WebView2?". Results and conclusions:
[docs/research/native-ui.md](../../docs/research/native-ui.md).

Its own Cargo workspace, so the app's build and `scripts/verify.ps1` never see it.

```powershell
./gen-posters.ps1                 # 60 test posters into posters/ (needs ffmpeg)
cargo build --release             # then copy ..\..\vendor-bin\libmpv\libmpv-2.dll next to the .exe files
./measure.ps1 -Kind slint -Renderer skia-opengl -Runs 5
./measure.ps1 -Kind egui -Renderer glow -Runs 5
./measure.ps1 -Kind granary -Runs 5     # the installed app; close it first
./capture-play.ps1 -Kind slint -Out play.png   # HDR film with the controls on top (switches Windows HDR on and off)
```

Environment: `SPIKE_RENDERER` (Slint: `skia`, `skia-opengl`, `femtovg`, `software`; egui: `wgpu`, `glow`),
`SPIKE_MODE` (`play` starts the film and closes after 12 s, `scroll` runs the 6 s scroll test). Results go to
`target/release/spike.log`.

- `common/` — Windows and mpv code shared by both apps: title bar hit-testing (Snap Layouts), Windows 11 frame,
  video child window with Granary's real mpv options, the see-through controls window, HDR on/off, measurements.
- `slint-test/` — Slint 1.19 (`ui/app.slint` + `src/main.rs`).
- `egui-test/` — eframe 0.38.
