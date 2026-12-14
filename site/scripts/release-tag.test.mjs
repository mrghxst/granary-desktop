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
  assert.equal(parseTag("libmpv-source-2026-01-01"), undefined);
  assert.deepEqual(parseTag("v2.0.0").pre, []);
});
