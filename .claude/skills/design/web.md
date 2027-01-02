# Website and README

Read `site/AGENTS.md` before touching `site/`: its Next.js is newer than the one you know.

## Look

The front page is one line, drawn by the dot of the icon while the reader scrolls. It starts as the n, runs through every
section and ends as the download button.

- The greys are the app's. Colour comes from film artwork only.
- The dot and the download button are the bright parts. Everything else is a text link.
- What sets nuaro apart comes first: TV mode, Xbox controller, speed and small size. Details such as bad connections belong in
  the docs.
- Few, large headings in sentence case. Short text in a narrow column, with room around it.
- Show the real app. A screenshot says more than a feature card with an icon.

## The line

- `site/app/landing.css` holds the look and all motion, as CSS scroll animations without a library. `one-line.tsx` only measures
  where the line has to go.
- Every section draws its own piece and reaches 1px past its ends, otherwise a dark seam shows between two pieces.
- The Motion switch sets `data-motion` on `html`. Without motion the line is fully drawn and every picture is lit, so the page has to
  be complete in that state too. It starts off when Windows has animations turned off.
- A rule with two animations needs `animation-duration: auto`. The CSS build writes `0s` otherwise, and the element disappears in the
  built page while the dev server shows it.

## Words

- Plain sentences that say what the app does. Run new text through a humanizer or unslop skill.
- README and website home page say the same things in the same order. Change both together.
- A number needs its conditions beside it: machine, date, and what differed between the apps. The front page compares the open app;
  figures from playing a film stay in the docs, where there is room to explain them.
- No ratings, user quotes or claims without a source in the repo. "Compatible with Silo" stays as it is.

## Pictures

- Only made-up titles and generated artwork. Never the owner's library, server or account.
- The pictures come from the real app code: `py scripts/gen-mock-art.py target/site-art`, then `node scripts/site-screens.mjs`.
  Render them again when a screen they show has changed.
- Every picture has alt text that says what is on it, and width and height set.

## Check before pushing

- Widths 1440, 768 and 375 px, with nothing cut off and no sideways scrolling.
- The front page with motion on and off, slowly from top to bottom: no gap in the line, no text under the dot.
- Keyboard focus visible on every control.
- `pnpm typecheck` and `pnpm build` in `site/`.
- README on GitHub in light and dark.
- A push to `main` that changes `site/` publishes the website. Look at the live page afterwards.
