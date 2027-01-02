// Packs the Corresponding Source of the bundled libmpv build (ADR-0005 amendment, 2026-11-18): one .tar.gz per
// repository at the exact commit in scripts/libmpv-sources.json (sub-paths and submodules as the build used them),
// the release tarballs it downloads (hash-checked), the build recipe with its patches, the manifest and SHA256SUMS.
// usage: node scripts/libmpv-source.mjs <out-dir> [--only name,name]
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import {
  mkdirSync,
  readFileSync,
  rmSync,
  writeFileSync,
  copyFileSync,
  readdirSync,
} from "node:fs";
import { join, resolve } from "node:path";

const args = process.argv.slice(2);
const out = resolve(args[0] ?? "");
if (!args[0]) {
  console.error("usage: libmpv-source.mjs <out-dir> [--only a,b]");
  process.exit(2);
}
const only = args.includes("--only")
  ? new Set(args[args.indexOf("--only") + 1].split(","))
  : null;
const manifestPath = resolve("scripts/libmpv-sources.json");
const manifest = JSON.parse(readFileSync(manifestPath, "utf8"));
const work = join(out, ".work");
mkdirSync(work, { recursive: true });

const git = (cwd, ...a) =>
  execFileSync("git", a, { cwd, stdio: ["ignore", "pipe", "inherit"] })
    .toString()
    .trim();

/** Fetch one commit (shallow) and archive it, optionally only some paths, under a prefix. */
function archive(name, repo, commit, file, prefix, paths = []) {
  const dir = join(work, name);
  rmSync(dir, { recursive: true, force: true });
  mkdirSync(dir, { recursive: true });
  git(dir, "init", "-q", "--bare");
  git(dir, "fetch", "-q", "--depth", "1", repo, commit);
  if (git(dir, "rev-parse", "FETCH_HEAD") !== commit)
    throw new Error(`${name}: fetched commit differs`);
  git(
    dir,
    "archive",
    "--format=tar.gz",
    `--prefix=${prefix}`,
    "-o",
    join(out, file),
    commit,
    ...paths,
  );
  rmSync(dir, { recursive: true, force: true });
}

const wanted = (n) => !only || only.has(n);

/** Download a tarball, or take the copy from an earlier source release when its host is down. */
async function download(url, file) {
  const get = async (from, headers) => {
    const res = await fetch(from, { headers });
    if (!res.ok) throw new Error(`${from}: HTTP ${String(res.status)}`);
    return res;
  };
  try {
    return Buffer.from(await (await get(url)).arrayBuffer());
  } catch (e) {
    console.log(`  ${e.cause?.code ?? e.message}, looking for a published copy`);
    const token = process.env.GH_TOKEN;
    const releases = await get(
      "https://api.github.com/repos/mrghxst/granary-desktop/releases?per_page=100",
      token ? { authorization: `Bearer ${token}` } : {},
    );
    const copy = (await releases.json())
      .filter((r) => r.tag_name.startsWith("libmpv-source-"))
      .flatMap((r) => r.assets)
      .find((a) => a.name === file);
    if (!copy) throw e;
    return Buffer.from(
      await (await get(copy.browser_download_url)).arrayBuffer(),
    );
  }
}

for (const p of manifest.packages) {
  if (!wanted(p.name)) continue;
  const short = p.commit.slice(0, 12);
  console.log(`${p.name} ${short}`);
  archive(
    p.name,
    p.repo,
    p.commit,
    `${p.name}-${short}.tar.gz`,
    `${p.name}-${short}/`,
    p.paths ?? [],
  );
  for (const s of p.submodules ?? []) {
    const sub = s.path.replaceAll("/", "_");
    archive(
      `${p.name}-${sub}`,
      s.repo,
      s.commit,
      `${p.name}-${short}-${sub}.tar.gz`,
      `${p.name}-${short}/${s.path}/`,
    );
  }
}

for (const t of manifest.tarballs) {
  if (!wanted(t.name)) continue;
  console.log(`${t.name} ${t.url}`);
  const file = decodeURIComponent(t.url.split("/").pop());
  const body = await download(t.url, file);
  const algo = t.sha256 ? "sha256" : "sha1";
  const got = createHash(algo).update(body).digest("hex");
  if (got !== (t.sha256 ?? t.sha1))
    throw new Error(`${t.name}: ${algo} mismatch`);
  writeFileSync(join(out, file), body);
}

if (wanted("recipe")) {
  const r = manifest.recipe;
  console.log(`recipe ${r.commit.slice(0, 12)}`);
  archive(
    "recipe",
    r.repo,
    r.commit,
    `mpv-winbuild-cmake-${r.commit.slice(0, 12)}.tar.gz`,
    "mpv-winbuild-cmake/",
  );
}

copyFileSync(manifestPath, join(out, "libmpv-sources.json"));
rmSync(work, { recursive: true, force: true });
const sums = readdirSync(out)
  .filter((f) => f !== "SHA256SUMS")
  .sort()
  .map(
    (f) =>
      `${createHash("sha256")
        .update(readFileSync(join(out, f)))
        .digest("hex")}  ${f}`,
  );
writeFileSync(join(out, "SHA256SUMS"), `${sums.join("\n")}\n`);
console.log(`${String(sums.length)} files in ${out}`);
