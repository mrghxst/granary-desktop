# ADR-0009: Seek-bar previews without server trickplay

- Status: Accepted
- Date: 2026-11-08
- Inputs: user request (0.2 list, item 8: "how the AIOStreams desktop app implemented ... preview images"); ADR-0002
  (in-process libmpv), ADR-0008 (loopback relay); `docs/research/silo-api.md` §9 (trickplay sheets, already used when
  the server has them).

## Context
- The seek bar already shows server trickplay tiles (`watch_trickplay`), but many libraries have no sheets generated,
  and then hovering the bar shows only a time.
- **How AIOStreams does it** (Viren070/AIOStreams, `packages/desktop/core/src/thumbnails.rs`, which uses the AGPL
  crates `aiostreams-container` / `aiostreams-thumbs` from github.com/AIOStreams/media @87dee2cc; read as data, no
  code copied): it reads the container index (MKV Cues, MP4 `stss`) over HTTP range requests, fetches only the
  keyframe packets near the hovered time, decodes them with a dynamically loaded libavcodec, tone-maps HDR to SDR,
  scales to a thumbnail and serves the JPEG to its web UI, with a per-file cache.
- Granary's libmpv build links FFmpeg statically, so there is no separate libavcodec DLL to load. Bundling a second
  FFmpeg (about 80–100 MB of DLLs) for this alone would almost double the installer.

## Decision
- A **second, headless libmpv handle** per previewed file (`granary_player::thumbs::Thumbnailer`): `vo=null`, no
  audio or subtitles, `pause=yes`, `hr-seek=no` (keyframe seeks), `hwdec=auto-copy`, no config or scripts. It opens
  the same loopback relay URL as the main player (ADR-0008), so no token reaches mpv, and only for direct play
  (`original_http`): seeking a transcode would start server work.
- Each preview: `seek <t> absolute+keyframes`, wait for `PLAYBACK_RESTART`, `screenshot-to-file <tmp>.jpg video`,
  read and delete the file. The video filter chain scales to 320 px wide; for PQ/HLG sources (`video-params/gamma`)
  it is `zscale` (linearise, BT.709 primaries) + `tonemap=hable` + `zscale` back to BT.709, all inside the preview
  handle. The main player's GPU pipeline is never touched.
- Host command `player_preview(seconds)` returns a JPEG data URL (CSP already allows `data:` images), caches 400
  frames per source (keyed by requested time), decodes one frame at a time, and remembers a source that failed to open so it is
  not retried on every hover. The overlay hook snaps hover positions to an interval of at
  least 30 s (about 120 frames per file for long ones, at most 2 min), waits 140 ms for the pointer to rest before
  asking, keeps one request in flight and always fetches the newest hover position next; while a frame loads it shows
  a decoded neighbour up to two intervals away. Revised 2026-11-08: the first version used 2 s buckets and asked on
  every bucket crossed, which on slow, high-latency remote sources meant many seeks and frames that arrived late or
  timed out on large files. Open and frame timeouts are now 20 s and 15 s.
- **Revision 2 (2026-11-08, 0.4.0): keyframe index first.** The seek-based previews still felt slow on large remote
  files: every spot was a seek in a multi-GB stream, so frames were coarse (30 s+) and late. Granary now follows the
  same idea as AIOStreams with its own implementation (no code or crate taken from it) and without a second FFmpeg:
  - `granary_player::mkv` parses the Matroska SeekHead, Info (timestamp scale), the first video TrackEntry (codec
    private data, colour transfer) and the video Cues with byte-range reads (`granary_player::range`: plain
    HTTP/1.1 `Range` requests to the loopback relay, or a local file), read in 256 KiB windows.
  - Each preview takes the cue at or before the hovered time, reads only that keyframe block (CueRelativePosition,
    or a bounded cluster scan), and wraps it in a minimal single-frame Matroska file (EBML header, Info, the original
    TrackEntry, one Cluster with one SimpleBlock). The headless handle `loadfile`s that local temp file
    (`keep-open=yes`), so the decode never touches the network or the playing stream. The previous temp file is
    deleted once mpv has moved on, the last one when the handle is dropped.
  - HDR is known from the track TransferCharacteristics (16 PQ, 18 HLG) before the first decode, and confirmed once
    from `video-params/gamma` for files without colour metadata.
  - The host caches frames per keyframe (`Thumbnailer::snap`) as well as per requested time, so hovering anywhere
    between two keyframes costs one fetch.
  - The overlay snaps to about 400 spots per file (2–10 s) and waits 60 ms for the pointer to rest.
  - Decoding is kept cheap so playback keeps priority: `vd-lavc-threads=2`, `vd-lavc-skiploopfilter=all`,
    `vd-lavc-fast`.
  - Files without Cues, laced blocks, and non-Matroska containers (MP4, AVI, ...) keep the seek mode above.
