# Manual test checklist

Checks that need human eyes or hardware not available to the automated build (the build machine: one HDR-capable internal
laptop panel, 60/120 Hz, no VRR, no second monitor, no AV receiver, no PresentMon). Fill in date/result per item.

## OLED desktop (primary target)
- [ ] Windows HDR Calibration profile: with a calibration profile applied, compare Granary's logged DXGI
      `MaxLuminance`/`MinLuminance` with the profile values; if they differ, set the per-monitor peak override and
      re-check highlight detail. (ADR-0003/0006, review phase-1 L14)
- [ ] Window straddling an SDR and an HDR monitor: drag the player window half-way; video must not flicker or show
      wrong colours; when released fully on one monitor, the logged display parameters must switch. (L14)
- [ ] Independent flip: fullscreen playback with controls hidden; run PresentMon (`PresentMon --process_name granary.exe`)
      and confirm `PresentMode` = `Hardware: Independent Flip` (or `Hardware Composed: Independent Flip`). Show the
      controls and confirm it drops to composed, then returns when they hide. (Phase 2 spike)
- [ ] SDR white under HDR: with Windows HDR on, set "SDR content brightness" to a clearly different value (e.g. 400
      nits); play an SDR title; its whites must match the Windows desktop's whites side by side (windowed). (Phase 2)
- [ ] DPI change: change scaling (e.g. 150% → 200%) during playback; the video must keep filling the window and the
      overlay must stay aligned. Move the window to a monitor with different scaling; same check. (Phase 2)
- [ ] Multi-monitor move during playback: drag the player to the other monitor; the log must show the new monitor's
      HDR state, peak luminance, SDR white and refresh decision; the old monitor's state must be restored. (Phase 2)
- [ ] Video visible under the controls (0.1.1 fix): start playback and move the mouse so the controls show. The
      picture must stay visible behind the seek bar and buttons; it must never show the desktop or a black window.
      Check windowed, maximized and fullscreen. (ADR-0003 Amendment 1)
- [ ] Overlay auto-hide with an idle cursor (review H1): start playback, leave the mouse resting over the video, wait
      15 s; the controls must hide once and stay hidden. Move the mouse; they must reappear. Press a key while hidden;
      the key must act (e.g. Space pauses) and wake the controls. (Phase 2 review)
- [ ] Pacing with the overlay hidden (review M1): unlocked session, fullscreen and windowed, 60 s each with the controls
      hidden; record `frame-drop-count` / `vo-delayed-frame-count` from the log for display-resample and
      `video-sync=audio`. (Phase 2 review)

## Browse UI (Phase 5, ADR-0001)
Every screen is rendered in both languages by the ignored test `native_page_snapshots` (`target/screens`). The items below
still need human eyes or a live server.
- [ ] Side-by-side with the Silo web UI on the same server (needs a test server): home rows and hero, library grid
      and sort, item details (movie, series with season tabs, episode), search. Spacing, type scale, colours and
      card proportions must read as the same product. Note differences here.
- [ ] Snap layouts: hover the maximise button and Win+Z; snap to halves/thirds; the sidebar must collapse to the icon
      rail below 1024 css px and no horizontal scroll bar may appear.
- [ ] Scaling: change Windows scaling 100 % → 150 % → 200 % with the app open; text and focus rings stay crisp, no
      clipped controls. Move the window to a monitor with different scaling.
- [ ] 4K at 100 % scaling: content stops at 2400 css px and stays centred.
- [ ] Settings → Accessibility → Visual effects → Animation effects off: card hover, row scroll and tab changes must
      not animate.
- [ ] Keyboard only: from launch, Tab through server list → sign-in → profile → home → library → item → Play using
      only Tab/Shift+Tab/Enter/Space/arrow keys/Esc; every focused control shows a ring; the skip link works.
- [ ] True-black theme on the OLED panel: background and sidebar are #000 (no grey glow in a dark room).

## Native playback (Phase 6, ADR-0008)
Automated: the controller, relay and real-libmpv tests in `apps/native/src/playback` and `crates/player`. Older runs of the
retired WebView client are in `docs/evidence/phase-6/`.
- [ ] Live server (needs `.env.local`): play a real library movie and an episode; the log line "playback plan
      accepted" shows `direct_play=true` and a stream path without transcode parameters; "mpv hardware decoding"
      shows `d3d11va`; stop half-way and check the resume point on the Silo web UI matches within 10 s.
- [ ] Live server: change a watched flag or resume point in the web UI while Granary shows the item; Granary's page
      updates within a few seconds (events socket).
- [ ] Transcode / HLS on a live server (pick a file the server will not direct-play, or cap the bitrate): the "Not
      direct play" notice names the reason, playback starts, seeking works, subtitles load.
