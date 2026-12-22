//! Damaged files must fail with an error, never a panic: the release build ends the app on one.
#![allow(clippy::unwrap_used)] // test code
use granary_player::mkv::{MkvIndex, RangeSource};
use granary_player::subtap::SubTap;

struct Bytes<'a>(&'a [u8]);

impl RangeSource for Bytes<'_> {
    fn read_at(&mut self, offset: u64, len: u64) -> std::io::Result<Vec<u8>> {
        let from = usize::try_from(offset).unwrap_or(usize::MAX).min(self.0.len());
        let to = from.saturating_add(len as usize).min(self.0.len());
        Ok(self.0[from..to].to_vec())
    }
}

/// xorshift64: the same damage on every run.
fn next(seed: &mut u64) -> usize {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    *seed as usize
}

fn read_all(file: &[u8]) {
    if let Ok(index) = MkvIndex::load(&mut Bytes(file)) {
        for cue in index.cues().iter().take(4) {
            let _ = index.seconds(cue);
            if let Ok(frame) = index.frame_file_sized(&mut Bytes(file), cue, 4096) {
                let _ = index.strip_files(&frame.block);
            }
        }
    }
    let tap = SubTap::new();
    let mut reader = tap.reader();
    for part in file.chunks(777) {
        reader.feed(part);
    }
    for track in 0..8 {
        let _ = tap.file(track, 1000);
    }
}

#[test]
fn damaged_matroska_files_never_panic() {
    // More rounds by hand: GRANARY_FUZZ_ROUNDS=20000.
    let rounds: usize = std::env::var("GRANARY_FUZZ_ROUNDS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(150);
    let mut seed = 0x9E37_79B9_7F4A_7C15;
    for entry in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures")).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|e| e != "mkv") {
            continue;
        }
        let good = std::fs::read(&path).unwrap();
        assert!(MkvIndex::load(&mut Bytes(&good)).is_ok(), "{}", path.display());
        for _ in 0..rounds {
            let mut bad = good.clone();
            // Headers and the index sit at the two ends of the file.
            let edge = bad.len().min(4096);
            for _ in 0..=next(&mut seed) % 6 {
                let at = next(&mut seed) % edge;
                let at = if next(&mut seed).is_multiple_of(3) {
                    bad.len() - 1 - at
                } else {
                    at
                };
                bad[at] = match next(&mut seed) % 4 {
                    0 => 0xFF,
                    1 => 0,
                    2 => 0x80,
                    _ => next(&mut seed) as u8,
                };
            }
            if next(&mut seed).is_multiple_of(4) {
                bad.truncate(next(&mut seed) % good.len());
            }
            read_all(&bad);
        }
    }
}