- **Revision 3 (2026-11-08, after 0.4.0): never wait on the hover.** On remote sources, the first byte of a cold range
  can take a second or more, so even one keyframe per spot left the tile empty for seconds. What others do:
  - Jellyfin, Plex, Netflix and YouTube pre-generate sprite sheets on the server. YouTube keeps several storyboard
    levels, coarse to fine, so something is always there (spec format as reverse-engineered by Invidious and others).
    Granary already uses server sheets when they exist.
  - Client-side generators on network files are known to be slow and heavy. mpv's thumbfast ships with `network=no`
    by default, and mpv_thumbnail_script recommends fewer thumbnails for remote files (`remote_thumbnail_count`).
  - Granary keeps the index reads but splits the work into three paths:
    - **Stand-in:** `player_preview_near` answers from the frame cache only (a separate lock from the decoder) with
      the nearest decoded keyframe. The overlay shows it at once, dimmed, if it is within a twelfth of the file.
    - **Exact:** `player_preview` fetches the hovered spot's keyframe as before. It goes ahead of everything else:
      the background fill yields while a hover request waits.
    - **Background fill:** `player_preview_warm` starts once per file, 4 s after the controls mount. Index mode only;
      seek mode would compete with playback. It decodes 12, then 48, then 120 evenly spread keyframes (at most 180
      fetches, minus those already cached), one at a time with a 300 ms pause. It runs only while the main player is
      playing or paused and not buffering, and stops when the source changes. Each frame is one keyframe, typically
      0.1–1.5 MB on 4K remuxes, so the fill costs well under 1 % of a remux and gives every hover a frame within a
      120th of the file.
  - Precision is not traded away: the exact keyframe still replaces the stand-in, usually within one range read.
  - The tile has a fixed 240 px width (trickplay tiles are scaled to it) and is clamped inside the bar, so it never
    shrinks at the right edge or leaves the screen at the left.
