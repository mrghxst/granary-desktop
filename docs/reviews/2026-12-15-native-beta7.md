# Granary native Windows design review · 2.0.0-beta.7

15 December 2026 · Impeccable native audit, critique, performance and visual polish

## Audit health

| Dimension | Score | Evidence |
| --- | --- | --- |
| Accessibility | 2/4 | Update status has an accessible name. The player keeps a large pointer region independent of the painted track. Narrator reading order and high contrast still need hands-on coverage. |
| Performance | 3/4 | Initial artwork requests fell within the visible strip and look-ahead. Concurrent loads and decodes are capped at eight and three. Resize work is coalesced. Live frame times remain unknown. |
| Appearance and theming | 3/4 | Shelf actions, player tracks and caption glyphs share a restrained neutral palette. NSIS still needs its own color definitions. |
| Windows conventions | 3/4 | Familiar title bar order and a continuous maximize glyph. The installer retains the standard wizard navigation. Native dialogs can vary with Windows theme and version. |
| Adaptivity | 3/4 | Compact rail and full navigation at 960 and 1440 pixels. Long translated labels and very large text need further testing. |

**14/20 · Good.** No observed P0 blockers. The biggest uncertainty is responsiveness against a large remote library.

## Findings by severity

- **P1, corrected.** Home discarded already rendered shelves on return. Retain models, compare refreshed data, share duplicate artwork work and retry failures on re-entry. The 16-card test requests 8 at 960 px and 10 at 1440 px. These counts measure demand, not network latency.
- **P1, corrected.** The first dark installer preview left black license text on charcoal. Explicit RichEdit foreground formatting restored legibility in the second build. Changing channels also clears staged downloads and installation checks the saved channel.
- **P2, corrected.** A tiny back control, crowded maximize corners and faint shelf arrows made distinct actions hard to recognize. Increased targets, redrew the caption glyphs and suppressed arrows for rows that fit. Moved seek previews clear of the larger elapsed and remaining times.
- **P2, open.** Compact navigation loses visible labels. Check keyboard travel and Narrator announcements, especially while update progress changes. Exercise a passive update in a disposable Windows installation.
- **P3, open.** The video toolbar still carries many equally weighted actions. Check use with all track, queue and device options enabled before deciding which actions belong in overflow.

## Visual critique

Continue Watching uses landscape frames while the film shelves use posters. This distinction and the timeline chapter label carry more useful information than extra decoration. The Home heading and Explore all stay together. The far edge is reserved for paging. The updated player gives time and position a separate line of sight from transport and utility controls.

The review found no need for decorative gradients, extra status pills or nested panels around artwork. Empty states in Collections and Notifications still use large framed areas. Smaller text and icon groups there could reduce empty space. On compact screens a frequent user can scan the narrow rail quickly, while a newcomer needs help recognizing the icons.

| Usability heuristic | /4 | What would raise the score |
| --- | --- | --- |
| Status visibility | 3 | Distinguish retrying images from permanently missing artwork. |
| Familiar language | 3 | Explain technical stream badges on demand. |
| User control | 3 | Make pending download cancellation independently discoverable. |
| Consistency | 3 | Check stock Windows dialogs alongside the custom wizard. |
| Error prevention | 3 | Exercise channel changes mid-download with a signed test package. |
| Recognition | 3 | Verify icon names from keyboard focus in the collapsed rail. |
| Efficiency | 3 | Measure rapid navigation and fast scrolling with a full library. |
| Minimalism | 3 | Test grouping infrequently used video utilities. |
| Error recovery | 2 | Surface specific retry guidance when art repeatedly fails. |
| Help | 2 | Document update channels and the no-downgrade rule beside release downloads. |

## Recommended actions

1. Record cold launch, warm return, fast scroll and live resize frame times against the same SiloServer library. Include both a slow network and a warm disk cache.
2. Test a signed passive upgrade and subsequent uninstall on a disposable Windows account, including high contrast and display scaling.
3. Walk the compact rail and player with Narrator and keyboard alone. Include the longest German labels.

Scope covers source and synthetic native renders of 18 surfaces at two widths, including loading and empty states. The installer preview covered welcome and license, then was cancelled. The screenshots do not establish real playback, authenticated server behavior or frame rate.
