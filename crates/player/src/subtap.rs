//! Text subtitles collected from the Matroska bytes mpv already reads (the loopback relay passes every byte,
//! ADR-0008). Selecting another embedded track in mpv makes it throw its whole read-ahead away and download it
//! again (`initiate_refresh_seek` in mpv's `demux/demux.c`), which on a remote or Usenet-backed file means seconds
//! of waiting and a late, out-of-sync line. Instead the lines of every text track (SRT, ASS/SSA) are kept here as
//! the stream passes, and the player shows a chosen track as a small subtitle file built from them: no network,
//! no seek, nothing for mpv to refill.
//!
//! Only what that needs is parsed: `Info` (timestamp scale), `Tracks` (text subtitle tracks and their compression)
//! and the blocks of those tracks; video and audio blocks are skipped by size. Each HTTP response gets its own
//! [`TapReader`]; a response that starts mid-file is searched for the next cluster. Anything unexpected stops that
//! reader, never the stream.
use crate::mkv::{
    BLOCK, BLOCK_GROUP, CLUSTER, CLUSTER_TIMESTAMP, CODEC_ID, CODEC_PRIVATE, CONTENT_ENCODINGS, CUES, EBML, INFO,
    SEEK_HEAD, SEGMENT, SIMPLE_BLOCK, TIMESTAMP_SCALE, TRACK_ENTRY, TRACK_NUMBER, TRACK_TYPE, TRACKS, children, header,
    read_vint, uint,
};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::io::Read;
use std::sync::{Arc, Mutex, MutexGuard};

const SUBTITLE_TRACK: u64 = 0x11;
const BLOCK_DURATION: u32 = 0x9B;
const CONTENT_ENCODING: u32 = 0x6240;
const CONTENT_ENCODING_SCOPE: u32 = 0x5032;
const CONTENT_ENCODING_TYPE: u32 = 0x5033;
const CONTENT_COMPRESSION: u32 = 0x5034;
const CONTENT_COMP_ALGO: u32 = 0x4254;
const CONTENT_COMP_SETTINGS: u32 = 0x4255;
/// Other top-level elements, skipped by size.
const VOID: u32 = 0xEC;
const CRC32: u32 = 0xBF;
const CHAPTERS: u32 = 0x1043_A770;
const ATTACHMENTS: u32 = 0x1941_A469;
const TAGS: u32 = 0x1254_C367;

/// Largest `Info` or `Tracks` read whole (ASS headers with many styles stay far below).
const MAX_HEADER_ELEMENT: u64 = 4 << 20;
/// Largest block group or subtitle block read whole; bigger ones are video and skipped.
const MAX_GROUP: u64 = 256 << 10;
/// Bytes searched for a cluster in a response that starts mid-file (a seek preview's single block has none).
const MAX_SCAN: u64 = 16 << 20;
/// Text kept per track; a pathological karaoke track stops growing here.
const MAX_TRACK_TEXT: usize = 8 << 20;
/// A text block without a duration (rare; muxers write one) stays on screen this long.
const DEFAULT_DURATION_MS: i64 = 4000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextFormat {
    Srt,
    Ass,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Coding {
    Plain,
    Zlib,
    /// Header stripping: these bytes were removed from the start of every frame.
    Strip(Vec<u8>),
}

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Event {
    start: i64,
    /// ASS `ReadOrder` (0 for SRT): lines starting together keep the muxed order.
    order: i64,
    end: i64,
    /// ASS: `Layer`; SRT: empty.
    layer: String,
    text: String,
}

#[derive(Debug)]
struct Track {
    format: TextFormat,
    /// ASS: the script header up to and including the `[Events]` format line.
    header: String,
    coding: Coding,
    events: BTreeSet<Event>,
    text_bytes: usize,
    /// A line did not fit any more ([`MAX_TRACK_TEXT`]).
    full: bool,
    generation: u64,
}

#[derive(Debug, Default)]
struct Store {
    scale_ns: Option<u64>,
    tracks: HashMap<u64, Track>,
    /// Stream time read so far, in ms: sorted, non-overlapping.
    spans: Vec<(i64, i64)>,
}

/// The subtitle lines of one file, shared by all its relayed responses.
#[derive(Debug, Default)]
pub struct SubTap {
    store: Mutex<Store>,
}

/// A track as a subtitle file, and how much of the stream it covers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TapFile {
    pub bytes: Vec<u8>,
    pub format: TextFormat,
    pub generation: u64,
    pub from_ms: i64,
    pub until_ms: i64,
}

