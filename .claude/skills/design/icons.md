# Icons and marks

## Construction

- The unit is the mark's own line width, never a number chosen first. Gaps, dots and the whole mark are whole units, and the icon is
  a whole number of units wide: on a 1024 canvas a unit of 128 gives 8 x 8, a unit of 64 gives 16 x 16.
- Curves have a radius of half, one or two units, with the centre on a grid point.
- Tile: corner radius 256, fill from `card` at the top to `background` at the bottom, hairline in `border`.
- Lay the grid over the finished drawing before showing it. An edge that runs between two grid lines means the unit or the shape is
  wrong.
- A shape that points somewhere moves half a unit towards its tip. Centred by numbers, it looks too far back.
- At most one off-white part. The rest uses colours from `DESIGN.md`.
- Three tones have to stay apart: tile, main shape and bright detail, each 3 to 1 against the next. `#7a7a86` is the grey in the middle
  (4 to 1 and 3.7 to 1). `border-strong` looks switched off on a taskbar, and `wordmark` swallows an off-white dot.
- A bright dot is one and a half lines wide and sits on the line, like the handle on a progress bar. Inside the line it disappears, at
  the same width it looks stuck on, and with a gap above it an n turns into "r.".

## Small sizes are drawn, not scaled

Windows shows 16, 24 and 32 px far more often than 256. Put 16, 20, 24, 30, 32, 36, 40, 48, 60, 64, 72, 80, 96 and 256 into the `.ico`
(the sizes of the title bar and the taskbar at every screen scaling), each drawn on whole pixels.

- The unit is a whole number of pixels, and the mark fills a little more of the tile than at full size: for a mark 4 units wide that is
  3 px at 16, 4 at 24, 5 at 32, 7 at 48 and 9 at 64. Parts that no longer fit are left out, never drawn thinner.
- Up to 40 px the tile's hairline is `border-strong`, or the tile melts into a dark taskbar. It stays 1 real pixel at every size.
- Up to 32 px the line is `#85858f`, the lightest grey that keeps 3 to 1 to the dot. The dot sticks out by the same whole pixels on both
  sides (at 16 px only inwards, so it stays clear of the hairline).
- Zoom in by a whole number to check. Blurred edges mean a coordinate is off the pixel grid.

## One colour

Every mark also needs a version in plain black and plain white. Where two parts only differ by shade, the brighter one becomes a
hole. A dot wider than its line needs nothing.

## Check before showing

- On a dark and a light taskbar at 24 px, next to ordinary Windows icons.
- Next to the closest competing apps. Name and icon together must not read as theirs.
- Beside the wordmark, and in the website header at 38 px.
- Before it becomes final: a comparison by picture with the public logo sets (Simple Icons, Arcticons, Dashboard Icons) and by eye with
  the closest hits. Uploading an unpublished mark to a search site needs the owner's yes.
- A fresh look: a subagent that is told nothing sees the icon and says what it reads, what it resembles and what looks wrong. For a
  choice between variants, two of them rank unlabelled pictures. They found three flaws the author had stopped seeing.
- No "Silo" and nothing that looks like a server's own logo (rule 7 in `CLAUDE.md`).

## Where an icon lives

Change all of them together:

- `apps/native/granary.ico`: the program and the installer
- `apps/native/ui/granary.png`: the window icon
- `site/public/icon.svg`: website, docs and README
- `site/public/og.jpg`: the picture shown with shared links

## SVG traps

- Blur in dark tones shows steps. Put `color-interpolation-filters="sRGB"` on the filter.
- Several inline SVGs on one page share their ids. Give every copy its own, or gradients and masks come from the wrong icon.
