# Granary 2.5 desktop review

19 December 2026 · [Previous review](impeccable-2.4.md)

The same five reviewer-assigned dimensions give **18/20 for the tested single-display desktop**. Impeccable does not calculate a numeric score. The website was outside this interaction pass.

| Dimension | 2.4 | 2.5 | Evidence and limits |
|---|---:|---:|---|
| Accessibility | 3 | 3 | Narrator ran during three clean app starts. The desktop automation runtime failed to initialize, so speech and announcement order remain unverified. |
| Performance | 3 | 3 | The faster rendering profile eliminated presentation drops in a short sample. A longer release-build run is still needed. |
| Appearance | 4 | 4 | Both volume controls share the seek outline, including engaged and high-contrast states. |
| Windows conventions | 4 | 4 | Keyboard menu dismissal returned control to the grid across a page boundary. |
| Adaptivity | 3 | 4 | German controls with 115% text at 960×600 logical pixels passed at 125%, 150%, 175% and 200% scale. One physical display was available. Cross-monitor Snap remains untested. |

The software fixture in `snapshots.rs` moves from index 59 to 60, opens the menu, dismisses it and activates 61. Review the resulting `target/screens/menu-de-*.png` files. The live Slint window reported 175% by default and accepted process-local 125%, 150% and 200% overrides. These leave Windows display preferences alone.

## SiloServer playback

A temporary diagnostic debug build sampled mpv counters roughly twice per second on integrated graphics. The source was 3840 pixels wide, Dolby Vision at 23.976 fps, with D3D11VA decoding, gpu-next and 120 Hz HDR output. Windows restored HDR and refresh after playback.

| Profile | Last media position | Presentation drops | Decoder drops | Mistimed frames | Delayed frames |
|---|---:|---:|---:|---:|---:|
| Automatic (Balanced) | 29.0 s | 36 | 0 | 236 | 266 |
| Balanced | 32.0 s | 34 | 0 | 109 | 146 |
| Fast | 32.5 s | 0 | 0 | 2 | 0 |

The counters point to presentation workload. This short comparison cannot isolate one specific shader, rule out every network stall or predict other GPUs. Fast uses bilinear scaling and turns off dynamic peak measurement. The new automatic choice is covered by a policy test. The table measures the profiles before changing that choice.

## Audit disposition

| # | Change |
|---:|---|
| 1 | Retain the loaded poster range, reuse decoded art and queue pagination during refresh. Refresh box sets and recommendations in place. |
| 2 | Leave open readers alone on catalog events. |
| 3 | Retain the last refresh time across bursts and test the trailing delay. |
| 4 | Reject events queued before replacement playback and exercise a stale file-loaded event. |
| 5 | Both shutdown paths flush progress, leave the room and wait up to two seconds for saves before host shutdown. |
| 6 | Reset the Discover offer model when rebuilding it. |
| 7 | Check the play generation again after session lookup. |
| 8 | Roll back failed display intents when readback confirms no change. |
| 9 | Accept a successful Windows default-mode reset during recovery. |
| 10 | Reapply hardware decoding on each new stream, respecting mpv.conf. |
| 11 | Ignore obsolete reader renders and track the latest requested page. |
| 12 | Drain disconnected Watch Party commands on reconnect. |
| 13 | Reinstall in passive mode and exercise /P without /UPDATE in release CI. |
| 14 | Cover refresh timing, old events and display failures. Include release-tag tests in verification. |
| 15 | Retire the old client, experiments and WebView-only tooling. Use the native Cargo version for packaging. |
| 16 | Update startup, architecture, contribution and release guides. |
| 17 | Chain writes by destination so a slower previous save cannot win. |
| 18 | The obsolete package and its formatting gate were removed with the old app. |

These are implementation dispositions. Live reading, multi-client parties, every failure mode and physical monitor combinations were not individually exercised.
