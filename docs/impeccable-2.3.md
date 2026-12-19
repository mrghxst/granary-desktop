# Granary 2.3 interaction review

19 December 2026 · Compared with the 2.2.0 review of 18 December

These are reviewer ratings on the same five 0–4 dimensions as the baseline. The
native rubric adapts platform criteria to Windows and Slint. Impeccable's
detector reports individual findings. It does not calculate these totals or
certify Slint accessibility.

## Desktop

| Dimension | 2.2 | 2.3 | Evidence |
|---|---:|---:|---|
| Accessibility | 2 | 3 | Keyboard fixture crosses three page boundaries, resizes and reaches title 1,000. Shared body sizes follow Windows text enlargement up to 115%. |
| Performance | 3 | 3 | The audiobook picker now renders visible rows. In five software-rendered debug samples, median opening time for 500 chapters fell from 1.96 s to 0.31 s. A later run measured 0.63 s for 500 and 0.60 s for 20. Release frame times remain unmeasured. |
| Appearance | 3 | 3 | Shared overlay colors, keyboard emphasis while seeking, higher-contrast borders and a themed poster menu. Real Windows contrast themes and bright HDR scenes still need review. |
| Windows conventions | 3 | 3 | Right presses retarget the menu before hit testing. Check Narrator, multiple monitors and Snap on hardware. |
| Adaptivity | 2 | 3 | The compact A–Z rail uses two columns and at least 24 logical pixels per row. The 800×500 prototype still leaves little space for the audiobook picker. The supported minimum remains 960×600. |
| **Total** | **13** | **15** | |

## Website

| Dimension | 2.2 | 2.3 | Evidence |
|---|---:|---:|---|
| Accessibility | 3 | 4 | Arrow selection moves focus. Enter preserves selection. Escape restores the preview. Arrow keys pan while zoomed. |
| Performance | 3 | 3 | Loading alternate scenes on request avoids 239,804 bytes of initial image payload. Production mobile LCP and first-switch latency remain unmeasured. |
| Theming | 3 | 3 | Dark docs and landing share foreground and focus colors. Small documentation toolbar targets remain. |
| Responsive design | 2 | 4 | All eight images fit on open at 320, 390, 768, 990 and 1366 CSS pixels. Zoom centers the image and clears on slide change. Landing and Browsing fit all five widths. |
| Implementation integrity | 4 | 4 | Four screenshots regenerated from native fixtures. The detector reported no findings in site/app or site/components. |
| **Total** | **15** | **18** | |

The test sample uses local static output in headless Edge and Slint's software
renderer with fictional media. Physical touch, live profile changes and
production performance need separate verification. See the
[manual checklist](../MANUAL_TEST_CHECKLIST.md).
