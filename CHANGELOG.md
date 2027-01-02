# Changelog

All notable changes to nuaro, called Granary until 3.12. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/); versions
follow [Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added

- Posters of a series you have started show how many episodes are left.
- A line beside the episodes of a season shows what you have watched and where you stopped.

### Changed

- Granary is now called nuaro and has a new icon. Settings, sign-ins and updates keep working
  ([#4](https://github.com/mrghxst/granary-desktop/issues/4)).
- New welcome, sign-in and "Add a server" pages with the n from the icon. Its dot opens into the button as soon as
  everything is filled in.
- The timeline, the volume, the chapters of an audiobook and every progress bar are drawn like the icon: a grey line for what
  is behind you, and a small dot where you are. Intro, recap and credits are only a faint hint on the timeline.
- While a title loads you already see its timeline, in the same place and with the dot where playback will start.
- "Explore all" and the arrows of a row on Home show when you point at the row or move to it, so the page is quieter.
- Calmer colours. Off-white now marks the main action on a screen, and the tab, filter or day you chose has a raised grey.
- Switches are outlined, with a hollow ring when off and a filled dot when on.
- Status colours such as Direct Play, Transcoding or a declined request are a small dot beside plain text. The four colours
  now belong together, and the player follows the theme you chose.
- Panels and menus use the same few corner sizes everywhere.
- The featured title on Home shows its own logo when the server has one. A featured episode also names its series, season
  and number.
- Home and For You keep the place of every row while they load, so nothing jumps when the pictures arrive.
- The letters beside a library are a quiet scale now. Point at it, or reach it with Tab or a controller, and every letter
  shows.
- Checkmarks are plain white or grey instead of green.

### Fixed

- The loading picture of a film or an episode stays until the video shows. On a slow connection the screen went black for a
  moment before.

## [3.12.0] - 2027-01-02

### Fixed

- On some AMD graphics chips the player controls turned into a black sheet over the video after going fullscreen or
  jumping, until Granary was restarted. That should no longer happen
  ([#3](https://github.com/mrghxst/granary-desktop/issues/3)).

## [3.11.0] - 2026-12-30

### Added

- Seek-bar previews can come from your server again: pictures the server has already made for a file. "Server previews" is
  back in Settings > Player, where you can turn each of the three sources on or off and put them in your order. It comes
  first by default and loads nothing when the server has no pictures for the file. Unlike local previews, it also works
  while the server converts the video.

### Changed

- "Use my own mpv.conf" is off until you create such a file; creating it in Settings turns the switch on. A file you
  already had stays in use.

## [3.10.0] - 2026-12-30

### Added

- Settings has an "Advanced" part for people who know mpv, the player inside Granary. It creates and opens your own
  `mpv.conf`, lists what that file sets and any line mpv could not use, and has a switch to turn the file off. The
  statistics in the player name the options too.

### Changed

- Your own `mpv.conf` always wins. Until now Granary replaced many of its options when a title started, such as HDR
  brightness, picture timing, scaling, audio and subtitles. Now it leaves alone every option your file sets, and
  everything you do not mention stays on Granary's presets. Changes to the file apply from the next title.
- `loop-file`, `loop-playlist`, `start`, `end` and `length` in that file no longer have an effect: they stopped the next
  episode and resuming from working. Granary also keeps choosing the tracks (`aid`, `sid`, `alang`, `slang`) and `pause`.
- Playback speed goes back to normal when you join a watch party.
- A user name and password inside an address no longer appear in the log.

## [3.9.0] - 2026-12-28

### Changed

- When the connection to the server drops, Granary reconnects at once and keeps trying for up to five minutes, at the
  same place in the film. Until now it gave up after three attempts.
- Another title starts at once: Granary no longer waits up to four seconds for the server to confirm that the last one
  stopped.
- The next episode starts sooner: what it needs from the server is fetched during the countdown.
- Jumps outside the buffer start sooner, because a second connection to the server is kept ready.
- The first screen is asked for earlier when Granary starts.

### Fixed

- The chosen audio track plays from the first moment of a film, and one title's choice no longer carries over to the
  next.
- A jump made while a film is still loading or reconnecting is no longer lost.
- Stopping a film while it reconnects saves the position.
- Turning a second screen on or off, or changing its refresh rate, during a film now adapts the timing of the picture
  right away. HDR is not switched for it.
- Posters that stayed blank after a short network outage appear by themselves.
- Home is sharp again after moving Granary to a screen with a higher scale.

## [3.8.0] - 2026-12-27

### Changed

- HDR films start about 1.5 seconds sooner when Windows HDR is switched on for them. Only the first one on each screen
  still waits for the screen to report its brightness.
- Films start sooner after a click: the player, the server's answers and the first part of the film are prepared at the
  same time instead of one after another.
- After a jump, seek-bar previews and the letterbox glow leave the connection and the graphics card to the film for ten
  seconds, and several quick skips land as fast as a single one.
- The player library is the build of 10 December 2026, with a month of fixes to how pictures are timed to the screen.
- Posters on screen load before those already scrolled past, and Home no longer redraws when nothing on it changed.

### Fixed

- Seek-bar previews are made in the background again when the film could not be opened for them at first.
- A long jump no longer lets the server end the session.
- Several skips on a converted stream ask the server for one new stream instead of one each.
- Subtitles of very large text tracks no longer stop part way through.
- A slow separate subtitle file no longer holds up the start of a film.

## [3.7.1] - 2026-12-25

### Fixed

- With two screens at different refresh rates the sound was about 94 ms off the picture on the slower one, and pictures
  came at uneven times on both. Sound and picture are now in step, and films resume faster after a jump. The picture
  quality settings are unchanged.

## [3.7.0] - 2026-12-25

### Changed

- After a jump the sound starts with the first picture instead of one film picture later.
- Films start one server round trip sooner.
- A jump gets the connection to itself: seek-bar previews that are still loading in the background make way for it.

### Fixed

- The short stutter after a jump: one picture stayed on screen twice as long, after every jump measured. It is now rare.
- Pressing skip several times quickly moves the full distance (outside watch parties). Presses made while the player was
  still jumping could be lost.

## [3.6.0] - 2026-12-23

### Changed

- Seek-bar previews made on your PC appear faster and follow the pointer, most of all in large files. On a server that
  answers quickly, more pictures load at a time; on a slow one Granary stays careful, as before.
- Seek-bar previews are sharper.

### Fixed

- Title pages: the version, audio, quality and subtitle buttons use the free width of the card, and wrap when it is too
  narrow, instead of being cut off in a small row that scrolls. The same goes for the tags above them.
- Dragging a window edge keeps the content in place instead of shaking and lagging behind.
- A preview that arrived while the pointer kept moving was thrown away.

## [3.5.0] - 2026-12-23

### Added

- TV mode (Settings → General, or start with `--tv`): full screen with larger text and controls, made for a television
  seen from the sofa.
- Xbox-style controllers work everywhere: browse, search, play, read and change settings without a mouse. A remote or
  the arrow keys of a keyboard work the same way.
- An on-screen keyboard for search and sign-in when a controller or remote is in use.
- Going back with a controller or remote returns to the poster you came from.

### Changed

- The arrow keys move between all controls on a page, not only inside poster grids.

### Fixed

- Sort, filter, track and settings menus can be used with the keyboard again, and long ones start in their search box.

## [3.4.0] - 2026-12-23

### Changed

- The chapter playing now looks the same in the audiobook player and on the book's page, and matches the sidebar: a
  lighter background, a border and a bold title, without the white bar.
- The audiobook player's chapter list follows your theme. It stays dark in light themes, like the rest of the player.
- The arrow keys mark a chapter in that list with the same focus ring as everywhere else.

### Fixed

- The current chapter's progress line no longer starts as a speck.

## [3.3.0] - 2026-12-23

The stable release of 3.3.0-beta.1 to 3.3.0-beta.3 with the fixes below. The next three sections list everything else
that is new since 3.2.0.

### Fixed

- A series page keeps the season you picked when it refreshes while similar titles are still loading.
- A damaged page in a comic or chapter in an EPUB says it is damaged, not that the format is unsupported.
- The first page of a PDF is sharp in a wide window.
- A playback that has just been given up no longer goes on behind its error message.
- Installing over an older version by hand no longer offers to delete settings, which it never did.

## [3.3.0-beta.3] - 2026-12-23

### Fixed

- The next episode's countdown no longer comes back while that episode is loading.
- Closing the shortcut list with its button lets the player controls hide again.
- The keyboard's Stop key also leaves the Watch Party.
- A failed audio or subtitle change no longer shows the new track as playing.
- The Home rows editor no longer gets stuck when you leave the page while it saves.
- The sidebar's libraries come back after a failed first try and follow changes on the server.
- Books keep your place when the text size or window width changes.
- Back keeps the type tab of a search, list or person, and the search text.
- For You, Collections and Calendar no longer go blank on live updates; cast pictures no longer go missing.
- With the server away, waiting requests fail together instead of one after another.
- The window opens at its saved size on a monitor with another scale, and maximised when it was closed that way.

## [3.3.0-beta.2] - 2026-12-22

### Changed

- The app file is more than 10% smaller.

### Fixed

- Joining another Watch Party no longer repeats the last pause or seek of the one before, and the title starts even when
  the party's connection is ready very early.
- Leaving a book while it is still loading ends its download, and resizing a PDF no longer queues page after page.
- Audiobooks show the loading spinner and the stats panel again.
- A title that fails before its first picture is tried again instead of counting as watched to the end.
- Seek previews of slow files appear even when opening the file takes more than ten seconds.
- Subtitles and audio tracks named in full ("Japanese") match your language settings, and labels no longer repeat the language.
- HDR set to "Always" gets its own attempt on battery after an automatic switch was refused.
- A renewed session no longer sends you to sign-in after downloading a subtitle or saving a marker.
- Removing a card from Home no longer reloads a page you have opened meanwhile.
- A title opened again right after leaving it shows its collection and similar titles.
- Damaged books are reported as damaged, not as an unsupported format.
- The shortcut list scrolls with the arrow keys; cards read out the author and the time left.

## [3.3.0-beta.1] - 2026-12-22

### Added

- Settings, General: "Edge-to-edge artwork" lets the Home banner and a title's artwork fill the full width of the page. The framed box stays the default.

- While a Watch Party plays, the player shows its room code, so the host can share it.

### Changed

- Languages of audio and subtitle tracks have German names when Granary is shown in German.
- An idle or paused player and local seek previews need less processor time and memory.

### Fixed

- Keyboard shortcuts work in the player after coming back to Granary with Alt+Tab or from the taskbar.
- Changing the quality or a track while a resumed title is still loading no longer starts it from the beginning.
- When the sign-in ends during playback, Granary asks for it instead of trying to reconnect.
- In German, the player no longer adds a second button to the taskbar.
- A trailer moved to another screen follows that screen's HDR settings.
- A drag on the seek bar also counts when the pointer leaves the bar before it is released, and its arrow keys use the seek step from the settings.
- The player's controls hide again after the mini player was left with the pointer on a button.
- A title opened by another profile no longer shows the watched state and choices of the profile before, and a PIN typed for one profile does not stay for the next.
- A slow answer to a PIN no longer undoes a profile chosen meanwhile.
- When the seasons or episodes of a series cannot be loaded, the page says so and offers Retry.
- Back returns to the same place in search results, lists, collections and people.
- The audiobook player's chapter list no longer covers its controls, and long chapter names no longer push buttons off the page.
- Labels of requests are readable in every theme.
- Updates keep the taskbar pin and the start with Windows.
- Pictures and headings inside a link show in EPUBs instead of being left out, and a picture keeps its distance from the text below.
- EPUBs whose package or contents file uses names such as `&nbsp;` open and list their chapters; an empty contents page falls back to the older contents file.

## [3.2.0] - 2026-12-22

The stable release of 3.2.0-beta.1 and 3.2.0-beta.2, with no further changes. The two sections below list everything
that is new since 3.1.1.

## [3.2.0-beta.2] - 2026-12-22

### Changed

- A server address without `https://` or `http://` also finds a server that offers only http, with a warning before it is saved.
- A library's collections fill the page as a grid instead of one long row.

### Fixed

- The first start opens the window in the middle of the screen and never larger than it.
- The audiobook player's speed and sleep timer menus show all their choices, not only the first.
- Stopping while the next title is still loading stops it too, and the place in an audiobook is saved when another title starts.
- Episode air dates are written out instead of shown as `2022-03-01`, and Resume no longer shows the progress of the title opened before.
- Entries in an EPUB's contents jump to their section even when several chapters share one file.
- Correcting a server address while it is being checked no longer brings back the old address or its error.
- E-books and manga no longer offer "Play" in their menu.
- A damaged page or chapter no longer closes the whole book: the reader says so and the other pages stay reachable.
- German dates are written as "21. Dezember 2026".
- A laptop screen without a name of its own is called "Display 1" in the settings instead of a long device path.
- Signing in works on a PC whose name has letters such as "ü" or Japanese characters.
- The place in an audiobook with several files is no longer overwritten with the place in the current file.
- After a long pause, a sleeping PC or a server restart, playback goes on at the same place instead of stopping with an error.
- Pausing while the quality changes shows as paused, and a trailer starts with the right volume and normal speed.
- The mini player can be made small again, and the window's smallest size fits small screens.
- A server whose certificate is refused is never contacted over plain http instead.
- Signing out no longer waits for a server that is away.
- Long lists of seasons, genres, tags and facts wrap onto a new line instead of being cut off, and the sleep timer menu marks the running timer.
- Searching for an audio or subtitle language says when nothing matches.
- The audiobook screen no longer shows the video controls behind it, and Back works while a title is loading.

## [3.2.0-beta.1] - 2026-12-22

### Added

- Menus, tabs and lists work fully from the keyboard. In the reader, Left and Right change the chapter of an EPUB, and Home and End go to the first and last page of PDFs and comics.
- Empty pages say what is missing and what would fill them, the same way everywhere.

### Changed

- Granary runs on every 64-bit Windows 11 PC: the player no longer needs a processor with AVX2, and the Visual C++ runtime comes with the app.
- If the graphics driver cannot draw the window, Granary starts again with software drawing. If it still cannot start, it says why.
- Updates are accepted only from GitHub, and a slow connection no longer cuts a download off.
- Better contrast in several themes, and corrected German texts.

### Fixed

- Playback: a server that stops converting early no longer counts as the end of the film. Signing out elsewhere stops playback and says why. Subtitles that arrive late no longer land in the next title.
- Turning audio passthrough on or off takes effect during playback.
- Switching the server or profile while a page loads no longer shows the previous account's content.
- The window opens on a visible screen after a monitor is removed, and settings survive a file that another program holds for a moment.
- Signing out no longer waits for the server.
- Scrolling through a very large library no longer keeps every poster in memory.
- Links and footnotes in EPUB books work when file names contain spaces, and a badly built book can no longer crash the app.
- Dates in notifications, requests and settings follow your time zone.
- Book pages name the author under the title, and the reader shows one Back button.
- The player's menus work with the arrow keys, and the shortcut list no longer lets keys through to the film.

### Security

- Logs hide secrets that are written in percent-encoded form. Server answers have a size limit.
- Updated libraries with known weaknesses (RUSTSEC-2026-0649, -0650, -0659).

## [3.1.1] - 2026-12-22

### Fixed

- Back returns to the opened title even when the server answers before the library page appears.

## [3.1.0] - 2026-12-21

### Fixed

- Keep new sign-ins intact when older sessions expire. Bind audiobook and reading saves to the original profile and refresh Watch Together availability on profile changes.
- Save EPUB jumps, retry failed reading updates, and count comic pages only after rendering. Load nearby illustrations on demand and open PDFs directly at the saved page.
- Show the first Seekr preview without another mouse movement, share sheet downloads and recover expired previews. Settings shows supported sources and preserves the saved key after an invalid replacement.
- Keep subtitle gaps out of cached coverage and prefer exact refresh rates with audio passthrough. Stop stalled trailer helpers and release disabled preview workers.
- Preserve normal window size on exit from mini mode, wrap large profile lists and release old search results.
- Restore saved settings after write failures and keep downloads available when setup cannot launch. Find stable updates even after several pages of prereleases.

## [3.0.0] - 2026-12-20

Granary 3.0 is a stable release. It's been running well on my PC.

### Added

- Right-click an episode's thumbnail or row in the season list to play it, open its details, or mark it watched or unwatched.

### Fixed

- Watched badges update immediately on episode rows and posters. Refreshing a series keeps the selected season in view.
- Chapter markers use consistent widths on video and audiobook timelines, including at fractional display scales.

## [2.9.0] - 2026-12-20

### Changed

- Restored the original playback loading screen with a poster, backdrop, title and animated progress line. Trailers reuse the movie or series artwork.
- Show cached artwork while details load and prioritize the images needed for the current screen.

### Fixed

- Retry temporary artwork failures and reduce disk writes when browsing cached posters.
- Improve native YouTube playback with faster stream selection, buffered reads, coalesced seeks and recovery from stalled playback.
- Keep the interface responsive when switching from theme music to playback.

## [2.8.0] - 2026-12-20

### Added
- EPUB reader now decodes the full HTML5 named entity table (2,125 entries, preserving XML safety, comments, and CDATA), renders inline bold, italic, underline, and code styling via native `StyledText`, makes text selectable, and supports clickable intra-book links and footnotes with an inline footnote drawer, "Go to note", and a Back pill.
- Video player bottom toolbar now groups secondary utilities (Speed, Sleep timer, Stats, Keyboard shortcuts, and Mini player) into a More (`…`) menu while keeping Audio, Subtitles, Quality, Picture, and Full screen direct, with active indicator dots when any secondary option is active.
- Updater signature verification now binds the feed version to the minisign trusted comment (`file:Granary_<version>_x64-setup.exe`), with automated tests against real release signature format and malformed feeds/Matroska inputs.

### Changed
- Collections, Recommendations, Notifications, Calendar, and Requests empty states now use compact centered icon + message layouts without heavy 240 px framed borders.
- Artwork loading now distinguishes permanent misses (400/401/403/404/410/415 or undecodable bodies) from transient failures (408/429/5xx), stopping wasted retries on missing art and retrying transient errors with exponential backoff.
- Update pill announces progress/readiness changes politely for screen readers (`accessible-live-region: polite`). Added missing German translations for the new reader footnote and player overflow labels (769 `@tr` strings, 0 missing).
- Restored native `app_ready()` cold-start logging and updated `scripts/measure-perf.ps1` and `docs/perf.md` for `granary-native.exe`, including release-mode 4K HDR10 and 1080p SDR seek-preview benchmark baselines.

### Fixed
- EPUB reader now saves and restores exact `epub:<chapter>:<share>` positions so stopping at the very end of a non-final chapter reopens there instead of jumping to the next chapter, while remaining compatible with legacy `fraction:` and web `epubcfi(...)` locations.

## [2.7.0] - 2026-12-20

### Fixed
- Native YouTube trailers now check that both video and audio support seeking before playback. Granary tries another stream when the highest quality fails that check.
- Seeking retries incomplete downloads and reuses recently played sections. Stopping and reopening a trailer clears the previous playback position.

## [2.6.1] - 2026-12-19

### Fixed

- Native YouTube trailer playback now streams through Granary's local loopback relay with bounded 2 MiB HTTP range requests (fixing YouTube CDN 403 errors on HEAD and open-ended GET requests), selects the highest available resolution up to 4K 2160p, loads audio in parallel via `audio-file`, and automatically falls back to the browser if a stream fails to open in mpv.

## [2.6.0] - 2026-12-19

### Added

- Nine new color themes in Settings: Catppuccin Latte, Catppuccin Frappé, Catppuccin Macchiato, Catppuccin Mocha, Rosé Pine, Tokyo Night, Nord, Dracula and Gruvbox.
- In-app native trailer playback: YouTube trailers in "Trailers and more" now play directly inside Granary's native player (with automatic browser fallback if a stream is unavailable).

### Fixed

- Atomic, locked writes and corrupt-file backup for `player.json` and `reader.json`; bare-filename and unique temp-file safety in `write_atomic`.
- EPUB reader no longer overwrites saved progress during initial restore or on short chapters, and collapses XHTML source line wraps outside `<pre>`.
- Cleared marker-edit permissions and per-library filter/sort state across profile and server switches; transient marker-edit errors are no longer cached.
- Fixed autoplay lockup after a failed next-episode start, server session leak on failed `load_plan()`, stale theme-music load race, and subtitle AI polling after playback stops.
- Capped HTTP error and sidecar subtitle response reads, stored new refresh tokens before revoking old sessions on re-login, preserved `device.json` on transient I/O errors, cleared expired profile tokens in `call_profile_once`, and classified WebSocket TLS errors properly.
- Hardened loopback relay path checks against mixed-case encoded dot segments, guarded Seekr sprite cropping against overflow with a bounded per-title cache, stripped S3 signing params in artwork cache keys, and stored artwork cache timestamps in `GRA2` headers (immune to NTFS tunneling).

## [2.5.0] - 2026-12-19

### Changed

- Volume and seek tracks now share the same outline, hover treatment and high-contrast style in video and audiobook players.
- Automatic rendering uses Fast for UHD HDR on integrated GPUs when HDR output is active. Choose Balanced for sharper scaling. Explicit rendering choices and custom mpv configuration retain priority.
- Windows packaging now lives with the native client. The archived WebView app and experiments remain available in Git history.

### Fixed

- Library changes refresh the loaded range without clearing the poster grid. Server event bursts are coalesced and no longer reopen a book. Discover remains interactive after switching tabs.
- Rapid page turns, successive playback requests, stale player events and Watch Party reconnects now discard obsolete work. Settings writes run in order.
- Quit and update wait briefly for pending saves and Watch Party cleanup. Hardware decoding changes apply at the next video.
- Display restoration handles refused changes and Windows fallback refresh rates. Video sync factors stay within mpv's accepted range.
- A passive same-version installer run reinstalls Granary.

See the [interaction review and audit checklist](docs/impeccable-2.5.md) for measurements and verification limits.

## [2.4.0] - 2026-12-19

### Changed

- Poster menus use smaller rows and fit their labels. In the library grid, open actions with Shift+F10 or the Menu key. Use arrows to select an action and Escape to return to the title.
- Short audiobook windows fit more chapters above the timeline. The chapter picker uses stronger outlines in high contrast.
- Playback controls have a darker backing on bright scenes, especially when Windows high contrast is enabled.
- Documentation buttons are easier to tap, with immediate keyboard focus feedback in light and dark themes.

## [2.3.0] - 2026-12-19

### Changed

- Right-click a poster for a dark menu that follows the pointer on subsequent right-clicks.
- Reload from Silo previews Home shelves in sidebar library order. Choose Save to update the profile.
- Navigate the library grid with arrow keys and return to the selected title after opening its details.
- Short windows use a two-column letter index. Controls respond to Windows contrast themes and text enlargement up to 115%.
- Long audiobook chapter lists render visible rows. Keyboard seeking highlights chapter marks.
- The website tour now fits screenshots to phones and supports centered zoom and keyboard navigation.

## [2.2.0] - 2026-12-18

### Changed

- Video and audiobook chapters now use subtle inset marks that become clearer when you hover or scrub.

## [2.1.1] - 2026-12-16

### Fixed

- Reload Home from the active Silo profile without deleting saved rows. Respect profile order on subsequent visits and keep generated shelves in place.
- Keep Settings and About independent of the last server after leaving it. Align warning icons and retry actions with wrapped messages.

### Changed

- Search Settings by group, label, hint or selected option. Press Escape to clear the search.
- Show labels for compact sidebar icons, announce alerts and toasts, and keep shelf cards reachable while images load lazily.
- Navigate the library alphabet with arrows, Home and End. Press Enter or Space to apply or clear the selected letter.

## [2.1.0] - 2026-12-16

Includes all changes from 2.1.0-beta.1.

### Changed

- Reset Home to the current SiloServer row order. Reset clears custom rows and other Home overrides for the active profile.
- Show the title and backdrop while playback starts. Continue Watching cards now resume directly, with Details available from the context menu.
- Improve keyboard controls, contrast, German labels, chapter navigation and compact layouts.

### Fixed

- Fix Watch Party connection crashes, subtitle translation polling, Requests search and library pagination on large displays.
- Preserve playback adjustments between related titles and improve monitor and HDR restoration.
- Improve session handling, PDF memory use, installer removal, update behavior and native third-party notices.

## [2.0.0] - 2026-12-15

Granary 2 brings the native Windows interface, SiloServer libraries and playback, audiobook chapters and separate stable and beta update channels to the stable release.

### Changed

- Reduce startup delay when Windows declines HDR on battery. In Auto mode, use 120 Hz for smoother 23.976 fps video when 119.88 Hz is unavailable and audio can be resampled.
- Use the Fast rendering profile for 4K video in Auto mode on integrated GPUs running on battery. Explicit quality preferences and custom mpv configurations still take precedence.
- Align the Windows setup, update and removal screens. Simplify the folder selection, license and completion steps.

## [2.0.0-beta.10] - 2026-12-15

### Changed

- Preview chapter names on the timeline before seeking. Increase marker contrast, soften the track outline and hide the Windows frame during fullscreen playback.
- Keep the audiobook player centered while browsing chapters. Add outlined chapters, compact playback controls and in-place refreshes when marking books complete.
- Keep library tabs aligned and add a draggable scrollbar to long grids. Increase portrait artwork resolution and add a subtle cast portrait zoom.
- Refine Back and Search, cap long searchable menus and keep the Seekr API key below preview source preferences.
- Match Windows setup and removal screens, including the welcome and finish pages.

## [2.0.0-beta.8] - 2026-12-15

### Changed

- Show elapsed time, duration and the chapter below the timeline. Keep available episode controls and keyboard seeking.
- Give Back more space and build Home poster controls only around the visible rows and columns.
- Match maintenance, finish and uninstall options to the dark Windows setup theme.

## [2.0.0-beta.7] - 2026-12-15

### Added
- Choose Stable or Beta in Settings → General → Update channel. Beta includes prereleases. Changing channels discards pending downloads and never downgrades Granary.
- A dark Windows installer and updater, with download progress in the sidebar.

### Changed
- Home retains loaded shelves, prioritizes nearby posters and shares duplicate image requests. Window resizing combines redundant work.
- Larger shelf arrows and Back controls, cleaner caption icons and fewer redundant controls on short rows.
- The player uses thicker outlined seek and volume bars without knobs. Larger elapsed and remaining times sit above the timeline.

## [2.0.0-beta.6] - 2026-12-15

### Added
- Library Shuffle starts a SiloServer playback queue. Next and autoplay advance that queue. Random remains available under Sort.
- Search long lists of studios, languages, audio tracks and subtitles. Press Enter in a selection popup to choose the first match.
- Drag the sidebar divider to resize it or double-click it to collapse and expand.

### Changed
- Updated the native title bar, window controls, search field and control outlines. Library posters fill the available width and the alphabet index stays at the right edge.
- Home and library section headings open Explore all even when SiloServer reports no further pages.
- Reuse poster images when resizing and skip off-screen card rendering. Keep title controls in place during live refreshes and ignore stale filter responses.

## [2.0.0-beta.5] - 2026-12-15

### Added
- Native app: restored Up/Down reordering for seek-bar preview sources (Server previews, Seekr, Generate locally)
  in Settings, and honoured the configured source order in the player.

### Changed
- Native app: aligned surfaces, borders, buttons, selectable ovals/pills, popups and `160ms` ease-out animations
  with SiloServer's visual language (no invisible buttons; thicker, consistent controls).
- Native app: restored pill Play/Details hero buttons with filled play icons, wrapped interactive star ratings and
  title ratings in pill/badge blocks, and upgraded episode watched indicators and hover play badges.
- Native app: pinned the sidebar's profile/servers/settings/about footer dock cleanly to the bottom while keeping
  the upper navigation non-scrolling when items fit.
- Native app: hid visible scrollbars across scrolling views and library grids, redesigned the Library filter bar
  into a structured card panel, and placed the A–Z jump rail inside a floating capsule with circular letter blobs
  positioned beside the poster grid.
- Native app: cleaned up the profile picker with a top-left Servers pill, server subtitle, upgraded profile cards,
  and a compact PIN panel with Cancel.

### Fixed
- Native app: Home is always the navigation root (no Back button leading back to Settings), and top-level sidebar
  screens no longer show a Back button while signed in.

## [2.0.0-beta.4] - 2026-12-14

### Added
- Settings: "Include beta versions" lets automatic updates offer pre-releases. The site now publishes a
  second update feed, `updates/beta.json`, with the newest release of any kind; `latest.json` lists only stable
  releases.
- Native app: restored search type filters (All, Movies, Series, Episodes, Audiobooks, Ebooks, Manga), offline
  status banner, remembered per-library tab, instant stale-while-revalidate Home cache, and global shortcuts
  (`Alt+Left` for Back and `/` to focus Search).

### Changed
- Native app: screens look like the WebView build again. Audiobooks get their own title page (cover with Listen or
  Resume, progress, Length, Chapters, Released and Publisher, chapters with start, length and time left). Cast is
  grouped under Direction, Writers and Cast. Episodes are cards. Libraries have the Recommended, Library and
  Collections tabs. Person, Requests, Calendar, Favorites, Watchlist and History use the rounded tab bar, lists have
  their subtitles and All, Movies and Series. Poster tags wrap. Settings rows have the original spacing and dividers.
  The home hero has the full backdrop and size again, and buttons have the original 8px corners.
- Native app: refined Midnight Cinema / True Black surface hierarchy, 1px hairline borders, unified corner radii,
  cleaner sidebar active indicator, hover play badges on trailers/wide cards, volume slider knob, and Windows
  reduced-motion support (`SPI_GETCLIENTAREAANIMATION`), with English and German translations.

### Fixed
- Native app: eliminated settings screen flicker when changing options by patching rows in place and avoiding
  redundant translation reloads and redraws.
- Native app: fixed white startup flash (`WM_ERASEBKGND`) and window size growth across restarts on frameless
  Windows windows.
- Native app: clamped select dropdowns and player context menus within window bounds so menus never clip or jump
  off-screen near edges.
- Native app: prevented poster card hover jitter, stopped drag-scrolling in rows from fighting scroll animation,
  clamped player hover state, and held the seek position smoothly while scrubbing or skipping.

## [2.0.0-beta.3] - 2026-12-14

### Added
- Native app: the audiobook player screen is back. Cover, authors and narrators, the chapter playing with the time
  left in it, one seek bar across all parts with chapter ticks, 30 s skips, previous and next chapter, a chapter list,
  volume, speed and sleep timer. The arrow keys skip 30 s and Page Up/Down move by chapter across parts.

### Fixed
- Native app: quality tags on posters no longer overlap on narrow posters (one tag per line).
- Native app: the keyboard shortcut list showed garbled arrow characters.
- Native app: an audiobook's cover on its title page is square, and the chapter progress bar sits next to its
  percentage instead of in the middle of the row.
- Native app: profile pictures are centred on the "Who is watching?" cards; the server list is wider so the address
  is not cut off next to its buttons.
- Native app: the More menu's entries are buttons to screen readers.

## [2.0.0-beta.2] - 2026-12-14

### Added

- Player: find, download and translate subtitles from the server's providers, and a subtitle style panel (size,
  colour, background, position) saved for this computer.
- Title page: the theme tune plays quietly when theme music is on, an Edit markers form for the intro, recap,
  credits and preview, and a Trailers and more row.
- Player: the title's backdrop shows until the first frame, and the optional ambient letterbox lights the black
  bars of wide films while the controls show.

## [2.0.0-beta.1] - 2026-12-14

A beta of the rebuilt Granary. Every screen is now drawn natively instead of in a web view, so WebView2 is no longer
needed. It installs over 0.8.x in the same place and keeps your servers and settings.

### Added

- German interface. Settings → Language picks System default, English or Deutsch.
- Seek-bar previews in the native player (Seekr tiles when you saved a key, otherwise frames from the file).
- Audiobooks play across their parts, with chapters, "Resume … left" and the series and author rows on the book page.
- Edit home rows from the home page (order, hide, reset).
- Player menus, keyboard shortcuts, up next, sleep timer and the streaming quality menu.

### Not yet in this beta

- Subtitle search, subtitle appearance and AI translation; the marker editor; theme music; trailers and extras; the
  ambient letterbox; the launch screen artwork; a dedicated audiobook player screen (books play in the video player).

## [0.8.3] - 2026-12-13

### Fixed

- Quality tags (2160p, DV, HDR10) stay locked to their posters while you scroll. Posters no longer lift and zoom one
  after another as they slide under a resting mouse.

### Changed

- Granary behaves more like an app and less like a web page: no browser right-click menu (text fields keep
  cut/copy/paste), no selecting interface text by dragging across it, no dragging posters or links out of the window,
  and browser shortcuts such as Ctrl+F (find), Ctrl+P (print) and F12 do nothing.

## [0.8.2] - 2026-12-09

### Fixed

- Settings and About opened from the server list now have a Back button at the top, like other pages, so you can
  return to the server list.
- The Back button no longer animates its hover colours when Windows asks for reduced motion.

## [0.8.1] - 2026-12-07

### Changed

- Switching to another built-in text subtitle (SRT, ASS) no longer throws the buffered video away and downloads it
  again: the player keeps the lines of every text track as the film streams, so the new language shows at once, in
  sync, with no skip and no wait. Picture subtitles (Blu-ray PGS, DVD) still switch the old way.

### Fixed

- The calendar's weekday names, the player menu headings and some website labels are easier to read; the
  third-party notices on the About page can be scrolled with the keyboard.

## [0.8.0] - 2026-12-02

### Changed

- The README, the website and the docs are rewritten in plainer English.

### Fixed

- After a crash with a monitor unplugged, a display that was already restored is no longer changed again at every
  start.
- "Edit markers" and "Watch together" follow the signed-in account and profile, not the first one of the app run.
- The live-update and Watch Together connections wait before reconnecting when a server or proxy closes them at once.
- Servers or accounts with ids that cannot be stored safely are refused.

## [0.7.8] - 2026-12-01

All 26 points of the stability, usability and design audit of 1 December 2026.

### Added

- Search finds audiobooks, ebooks and manga.

### Changed

- A library keeps its tab, sort order, filters and open collection when you come back to it.
- Speed, subtitle delay, zoom and hidden subtitles no longer carry over to the next title.
- Player menus take the keyboard focus; Up and Down move in them.
- Screens reload at most once every 5 seconds while the server sends many updates.

### Fixed

- Player: changing the quality while paused no longer freezes playback; the sleep timer survives the next episode;
  the chosen subtitle survives a reconnect; HDR, refresh rate and audio output are decided again after a quality
  change; a dropped, resumed stream no longer counts as finished; a spinner shows while reconnecting; shortcuts work
  after a click on a control; the seek bar is easier to hit; a double-click no longer pauses; Escape in the
  right-click menu stays in full screen; F5 and Ctrl+R no longer reload the app.
- A title that cannot be played says so everywhere.
- Favorites, Watchlist and History keep their place while they reload; "Edit home rows" shows the editor; libraries
  appear in the sidebar after a start without the server; Back keeps the place in search results; "Mark all read" no
  longer hides later notifications; a loading error goes away with a new sort order.
- The Home banner title is not repeated as a row; switched-off toggles are easier to see.

## [0.7.7] - 2026-11-30
All 24 findings of the code review of 30 November 2026.

### Added

- The launch screen has a Back button that cancels the start.

### Changed

- A server connection that says nothing for 60 seconds is replaced by a new one.
- Signing in again on the same server ends this device's previous session there.

### Fixed

- Books: pages of a short chapter after a long one no longer end in empty space; table of contents entries jump to
  their section; a reading position that could not be loaded is never overwritten; large books and theme music
  may take longer than 20 seconds to download; one damaged comic page no longer hides the others.
- Player: Stop and pause act at once even when the server is slow; a cancelled start no longer begins later; rare
  connection drops no longer add up to a failure in long films; right-clicking the seek bar does not seek.
- The display mode is restored at exit even when the player is busy.
- Settings and the list of servers are not lost when Windows briefly locks their file or the PC loses power while saving.
- Signed links are hidden in logs.

## [0.7.6] - 2026-11-30
The seek bar no longer jumps back when you let go.

### Fixed

- After a click or drag on the seek bar (videos and audiobooks), the bar stays at the chosen spot instead of showing
  the old position for a moment. Seeking itself is unchanged.

## [0.7.5] - 2026-11-30
Dependency security fixes and up-to-date documentation.

### Changed

- The README, website and documentation describe the current version, with new screenshots and pages for streaming
  quality, audiobooks and reading, and Watch Together.

### Security

- Updated the `url` (RUSTSEC-2026-0592) and `cookie` (RUSTSEC-2026-0594) libraries, and Next.js on the website.

## [0.7.4] - 2026-11-30
Volume control in the audiobook player.

### Fixed

- The audiobook player has a volume control: mute, a slider (also with the mouse wheel over it) and the video player's
  volume keys (9, 0, M).
- After the first playback the volume display went back to 100 and unmuted while the sound stayed where it was set
  (videos, and each new part of an audiobook). It now shows the real volume.

## [0.7.3] - 2026-11-28
Blu-ray subtitles show right away after switching tracks.

### Fixed

- Switching to a Blu-ray (PGS), DVD or DVB subtitle track during playback shows the subtitle already on screen at
  once. The seek that makes a new text track show its current line skipped that picture, so nothing appeared until
  the next line, often seconds later. Picture tracks now use the player's own refresh, which shows it in about a
  second; text tracks switch as before.

## [0.7.2] - 2026-11-28
No more needless transcoding when a server is slow to open a file.

### Fixed

- A slow first second of a start no longer counts as a slow connection. Servers that read from network storage
  (Usenet or debrid mounts) can take seconds to open a large file on a fast link; that single sample lowered quality
  to a transcode and left a learned limit that kept every later play transcoding for a day. A start wait now counts
  only after 3 seconds of measured throughput below the plan's bitrate.

## [0.7.1] - 2026-11-22
A redesigned audiobook player, and audiobooks no longer open in full screen. The first version installed through the
in-app updater (from 0.7.0).

### Changed

- The audiobook player is redesigned in the style of the video player: cover-coloured backdrop, a custom timeline
  with chapter ticks and hover labels, a chapter pill with the time left in the chapter, glass menus for speed and
  the sleep timer, and a chapter panel that opens beside the book.

### Fixed

- Audiobooks no longer open in full screen because the last video ended there, and closing a book no longer changes
  how the next video opens. Full screen in the audiobook player is entered with its button or F.

## [0.7.0] - 2026-11-18
In-app updates with Restart to update, and the complete source of the bundled player libraries.

### Added

- In-app updates: Granary checks for new versions in the background, downloads and verifies them, and installs with
  one click on **Restart to update** (sidebar and About → Updates). Playback stops properly first and Granary opens
  again by itself; afterwards a notice links to what's new. Settings → General → "Download updates automatically".
  The first version with the updater still has to be installed by hand once.

### Changed

- docs/signing.md is now a step-by-step guide to code signing (SignPath Foundation, Certum, Azure).

### Fixed
- Licensing: the complete source of every library inside the bundled libmpv build is published as the release
  `libmpv-source-20261106` and linked from the third-party notices.

## [0.6.1] - 2026-11-18

Fixes: MP3 audiobooks, calendar week bar, launch screen backdrop, seek bar ends, faster start, sidebar groups.

### Fixed

- Calendar: the week bar stays pinned as a clean band at the top instead of sliding against the window edge.
- Playback starts faster (episode neighbours, settings and subtitle style load together), and episodes show the series backdrop on the launch screen.
- The seek bar is equally round at both ends.
- Audiobooks made of MP3 parts (for example Towers of Midnight) play again: the parts now play directly instead of
  through a server remux that failed at once and made the player skip through every part.
- A stream that stops long before its end is retried and then reported as an error, instead of counting as finished
  and starting the next episode or part.
- The launch screen shows the title's backdrop also with Windows animation effects turned off.

### Changed

- The sidebar has the web app's three groups: Libraries, Discover (For You, Requests, Calendar, Notifications) and
  Your stuff (Favorites, Watchlist, Watch Party, Collections, History).

## [0.6.0] - 2026-11-18

Streaming quality with a clear Direct Play, Direct Stream or Transcoding indicator, and web-style audiobook pages.

### Added

- Streaming quality: the player always shows how a title plays, as a coloured chip in the top bar: green Direct
  Play, blue Direct Stream, amber Transcoding, with the resolution and bitrate you receive. The quality menu explains
  why (your choice, your maximum bitrate, the connection, the device, the subtitles, the HDR format) and what the
  server changes, and lets you pick Auto or a lower quality that the server transcodes.
- Settings → Streaming quality (per computer): default quality, maximum bitrate and what happens when playback keeps
  buffering (lower automatically with Undo, ask first, or never). The limit a connection learned after buffering is
  shown with Reset.
- The item page has a quality choice next to the version, audio and subtitle pickers.
- Lower quality when buffering: when playback keeps stalling on a slow link, Granary asks the server for a lower
  quality (or offers to), and Restore quality brings the original back.

### Changed

- Audiobooks look like the web app's: square covers with the author and time left on cards, and a book page with the
  cover and Listen beside the series, author, narrator, length, chapters, publisher, the chapter list and rails of
  the series, the author's other books and similar ones.

## [0.5.0] - 2026-11-17

The whole feature roadmap: lists, collections, calendar, recommendations, requests, notifications, home row
editing, theme music, player extras, Watch Together, audiobooks and a reader for ebooks and manga.

### Added

- Reader for ebooks and manga: EPUB, PDF and CBZ books open in the app, with a contents list, text size and
  page colour for EPUB, page-by-page PDFs and comics, and right-to-left reading for manga. A manga's page lists its
  chapters by volume and opens the next one. Your place is saved on the server and shared with the web reader.
- Audiobook player: books play on one timeline across all their parts, with chapters, 30-second skips, speed
  (0.75× to 3×), sleep timer and the position saved on the server for every app. The book page shows authors,
  narrators and length.
- Watch Together: start a Watch Party from a movie or episode (More → Watch together) or join one with its code
  (Watch Party in the sidebar). Play, pause and seek stay in sync with everyone in the room, whichever app they use;
  the room code shows in the player.
- Edit markers (item page, More menu): type the intro, recap, credits and preview times of a movie or episode.
  Shown to accounts the server lets edit markers; the times are saved on the server for every app.
- Ambient letterbox (Settings → Player, off by default): while the controls show, the black bars above and below a
  wide film glow softly in the colours of the scene, taken from the seek previews of the current spot.
- Find subtitles in the player (Subtitles menu): search the server's subtitle providers in a language and add one,
  or have the server translate the subtitles you are watching into another language. The new track is switched on
  when it is ready.
- Subtitle style in the player (Subtitles menu): size, text colour, background and position, saved on the server
  for this computer and shared with the profile's other apps. Text subtitles follow the profile's style from the
  first frame; styled (ASS) subtitles keep their own look.
- Sleep timer in the player (moon button): pause after 15 to 120 minutes of playing, or stop at the end of the
  video. It counts only while the video plays.
- "Are you still watching?": after a number of episodes in a row that started on their own (Settings, default 3),
  the next one waits for you.
- Edit home rows (bottom of the home page): hide, show and reorder the home page's rows for your profile, or go
  back to the server's layout. Rows renamed or built in the web app are kept.
- Theme music (Settings, off by default): a title page plays the title's theme tune quietly, fading in and out,
  carrying on across the pages of one series and stopping when playback starts; it can loop.
- Notifications page (sidebar, with the number of unread ones): new episodes of what you follow and answers to
  your requests. Opening one marks it read; "Mark all read" clears the rest.
- Requests page (sidebar): ask the server for films and series it does not have, from its suggestion rows or by
  search, and follow or withdraw your own requests. Shown only as a notice when the server has requests off.
- "For You" page (sidebar): the server's recommendation rows for your profile, with your top genres and directors
  once the server knows them; a row's heading opens the whole row.
- Calendar page (sidebar): what airs or is released in a week, day by day, for the titles you follow, the
  trending ones or everything on the server; with premiere and finale badges and the airing time on your clock.
- Collections page (sidebar): your collections, those shared with you and the server's by library; each opens
  with its titles. Collections are still made and edited in the web app.
- Box sets: a film that belongs to one shows the other films of the set on its page, with a page for the set.
- Watchlist, Favorites and History pages, in the sidebar under "Your lists": the profile's lists from the server,
  newest entry first, with tabs for movies and series.

### Changed

- The sidebar lists the libraries right after Home and Search, with "Your lists" below them, as the web app does.

### Fixed

- The subtitle size from Settings now applies when a video starts; before, only the player's reset used it.
- Dragging a row with the mouse trailed one frame behind the hand: the row now moves in the same frame as the
  mouse.

### Removed

- The line at the bottom of the seek preview tile. It showed that a frame was loading, not how far, and read as a
  progress bar stuck in one place.

## [0.4.8] - 2026-11-16

Seek previews that keep up with the pointer on slow links, smoother rows, and one hover look.

### Fixed

- Seek previews stopped appearing under a resting pointer: the player controls (and with them the preview) hid after
  2.5 s although the pointer was on the seek bar. They now stay while the pointer rests on the bar.
- Seek previews on links that are slow to answer: downloads for spots the pointer had already left kept every
  download slot busy, so the spot under the pointer waited behind them. The keyframe under the pointer is now
  fetched first and at once, downloads the pointer has left are given up when their slot is needed, a request that
  is not answered within 1.2 s gets a second one, a failed download is tried again, and a late answer no longer
  moves the preview back to an older spot.
- Dragging a row of cards with the mouse stuttered. The row now moves once per frame, and the cards do not react to
  the pointer while the row is dragged.

### Changed

- Seek previews ask the server for less: at most two downloads at a time, nothing for spots the pointer only
  passes, and a keyframe download ends as soon as the keyframe is complete.
- A thin line on the preview tile shows that the exact frame for the spot is still loading.
- Movie and series pages: the poster is as tall as the title and text beside it, so both start and end on the same
  lines whatever the shape of the title art.
- Cards, episodes, collections and trailers share one hover look and one play badge.

## [0.4.7] - 2026-11-11

Seek previews of large 4K files: keyframes with several slices are decoded side by side.

### Changed

- Seek previews of 4K HEVC files whose keyframes have several slices (disc remuxes): the slices are decoded side by
  side instead of one after the other. On a disc-like 2160p test clip a keyframe takes 65 to 140 ms instead of 155
  to 520 ms. The first such keyframe of a file is checked against the picture decoded whole; if they differ, the
  file is decoded as before.
- The first keyframes of a high-bitrate file are fetched with one request instead of two (the first read is sized
  from the file's byte rate).

### Added

- Stats overlay: how seek previews are made for the playing file, and what the last keyframe download and the last
  decode cost.

## [0.4.6] - 2026-11-11

Posters on the movie and series pages, the app opens where you left it, and seek previews that are quicker on a
sweep and step back when playback needs the connection.

### Added

- Movie and series pages show the poster beside the title on wide windows. Narrow windows and episode pages keep
  the previous layout.
- The app opens the server and profile used last. A profile with a PIN is preselected and only asks for the PIN.
  The server list is still reachable from inside a server.

### Changed

- Seek previews decoded from the file: a second decoder helps while the pointer sweeps the bar (it is created at
  the first sweep and idle otherwise). Playback comes first: while the player has less than 4 s buffered, or is
  loading, seeking or stalled, previews fetch one keyframe at a time and nothing ahead.
- The background preview grid starts at 10 s of buffered video instead of 20 s, and also when the player's buffer
  is full, so slow links and small buffer settings get their grid too. A file whose previews failed to open is
  tried again after 15 s.

## [0.4.5] - 2026-11-11

A speed and health pass: seek previews that answer small pointer moves from memory, a Home page that is there at
once when you come back to it, and a tidier interface.

### Changed

- Seek previews decoded from the file: once the frame under the pointer is up, the frames next to it are fetched
  ahead (in the direction of travel first), so small pointer moves are answered from memory. 4K HEVC frames decode
  about a fifth faster (105 → 85 ms median on the test file; slice threads). The preview box keeps its size while the
  first frame loads, so the time label no longer jumps.
- Home draws the rows it loaded before at once when you come back to it and reloads them behind. They are kept in
  memory only and forgotten on sign-in, sign-out and profile change.
- Interface: one pace (160 ms) for hover and focus transitions, the same focus ring everywhere, 1 px borders on
  buttons, a hairline instead of the heavy shadow on posters, a smaller hover lift.

### Fixed

- The page kept every preview frame it ever received; it now keeps the newest 300.
- The host kept working on a preview spot the pointer had left when the new spot was already known to the page.
- The preview decoder, its threads and its frames stayed in memory after playback stopped until the next hover; they
  are released at stop.

## [0.4.4] - 2026-11-09

Fixes for 0.4.3: fast, reliable starts again, quicker seek previews on large files, no desktop showing through the
player, and skip prompts that appear by themselves.

### Fixed

- Starting playback was slow, and large files sometimes failed or disconnected (0.4.3). Granary downloaded every
  subtitle track in advance, including embedded ones, which the server extracts from the whole video file. That
  competed with the video stream. Now only separate subtitle files are downloaded in advance, and only after the
  picture is up. Embedded subtitles are read from the stream as before.
- Media requests (video stream, seek previews, subtitles) each use their own connection to the server, so preview
  downloads can no longer slow the video stream down.
- Seek previews on large files: a keyframe deep inside its cluster is now read on its own. Before, everything from
  the cluster start was downloaded, which on large remuxes made each preview read several megabytes. Frames the
  pointer has already left are no longer decoded, and the background fill waits until 20 s of the video are
  buffered.
- The desktop no longer shows through the player while a title loads, or when the next episode starts. The video
  surface now stays black between titles.
- Skip intro, Skip recap, Skip credits and Next episode now appear by themselves for 8 s when they become available,
  even with the controls hidden. The up-next countdown stays visible while it runs.

## [0.4.3] - 2026-11-09

Seek previews that keep up with the pointer, a rendering quality setting, opt-in RTX and Intel Video Super
Resolution, a Dolby Vision switch, and instant external subtitles.

### Added

- **Rendering quality** (Settings → Player): Automatic, Fast, Balanced, High or Maximum. Automatic is a little
  lighter on integrated GPUs: no debanding and cheaper HDR peak detection. Elsewhere it is High, as before. Maximum
  uses mpv's high-quality profile. With your own `mpv.conf`, Automatic leaves the rendering to it.
- **Video Super Resolution** (opt-in) on NVIDIA RTX and Intel Arc/Xe GPUs. The driver upscales SDR video that is
  smaller than the screen.
- **RTX Video HDR** (opt-in) on NVIDIA GPUs that support it: SDR video in HDR while Windows HDR is on.
- **Dolby Vision switch**: when off, profile 7 and 8 files play their HDR10 base layer. Profile 5 keeps Dolby Vision.
- The stats overlay shows the rendering level and any GPU video processing in use.

### Changed

- Local seek previews follow the pointer. Every spot you move over is asked for at once; the newest request always
  goes first, and each frame appears as soon as it is decoded, so a sweep no longer waits until the pointer stops.
  Most keyframes now take a single download, sized from the ones before.
- Stand-in preview frames are no longer dimmed while the exact frame loads, so the colours no longer appear to
  change.
- External subtitles are downloaded in the background when playback starts. Turning one on shows it at once.
- The stream cache follows the installed memory: a sixteenth of it, 384 MiB to 1 GiB ahead.

## [0.4.2] - 2026-11-08

Instant subtitle switches, gapless audio switches, much faster local seek previews, no leftover files on disk, and steadier streams.

### Changed

- Local seek previews are about six times faster to decode (about 0.1 s for a 4K HDR keyframe instead of 0.9 s) and
  never touch the disk: keyframes are decoded in memory in software and encoded to JPEG in the app. Several hovered
  spots download at once while one decodes, so moving along the bar no longer queues behind one slow request.
- Switching to an audio track that the open output can already play (for example stereo on a 5.1 output, or a track
  that Windows mixes down anyway) keeps the audio device open, so the sound comes back with the picture instead of a
  moment later.
- Seek-preview sheets from the server are kept in memory only (at most 64 MB) and never written to disk; sheets an
  earlier version stored in the artwork cache are removed once.
- Cached artwork that is due for its weekly refresh is shown at once and refreshed in the background, instead of
  waiting for the server.

### Fixed

- Playback rides out short server hiccups (a reverse proxy restarting, a rate limit, a gateway timeout): the stream
  retries in place and keeps what it has buffered, instead of reloading.
- Turning on or switching to an embedded subtitle shows the current line right away; before, it often appeared only
  after a seek.
- No leftover files on disk: interrupted artwork-cache writes and local seek-preview scratch files from a run that
  did not end cleanly are removed at the next start, and the list of kept artwork is capped.

## [0.4.1] - 2026-11-08

Fixes and polish: a working right-click menu with more actions, Seekr seek previews, an artwork cache, the right subtitles at start and steadier audio switches.

### Added

- Right-click menu on every poster card (home rows, libraries, search, detail pages): Play, Play from beginning, Mark
  watched / unwatched and Remove from Continue Watching / Next Up, each shown only where it applies.
- Seek previews from Seekr (seekr.tv) with your own API key. Previews now come from a chain you can reorder and switch
  in Settings → Player: server previews first, then Seekr, then local generation. A title Seekr does not know, or a
  reached daily limit, falls back to the next source. The key is stored in Windows Credential Manager.
- Artwork is cached on disk (at most 300 MB), so posters and backgrounds appear at once after a restart and also
  offline. Artwork of titles you are still watching is kept longest. Settings → Servers shows the size and has a
  Clear button.
- Search has type filters: All, Movies, Shows or Episodes. The choice is remembered, so going back to search
  restores it.
- Seek previews feel instant. Once a file has played for a few seconds, a paced background fill fetches a
  coarse-to-fine grid of keyframes (12, then 48, then 120 over the file). It runs only while playback is healthy and
  never while you hover. Hovering shows the nearest decoded frame right away, slightly dimmed, and swaps in the exact
  keyframe for that spot a moment later.

### Changed

- Seek previews always have the same size (sheets of any tile size are scaled to it) and stay inside the bar at both
  ends instead of shrinking or going off-screen.
- The loading spinner stays visible while the controls are hidden, so a stalled picture always shows that it is
  loading.

### Fixed

- Right-clicking a card in a home row or a library no longer breaks the page. The menu was positioned relative to
  the hovered card and clipped by the row.
- The right subtitle starts with the video. The player sent the catalog's track number where the server expects
  its own track order, which could switch on an unrelated language (for example Arabic instead of forced English).
  The "forced only" subtitle mode now picks forced tracks, and when the server's pick cannot be matched, subtitles
  stay off instead of mpv choosing one.
- Starting the next episode (manually or by autoplay) shows the launch screen instead of a see-through window when
  the controls were hidden.
- After an audio-track switch on large remote files, the player checks that audio actually resumed in sync and
  resyncs on its own if it did not (no more seeking by hand to get sound back).

## [0.4.0] - 2026-11-08

First public beta: finer seek previews, a cleaner detail page and steadier playback.

### Changed

- Detail pages have a cleaner, more consistent banner: the artwork fills the frame (a blurred poster when there is no
  backdrop), the logo sits in a fixed-height slot, facts and quality tags share one line, credits are aligned, and the
  small poster beside the title is gone. Episodes show the show (logo or name) and season/episode above their title.
- Seek-bar previews read the keyframe index of Matroska files and fetch only one keyframe per preview, so they are
  much finer (every 2–10 s) and quicker on large remote files; other containers keep the previous method.
- Playback gets priority: a larger read-ahead buffer for big files, a short wait to refill the cache instead of
  stuttering, and seek-preview decoding limited to two threads with cheaper settings.
- Back sits in one fixed place on detail and person pages, is there before the page has loaded, and stays reachable
  while you scroll; pages from the sidebar have none. Going back restores the scroll position in one step.
- Long filter lists (studios, networks, countries, languages, genres) get a search field and show only the best
  matches instead of filling the whole panel.

### Fixed

- Switching audio tracks during playback no longer speeds up or breaks audio: the player pauses, switches and
  resyncs at the same spot, then continues.
- Picking the same external subtitle again reuses it instead of downloading another copy.

## [0.3.0] - 2026-11-08

Fixes from the 0.2 test round: filters, navigation, a calmer player and lighter seek previews.

### Added

- Audio and subtitle picks carry over to the next episodes of a series (matched by language and track type, so a
  different track order does not matter).
- Credits with an epilogue after them get Skip credits and Next episode buttons; the up-next countdown waits for the
  real end, and Next episode shows again there when autoplay is off or was cancelled.
- Library filters: watch state, 4K / HDR / Dolby Vision, minimum IMDb rating, recently added, age rating, language,
  studio, network and country, next to genre and decade; more sorts (year, runtime).
- Back button on detail and person pages; scroll position is restored when you go back.
- Rows (cast, trailers, more like this) can be dragged with the mouse.
- A new app icon (play mark centred on the grain).

### Changed

- Scrollbars and the A–Z rail follow the theme (thin rounded thumb, rail docked to the right edge); cards lift and
  zoom slightly on hover.
- Player menus are cleaner and close after you pick an audio track, subtitle or speed.
- Fullscreen is remembered separately for the player and for browsing.
- Seek-bar previews ask for a frame only once the pointer rests and step at least 30 s (more on long files), so they
  stay quick on slow remote files.
- The launch screen shows the poster and stays until the picture is actually moving, without the see-through flash.

### Fixed

- The poster is back on movie and series pages; audio and subtitle menus open above the cast row.
- Switching audio tracks no longer leaves audio muted or out of sync on direct-played files.

## [0.2.0] - 2026-11-08

Closer to the web app, still minimal: richer detail pages, library tabs, local seek previews, a website.

### Added

- Detail page redesign (banner stays inside its box): logo or title, chips for year, rating, runtime and the best
  file's quality (4K, HDR, audio), TMDB score, a Play button whose fill shows how far you got, Mark watched, favourite,
  a 1–5 star rating and a menu with watchlist and not interested.
- Audio and subtitle pickers that always lead with the language (Deutsch, English, …), with codec, channels, Atmos,
  forced, SDH and default as badges, on the detail page and in the player.
- "Directed by / Written by", a Cast & crew carousel grouped into direction, writers and cast, and person pages with
  photo, life facts, biography and a filmography (all, movies, series).
- Trailers & more: local extras play in the app; YouTube trailers open in the browser.
- More like this on movie and series pages.
- A full-screen launch screen (backdrop, logo, loading line) from Play until the first frame, instead of an empty
  window.
- Libraries have Recommended, Library and Collections tabs. The grid loads more as you scroll, and has an A–Z rail,
  genre and decade filters, sort and shuffle.
- Optional quality tags (4K, HDR, audio) on posters (Settings → Appearance, off by default).
- Seek-bar preview images for files without server preview sheets: Granary decodes a small frame from the file
  itself (HDR tone-mapped), cached as you hover. Settings → Player → Seek-bar previews (on by default).
- A website with documentation in `site/` (Next.js static export with Fumadocs), deployed to GitHub Pages by the
  `pages` workflow.

### Changed

- Monochrome app icon (black and white) instead of the yellow one.
- README rewritten: screenshots, feature overview, install, build, architecture and how the app was built.

## [0.1.1] - 2026-11-08

Bug-fix release.

### Fixed

- The movie disappeared while the player controls were shown, and the window showed the desktop behind it; it came
  back only when the controls hid. The video window is no longer clipped by the overlay (ADR-0003 Amendment 1).
  The playback evidence run now checks the composed screen pixels with the controls shown and hidden.

## [0.1.0] - 2026-11-07

First private test release (unsigned, per-user installer).

### Added

- Connect to a self-hosted Silo server (compatible with Silo, not affiliated): address check, sign-in, profiles with
  PIN, refresh tokens in Windows Credential Manager.
- Browsing in the Silo web-app look: home rows, libraries with filters, search, movie, series, season and episode pages.
- Native playback through libmpv (gpu-next, D3D11, d3d11va) in the app window, with a transparent overlay for the
  controls: seeking with trickplay previews, chapters, intro/credits skip, audio and subtitle tracks, next episode
  (also across seasons), mini player, statistics, keyboard shortcuts that follow the keyboard layout.
- Progress reporting, resume points and server-side playback plans (direct play, remux, transcode).
- Display handling for OLED HDR monitors: automatic HDR switching and refresh-rate matching, always restored (also
  after a crash, through a restore marker); tone mapping, audio device, channels and passthrough settings.
- English and German UI, onboarding, About with licences, the exact source commit and an update link, log viewer and redacted log export,
  offline banner with automatic reload.
- Bundled mpv defaults (`mpv.conf`) and an optional power-user `%APPDATA%\Granary\mpv.conf`.
- NSIS per-user installer with libmpv, full third-party licence texts and the WebView2 bootstrapper; draft releases from CI.
- Security review (`docs/security.md`), architecture overview (`docs/ARCHITECTURE.md`), `CONTRIBUTING.md`.

### Security

- Loopback relay route tokens are masked in logs, and error messages shown in the UI get the same redaction as logs.
- Artwork references on foreign hosts may no longer name `localhost` or a loopback/private/link-local address.
- mpv never auto-loads scripts or starts `yt-dlp` (`load-scripts=no`, `ytdl=no` forced).
- A test checks the IPC contract: commands, capability, permissions and argument names.
- Dev dependency `minimatch` pinned past GHSA-g3hv-75wg-m249.

[0.3.0]: https://github.com/mrghxst/granary-desktop/releases/tag/v0.3.0
[0.2.0]: https://github.com/mrghxst/granary-desktop/releases/tag/v0.2.0
[0.1.1]: https://github.com/mrghxst/granary-desktop/releases/tag/v0.1.1
[0.1.0]: https://github.com/mrghxst/granary-desktop/releases/tag/v0.1.0