- [ ] Idle cursor over the video (unlocked session): controls and cursor hide after ~2.5 s while playing; moving the
      mouse brings both back; keys act while hidden (Space pauses) without showing the controls.
- [ ] Paused: controls dim after 8 s and hide after 30 s.
- [ ] Media keys on a keyboard and the Windows media flyout (Win+A volume panel): play/pause, next/previous episode,
      title and series lines shown.
- [ ] Mini player (T) and fullscreen (f, double-click) round-trips keep the video aligned with the overlay.
- [ ] Mini player size (Gate 6 review M4): T shrinks the window to about 480x270 in the bottom-right corner of the
      current monitor, fully on screen and always on top; T again restores the previous size/position (and maximised
      state); stopping playback in mini or fullscreen mode returns to the normal window (L7).
- [ ] Track change on a transcode (live server, review M3): during a non-direct playback pick another audio track and
      an embedded subtitle; playback reloads at the same position with the new track (log: "tracks changed on the
      server; reloading"), no silent audio.
- [ ] Unreachable server during playback (pull the network cable or block the server): q closes the player at once;
      the log shows "server stop still pending; delivering in the background" (review M2).
- [ ] German UI: a refused file shows a German error card with the server reason in brackets (review M5).
- [ ] Up next on a real episode with a credits marker: the card appears at the marker, counts down 10 s and starts the
      next episode; Cancel keeps playing to the end; with autoplay off nothing happens.
- [ ] Trickplay previews on a server with trickplay generated: hover the seek bar; the thumbnail matches the frame
      after seeking there (tile arithmetic is UNVERIFIED, silo-api.md open question 10).
- [ ] Window background: with a slow-starting stream, the area behind the overlay is #141417 before the first frame,
      never white or a stale frame (Design A re-check, phase-3 review L2).

## Display & audio output (Phase 7, ADR-0006 amendment 1)
Automated evidence: `docs/evidence/phase-7/` and the unit tests for mode selection and restore in `crates/display` and
`playback/output.rs`; `display_roundtrip` on this laptop.
Before each block: note every monitor's HDR state and refresh rate (Settings → System → Display → Advanced display),
so you can confirm they are back afterwards. Run on AC power: Windows will not enable HDR on battery.

### A. OLED desktop monitor (primary target), Windows HDR normally ON
1. [ ] Settings → Display: HDR mode "HDR content only", refresh "Automatic"; your monitor is listed with its current
       refresh, HDR state and DXGI peak. If the monitor runs VRR (G-SYNC/FreeSync) for video, tick "Uses VRR (G-SYNC/FreeSync) for video".
2. [ ] Play an HDR10 title. Press `i`: "output dynamic range" HDR, "target peak" ≈ the monitor's peak (or your
       override), "source dynamic range" hdr10. Windows HDR was already on, so it is **not** toggled (no black flash).
       Check it **windowed and fullscreen** (`f`): same brightness and colours in both (composed vs independent flip).
3. [ ] Highlights: compare a bright scene with the Windows HDR Calibration result; if clipped or dim, set the
       per-monitor peak override (e.g. the calibrated max nits) while it plays; `target-peak` follows at once
       (no restart, no black flash).
4. [ ] Play an SDR title with HDR on: whites match the desktop's SDR whites side by side (windowed);
       `hdr-reference-white` in the stats equals Windows "SDR content brightness".
5. [ ] Dolby Vision title (profile 5 or 8): stats show "Dolby Vision P5/P8" and "dolby-vision-rpu active"; colours
       are not green/purple (P5) and not washed out. Check it **windowed and fullscreen** (`f`).
6. [ ] 23.976 fps title on a 120/144/165/240 Hz monitor with VRR **off**: the log line "display output decided" shows
       the reason. Automatic switches only to an exact multiple within 10 % of the current rate (120 Hz → 119.88 Hz);
       on 144/165 Hz it keeps the rate and resamples (`display-resample`, ADR-0006 amendment 2). No stutter in a slow
       pan (`frame-drop-count` stays 0 in the stats over 60 s).
7. [ ] Same with VRR ticked: no refresh change at all; stats show `video-sync=audio`.
8. [ ] Stop playback: settings stay for 10 s (start the next episode within that time: no second black flash), then
       the monitor returns to its original refresh/HDR state.
9. [ ] HDR off in Windows, mode "HDR content only": HDR10 title switches HDR on **before** the first frame (no SDR
       flash of the first picture), and HDR is off again 10 s after stopping. Mode "Off": HDR is never touched and the
       title is tone-mapped to SDR.
