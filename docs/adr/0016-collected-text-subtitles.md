# ADR-0016: Embedded text subtitles shown from lines collected in the relay

- Status: Accepted
- Date: 2026-12-07
- Inputs:
  - Owner report (2026-12-07): switching to another built-in subtitle language needs a skip and a wait before the
    lines are in sync, and causes more lag than a small text track should, mostly on files served from Usenet
    through segmnt.
  - mpv `demux/demux.c` (master, 2026-12-07): packets of streams that are not selected are dropped
    (`add_packet_locked`, `drop = !ds->selected`); selecting a stream calls `refresh_track` →
    `initiate_refresh_seek`, which clears the queues of **every** stream ("We need to re-read all packets anyway, so
    discard the buffered data") and seeks back. `player/loadfile.c` `reselect_demux_stream` starts a subtitle refresh
    10 s before the playback position. There is no option to keep packets of unselected streams.
  - mpv `player/sub.c` `get_all_attachments`: an added subtitle file gets the fonts attached to the main file.

## Context

- Direct play streams the original Matroska file through the loopback relay (ADR-0008). With a read-ahead of
  384 MiB to 1 GiB (ADR-0014), a subtitle switch in mpv throws all of it away and downloads it again from the
  server, which on a Usenet-backed file means fetching articles again. Until it is back, video starves (stutter) and
  the new line shows late. Our own seek to the current position after the switch (0.4.x) avoided mpv's 3 s
  buffer wait but not the download.
- Text subtitle tracks are tiny, and every one of their blocks already passes through the relay as mpv reads.

## Decision

- The playing stream's relay route wraps its source in `Tapped`: each GET response is also read by a
  `granary_player::subtap::TapReader`, a streaming Matroska parser that reads `Info`, `Tracks` and the blocks of
  text subtitle tracks (`S_TEXT/UTF8`, `S_TEXT/ASS`, `S_TEXT/SSA`, plain, zlib or header-stripped) and skips all
  other blocks by size. Lines go into a `SubTap` per file, with the stream time read so far. mpv gets the bytes
  unchanged.
- A switch to an embedded text track whose stream around the playback position was read is shown as a subtitle file
  built from the collected lines (`sub-add hex://… select`): mpv's embedded selection, its refresh and our seek do
  not happen. The file is renewed (added again, the old copy removed) when playback comes within 30 s of the end of
  what it covered, or leaves it after a seek, and new lines were read; at most every 2 s.
- Not collected, so mpv selects them as before: picture subtitles (PGS, DVD, DVB), WebVTT, encrypted or
  otherwise compressed tracks, a position the stream was not read around, and the subtitle chosen at start (nothing
  is buffered yet, so selecting it in mpv costs nothing).

## Consequences

- Switching between text subtitle languages needs no download and no seek; the line on screen shows at once
  (5 ms in the real-libmpv test).
- A line that started before the first cluster read by the current response may be missing until playback reaches
  the next one.
- Memory: at most 8 MiB of text per track, kept for the playing file only.
- A file that does not start at time 0 is assumed to be rare; collected times are in stream time, mpv's in playback
  time.

## Alternatives considered

- **Server-side extraction of the embedded track:** reads the whole file on the server (0.4.3 regression), which on
  segmnt downloads the whole film from Usenet.
- **A byte cache in the relay for mpv's re-read:** would have to hold the whole read-ahead a second time (up to
  1 GiB).
- **Selecting a second track with `secondary-sid`:** covers one extra track only and still refreshes on change.
