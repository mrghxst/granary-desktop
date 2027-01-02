---
name: design
description: Design standards for everything people look at in this project. Use when making or changing an app screen, the icon or logo, the website, the README, or screenshots and release pictures.
---

# design

[`DESIGN.md`](../../../DESIGN.md) holds the app's colours, type, spacing and motion. [`PRODUCT.md`](../../../PRODUCT.md) holds
the users and the voice. This skill holds the taste behind them and the way to work. Then read the file for the job:

- Icon, logo or any small mark: [`icons.md`](icons.md)
- Website, README, screenshots: [`web.md`](web.md)

## The look: quiet

The model is Dieter Rams' work for Braun: a plain dark body with one small thing that catches the eye.

1. **One bright detail.** Each surface has one off-white element (`primary`): the Play button, the dot on a mark. The rest is
   dark and grey. That one detail is where the "bit of fancy" goes.
2. **Flat with hairlines.** Surfaces are plain fills with a 1px border. Depth, glow and texture come from film artwork.
3. **One measure.** Pick a module and build line, gap, radius and step from it. Things that look equal are equal.
4. **Colour means something.** It is artwork or a status from `DESIGN.md`. Everything else is neutral.
5. **Shape first.** A design has to work in one colour and at its smallest size before shades are added.
6. **One family.** Put the new thing beside a real screenshot of the app. If it speaks another language it is wrong, even when it
   is prettier on its own.

What the owner has said so far: liked lowercase wordmarks, mostly dark marks, a letter built from one line, rows of lines.
Turned down yellow and warm light, glow, a milled 3D look ("a bit too fancy for the rest of the app"), and a dot bigger than its
line ("wouldn't be Dieter Rams approved"). Finds a plain play triangle too ordinary.

## How to work

1. **Look first.** Open the real surface as it ships today, at full size. Done when you can name the parts the change has to match.
2. **Study, for a new look.** Look at two or three real references and write down the rules behind them. Take the rules and leave
   the look, and check that the result is not close to someone else's mark or screen.
3. **Go wide.** Put about ten rough ideas on one sheet. Keep the two to four that need no explanation.
4. **Refine.** Tune weight, spacing and tone until no part can be removed. Ask what makes each part that size; "it looked right"
   means the module is missing. When a fix adds a second size or a second idea, go back to the version before it first.
5. **Look at the result** in every size, theme and place it ships in, and zoom in on the edges. State
   (on, chosen, off) has to show by shape or position too: in half the themes two colours are equally bright. Fix what you see and look again.
   Done when a fresh look finds nothing.
6. **Show it.** Before and after side by side, in its real place, with your pick and the reason. The owner chooses before a new
   look goes into the app or the website.

Unpublished names, logos and drafts go into `brand-drafts/`, which git ignores. This repository is public.

## Rendering

A page or SVG sheet, through Edge (Git Bash, full `C:/` paths, the height has to cover the whole page):

```bash
"/c/Program Files (x86)/Microsoft/Edge/Application/msedge.exe" --headless=new --hide-scrollbars --allow-file-access-from-files \
  --force-device-scale-factor=2 --window-size=1600,2000 --screenshot="C:/full/path/out.png" "file:///C:/full/path/page.html"
```

App screens, without a server or the owner's data, as PNG files under `target/`:

```powershell
cargo test --locked -p granary-native native_page_snapshots -- --ignored
```

Mock mode in the running app uses the real `%APPDATA%\Granary`. Point `APPDATA` and `LOCALAPPDATA` at a temporary folder first.
