// Release tags for the update feeds: vX.Y.Z and vX.Y.Z-<pre> (e.g. v2.0.0-beta.3), ordered as semver.
// -dev builds are manual workflow runs, never offered as updates.

/** Parsed tag, or undefined when it is not a release tag. */
export function parseTag(tag) {
  const m = /^v(\d+)\.(\d+)\.(\d+)(?:-([0-9A-Za-z.-]+))?$/.exec(tag);
  if (!m || /(^|[.-])dev([.-]|$)/.test(m[4] ?? "")) return undefined;
  return { core: m.slice(1, 4).map(Number), pre: m[4]?.split(".") ?? [] };
}

/** Negative when a is older than b (semver precedence). */
export function compareTags(a, b) {
  for (let i = 0; i < 3; i++) {
    if (a.core[i] !== b.core[i]) return a.core[i] - b.core[i];
  }
  // A release ranks above its pre-releases.
  if (!a.pre.length || !b.pre.length) return b.pre.length - a.pre.length;
  for (let i = 0; i < Math.min(a.pre.length, b.pre.length); i++) {
    const [x, y] = [a.pre[i], b.pre[i]];
    if (x === y) continue;
    const [nx, ny] = [/^\d+$/.test(x), /^\d+$/.test(y)];
    if (nx && ny) return Number(x) - Number(y);
    if (nx !== ny) return nx ? -1 : 1;
    return x < y ? -1 : 1;
  }
  return a.pre.length - b.pre.length;
}
