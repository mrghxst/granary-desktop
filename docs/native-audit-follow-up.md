# Native audit follow-up

The starting point was Granary 2.0.0 at `bcb9d22`. This is a change log and a list of remaining checks, not a new release.

## Home and playback

Reset still uses SiloServer's profile reset. It clears all Home customizations for the current profile, including custom rows. The client drops the old shelf models, requests fresh content and reads the current row positions from Silo. Rows without an editor entry keep their relative order at the end. If the extra settings read fails, the fresh feed order is used. Reset does not save a copy of today's order as a new override.

The main window shows a loading view while the player starts. The player uses the same layout until playback starts. The title and darkened backdrop appear as they become available. The loading view can run without artwork and respects reduced motion.

## Reliability report

| Finding | Change or decision |
| --- | --- |
| 1. Watch Party | Release the room state before the first clock ping. A regression test re-enters the state at that point. |
| 2. Translation | Follow the playback generation on the worker. Clear busy state and translation status for a new file. |
| 3. Monitor changes | Forward movement, display and DPI changes to the existing coalesced monitor check. Restore on suspend and session end, and re-evaluate on resume. Physical monitor transitions still need testing. |
| 4. HDR restore | Skip incomplete display records, treat white level as optional and require confirmation from DXGI before declaring HDR restored. |
| 5. Updater | Bound the feed wait, save window placement and stop playback before starting NSIS with update flags. Remove old installer files in matching temporary folders. A failed installer launch after shutdown can require restarting the app. |
| 6–8. Account and Seekr | Serialize session resume and logout cleanup, reserve local names regardless of case, and restrict the Seekr client to direct requests without URL credentials. |
| 9–10. Requests and Home | Invalidate older searches on every edit and handle sign-in or profile errors even when Home has cached rows. |
| 11. Reader | Account for rounding when reopening, handle Page Up and Page Down within and between chapters, and recognize more named entities. Full HTML entity coverage and exact end-of-chapter restoration remain open. |
| 12. Large grids | Request more items when viewport or content height changes. Keep the page error above the grid and retry the failed cursor where available. |
| 13. Installer | Exit after successful same-version removal. Include artwork when the user explicitly chooses to delete app data. |
| 14. Notices | Generate the inventory from the native Cargo package and include the font and icon notices. Packages that publish no license file still use the generator's SPDX and source listing. |
| 15–16. Playback and PDF | Capture the previous title and series on the UI thread. Release the book body on exit and drop an idle PDF worker document after 30 seconds. |
| 17. CI | Check the last commit when main and HEAD coincide, preserve file lists as arrays, match tags to the native version and wait for asynchronous uninstall cleanup. |
| 18–19. Input handling | Improve log redaction, check cache dates and guard Matroska offset calculations. Existing signature checks remain in place. Binding versions to signer comments and additional updater and parser failure fixtures are deferred pending representative signed releases and test data. |
| 20. Legacy removal | Deferred. The packaging configuration and verification jobs still depend on the old tree. Retire it separately with a clean Windows build and upgrade comparison. |

## Interface report

- Player controls disappear from hit testing when hidden. Sliders accept arrow keys, volume tops out at 100%, fatal errors clear the launch view, and the player follows the app's theme and motion settings.
- Settings and Reader retry load errors. A missing book file and a failed party action no longer offer a misleading generic retry. The room code is selectable. Ending a hosted party or withdrawing a request requires a second click.
- Continue Watching and Next Up play from the card when playable. The context menu still opens Details. The reader shows page counts or font size, and book completion labels distinguish reading from watching.
- The shared controls have less redundant padding, clearer field and focus states, an animated busy state and keyboard selection. The compact rail has centered icons and a shorter wordmark. The top resize strip is narrower. The expanded biography scrolls independently of the grid.
- German strings cover the new controls and missing simple labels. Display fields reject invalid values. The artwork cache accounts for replacement images. The product and design references and native snapshot scenarios were updated.

## Deferred interface work

Keep the 960-pixel minimum and direct player controls until narrower layouts and an overflow menu can be compared with real playback. A compact-rail tooltip system, alphabet rail keyboard redesign, full offscreen keyboard traversal, toast announcements, a broader settings reorganization, exhaustive translation of dynamic metadata and diagnostics, and remaining narrow-layout and animation work need a separate interaction pass. No wholesale player rewrite, artwork resolution change or cache algorithm replacement was made without profiling. The reports' smaller unenumerated findings were not treated as individually verified defects.

## Manual checks before release

Use a disposable Silo profile to test reset with renamed, moved and newly added rows. Test a live party and subtitle translation over a file change. Check HDR on two real monitors, including sleep and wake. Exercise setup, same-version removal, upgrade with deleted shortcuts and optional data removal in an isolated Windows installation. Check the updater with a signed release and with a cancelled install.
