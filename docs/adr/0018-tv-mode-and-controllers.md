# ADR-0018: TV mode, controllers and arrow-key navigation

- Status: Accepted
- Date: 2026-12-23
- Input: owner request (2026-12-23): Granary should look good and work on a TV in the living room, controlled with an
  Xbox-style controller first and a remote second, on Windows now and on Linux boxes later.

## Decision

- **One input path.** A controller's buttons become the key presses a remote or keyboard sends (`src/pad.rs` reads,
  `src/tv.rs` maps). Pages need no controller code. Only `pad::read` knows XInput; Linux needs its own `read`.
- **XInput** through the `windows` crate that is already used, so no new library. It is read only while Granary is in
  front. Other controllers work when something presents them as Xbox controllers, as Steam does.
- **Arrow keys move to the nearest control** (`src/spatial.rs`) on every page, with or without TV mode. Slint 1.19 has
  Tab order only, so this walks its item tree through `i-slint-core`, pinned to the exact version of `slint`.
- **TV mode** (setting `tvMode`, off by default, or `--tv` for one run): full screen, a layout 720 logical pixels high
  at any resolution, the largest text step, no window buttons, "Exit Granary" in the sidebar. It is never chosen from
  the screen size: a 4K desktop monitor and a 4K TV look the same to Windows.
- **On-screen keyboard** of our own for text fields. The text field keeps the focus, so a real keyboard still types.

## Consequences

- Every Slint update must also update the `i-slint-core` pin; its API is internal and may change. The navigation test
  in `src/snapshots.rs` (`arrow_keys_reach_everything_on_a_tv`) shows when it does.
- Letter positions on the on-screen keyboard are QWERTY in every language.
- No overscan margin: current TVs show a PC input in full.

## Alternatives considered

- **SDL or gilrs for controllers:** more controller types, but a new library for what Windows offers itself.
- **Hand-written neighbours for every control:** no internal API, but every page and every new button would need it.
- **Windows' touch keyboard:** cannot be controlled reliably with a controller from a desktop app.
