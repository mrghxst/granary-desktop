// node --test site/scripts/release-tag.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { compareTags, parseTag } from "./release-tag.mjs";

const older = (a, b) => compareTags(parseTag(a), parseTag(b)) < 0;

test("tags order as semver", () => {
  assert.ok(older("v2.0.0-beta.3", "v2.0.0-beta.4"));
  assert.ok(older("v2.0.0-beta.9", "v2.0.0-beta.10"));
  assert.ok(older("v2.0.0-beta.4", "v2.0.0"));
  assert.ok(older("v1.9.9", "v2.0.0-beta.1"));
  assert.ok(older("v0.9.0", "v0.10.0"));
});

test("dev builds and other tags are not releases", () => {
  assert.equal(parseTag("v2.0.0-dev"), undefined);
  assert.equal(parseTag("v3.2.0-beta.1-dev"), undefined);
  assert.equal(parseTag("libmpv-source-2026-01-01"), undefined);
  assert.deepEqual(parseTag("v2.0.0").pre, []);
});

test("the shipped libmpv and its published sources are the same build", async () => {
  const { readFile } = await import("node:fs/promises");
  const read = async (name) => JSON.parse(await readFile(new URL(`../../scripts/${name}`, import.meta.url), "utf8"));
  const pin = await read("libmpv.pin.json");
  const { libmpv } = await read("libmpv-sources.json");
  assert.deepEqual(libmpv, { asset: pin.asset, sha256: pin.sha256 });
});

test("stable feed survives 100 newer prereleases", async (t) => {
  const { mkdtemp, readFile, rm } = await import("node:fs/promises");
  const { tmpdir } = await import("node:os");
  const { join } = await import("node:path");
  const dir = await mkdtemp(join(tmpdir(), "granary-feed-"));
  const out = join(dir, "latest.json");
  const argv = process.argv;
  t.after(async () => {
    process.argv = argv;
    await rm(dir, { recursive: true, force: true });
  });
  process.argv = ["node", "update-feed", "owner/repo", out];
  const release = (version) => ({
    tag_name: "v" + version,
    assets: [{ name: "latest.json", browser_download_url: version }],
  });
  t.mock.method(globalThis, "fetch", async (url) => {
    if (url.endsWith("per_page=100"))
      return Response.json(
        Array.from({ length: 100 }, (_, i) => release("4.0.0-beta." + i)),
        { headers: { link: '<https://api.github.com/page2>; rel="next"' } },
      );
    if (url.endsWith("/page2")) return Response.json([release("3.1.0")]);
    return Response.json({
      version: url,
      platforms: { "windows-x86_64": { signature: "fixture" } },
    });
  });
  await import("./update-feed.mjs");
  assert.equal(JSON.parse(await readFile(out)).version, "3.1.0");
  assert.equal(JSON.parse(await readFile(join(dir, "beta.json"))).version, "4.0.0-beta.99");
});