impl SubTap {
    pub fn new() -> Arc<Self> {
        Arc::default()
    }

    fn lock(&self) -> MutexGuard<'_, Store> {
        match self.store.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    /// A parser for one HTTP response of the file.
    pub fn reader(self: &Arc<Self>) -> TapReader {
        TapReader {
            tap: Arc::clone(self),
            stage: Stage::Start,
            buf: Vec::new(),
            skip: 0,
            pos: 0,
            scanned: 0,
            dead: false,
            cluster_end: None,
            cluster_ts: None,
            scale_ns: 1_000_000,
            text: HashSet::new(),
            span: None,
        }
    }

    /// Generation and read span around `at_ms` of text track `number` (the Matroska `TrackNumber`, mpv's
    /// `src-id`); `None` when the track is not a collected text track, has lost lines for its size, or that part of the
    /// stream was not read. The player then shows the track itself.
    pub fn coverage(&self, number: u64, at_ms: i64) -> Option<(u64, i64, i64)> {
        let s = self.lock();
        let t = s.tracks.get(&number).filter(|t| !t.full)?;
        let &(from, until) = s.spans.iter().find(|(a, b)| *a <= at_ms && at_ms <= *b)?;
        Some((t.generation, from, until))
    }

    /// Text track `number` as a subtitle file, when the stream around `at_ms` was read and it has a line.
    pub fn file(&self, number: u64, at_ms: i64) -> Option<TapFile> {
        let (generation, from_ms, until_ms) = self.coverage(number, at_ms)?;
        let s = self.lock();
        let t = s.tracks.get(&number)?;
        if t.events.is_empty() {
            return None;
        }
        let bytes = match t.format {
            TextFormat::Srt => srt(&t.events),
            TextFormat::Ass => ass(&t.header, &t.events),
        };
        Some(TapFile {
            bytes: bytes.into_bytes(),
            format: t.format,
            generation,
            from_ms,
            until_ms,
        })
    }

    fn set_tracks(&self, info_scale: Option<u64>, tracks: Vec<(u64, Track)>) {
        let mut s = self.lock();
        if let Some(scale) = info_scale.filter(|&v| v > 0) {
            s.scale_ns = Some(scale);
        }
        for (number, track) in tracks {
            // Read again after a reload: keep what was collected.
            s.tracks.entry(number).or_insert(track);
        }
    }

    fn add_span(&self, span: (i64, i64)) {
        let mut s = self.lock();
        s.spans.push(span);
        s.spans.sort_unstable();
        let mut merged: Vec<(i64, i64)> = Vec::with_capacity(s.spans.len());
        for &(a, b) in &s.spans {
            match merged.last_mut() {
                Some(last) if a <= last.1 => last.1 = last.1.max(b),
                _ => merged.push((a, b)),
            }
        }
        s.spans = merged;
    }

    fn add_line(&self, number: u64, start: i64, end: i64, frame: &[u8]) {
        let mut s = self.lock();
        let Some(t) = s.tracks.get_mut(&number) else { return };
        let Some(raw) = decode(&t.coding, frame) else { return };
        let line = String::from_utf8_lossy(&raw);
        let line = line.trim_end_matches(['\0', '\r', '\n']);
        if line.is_empty() {
            return;
        }
        let event = match t.format {
            TextFormat::Srt => Event {
                start,
                order: 0,
                end,
                layer: String::new(),
                text: line.to_owned(),
            },
            // ReadOrder, Layer, Style, Name, MarginL, MarginR, MarginV, Effect, Text.
            TextFormat::Ass => {
                let mut f = line.splitn(3, ',');
                let (Some(order), Some(layer), Some(rest)) = (f.next(), f.next(), f.next()) else {
                    return;
                };
                Event {
                    start,
                    order: order.trim().parse().unwrap_or(0),
                    end,
                    layer: layer.to_owned(),
                    text: rest.to_owned(),
                }
            }
        };
        let len = event.text.len();
        if t.text_bytes + len > MAX_TRACK_TEXT && !t.events.contains(&event) {
            t.full = true;
            return;
        }
        if t.events.insert(event) {
            t.text_bytes += len;
            t.generation += 1;
        }
    }
}