- **Revision 4 (2026-11-08, 0.4.2): decode in memory, in software, in parallel.** Measured per frame on the test
  media (local file, so network time is excluded), the decoder itself was the slow part: about 0.86 s for an HDR10
  2160p keyframe and 0.33 s for SDR 1080p. Broken down:
  - `hwdec=auto-copy` alone cost about 0.4 s per frame: a new D3D11 decoder is set up for every single-frame file,
    then the frame is copied back. The software decoder (`hwdec=no`) decodes one HEVC Main10 4K keyframe in about
    0.1 s. Thread count, `demuxer=mkv` and the HDR filter made little difference.
  - Each frame went through two temp files (the keyframe for mpv, then mpv's JPEG screenshot), each with its own
    open, write, read and delete.
  - The new pipeline:
    - Keyframes are served to mpv from memory through a custom protocol (`mpv_stream_cb_add_ro`, `granary-frame://`).
    - The frame comes back as pixels (`screenshot-raw`) and is encoded to JPEG in process (`jpeg-encoder`, quality
      78). Previews now write nothing to disk; the startup sweep of the old `granary-previews` folder stays for files
      older versions left behind.
    - Keyframe downloads run outside the decoder lock (`KeyframeFetcher`), so several hover requests fetch at once
      while one decodes. The overlay keeps up to three exact requests in flight; the spot under the pointer always
      goes next.
  - Result: about 0.12 s per frame for HDR10 2160p and 0.06 s for SDR 1080p (was 0.86 s and 0.33 s), plus the range
    read. On remote sources the range read is now most of the wait, and parallel fetches hide it for quick series of
    rests.
- **Revision 5 (2026-11-09, 0.4.3): newest request wins, frames are pushed.** Sweeping the bar still felt slow
  compared with the AIOStreams desktop app. We read its thumbnail code (AIOStreams/media @87dee2c). Its libmpv build
  ships shared FFmpeg libraries and decodes with libavcodec directly. Ours (shinchiro) exports no `av*` symbols, so
  decoding stays in mpv. Measured with `crates/player/tests/preview_bench.rs`, mpv costs 40–70 ms per 4K keyframe
  and about 20 ms per 1080p one, against about 20–40 ms for plain libavcodec. The decoder was therefore not why it
  felt slow. The causes were in the scheduling and the reads:
  - **Dimmed stand-ins.** A frame from elsewhere was drawn dimmed and desaturated until the exact one came, which
    looked like the colours "correcting". Stand-ins are now drawn as they are.
  - **Waiting for the pointer.** Nothing was asked until the pointer had rested for 60 ms.
  - **A queue of stale spots.** Requests waited up to three deep in the overlay, all of them for spots the pointer
    had already left.
  - **Several reads per keyframe.** Each keyframe took two or three sequential range requests: a 256 KB probe, then
    the rest of the block.

  The new design follows AIOStreams' session model:
  - One preview session per file, held by the host. Each new spot under the pointer replaces the previous request
    at once (`player_preview_want`); there is no queue.
  - Three fetch threads read keyframes, taking the wanted one first. One render thread decodes the wanted keyframe
    if it has arrived, else the most recently asked one.
  - Every decoded frame is pushed to the overlay (`player://preview`) when it answers a request newer than the
    frame on screen. During a sweep the tile therefore keeps following the pointer instead of waiting for the end.
  - Each keyframe is one range request, sized from the keyframes read so far: the 75th percentile × 1.4, between
    256 KiB and 8 MiB. A short read only fetches the missing tail.
  - The background fill of the grid starts 4 s after playback, pauses while the pointer moves, and takes at most one
    keyframe per 300 ms. Answers about an earlier file are dropped by generation.
- **Revision 6 (2026-11-09, 0.4.4): large files.** After 0.4.3, previews of small files were quick, but large ones
  stayed slow and unreliable. We compared the read path with AIOStreams' (`container/src/mkv.rs`, `http.rs`
  @87dee2c, read as data) and found three differences:
  - **Reading from the cluster start.** Our reader always started at the cluster, then reached the block at
    CueRelativePosition. In large remuxes audio blocks often come first, so the block can sit hundreds of KB to
    MBs in. Those bytes were downloaded for nothing. They were also counted as the keyframe's size, so the read size
    soon reached the 8 MiB cap. AIOStreams reads a near block (under 256 KiB in) with the cluster header and a far
    one at its own offset. Granary now does the same, and learns only the block's own size
    (`a_keyframe_deep_in_its_cluster_is_read_at_its_own_offset`).
  - **Stale decodes.** Keyframes fetched for spots the pointer has left were still decoded. Like AIOStreams' render
    thread, they are now dropped. Background-fill keyframes are kept.
  - **One shared connection.** The relay's media client allowed HTTP/2. Through an HTTPS proxy, the video stream,
    preview reads and subtitle downloads then shared one TCP connection and its flow-control window. Media requests
    are now HTTP/1.1, one connection each, as with mpv and AIOStreams' `ureq` agent.
  - The background fill also waits until the main player has 20 s buffered (`demuxer-cache-duration`), so it never
    takes bandwidth from a start or a seek.
- Server trickplay sheets win when they exist. Setting **Seek-bar previews** (Player, on by default) turns local
  previews off, for example on a metered remote connection.

