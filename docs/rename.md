# Renaming Granary to nuaro

Written nuaro, lowercase, also at the start of a sentence. Reason: another app for the same server used the old name first
([issue 4](https://github.com/mrghxst/granary-desktop/issues/4)). The name and icon
have been public on the website and in the source since 2 January 2027. The address nuaro.app is registered.

## Done

Name and icon in the app, the German texts, file properties, the installer's own texts, website, docs, README and comments. The window title and its
lookup in `single.rs` changed together. 4.0.0 will be the first release with them.

## Has to change together, in 4.0.0

Changing one of these alone loses a user's settings or sign-in, or stops their updates.

| What | Where | What it needs |
|---|---|---|
| Data folders `%APPDATA%\Granary`, `%LOCALAPPDATA%\Granary` | `paths.rs` `APP_DIR`, `hooks.nsh`, docs | Move our own files at the first start. The program itself also lives in the local folder. |
| Sign-ins in Windows Credential Manager | `credentials.rs` `SERVICE`, `seekr.rs` | Copy each entry, then remove the old one |
| Update file name `Granary_<version>_x64-setup.exe` | `update.rs` (3.x only accepts this name), `tauri.conf.json`, `release.yml`, docs, README | The release that renames has to carry the old file name once |
| Update address `mrghxst.github.io/granary-desktop/updates/latest.json` | `update.rs` `ENDPOINT`, `pages.yml` | GitHub redirects a renamed repository but not its Pages address: the old address has to keep answering |
| Program name, shortcuts, uninstall entry, `HKCU\Software\Granary contributors` | `tauri.conf.json`, `windows/`, `install-test.ps1`, `granary.rc`, `granary.manifest` | The installer finds and replaces the old entry |
| One app at a time, video window class | `single.rs` mutex, `video.rs` `GranaryVideo` | Change with the program name |
| User agent `Granary/<version>` | `api.rs`, `commands.rs`, `seekr.rs`, `update.rs` | Nothing; mention it in the changelog for people who filter by it |
| `GRANARY_*` variables, crate and file names (`granary-native`, `granary.ico`, `granary.png`) | whole repository | Only developers see them |
| Repository, website address, badges and links | GitHub, `site/lib/site.ts`, README | Owner. Never create a new repository under the old name, it would break the redirect |
| Issue 4 | GitHub | Close it once the release is out |
