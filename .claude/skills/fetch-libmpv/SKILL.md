---
name: fetch-libmpv
description: Download the pinned libmpv dev build, verify its SHA-256 and extract it to vendor-bin/libmpv (with a generated MSVC mpv.lib). Use before any build that links libmpv, or when bumping the libmpv pin.
---

# fetch-libmpv

Run from the repo root (Windows PowerShell 5.1 or pwsh 7):

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/fetch-libmpv.ps1          # idempotent
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/fetch-libmpv.ps1 -Force   # re-download
```

Result: `vendor-bin/libmpv/{libmpv-2.dll, mpv.lib, mpv.def, include/mpv/*.h, .pinned}`. Exit 0 = ready.

## Bumping the pin
1. `curl -s "https://api.github.com/repos/shinchiro/mpv-winbuild-cmake/releases?per_page=1"` — pick the
   `mpv-dev-x86_64-<date>-git-<sha>.7z` asset (the baseline build, not `-v3`: ADR-0005 amendment 3); copy its `digest` (sha256) and `size`.
2. Edit `scripts/libmpv.pin.json` (tag, asset, size, sha256, mpv_commit, mirror_release) and upload the archive to the
   public release `libmpv-source-<date>`; shinchiro deletes releases after about 30 days.
3. Run the script with `-Force`, then update `THIRD_PARTY_NOTICES.md` (mpv/FFmpeg versions: run the app and read
   `mpv-version` / `ffmpeg-version` from the log).
4. Update `scripts/libmpv-sources.json` to the same build (the release tag tests compare both) so its sources are published.
5. The CI cache key covers the pin and the script, so CI refetches automatically.