- **Revision 7 (2026-11-11, after 0.4.6): 4K keyframes slice by slice.** Previews of 1080p files were quick, those
  of large 4K files still slow. The benchmark clip had hidden why: it is encoded by libx265, which writes one slice
  per picture with wavefronts, and FFmpeg decodes wavefront rows on several threads. Disc remuxes are different:
  several independent slices per picture (four on the clips looked at), no wavefronts, keyframes of 1 to 4 MB.
  FFmpeg decodes such slices one after the other whatever the thread count. Measured on a disc-like 2160p Main10
  clip (4 slices, 70 Mbit/s, `preview_bench.rs::preview_decode_slices`): 155 to 520 ms per keyframe in the preview
  handle, against 85 ms on the old clip; `vd-lavc-threads` made no difference.
  - `crates/player/src/hevc.rs` turns each slice of an HEVC keyframe into a picture of its own: a sequence parameter
    set with the slice's height (the conformance window kept where it applies) and a slice header marked as the
    first of its picture. Intra prediction never crosses a slice boundary and previews skip the in-loop filters, so
    the stacked strips are the picture. The idea is the one AIOStreams' thumbnailer uses; the code is written from
    the H.265 syntax tables (their repository is AGPL-3.0-only, Granary is AGPL-3.0-or-later).
  - `MkvIndex::strip_files` wraps each strip in a single-frame file with the track header's height adjusted;
    `StripPool` (`thumbs.rs`) decodes them on up to four more headless handles (half the cores, two to four) and the
    pictures are stacked before the JPEG is encoded. Same clip: 65 to 140 ms per keyframe (3.7 times faster on
    the 4 MB ones).
  - Guard rails: the first split keyframe of a file is also decoded whole, at the same time, and the two pictures are
    compared on a coarse grid; a mismatch or a failed strip turns the split off for that file. Tiles, wavefronts,
    dependent slices, slices that do not start at a CTB row, header-stripped tracks, non-square pixels and container
    cropping are never split.
  - The strip handles are created at the first split keyframe and closed with the session. A playing 4K remux can
    hold six preview handles (two decoders, four strip decoders); they idle unless a preview is being made.
  - The first read of a keyframe is sized from the file's average byte rate (a twelfth of a second, 256 KiB to
    2 MiB), so the first 4K keyframes take one request instead of two.
  - The stats overlay shows how previews are made for the playing file and what the last download and the last
    decode cost (`preview`, `preview-fetch`, `preview-decode`), to tell a slow link from a slow decode on a real
    server. The download time on a real remote link is still not measured here.
- **Revision 8 (2026-11-16, 0.4.8): ask the server for little.** On the owner's server (4K remux, 18 544
  keyframes, files on remote storage) previews still often did not appear under a resting pointer. Measured through
  the relay with a scripted pointer (`player_preview_want` over the WebView's debug port): decoding took 130 to
  330 ms and was never the limit. The time until the server answered a range request was: 0.02 to 0.7 s for one
  request alone, 2 to 5 s with three others in the air, and after ten requests within a second nothing for 20 s.
  Some requests failed outright. Two more causes were in the client: the controls hid after 2.5 s with the pointer
  resting on the bar, and requests handled out of order could move the wanted spot back.
  - `Sched::take_job` now paces the downloads: at most `SLOTS` (2) in the air, the keyframe under the pointer first;
    while another download is in the air a new spot waits `SETTLE` (120 ms), so a sweep asks only for where it
    stops; at most `BURST` (4) starts per 2 s; a request unanswered after `HEDGE` (1.2 s) gets a second one, after
    `PATIENCE` (8 s) it is given up and asked again; a failed hover keyframe is retried three times.
  - Downloads the pointer has left are given up when their slot is needed (`Cancel`, `HttpRange::with_cancel`). On
    Windows, shutting the socket down from another thread does not wake a blocked read, so the reader reads in
    100 ms turns and checks the flag between them.
  - A keyframe read ends as soon as the keyframe's block is complete (`RangeSource::read_at_until`), instead of
    reading the whole window sized from the byte rate.
  - The page numbers its requests (`seq`); an older request arriving late is ignored.
  - The background fill decodes a grid in three levels (12, 48, 144 spots), so a stand-in close to any spot is
    there once the file has played for a while.
  - The controls stay for 20 s while the pointer rests on the seek bar; the tile shows a thin line while the exact
    frame is loading.
  - Same benchmark after the change (ms until the exact frame, eight spots each): resting on far spots 0 to 3800,
    one 8800; steps of a few seconds 0 to 6500, one 14 900 and one not delivered; a sweep's end 530 to 6300. Before,
    sweeps often delivered nothing. What remains is the server's answer time for a cold part of the file; the
    client cannot shorten it, only avoid making it worse.
  - Tried on 2026-11-16 and not kept (same file and server, two benchmark runs each, about 150 keyframe requests
    per variant): connections kept open between requests with exact ranges read to the end (as AIOStreams' reader
    does), no giving up of downloads, no background fill, and all three together. A keyframe of this file is about
    700 KB. Alone in the air, the server started to answer after 0.3 to 0.7 s (median) and the body took another
    0.2 to 0.6 s, so about 1 s per keyframe, 2.4 to 5 s at the 90th percentile; with a second request in the air
    2 to 2.8 s. No variant moved these numbers beyond the spread between runs. The time is the server reading a
    far part of the file from its storage.
  - What does make previews immediate on such a server is the server's own trickplay (section "Trickplay" of
    `docs/research/silo-api.md`): it is generated per library when `trickplay_enabled` is on, which is off by
    default (`silo-server/docs/architecture/trickplay.md@749db96a`). Granary uses it whenever
    `trickplay_available` is true.
