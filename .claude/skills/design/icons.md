# Icons and marks

## Construction

- Canvas 1024 x 1024. Module 64, so the icon is 16 modules wide.
- Tile: corner radius 232, fill from `card` at the top to `background` at the bottom, hairline in `border`.
- The mark sits in a field of 9 x 9 modules in the middle.
- A line, the gap beside it and a dot are the same width, or a whole multiple of it.
- A shape that points somewhere moves half a module towards its tip. Centred by numbers, it looks too far back.
- At most one off-white part. Other parts use greys near `border-strong` and `border`.

## Small sizes are drawn, not scaled

Windows shows 16, 24 and 32 px far more often than 256. Draw 16, 24, 32, 48 and 64 on whole pixels, each on its own.

- The module is 2 px up to 32 px, 3 px at 48 and 4 px at 64. Leave parts out instead of making them thinner: five lines become four
  at 24 px and three at 16.
- Greys get lighter as the icon gets smaller, or they vanish on a dark taskbar. The hairline stays 1 real pixel.
- Zoom in by a whole number to check. Blurred edges mean a coordinate is off the pixel grid.

## One colour

Every mark also needs a version in plain black and plain white. Where two parts only differ by shade, cut a gap of a fifth of the
line width between them, following the shape of the brighter part.

## Check before showing

- On a dark and a light taskbar at 24 px, next to ordinary Windows icons.
- Next to the closest competing apps. Name and icon together must not read as theirs.
- Beside the wordmark, and in the website header at 38 px.
- Before it becomes final: a search for similar logos, above all in media software.
- No "Silo" and nothing that looks like a server's own logo (rule 7 in `CLAUDE.md`).

## Where an icon lives

Change all of them together:

- `apps/native/granary.ico`: 16, 24, 32, 48, 64 and 256 px, for the program and the installer
- `apps/native/ui/granary.png`: the window icon
- `site/public/icon.svg`: website, docs and README
- `site/public/og.jpg`: the picture shown with shared links

## SVG traps

- Blur in dark tones shows steps. Put `color-interpolation-filters="sRGB"` on the filter.
- Several inline SVGs on one page share their ids. Give every copy its own, or gradients and masks come from the wrong icon.