10. [ ] Two monitors (one SDR, one HDR): drag the playing window to the other monitor; within ~1 s the log shows the
        old monitor restored and a new decision for the new one; the picture adapts (tone-mapping target changes).
11. [ ] Quit Granary while a switched refresh/HDR state is active (close the window): the monitor is restored
        immediately. Kill it instead (Task Manager → End task): on the next start the log says "restored display
        state left over by a previous run" and the monitor is back before the window appears.
12. [ ] Audio: device list shows your outputs; switching device or channels in Settings during playback applies
        without restarting the file (Settings hint: "Audio and display settings apply immediately").
13. [ ] HDR10+ title (dynamic metadata), **windowed and fullscreen**: stats show "source dynamic range" hdr10_plus and
        HDR output; scene-to-scene brightness changes follow the metadata without pumping (libplacebo applies the
        dynamic metadata; `hdr-compute-peak=auto`).
14. [ ] Near-black gradients: `./scripts/gen-test-media.ps1` makes `hdr10_near_black_ramp.mkv` and
        `sdr_near_black_ramp.mkv` (left edge black, right edge ~10 nits / ~10 %; smooth top half, 32 steps bottom).
        On the OLED, with no black override: the left edge is true black (no raised/grey blacks), the top half shows no
        banding, the steps in the bottom half are all distinguishable; `target-contrast` in the log is `inf` (HDR) or `auto` (SDR).
        Then set a black override of 0.5 nits: the darkest steps lift visibly (proves the override reaches mpv);
        clear it again.
15. [ ] Battery (laptop with an HDR panel): unplug, Windows HDR off, play an HDR title: Windows refuses HDR on battery;
        the log says "HDR switch failed ... on battery" once, the title plays tone-mapped, and the next HDR title starts
        without the wait ("HDR switch skipped"). Plug in: the next HDR title switches HDR on again.

### B. TV / AV receiver (HTPC, opt-in features)
1. [ ] Settings → Display: refresh "Match content" (or per-monitor override for the TV only). Play 23.976, 25, 29.97
       and 50 fps clips: the TV's info banner shows 23.976/24, 25, 29.97/30 and 50 Hz respectively; the original mode
       comes back 10 s after stopping.
2. [ ] Passthrough on, codecs AC-3/E-AC-3/DTS (and TrueHD/DTS-HD only with exclusive mode on): the receiver display
       shows "Dolby Digital"/"DTS"/"Atmos" instead of PCM; stats show `audio-spdif` with the codec list. With an
       unsupported codec (e.g. AAC) playback falls back to PCM without silence.
3. [ ] Exclusive mode on: other apps' sounds are muted during playback; after stopping they play again.
4. [ ] Channels "5.1" / "7.1" with PCM: the receiver shows multichannel PCM; with stereo speakers on "Stereo" a 5.1
       title downmixes with dialogue audible (normalise downmix on) and without clipping.
5. [ ] HDR TV with Windows HDR off: an HDR title switches HDR on before the first frame; the TV shows its HDR badge;
       restored after stopping.
6. [ ] Receiver switched off during playback (device disappears): playback continues silently
       (`audio-fallback-to-null`), no crash; switching it on and re-selecting the device restores sound.
7. [ ] TV mode with an Xbox controller, from the sofa (ADR-0018): pick a profile, open a title, play, seek, change the
       subtitles, go back, search with the on-screen keyboard. Every step works without a mouse, the focused control is
       always visible, held directions repeat at a comfortable speed, and the mouse pointer stays hidden until the
       mouse moves. Pull the controller's battery and connect it again: it works within a few seconds.
8. [ ] TV mode on a 4K TV at 100 % and at 300 % Windows scaling: the layout is the same size and nothing is cut off at
       the edges.

## Polish (Phase 8)
- [ ] German keyboard during playback with the controls hidden: `#` cycles the audio track, Shift+ß (`?`) opens the
      shortcuts help.
- [ ] First run on a clean user profile (no `%APPDATA%\Granary`): the start screen shows the three onboarding steps
      and "Connect to a server"; nothing else asks for input.
- [ ] About (sidebar → About, or the link on the start screen): version matches the installer, "Check for updates"
      reports the newest version or offers "Restart to update", "Source code" opens the repository in the browser, the third-party notices list mpv/FFmpeg/libplacebo with source links.
- [ ] Logs: "Show recent log" lists the latest lines; "Export logs" writes `Downloads\granary-logs-<UTC stamp>.txt`;
      open it and search for your password, `access_token`, `Bearer` and `sig=` — none may show a value.
- [ ] Offline: disable the network adapter; an amber "You are offline" banner appears at the top; re-enable it and
      the banner goes away and the page reloads by itself; an error that appeared while offline has a Retry button.
