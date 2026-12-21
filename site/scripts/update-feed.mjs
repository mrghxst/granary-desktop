// Writes the in-app update feeds (ADR-0015): <out-file> gets the latest.json of the highest published vX.Y.Z release
// that has one, beta.json next to it the highest including vX.Y.Z-<pre> tags (the "Include beta versions" setting).
// Version tags determine the channel. Drafts and -dev builds never count.
// No release with a feed entry yet: that file is not written and installed apps simply find no update.
// usage: node site/scripts/update-feed.mjs <owner/repo> <out-file>
import { mkdir, writeFile } from "node:fs/promises";
import { dirname, join } from "node:path";
import { compareTags, parseTag } from "./release-tag.mjs";

const [repo, out] = process.argv.slice(2);
if (!repo || !out) {
  console.error("usage: update-feed.mjs <owner/repo> <out-file>");
  process.exit(2);
}

const headers = {
  Accept: "application/vnd.github+json",
  "User-Agent": "granary-pages",
};
if (process.env.GH_TOKEN)
  headers.Authorization = `Bearer ${process.env.GH_TOKEN}`;

const releases = [];
let url = `https://api.github.com/repos/${repo}/releases?per_page=100`;
while (url) {
  const res = await fetch(url, { headers });
  if (!res.ok) throw new Error(`releases: HTTP ${res.status}`);
  releases.push(...(await res.json()));
  url = res.headers.get("link")?.match(/<([^>]+)>;\s*rel="next"/)?.[1];
  if (url && new URL(url).origin !== "https://api.github.com")
    throw new Error("Unexpected releases pagination origin");
}

const candidates = releases
  .filter(
    (r) =>
      !r.draft &&
      parseTag(r.tag_name) &&
      r.assets.some((a) => a.name === "latest.json"),
  )
  .sort((a, b) => compareTags(parseTag(b.tag_name), parseTag(a.tag_name)));

const stable = candidates.find((r) => !parseTag(r.tag_name).pre.length);
const beta = candidates[0];
for (const [best, file] of [
  [stable, out],
  [beta, join(dirname(out), "beta.json")],
]) {
  if (best) await writeFeed(best, file);
  // No process.exit here: with fetch handles still open it trips a libuv assertion on Windows.
  else console.log(`no published release for ${file} yet; not written`);
}

async function writeFeed(best, out) {
  const asset = best.assets.find((a) => a.name === "latest.json");
  const feedRes = await fetch(asset.browser_download_url, {
    headers: { "User-Agent": "granary-pages" },
  });
  if (!feedRes.ok)
    throw new Error(
      `latest.json of ${best.tag_name}: HTTP ${String(feedRes.status)}`,
    );
  const feed = await feedRes.json();
  if (
    feed.version !== best.tag_name.slice(1) ||
    !feed.platforms?.["windows-x86_64"]?.signature
  ) {
    throw new Error(
      `latest.json of ${best.tag_name} is not a valid feed entry`,
    );
  }

  await mkdir(dirname(out), { recursive: true });
  await writeFile(out, `${JSON.stringify(feed, null, 2)}\n`);
  console.log(`update feed ${out}: ${best.tag_name}`);
}