fn to_ms(units: i64, scale_ns: u64) -> i64 {
    i64::try_from(i128::from(units) * i128::from(scale_ns) / 1_000_000).unwrap_or(i64::MAX)
}

fn decode(coding: &Coding, data: &[u8]) -> Option<Vec<u8>> {
    match coding {
        Coding::Plain => Some(data.to_vec()),
        Coding::Strip(prefix) => Some([prefix.as_slice(), data].concat()),
        Coding::Zlib => {
            let mut out = Vec::new();
            flate2::read::ZlibDecoder::new(data)
                .take(MAX_GROUP * 16)
                .read_to_end(&mut out)
                .ok()?;
            Some(out)
        }
    }
}

/// `(frame coding, codec private coding)` of a track's `ContentEncodings`; `None` = not supported (encryption,
/// bzip2/LZO, several encodings).
fn encodings(p: &[u8]) -> Option<(Coding, Option<Coding>)> {
    let list: Vec<&[u8]> = children(p)
        .filter(|(id, ..)| *id == CONTENT_ENCODING)
        .map(|(_, e, _)| e)
        .collect();
    let enc = match list.as_slice() {
        [] => return Some((Coding::Plain, None)),
        [one] => *one,
        _ => return None,
    };
    let (mut scope, mut kind, mut algo, mut settings) = (1, 0, 0, Vec::new());
    for (id, v, _) in children(enc) {
        match id {
            CONTENT_ENCODING_SCOPE => scope = uint(v),
            CONTENT_ENCODING_TYPE => kind = uint(v),
            CONTENT_COMPRESSION => {
                for (cid, cv, _) in children(v) {
                    match cid {
                        CONTENT_COMP_ALGO => algo = uint(cv),
                        CONTENT_COMP_SETTINGS => settings = cv.to_vec(),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    if kind != 0 {
        return None;
    }
    let coding = match algo {
        0 => Coding::Zlib,
        3 => Coding::Strip(settings),
        _ => return None,
    };
    let frames = if scope & 1 != 0 { coding.clone() } else { Coding::Plain };
    Some((frames, (scope & 2 != 0).then_some(coding)))
}

fn text_track(entry: &[u8]) -> Option<(u64, Track)> {
    let (mut number, mut kind, mut codec, mut private) = (None, None, String::new(), &[][..]);
    let mut coding = Some((Coding::Plain, None));
    for (id, v, _) in children(entry) {
        match id {
            TRACK_NUMBER => number = Some(uint(v)),
            TRACK_TYPE => kind = Some(uint(v)),
            CODEC_ID => codec = String::from_utf8_lossy(v).trim_end_matches('\0').to_owned(),
            CODEC_PRIVATE => private = v,
            CONTENT_ENCODINGS => coding = encodings(v),
            _ => {}
        }
    }
    if kind != Some(SUBTITLE_TRACK) {
        return None;
    }
    let (format, ssa) = match codec.as_str() {
        "S_TEXT/UTF8" => (TextFormat::Srt, false),
        "S_TEXT/ASS" | "S_ASS" => (TextFormat::Ass, false),
        "S_TEXT/SSA" | "S_SSA" => (TextFormat::Ass, true),
        _ => return None,
    };
    let (frames, private_coding) = coding?;
    let private = match private_coding {
        Some(c) => decode(&c, private)?,
        None => private.to_vec(),
    };
    let mut head = String::new();
    if format == TextFormat::Ass {
        head = String::from_utf8_lossy(&private)
            .trim_end_matches(['\0', '\r', '\n', ' '])
            .to_owned();
        if !head.contains("[Events]") {
            let first = if ssa { "Marked" } else { "Layer" };
            head.push_str(&format!(
                "\r\n\r\n[Events]\r\nFormat: {first}, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text"
            ));
        }
    }
    Some((
        number?,
        Track {
            format,
            header: head,
            coding: frames,
            events: BTreeSet::new(),
            text_bytes: 0,
            full: false,
            generation: 0,
        },
    ))
}

fn srt(events: &BTreeSet<Event>) -> String {
    let t = |ms: i64| {
        let ms = ms.max(0);
        format!(
            "{:02}:{:02}:{:02},{:03}",
            ms / 3_600_000,
            ms / 60_000 % 60,
            ms / 1000 % 60,
            ms % 1000
        )
    };
    let mut out = String::new();
    for (i, e) in events.iter().enumerate() {
        out.push_str(&format!(
            "{}\r\n{} --> {}\r\n{}\r\n\r\n",
            i + 1,
            t(e.start),
            t(e.end),
            e.text
        ));
    }
    out
}

fn ass(head: &str, events: &BTreeSet<Event>) -> String {
    let t = |ms: i64| {
        let cs = ms.max(0).saturating_add(5) / 10;
        format!(
            "{}:{:02}:{:02}.{:02}",
            cs / 360_000,
            cs / 6000 % 60,
            cs / 100 % 60,
            cs % 100
        )
    };
    let mut out = format!("{head}\r\n");
    for e in events {
        out.push_str(&format!(
            "Dialogue: {},{},{},{}\r\n",
            e.layer,
            t(e.start),
            t(e.end),
            e.text
        ));
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    /// First bytes: a Matroska header, or a response that starts mid-file.
    Start,
    /// Looking for the next cluster.
    Scan,
    /// Between top-level elements.
    Top,
    /// Inside a cluster.
    Cluster,
}

/// Parses one relayed response as it streams by ([`SubTap::reader`]).
pub struct TapReader {
    tap: Arc<SubTap>,
    stage: Stage,
    /// Bytes not parsed yet (element headers, `Tracks`, subtitle blocks; never video).
    buf: Vec<u8>,
    /// Bytes still to pass over unread (a video or audio block).
    skip: u64,
    /// Offset in the response of the next byte to parse.
    pos: u64,
    scanned: u64,
    dead: bool,
    cluster_end: Option<u64>,
    /// The cluster's timestamp in timestamp-scale units.
    cluster_ts: Option<i64>,
    scale_ns: u64,
    text: HashSet<u64>,
    /// Stream time this response covered, in ms, not yet handed to the tap.
    span: Option<(i64, i64)>,
}

impl Drop for TapReader {
    fn drop(&mut self) {
        self.commit();
    }
}

fn clamp(n: u64, len: usize) -> usize {
    usize::try_from(n).map_or(len, |n| n.min(len))
}

/// Whether `b` starts with a cluster whose first child is its timestamp, after an optional checksum, padding or
/// position; `None` = not enough bytes to tell.
fn cluster_at(b: &[u8]) -> Option<bool> {
    let h = header(b)?;
    if h.id != CLUSTER {
        return Some(false);
    }
    let mut at = h.len;
    loop {
        match *b.get(at)? {
            0xE7 => return Some(true),
            // CRC-32, Void, Position, PrevSize. A larger one is no cluster start worth waiting for.
            0xBF | 0xEC | 0xA7 | 0xAB => {
                let child = header(&b[at..])?;
                match child.size.filter(|&s| s <= 64) {
                    Some(size) => at += child.len + size as usize,
                    None => return Some(false),
                }
            }
            _ => return Some(false),
        }
    }
}

impl TapReader {
    /// The next bytes of the response, in order.
    pub fn feed(&mut self, mut data: &[u8]) {
        if self.dead {
            return;
        }
        if self.buf.is_empty() && self.skip > 0 {
            let n = clamp(self.skip, data.len());
            data = &data[n..];
            self.skip -= n as u64;
            self.pos += n as u64;
            if data.is_empty() {
                return;
            }
        }
        let mut buf = std::mem::take(&mut self.buf);
        buf.extend_from_slice(data);
        let mut at = 0;
        while !self.dead {
            if self.skip > 0 {
                let n = clamp(self.skip, buf.len() - at);
                at += n;
                self.skip -= n as u64;
                self.pos += n as u64;
                if self.skip > 0 {
                    break;
                }
            }
            match self.step(&buf[at..]) {
                Some(n) => {
                    at += n;
                    self.pos += n as u64;
                }
                None => break,
            }
        }
        if self.dead {
            self.commit();
            return;
        }
        buf.drain(..at);
        if buf.len() as u64 > MAX_HEADER_ELEMENT + 64 {
            self.dead = true;
            buf = Vec::new();
        }
        self.buf = buf;
    }

    /// Parse what `b` allows: `Some(n)` consumed `n` bytes (and maybe set `skip` or the stage), `None` = need more.
    fn step(&mut self, b: &[u8]) -> Option<usize> {
        match self.stage {
            Stage::Start => {
                let magic = b.get(..4)?;
                self.stage = if magic == EBML.to_be_bytes() {
                    Stage::Top
                } else {
                    Stage::Scan
                };
                Some(0)
            }
            Stage::Scan => self.scan(b),
            Stage::Top => self.top(b),
            Stage::Cluster => self.in_cluster(b),
        }
    }

    /// No element header in `b`: wait for more bytes, or look for the next cluster when 12 bytes hold none.
    fn garbage(&mut self, b: &[u8]) -> Option<usize> {
        (b.len() >= 12).then(|| {
            self.stage = Stage::Scan;
            0
        })
    }

    /// Pass over an element; one of unknown size cannot be passed, so look for the next cluster instead.
    fn skip_element(&mut self, h: crate::mkv::Header) -> Option<usize> {
        match h.size {
            Some(size) => self.skip = size,
            None => self.stage = Stage::Scan,
        }
        Some(h.len)
    }

    fn scan(&mut self, b: &[u8]) -> Option<usize> {
        if let Some(span) = self.span.take() {
            self.tap.add_span(span);
        }
        let id = CLUSTER.to_be_bytes();
        let mut from = 0;
        while let Some(k) = b[from..].windows(4).position(|w| w == id) {
            let at = from + k;
            match cluster_at(&b[at..]) {
                Some(true) => {
                    self.stage = Stage::Top;
                    return Some(at);
                }
                Some(false) => from = at + 1,
                None => return (at > 0).then_some(at),
            }
        }
        // Keep a cluster id that may continue in the next chunk.
        let n = b.len().saturating_sub(3);
        self.scanned += n as u64;
        if self.scanned > MAX_SCAN {
            self.dead = true;
            return None;
        }
        (n > 0).then_some(n)
    }

    fn top(&mut self, b: &[u8]) -> Option<usize> {
        let Some(h) = header(b) else { return self.garbage(b) };
        match h.id {
            SEGMENT => Some(h.len),
            INFO | TRACKS => {
                let Some(size) = h.size.filter(|&s| s <= MAX_HEADER_ELEMENT) else {
                    return self.skip_element(h);
                };
                let end = h.len + usize::try_from(size).ok()?;
                let payload = b.get(h.len..end)?;
                if h.id == INFO {
                    let scale = children(payload)
                        .find(|(id, ..)| *id == TIMESTAMP_SCALE)
                        .map(|(_, v, _)| uint(v));
                    self.tap.set_tracks(scale.or(Some(1_000_000)), Vec::new());
                } else {
                    let tracks = children(payload)
                        .filter(|(id, ..)| *id == TRACK_ENTRY)
                        .filter_map(|(_, e, _)| text_track(e))
                        .collect();
                    self.tap.set_tracks(None, tracks);
                }
                Some(end)
            }
            CLUSTER => {
                self.cluster_ts = None;
                self.cluster_end = h.size.map(|s| self.pos + h.len as u64 + s);
                self.stage = Stage::Cluster;
                let s = self.tap.lock();
                self.scale_ns = s.scale_ns.unwrap_or(1_000_000);
                self.text = s.tracks.keys().copied().collect();
                Some(h.len)
            }
            EBML | SEEK_HEAD | VOID | CRC32 | CHAPTERS | ATTACHMENTS | TAGS | CUES => self.skip_element(h),
            _ => {
                self.stage = Stage::Scan;
                Some(0)
            }
        }
    }

    fn in_cluster(&mut self, b: &[u8]) -> Option<usize> {
        if self.cluster_end.is_some_and(|end| self.pos >= end) {
            self.stage = Stage::Top;
            self.cluster_end = None;
            return Some(0);
        }
        let Some(h) = header(b) else { return self.garbage(b) };
        match h.id {
            CLUSTER_TIMESTAMP => {
                let end = h.len + usize::try_from(h.size?).ok()?;
                let ts = i64::try_from(uint(b.get(h.len..end)?)).ok()?;
                self.cluster_ts = Some(ts);
                self.commit();
                self.note(to_ms(ts, self.scale_ns));
                Some(end)
            }
            SIMPLE_BLOCK | BLOCK_GROUP => self.block(b, h),
            // The next element after a cluster of unknown size.
            CLUSTER | CUES | TAGS | CHAPTERS | ATTACHMENTS | SEEK_HEAD | INFO | TRACKS => {
                self.stage = Stage::Top;
                self.cluster_end = None;
                Some(0)
            }
            _ => self.skip_element(h),
        }
    }

    fn block(&mut self, b: &[u8], h: crate::mkv::Header) -> Option<usize> {
        let Some(size) = h.size else {
            return self.skip_element(h);
        };
        let end = h.len + usize::try_from(size).ok()?;
        if h.id == BLOCK_GROUP {
            if size > MAX_GROUP {
                return self.skip_element(h);
            }
            let payload = b.get(h.len..end)?;
            let mut block = None;
            let mut duration = None;
            for (id, v, _) in children(payload) {
                match id {
                    BLOCK => block = Some(v),
                    BLOCK_DURATION => duration = Some(uint(v)),
                    _ => {}
                }
            }
            if let Some(block) = block {
                self.frame(block, duration);
            }
            return Some(end);
        }
        // A simple block: the track number and time decide whether it is read or passed over.
        let peek = &b[h.len..b.len().min(end)];
        let (track, n) = match read_vint(peek) {
            Some((Some(t), n)) => (t, n),
            Some((None, _)) => return self.skip_element(h),
            None if peek.len() >= 8 || peek.len() as u64 >= size => return self.skip_element(h),
            None => return None,
        };
        if peek.len() < n + 2 {
            return if peek.len() as u64 >= size {
                self.skip_element(h)
            } else {
                None
            };
        }
        if !self.text.contains(&track) || size > MAX_GROUP {
            if let Some(ts) = self.cluster_ts {
                let rel = i64::from(i16::from_be_bytes([peek[n], peek[n + 1]]));
                self.note(to_ms(ts.saturating_add(rel), self.scale_ns));
            }
            return self.skip_element(h);
        }
        let payload = b.get(h.len..end)?;
        self.frame(payload, None);
        Some(end)
    }

    /// A block's payload: track number, relative time, flags, frame.
    fn frame(&mut self, payload: &[u8], duration: Option<u64>) {
        let Some((Some(track), n)) = read_vint(payload) else {
            return;
        };
        let (Some(ts), Some(head)) = (self.cluster_ts, payload.get(n..n + 3)) else {
            return;
        };
        let start = to_ms(
            ts.saturating_add(i64::from(i16::from_be_bytes([head[0], head[1]]))),
            self.scale_ns,
        );
        self.note(start);
        // Laced frames never carry subtitles.
        if head[2] & 0x06 != 0 || !self.text.contains(&track) {
            return;
        }
        let end = match duration.and_then(|d| i64::try_from(d).ok()) {
            Some(d) => start.saturating_add(to_ms(d, self.scale_ns)),
            None => start.saturating_add(DEFAULT_DURATION_MS),
        };
        self.tap.add_line(track, start, end, &payload[n + 3..]);
    }

    fn note(&mut self, ms: i64) {
        if self.text.is_empty() {
            return;
        }
        let span = self.span.get_or_insert((ms, ms));
        span.0 = span.0.min(ms);
        span.1 = span.1.max(ms);
    }

    fn commit(&mut self) {
        if let Some(span) = self.span {
            self.tap.add_span(span);
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)] // test code
mod tests {
    use super::*;
    use crate::mkv::{element, uint_element};
    use std::io::Write;

    #[test]
    fn a_cluster_may_start_with_a_checksum() {
        let time = uint_element(CLUSTER_TIMESTAMP, 5);
        let with = |first: &[u8]| cluster_at(&element(CLUSTER, &[first, &time[..]].concat()));
        assert_eq!(with(&[]), Some(true));
        assert_eq!(with(&[0xBF, 0x84, 1, 2, 3, 4]), Some(true), "CRC-32");
        assert_eq!(with(&[0xEC, 0x82, 0, 0, 0xA7, 0x81, 9]), Some(true), "Void, Position");
        assert_eq!(with(&[0xA3, 0x81, 0]), Some(false), "a block first");
        assert_eq!(
            cluster_at(&[0x1F, 0x43, 0xB6, 0x75, 0x90, 0xBF]),
            None,
            "more bytes needed"
        );
    }

    #[test]
    fn a_track_too_large_to_keep_is_left_to_the_player() {
        let tap = SubTap::new();
        let track = Track {
            format: TextFormat::Srt,
            header: String::new(),
            coding: Coding::Plain,
            events: BTreeSet::new(),
            text_bytes: 0,
            full: false,
            generation: 0,
        };
        tap.set_tracks(None, vec![(3, track)]);
        tap.add_span((0, 60_000));
        let line = vec![b'a'; MAX_TRACK_TEXT / 2];
        tap.add_line(3, 0, 1000, &line);
        tap.add_line(3, 1000, 2000, &line);
        tap.add_line(3, 1000, 2000, &line);
        assert!(tap.coverage(3, 500).is_some(), "a line read again needs no room");
        tap.add_line(3, 2000, 3000, b"lost");
        assert!(tap.coverage(3, 500).is_none());
        assert!(tap.file(3, 500).is_none());
    }

    fn zlib(b: &[u8]) -> Vec<u8> {
        let mut e = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        e.write_all(b).unwrap();
        e.finish().unwrap()
    }

    fn track(number: u64, kind: u64, codec: &str, extra: &[Vec<u8>]) -> Vec<u8> {
        let mut p = [
            uint_element(TRACK_NUMBER, number),
            uint_element(TRACK_TYPE, kind),
            element(CODEC_ID, codec.as_bytes()),
        ]
        .concat();
        for e in extra {
            p.extend_from_slice(e);
        }
        element(TRACK_ENTRY, &p)
    }

    fn encoding(algo: u64, settings: &[u8], scope: u64) -> Vec<u8> {
        let comp = [
            uint_element(CONTENT_COMP_ALGO, algo),
            element(CONTENT_COMP_SETTINGS, settings),
        ]
        .concat();
        let enc = [
            uint_element(CONTENT_ENCODING_SCOPE, scope),
            element(CONTENT_COMPRESSION, &comp),
        ]
        .concat();
        element(CONTENT_ENCODINGS, &element(CONTENT_ENCODING, &enc))
    }

    fn block(track: u8, rel: i16, frame: &[u8]) -> Vec<u8> {
        [&[0x80 | track][..], &rel.to_be_bytes(), &[0x80], frame].concat()
    }

    fn group(track: u8, rel: i16, duration: u64, frame: &[u8]) -> Vec<u8> {
        element(
            BLOCK_GROUP,
            &[
                element(BLOCK, &block(track, rel, frame)),
                uint_element(BLOCK_DURATION, duration),
            ]
            .concat(),
        )
    }

    const ASS_HEAD: &str = "[Script Info]\r\nScriptType: v4.00+\r\n\r\n[V4+ Styles]\r\nStyle: Default,Arial,20\r\n\r\n[Events]\r\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text";

    /// A small file: video (1), ASS with zlib frames and private data (2), SRT with header stripping (3),
    /// PGS (4, not collected). Returns the bytes and where the second cluster starts.
    fn sample() -> (Vec<u8>, usize) {
        let tracks = element(
            TRACKS,
            &[
                track(1, 1, "V_MPEG4/ISO/AVC", &[]),
                track(
                    2,
                    0x11,
                    "S_TEXT/ASS",
                    &[element(CODEC_PRIVATE, &zlib(ASS_HEAD.as_bytes())), encoding(0, &[], 3)],
                ),
                track(3, 0x11, "S_TEXT/UTF8", &[encoding(3, b"He", 1)]),
                track(4, 0x11, "S_HDMV/PGS", &[]),
            ]
            .concat(),
        );
        let video = element(SIMPLE_BLOCK, &block(1, 0, &[0x55; 3000]));
        let first = element(
            CLUSTER,
            &[
                uint_element(CLUSTER_TIMESTAMP, 0),
                video.clone(),
                group(3, 500, 1500, b"llo"),
                group(2, 1000, 2000, &zlib(b"7,0,Default,,0,0,0,,Hi there")),
                group(4, 1200, 1000, &[1, 2, 3]),
            ]
            .concat(),
        );
        // The second cluster has an unknown size, as in a live-written file.
        let mut second = vec![0x1F, 0x43, 0xB6, 0x75, 0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF];
        second.extend(
            [
                uint_element(CLUSTER_TIMESTAMP, 10_000),
                video,
                group(3, 200, 1000, b"y"),
            ]
            .concat(),
        );
        let ebml = element(EBML, &uint_element(0x4282, 1));
        let info = element(INFO, &uint_element(TIMESTAMP_SCALE, 1_000_000));
        let head = [
            ebml,
            vec![0x18, 0x53, 0x80, 0x67, 0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF],
            info,
            tracks,
        ]
        .concat();
        let at = head.len() + first.len();
        ([head, first, second].concat(), at)
    }

    fn feed(tap: &Arc<SubTap>, bytes: &[u8], chunk: usize) {
        let mut r = tap.reader();
        for c in bytes.chunks(chunk) {
            r.feed(c);
        }
    }

    #[test]
    fn collects_text_tracks_in_any_chunking() {
        let (file, _) = sample();
        for chunk in [1, 7, 64, 4096, file.len()] {
            let tap = SubTap::new();
            feed(&tap, &file, chunk);
            let srt = tap.file(3, 600).unwrap();
            assert_eq!(srt.format, TextFormat::Srt);
            assert_eq!(
                String::from_utf8(srt.bytes).unwrap(),
                "1\r\n00:00:00,500 --> 00:00:02,000\r\nHello\r\n\r\n2\r\n00:00:10,200 --> 00:00:11,200\r\nHey\r\n\r\n",
                "chunk {chunk}"
            );
            assert_eq!((srt.from_ms, srt.until_ms), (0, 10_200));
            let ass = String::from_utf8(tap.file(2, 5000).unwrap().bytes).unwrap();
            assert_eq!(
                ass,
                format!("{ASS_HEAD}\r\nDialogue: 0,0:00:01.00,0:00:03.00,Default,,0,0,0,,Hi there\r\n")
            );
            assert!(tap.file(4, 600).is_none(), "picture subtitles are left to mpv");
            assert!(tap.file(1, 600).is_none());
            assert!(tap.file(3, 20_000).is_none(), "not read yet");
        }
    }

    #[test]
    fn a_response_from_the_middle_and_a_second_read_add_nothing_twice() {
        let (file, second) = sample();
        let tap = SubTap::new();
        // The header only (mpv reads it, then seeks), then a response starting a little before the second cluster.
        feed(&tap, &file[..second - 200], 4096);
        feed(&tap, &file[second - 5..], 333);
        let srt = String::from_utf8(tap.file(3, 10_100).unwrap().bytes).unwrap();
        assert_eq!(srt, "1\r\n00:00:10,200 --> 00:00:11,200\r\nHey\r\n\r\n");
        assert!(tap.coverage(3, 5000).is_none(), "the first cluster was not read");
        let (generation, ..) = tap.coverage(3, 10_100).unwrap();
        // The whole file again (a reload): one more line, and the read spans join.
        feed(&tap, &file, 1000);
        feed(&tap, &file, 999);
        let (later, from, until) = tap.coverage(3, 600).unwrap();
        assert_eq!((later, from, until), (generation + 1, 0, 10_200));
        assert_eq!(
            String::from_utf8(tap.file(3, 0).unwrap().bytes)
                .unwrap()
                .matches("-->")
                .count(),
            2
        );
    }

    #[test]
    fn coverage_excludes_unknown_tracks_and_scan_gaps() {
        let (file, second) = sample();
        let tap = SubTap::new();
        feed(&tap, &file[second..], 512);
        assert!(tap.lock().spans.is_empty());
        let mut reader = tap.reader();
        reader.feed(&file[..second]);
        reader.feed(&[0; 32]);
        reader.feed(&file[second..]);
        drop(reader);
        assert!(tap.coverage(3, 600).is_some());
        assert!(tap.coverage(3, 5000).is_none());
        assert!(tap.coverage(3, 10100).is_some());
    }

    #[test]
    fn garbage_and_cut_responses_never_panic() {
        let (file, _) = sample();
        let tap = SubTap::new();
        let mut x: u32 = 12345;
        let noise: Vec<u8> = (0..200_000)
            .map(|_| {
                x = x.wrapping_mul(1_103_515_245).wrapping_add(12345);
                (x >> 16) as u8
            })
            .collect();
        feed(&tap, &noise, 997);
        for cut in (0..file.len()).step_by(37) {
            feed(&tap, &file[..cut], 61);
            feed(&tap, &file[cut..], 61);
        }
        assert!(tap.file(3, 600).is_some());
    }
}