- **Revision 9 (2026-12-23, 3.6.0): as much as the server can take.** Previews of a 2 GB episode felt good, those of
  20 to 60 GB films did not. Benchmark: `preview_feel` in `preview.rs`, a scripted pointer through the real relay
  against sparse Matroska files on a server behind an emulated link (20 ms round trip, 250 Mbit/s). A jump took
  306 ms at 2 GB and 689 ms at 60 GB (median), a sweep showed 4 to 5 new pictures a second.
  - **The limits of revision 8 held everywhere.** They protect a server on slow remote storage, but a server that
    answers in 25 ms was asked just as little. `Sched::quick` now looks at the median time to the first byte of the
    last 8 requests. Up to 120 ms: three downloads at once, no wait and no limit for passed spots, no pause in the
    background fill. Above it, or as soon as one request waits longer: the limits of revision 8, with 6
    instead of 4 downloads started per 2 s (4 made the fifth quick jump wait). With the line at 400 ms, slow
    storage was asked for too much and the picture at the end of a sweep came later than before. A moving pointer
    waits for the next free slot rather than giving up downloads that are nearly done; once it rests, all others are
    given up. Four or five downloads brought nothing more.
  - **The page dropped pictures.** It only took the picture for its newest request, so a moving pointer showed
    none that arrived a moment later. It now takes each one that is closer to the pointer than the one shown.
  - **A new connection per keyframe.** Stopping a read at the keyframe's end closed the connection. A 1.4 MB range
    took 201 ms on a new connection and 71 ms on a kept one. A rest of up to 1 MiB is now read and dropped, which
    keeps it.
  - **Three decoders during a hover** instead of two. A 4K keyframe in one slice takes 230 to 430 ms on one core;
    five decoders were slower than three. Hardware decoding again did not pay (330 against 297 ms): each keyframe
    is a file of its own and sets the decoder up anew.
  - Pictures are 480 pixels wide instead of 320, at no measurable cost.
  - Result on the same link: a jump 96 ms at 2 GB and 180 to 310 ms at 60 GB, a sweep 26 and 7 to 9 new pictures a
    second. On a 900 Mbit/s link 96 ms at 60 GB: what remains is the download. On emulated slow storage (100 to 300 ms per answer, median of
    several cold starts), the longest jump went from about 1110 to 910 ms, the end of a sweep from about 800 to
    660 ms and a sweep from 3.8 to 4.6 pictures a second. Not compared side by side with another app.

## Consequences
- Measured on the dev machine (test media, mock server through the relay): open 0.24 s, a new frame 35–90 ms (SDR
  1080p to HDR10 2160p), cached 4 ms. Integration test `preview_frames_from_real_files` checks SDR and HDR against the
  pinned DLL.
- Extra traffic only while hovering: the index once (Cues are usually tens to hundreds of KiB), then one keyframe per
  new spot. Integration test `preview_frames_from_real_files` asserts index mode on the generated test media: open
  plus two frames each for SDR 1080p and HDR10 2160p in about 0.5 s.
- Dolby Vision profile 5 (no HDR10 base layer) is not reshaped by libavfilter, so its previews have wrong colours;
  profiles 7/8 use the HDR10 base and look right. Known issue, low impact (previews only).
- No new dependency or licence: the bundled libmpv/FFmpeg already provide everything (zscale/zimg is part of the
  pinned build).
