// Generate THIRD_PARTY_LICENSES.txt: the full licence texts of everything shipped in the installer (phase-9 review
// H1). Sources:
//   - libmpv / FFmpeg (GPL-3.0-or-later build): licenses/GPL-3.0.txt (verbatim FSF text);
//   - Rust crates linked into the Windows binary: `cargo metadata` for x86_64-pc-windows-msvc, normal dependencies
//     reachable from the `granary-native` package (build-only, dev-only and proc-macro crates are not shipped);
//   - Skia (C++, inside skia-bindings) and the Boost licence, whose crates are published without a licence file;
//   - Plus Jakarta Sans and Lucide artwork embedded in Slint.
// Licence files are read from each package's published sources. Identical texts are printed once with every package
// that uses them. Usage: node scripts/gen-licenses.mjs [--check]   (--check exits 1 when the file is out of date).
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, readFileSync, readdirSync, statSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const out = join(root, "THIRD_PARTY_LICENSES.txt");
const check = process.argv.includes("--check");
const LICENSE_FILE = /^(licen[cs]e|copying|notice|unlicense)([-._].*)?$/i;
const norm = (t) => t.replace(/\r\n?/g, "\n").replace(/[ \t]+$/gm, "").trim();

function licenseFiles(dir, extra) {
  const names = existsSync(dir) ? readdirSync(dir).filter((n) => LICENSE_FILE.test(n)) : [];
  if (extra && !names.includes(extra) && existsSync(join(dir, extra))) names.push(extra);
  return names
    .filter((n) => statSync(join(dir, n)).isFile())
    .sort()
    .map((n) => ({ name: n, text: norm(readFileSync(join(dir, n), "utf8")) }))
    .filter((f) => f.text.length > 0);
}

// ---- Rust ----
function rustPackages() {
  const meta = JSON.parse(
    execFileSync(
      "cargo",
      ["metadata", "--format-version", "1", "--locked", "--filter-platform", "x86_64-pc-windows-msvc"],
      { cwd: root, encoding: "utf8", maxBuffer: 256 * 1024 * 1024 },
    ),
  );
  const pkgs = new Map(meta.packages.map((p) => [p.id, p]));
  const nodes = new Map(meta.resolve.nodes.map((n) => [n.id, n]));
  const members = new Set(meta.workspace_members);
  const start = meta.packages.find((p) => p.name === "granary-native" && members.has(p.id));
  if (!start) throw new Error("package granary-native not found");
  const seen = new Set();
  const stack = [start.id];
  while (stack.length) {
    const id = stack.pop();
    if (seen.has(id)) continue;
    seen.add(id);
    for (const d of nodes.get(id)?.deps ?? []) {
      if (d.dep_kinds.some((k) => k.kind === null)) stack.push(d.pkg);
    }
  }
  return [...seen]
    .map((id) => pkgs.get(id))
    .filter((p) => !members.has(p.id))
    .filter((p) => !p.targets.every((t) => t.kind.includes("proc-macro")))
    .map((p) => ({
      label: `${p.name} ${p.version}`,
      license: p.license ?? (p.license_file ? `see ${p.license_file}` : "unspecified"),
      repo: p.repository ?? "",
      files: licenseFiles(dirname(p.manifest_path), p.license_file ?? undefined),
    }));
}

function section(title, packages) {
  const byText = new Map();
  const missing = [];
  for (const p of packages) {
    if (p.files.length === 0) {
      missing.push(p);
      continue;
    }
    for (const f of p.files) {
      const key = createHash("sha256").update(f.text).digest("hex");
      const entry = byText.get(key) ?? { text: f.text, users: new Set() };
      entry.users.add(`${p.label} (${p.license}; ${f.name})`);
      byText.set(key, entry);
    }
  }
  const lines = [`${"=".repeat(100)}`, title, `${"=".repeat(100)}`, ""];
  const entries = [...byText.values()]
    .map((e) => ({ text: e.text, users: [...e.users].sort() }))
    .sort((a, b) => a.users[0].localeCompare(b.users[0]));
  for (const e of entries) {
    lines.push("Used by:", ...e.users.map((u) => `  - ${u}`), "", e.text, "", "-".repeat(100), "");
  }
  if (missing.length) {
    lines.push("Published without a licence file (licence by SPDX expression; text above or in the named source):");
    for (const p of missing.sort((a, b) => a.label.localeCompare(b.label))) {
      lines.push(`  - ${p.label}: ${p.license}${p.repo ? ` (${p.repo})` : ""}`);
    }
    lines.push("");
  }
  return lines;
}

const rust = rustPackages();
const bundled = (list) => list.map(([label, license]) => ({
  label, license, files: [{ name: label + ".txt", text: norm(readFileSync(join(root, "licenses", label + ".txt"), "utf8")) }],
}));
const assets = bundled([["Plus-Jakarta-Sans", "OFL-1.1"], ["Lucide", "ISC / MIT"]]);
const native = bundled([["Skia", "BSD-3-Clause"], ["BSL-1.0", "clipboard-win"]]);
const gpl = norm(readFileSync(join(root, "licenses", "GPL-3.0.txt"), "utf8"));
const lgpl = norm(readFileSync(join(root, "licenses", "LGPL-2.1.txt"), "utf8"));
const text = [
  "Granary third-party licences",
  "",
  "Granary itself is licensed under the GNU Affero General Public License v3.0 or later (LICENSE.txt). This file",
  "contains the licence texts of the third-party components shipped with it; THIRD_PARTY_NOTICES.md lists versions",
  "and source links. Generated by scripts/gen-licenses.mjs; do not edit by hand.",
  "",
  `${"=".repeat(100)}`,
  "GNU General Public License version 3: libmpv-2.dll (mpv, FFmpeg and the libraries linked into it) and Slint",
  `${"=".repeat(100)}`,
  "",
  "This build of libmpv is configured with --enable-gpl --enable-version3 and is distributed under the GNU General",
  "Public License version 3 (or later). Slint (Copyright (c) SixtyFPS GmbH) is used under its GPL-3.0-only option.",
  "Corresponding source: see THIRD_PARTY_NOTICES.md.",
  "",
  gpl,
  "",
  `${"=".repeat(100)}`,
  "GNU Lesser General Public License version 2.1 (referenced by LGPL-2.1 components below, e.g. libmpv2-sys)",
  `${"=".repeat(100)}`,
  "",
  lgpl,
  "",
  ...section(`Rust crates linked into granary.exe (${rust.length})`, rust),
  ...section("Skia and the Boost Software License (clipboard-win), linked into granary.exe", native),
  ...section("Fonts and icons embedded in Granary", assets),
].join("\n") + "\n";

if (check) {
  const current = existsSync(out) ? readFileSync(out, "utf8").replace(/\r\n/g, "\n") : "";
  if (current !== text) {
    console.error("THIRD_PARTY_LICENSES.txt is out of date; run: node scripts/gen-licenses.mjs");
    process.exit(1);
  }
  console.log(`THIRD_PARTY_LICENSES.txt is current (${rust.length} crates, ${assets.length} UI assets)`);
} else {
  writeFileSync(out, text);
  console.log(`wrote THIRD_PARTY_LICENSES.txt (${rust.length} crates, ${assets.length} UI assets, ${text.length} bytes)`);
}
