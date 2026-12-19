# Granary 2.4 interaction review

19 December 2026 · [Previous review](impeccable-2.3.md)

These are reviewer scores using the same five 0–4 dimensions. Impeccable
reports individual findings. It does not calculate the totals.

## Desktop

| Dimension | 2.3 | 2.4 | Evidence |
|---|---:|---:|---|
| Accessibility | 3 | 3 | The library menu accepts arrow keys, Home, End, Tab and Escape. Windows Narrator and scaling beyond 115% remain open. |
| Performance | 3 | 3 | Five debug software renders per book gave median chapter opening times of 457 ms for 20 chapters and 500 ms for 500 chapters. These are local layout and paint timings. |
| Appearance | 3 | 4 | The compact menu fits the available actions. Stronger player backings protect the title and controls over bright scenes. High contrast also strengthens chapter outlines. |
| Windows conventions | 3 | 4 | Shift+F10 and the Menu key open actions at the selected grid cell. The keyboard fixture checks Escape, moving to the next title and wrapping to Details. Right-click continues to use the pointer. |
| Adaptivity | 3 | 3 | The 800×450 player fixture at 115% now fits two chapter rows instead of one without covering the transport. The application minimum remains 960×600. |
| **Total** | **15** | **17** | **Target 18** |

The 960×540 overlay was sampled at x=7 and y=48, 460 and 502, away
from glyphs. Compositing the black backing over white in sRGB gives
white foreground contrast of 7.0, 9.9 and 13.2 to one at those heights.
With high contrast enabled the lowest sample was 18.7 to one. These
samples do not measure HDR output or every label.

For the next point, verify announcements and focus recovery with Narrator
across a virtual page boundary, including German labels and enlarged text.
Also check Windows Snap across monitors and time release playback on a GPU.

## Website

| Dimension | 2.3 | 2.4 | Evidence |
|---|---:|---:|---|
| Accessibility | 4 | 4 | The focused heading link button is immediately opaque. |
| Performance | 3 | 3 | Five local Edge navigations at 390×844 gave median LCP of 188 ms and 101 ms from click initiation to the second scene becoming active. No production network or physical phone was involved. |
| Theming | 3 | 4 | Light and dark documentation focus outlines, system highlight in forced colors, larger toolbar and copy-link controls. |
| Responsive design | 4 | 4 | Browsing fit at 320, 390, 768, 990 and 1366 CSS pixels in all three modes. No visible button in the sample measured below 32×32. |
| Implementation integrity | 4 | 4 | Static build passed. Impeccable 0.1.42 returned no findings in site/app or site/components. |
| **Total** | **18** | **19** | **Target 19** |

The browser checks used the local static export in headless Edge.
Production mobile loading and physical touch remain unmeasured.
