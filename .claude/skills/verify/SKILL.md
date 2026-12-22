---
name: verify
description: Run Granary's full local check suite (cargo fmt --check, clippy -D warnings, cargo test, release tag tests, licenses, secret scan). Use to reproduce a CI failure locally or when the owner asks; CI runs it after every push, so don't run it after each fix.
---

# verify

From the repo root (Windows PowerShell 5.1 or pwsh 7):

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/verify.ps1            # normal
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/verify.ps1 -Install   # fresh clone / after lockfile change
```

- Each step prints `==> <name> : <command>` and `<== <command> -> exit <code>`; a summary table follows.
- Exit 0 and `VERIFY OK` = green. Any non-zero step → `VERIFY FAILED: <steps>` and exit 1.
- The script calls `scripts/fetch-libmpv.ps1` first (idempotent); pass `-SkipFetch` if `vendor-bin/libmpv` is
  already prepared (CI does this after its cache step).
- CI (`.github/workflows/ci.yml`) runs the same script: `scripts/verify.ps1 -Install -SkipFetch`.

When reporting the result, say whether it passed and name any step that failed.

Common fixes:
- `rustfmt` failed → `cargo fmt --all`.
- `clippy` lint drift → toolchain is pinned in `rust-toolchain.toml`; fix the code, do not allow the lint globally.