- [ ] Keyboard only: Tab from the start screen through add server → sign in → profile → library → item → play
      without a mouse; every focused control has a visible focus ring; "Skip to content" appears on the first Tab.
- [ ] Screen reader (Narrator, Win+Ctrl+Enter): page headings, buttons in the player bar and the settings toggles are
      announced with their labels in the chosen language (English/German).
- [ ] In a library of at least 240 titles, use arrows to pass three 60-title boundaries. Resize across a column
      change, open a title and press Back. Check the same title is visible and Enter opens it again.
- [ ] At 960×600, move through both columns of the letter index. End reaches Z and Home reaches #.
      Only Enter or Space applies a keyboard selection. Check that Narrator announces the letter once.
- [ ] Change Windows text size, contrast theme and animation effects with Granary open. Check the library,
      offline warning, subtitle search and both players. Use Tab to focus the seek bar over a bright scene.
- [ ] Open a long audiobook near the end. Verify the current chapter is visible, the last row is reachable
      and choosing it seeks correctly. Reopen and close the list without changing playback.

## Website tour
- [ ] At 320, 390, 768, 990 and 1366 CSS pixels, open each screenshot and check all four edges are visible.
      Zoom, pan with touch or arrow keys, then change screenshots. The next image should fit again.
- [ ] On Home press Right, then Enter. Library should stay focused and selected. Enlarge the image,
      tab through the controls and press Escape. Focus should return to the preview.
- [ ] With caching disabled, only the first hero scene should load initially. Switch scenes quickly on a
      throttled connection and verify the last chosen artwork appears without a blank frame.

## Playback performance
- [ ] Cold start on the target PC: start Granary from the Start menu 3 times; the start screen is usable in under
      ~2 s each time (`ready cold_start_ms=` in the log, About → Show recent log).
- [ ] Time to first frame against your real server (installed release build): play a 1080p SDR and a 4K HDR title
      twice each with HDR already on; `first frame time_to_first_frame_ms=` in the log stays near the debug-build
      numbers in `docs/perf.md` (about 1.5 s; the very first play after install compiles shaders and is slower).

## Packaging (Phase 9)
- [ ] Download the installer from the draft release; `Get-FileHash -Algorithm SHA256` matches the `.sha256` asset.
- [ ] Run it normally (not /S): SmartScreen shows "Windows protected your PC" (unsigned, docs/signing.md); More info →
      Run anyway; no administrator prompt; Granary starts from the Start menu entry.
- [ ] On a PC (or VM) that never had developer tools or the Visual C++ runtime: Granary starts after installing.
- [ ] On a VM without a graphics driver: Granary starts with the software renderer (log: "software").
- [ ] Power-user mpv.conf: Settings > Advanced > Create (the switch turns on by itself), add `deband=no`, play a title; the statistics (`I`) show
      `mpv.conf: 1 · deband`. Change the file and play another title: it applies. Delete the file again.
- [ ] Uninstall from Settings → Apps with "Also delete settings and local app data" ticked: `%APPDATA%\Granary`,
      `%LOCALAPPDATA%\Granary\logs`, `artwork` and `shader-cache` are gone; unticked (or `uninstall.exe /S`): they stay.
      Saved sign-ins (Credential Manager, "Granary") are removed by "Remove" on the start screen, not by the uninstaller.

## Granary 2.8 checks
- [ ] EPUB reader: open a book with HTML5 entities (`&trade;`, `&rarr;`, `&alpha;`), inline bold/italic/code/underline,
      intra-book links and footnotes. Verify footnote drawer opens, "Go to note" jumps cleanly, Back returns to the
      exact prior position, and stopping at the very end of a non-final chapter reopens at the end of that chapter.
- [ ] Video player toolbar: verify Audio, Subtitles, Quality, Picture and Full screen stay direct, and the More (`…`)
      menu opens Speed, Sleep timer, Stats, Keyboard shortcuts and Mini player with active indicator dots when any
      secondary option is active (non-1× speed, sleep timer running, stats open).
- [ ] Compact rail & Narrator (Win+Ctrl+Enter): tab across compact rail icons (labels shown on focus/hover and spoken
      once), open the player More menu, click a footnote link, and verify update-pill status changes announce politely.
- [ ] Artwork states: block or simulate a 404 image vs a 503 image; confirm 404 stops retrying while 503 retries with
      backoff. Check Collections, Notifications, Calendar and Requests empty states render compactly without heavy borders.
- [ ] Updater binding: verify a real release update feed installs cleanly when the minisign trusted comment contains
      the matching `file:Granary_<version>_x64-setup.exe`, and rejects mismatched versions.
