# Icons and marks

## Construction

- The unit is the mark's own line width, never a number chosen first. Gaps, dots and the whole mark are whole units, and the icon is
  a whole number of units wide: on a 1024 canvas a unit of 128 gives 8 x 8, a unit of 64 gives 16 x 16.
- Curves have a radius of half, one or two units, with the centre on a grid point.
- Tile: corner radius 256, fill from `card` at the top to `background` at the bottom, hairline in `border`.
- Lay the grid over the finished drawing before showing it. An edge that runs between two grid lines means the unit or the shape is
  wrong.
- A shape that points somewhere moves half a unit towards its tip. Centred by numbers, it looks too far back.
- At most one off-white part. Other parts use colours from `DESIGN.md`, mostly `border-strong`.

## Small sizes are drawn, not scaled

Windows shows 16, 24 and 32 px far more often than 256. Draw 16, 24, 32, 48 and 64 on whole pixels, each on its own.

- The unit is a whole number of pixels, and the mark fills a little more of the tile than at full size: for a mark 4 units wide that is
  3 px at 16, 4 at 24, 5 at 32, 7 at 48 and 9 at 64. Parts that no longer fit are left out, never drawn thinner.
- Greys get lighter as the icon gets smaller, or they vanish on a dark taskbar. The hairline stays 1 real pixel.
- Zoom in by a whole number to check. Blurred edges mean a coordinate is off the pixel grid.

## One colour

Every mark also needs a version in plain black and plain white. Where two parts only differ by shade, cut a gap of a quarter of the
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
