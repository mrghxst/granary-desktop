# Website and README

Read `site/AGENTS.md` before touching `site/`: its Next.js is newer than the one you know.

## Look

- Film artwork carries the colour and the mood. Around it the page is near black, with off-white text and hairlines.
- One filled button per screen: the download. Everything else is a text link.
- One accent, `--focus-accent` in `site/app/global.css`, for focus, hover and our own bar in a chart.
- Few, large headings in sentence case. Short text in a narrow column, with room around it.
- Show the real app. A screenshot says more than a feature card with an icon.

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
- Keyboard focus visible on every control, and the page calm with reduced motion on.
- `pnpm typecheck` and `pnpm build` in `site/`.
- README on GitHub in light and dark.
- A push to `main` that changes `site/` publishes the website. Look at the live page afterwards.
