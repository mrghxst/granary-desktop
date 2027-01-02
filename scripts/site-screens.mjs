// From the repository root, generate the art first (Python with Pillow and NumPy):
// py scripts/gen-mock-art.py target/site-art
// node scripts/site-screens.mjs
import { execFileSync } from "node:child_process";
import { mkdirSync, readdirSync } from "node:fs";

const output = "site/public/screens";
mkdirSync(output, { recursive: true });
execFileSync(
  "cargo",
  [
    "test",
    "--locked",
    "-p",
    "granary-native",
    "website_screens",
    "--",
    "--ignored",
  ],
  { stdio: "inherit" },
);

function encode(name, ...args) {
  execFileSync(
    "ffmpeg",
    [
      "-v",
      "error",
      "-y",
      ...args,
      "-frames:v",
      "1",
      "-c:v",
      "libwebp",
      "-quality",
      "82",
      output + "/" + name + ".webp",
    ],
    { stdio: "inherit" },
  );
}
for (const name of [
  "home",
  "library",
  "detail",
  "audiobook",
  "book",
  "settings",
  "tv",
]) {
  encode(name, "-i", "target/site-shots/" + name + ".png");
}
for (const file of readdirSync("target/site-shots")) {
  if (file.startsWith("theme-"))
    encode(file.replace(".png", ""), "-i", "target/site-shots/" + file);
}
// Slint draws the transparent controls. The illustration stands in for the separate mpv video surface.
for (const name of ["player", "subtitles"]) {
  encode(
    name,
    "-i",
    "target/site-art/backdrop-m4.png",
    "-i",
    "target/site-shots/" + name + ".png",
    "-filter_complex",
    "[0]scale=2880:1620[frame];[frame][1]overlay=format=rgb",
  );
}
// The still behind the timeline previews on the front page.
encode("film", "-i", "target/site-art/backdrop-m4.png", "-vf", "scale=1600:-2");
