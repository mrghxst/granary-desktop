# Security review

Scope: Granary 3 (native Slint client), reviewed on 2026-12-22. The review of the retired WebView client (0.1) is in the
Git history.

Sources of risk:

- **The Silo server and anything it returns:** metadata, artwork references, stream plans, socket events, books.
- **The network path to it:** the LAN, the internet or a proxy.
- **Other local processes and web pages:** they can reach loopback ports.
- **Third parties:** Seekr.tv and YouTube when the user uses them, and GitHub for updates.

Goals: credentials reach only the server they belong to; logs never contain secrets; nothing a server or a book contains can
run code, read files or reach other hosts with credentials; display changes are always undone (ADR-0006).

## Credentials (ADR-0004)

- The refresh token and the Seekr key are kept in Windows Credential Manager. Access and profile tokens stay in memory, and
  a profile PIN is asked again after a restart.
- Bearer and profile headers go only to the configured server's origin. The API client follows no redirects.
- TLS uses rustls with the Windows certificate store. A plain `http://` server is marked as unencrypted before it is added
  and in the server list.
- A session that ends elsewhere stops playback and asks for a new sign-in. Answers that arrive after a change of account or
  profile are dropped, so they are never shown or saved for the wrong person.

## Logs (`redact.rs`)

- Every log line passes through `RedactingWriter`. It masks tokens, passwords, PINs, signatures, tickets and API keys in
  `key=value`, JSON, Debug and percent-encoded form, bearer credentials, bare JWTs and relay route tokens.
- The log view and "Export logs" redact again.

## Content from the server

- **Text** is drawn by Slint. There is no HTML engine, script or style evaluation anywhere in the app.
- **JSON** answers are limited to 64 MiB, images to 16 MiB, theme music to 32 MiB and books to 512 MiB.
- **Artwork** is fetched without credentials from other hosts, which must use https and must not be loopback, private or
  link-local addresses. Only raster formats are decoded.
- **Books** (`books.rs`, `reader.rs`, `pdf.rs`): archives have limits on entries and unpacked size and are never written to
  disk. An EPUB chapter is turned into plain text blocks; scripts, forms and remote references do nothing, and links
  work only inside the book. PDFs are drawn by Windows' own renderer.
- **Links** opened in the browser are a fixed list plus YouTube trailers, whose URL is built from a checked video ID.

## Playback

- mpv opens only the loopback relay (ADR-0008). The relay binds `127.0.0.1`, checks `Host`, answers GET and HEAD for
  unguessable 128-bit routes, forwards a fixed set of headers and drops its routes when playback stops.
- libmpv runs with `config`, `ytdl`, `load-scripts`, `osc` and default key bindings off. These options are applied after
  the user's own `mpv.conf`, which is trusted because it belongs to the person running the app. Such a file can load a
  script it names itself (`script=`); Granary never writes one, and the file can be switched off in Settings.
- Settings shows what that file sets by loading it into mpv handles without a window, scripts, pipes, log or
  statistics files. The log has the names of its options, never their values, and hides user names and passwords in
  addresses.
- **Trailers** use YouTube directly and `yt-dlp` from `PATH` only if the user installed it. Video IDs are validated.
- **Seekr** is asked only when the user added a key. It receives a title's public database ID and its length.

## Updates (ADR-0015)

- The feed and the installer must come from GitHub over https; redirects to other hosts are refused.
- The installer runs only when its minisign signature matches the key built into the app and the signed file name matches the
  offered version, so an old installer cannot be passed off as a new one.
- The signing key is used only in the release job's signing step, with the Tauri CLI installed from the lockfile.
- The installer is not code-signed (`docs/signing.md`), so SmartScreen warns. Each release has a SHA-256 file.

## Dependencies (2026-12-22)

- `cargo audit`: no known vulnerabilities after updating `serde_json` to 1.0.157 or later (RUSTSEC-2026-0649, 0650, 0659;
  0650 let a server's answer overflow the stack).
- Its warnings are for unmaintained crates. `zbus_names`, `zvariant` and `zvariant_derive` are Linux-only and not built for
  Windows. `bincode`, `chrono`, `pin-utils` and `ttf-parser` come from dependencies and wait for their updates.
- `pnpm audit` in the repository root and in `site/`: no known vulnerabilities.

## Accepted risks

| Risk | Why |
| --- | --- |
| Unsigned installer | No code-signing certificate; the checksum and the update signature cover integrity |
| Plain `http://` servers | Common on home networks; confirmed by the user first |
| A public name that resolves to a private address passes the artwork host check | The request carries no credentials and its answer is shown only if it is an image |
