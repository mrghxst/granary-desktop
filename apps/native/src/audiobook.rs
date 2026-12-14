//! An audiobook's timeline across its files (the WebView build's `lib/audiobook.ts`): the item's versions are its
//! parts in order, each with its own chapters; the book position runs across them.
use granary_silo_api::catalog::FileVersion;

/// Book seconds where a part starts and ends.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Part {
    pub start: f64,
    pub end: f64,
}

/// A chapter on the book timeline. An empty title means the caller names it ("Chapter 3").
#[derive(Debug, Clone, PartialEq)]
pub struct BookChapter {
    pub title: String,
    pub start: f64,
}

fn finite(v: f64) -> f64 {
    if v.is_finite() && v > 0.0 { v } else { 0.0 }
}

pub fn parts(versions: &[FileVersion]) -> Vec<Part> {
    let mut at = 0.0;
    versions
        .iter()
        .map(|v| {
            let d = finite(v.duration_seconds as f64);
            let part = Part { start: at, end: at + d };
            at += d;
            part
        })
        .collect()
}

pub fn duration(parts: &[Part]) -> f64 {
    parts.last().map_or(0.0, |p| p.end)
}

/// The part playing book second `at`, and the position inside it.
pub fn part_at(parts: &[Part], at: f64) -> Option<(usize, f64)> {
    let last = parts.last()?;
    let t = finite(at);
    let index = parts
        .iter()
        .position(|p| t >= p.start && t < p.end.max(p.start + 1.0))
        .unwrap_or(if t >= last.end { parts.len() - 1 } else { 0 });
    let p = parts[index];
    Some((index, (t - p.start).min((p.end - p.start - 1.0).max(0.0)).max(0.0)))
}

/// Every chapter on the book timeline; a part without chapters counts as one.
pub fn chapters(versions: &[FileVersion], parts: &[Part]) -> Vec<BookChapter> {
    let mut out = Vec::new();
    for (v, p) in versions.iter().zip(parts) {
        if v.chapters.is_empty() {
            out.push(BookChapter {
                title: String::new(),
                start: p.start,
            });
        }
        for c in &v.chapters {
            out.push(BookChapter {
                title: c.title.trim().to_owned(),
                start: p.start + finite(c.start_seconds),
            });
        }
    }
    out
}

/// The chapter playing at book second `at` (the last one that started).
pub fn chapter_at(chapters: &[BookChapter], at: f64) -> Option<usize> {
    chapters.iter().rposition(|c| c.start <= at + 0.25)
}

#[cfg(test)]
mod tests {
    use super::*;
    use granary_silo_api::catalog::Chapter;

    fn v(id: &str, d: i64, chapters: &[(&str, f64)]) -> FileVersion {
        FileVersion {
            file_id: id.into(),
            duration_seconds: d,
            chapters: chapters
                .iter()
                .map(|(t, s)| Chapter {
                    title: (*t).into(),
                    start_seconds: *s,
                    ..Chapter::default()
                })
                .collect(),
            ..FileVersion::default()
        }
    }

    #[test]
    fn timeline() {
        let versions = [
            v("p1", 3192, &[("Prologue", 0.0)]),
            v("p2", 3586, &[("One", 0.0), ("", 1800.0)]),
            v("p3", 4035, &[]),
        ];
        let p = parts(&versions);
        assert_eq!(p.iter().map(|p| p.start).collect::<Vec<_>>(), [0.0, 3192.0, 6778.0]);
        assert_eq!(duration(&p), 10813.0);
        assert_eq!(part_at(&p, 0.0), Some((0, 0.0)));
        assert_eq!(part_at(&p, 3200.0), Some((1, 8.0)));
        assert_eq!(part_at(&p, 99999.0), Some((2, 4034.0)));
        assert_eq!(part_at(&[], 5.0), None);
        let c = chapters(&versions, &p);
        let got: Vec<(&str, f64)> = c.iter().map(|c| (c.title.as_str(), c.start)).collect();
        assert_eq!(got, [("Prologue", 0.0), ("One", 3192.0), ("", 4992.0), ("", 6778.0)]);
        assert_eq!(chapter_at(&c, 5000.0), Some(2));
        assert_eq!(chapter_at(&c, 0.0), Some(0));
    }
}
