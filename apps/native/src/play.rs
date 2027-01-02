//! What to play: version, audio and subtitle track and the resume point. A port of the WebView build's
//! `lib/play.ts`, itself ported from the web app (`usePlaybackSession.ts`, `subtitleSort.ts`, `languageTags.ts`
//! @6791aac), so nuaro starts with the tracks the web app would.
use granary_silo_api::catalog::{FileVersion, SubtitleTrack, WatchDetail, WatchSubtitleSignature};

#[derive(Debug, Clone, PartialEq)]
pub struct Choice {
    pub file_id: String,
    pub audio_index: Option<u32>,
    /// Catalog index of the subtitle track.
    pub subtitle_index: Option<i64>,
}

/// The version last played if it still exists, else one of the last edition (or the profile's), else one without an
/// edition, else the first.
pub fn default_version(w: &WatchDetail) -> Option<&FileVersion> {
    let last = w.user_data.as_ref().and_then(|u| u.last_file_id.as_deref());
    if let Some(v) = last.and_then(|l| w.versions.iter().find(|v| v.file_id == l)) {
        return Some(v);
    }
    let edition = w
        .user_data
        .as_ref()
        .and_then(|u| u.last_edition_key.as_deref())
        .or(w.effective_version_edition_key.as_deref());
    edition
        .and_then(|e| w.versions.iter().find(|v| v.edition_key.as_deref() == Some(e)))
        .or_else(|| w.versions.iter().find(|v| v.edition_key.is_none()))
        .or_else(|| w.versions.first())
}

/// The server's profile-resolved audio track, else the default-flagged one, else the first.
pub fn default_audio(v: &FileVersion) -> Option<u32> {
    if v.audio_tracks.is_empty() {
        return None;
    }
    if let Some(e) = v.effective_audio_track_index
        && e >= 0
        && (e as usize) < v.audio_tracks.len()
    {
        return Some(e as u32);
    }
    Some(v.audio_tracks.iter().position(|t| t.default).unwrap_or(0) as u32)
}

/// ISO 639-2 codes and names the server and files use, mapped to the BCP 47 primary language (the aliases
/// `Intl.Locale` applies in the web app).
const ALIASES: &[(&str, &str)] = &[
    ("eng", "en"),
    ("ger", "de"),
    ("deu", "de"),
    ("fre", "fr"),
    ("fra", "fr"),
    ("spa", "es"),
    ("ita", "it"),
    ("jpn", "ja"),
    ("por", "pt"),
    ("rus", "ru"),
    ("chi", "zh"),
    ("zho", "zh"),
    ("kor", "ko"),
    ("dut", "nl"),
    ("nld", "nl"),
    ("swe", "sv"),
    ("nor", "no"),
    ("nob", "nb"),
    ("dan", "da"),
    ("fin", "fi"),
    ("pol", "pl"),
    ("tur", "tr"),
    ("ara", "ar"),
    ("hin", "hi"),
    ("cze", "cs"),
    ("ces", "cs"),
    ("gre", "el"),
    ("ell", "el"),
    ("heb", "he"),
    ("hun", "hu"),
    ("tha", "th"),
    ("ukr", "uk"),
    ("vie", "vi"),
    ("ind", "id"),
    ("rum", "ro"),
    ("ron", "ro"),
    ("hrv", "hr"),
    ("srp", "sr"),
    ("slv", "sl"),
    ("slo", "sk"),
    ("slk", "sk"),
    ("bul", "bg"),
    ("cat", "ca"),
    ("may", "ms"),
    ("msa", "ms"),
    ("ice", "is"),
    ("isl", "is"),
    ("est", "et"),
    ("lav", "lv"),
    ("lit", "lt"),
    ("per", "fa"),
    ("fas", "fa"),
    ("brazilian portuguese", "pt-BR"),
    ("portuguese (brazil)", "pt-BR"),
    ("chinese (traditional)", "zh-Hant"),
    ("traditional chinese", "zh-Hant"),
];

/// Canonical tag for comparison (`eng` → `en`, `pt_br` → `pt-BR`); None when not a language.
fn canonical(value: Option<&str>) -> Option<String> {
    let raw = value?.trim();
    let lower = raw.to_lowercase();
    let mapped = ALIASES
        .iter()
        .find(|(k, _)| *k == lower)
        .map(|(_, v)| *v)
        .or_else(|| {
            let named = |n: &str| n.to_lowercase() == lower;
            NAMES
                .iter()
                .find(|(_, en, de)| named(en) || named(de))
                .map(|(k, ..)| *k)
        })
        .map(str::to_owned);
    let tag = mapped.unwrap_or_else(|| raw.replace('_', "-"));
    let mut parts = tag.split('-');
    let lang = parts.next()?.to_lowercase();
    if !(2..=3).contains(&lang.len()) || !lang.chars().all(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    let lang = ALIASES
        .iter()
        .find(|(k, _)| *k == lang)
        .map(|(_, v)| v.to_string())
        .unwrap_or(lang);
    let rest: Vec<String> = parts
        .map(|p| match p.len() {
            2 => p.to_uppercase(),
            4 => {
                let mut c = p.chars();
                c.next()
                    .map(|f| f.to_uppercase().chain(c.flat_map(char::to_lowercase)).collect())
                    .unwrap_or_default()
            }
            _ => p.to_lowercase(),
        })
        .collect();
    Some(std::iter::once(lang).chain(rest).collect::<Vec<_>>().join("-"))
}

fn primary(value: Option<&str>) -> String {
    canonical(value)
        .map(|t| t.split('-').next().unwrap_or_default().to_owned())
        .unwrap_or_default()
}

fn norm(v: Option<&str>) -> String {
    v.unwrap_or_default().trim().to_lowercase()
}

/// A concrete language: not empty, not `und`, not the "original language" sentinel.
fn concrete(v: Option<&str>) -> Option<String> {
    let n = norm(v);
    (!matches!(n.as_str(), "" | "und" | "original" | "x-silo-original")).then_some(n)
}

pub fn same_language(a: Option<&str>, b: Option<&str>) -> bool {
    let left = primary(concrete(a).as_deref());
    !left.is_empty() && left == primary(concrete(b).as_deref())
}

/// 0 exact tag, 1 bare language, 2 another variant of the language; None no match.
fn match_rank(candidate: Option<&str>, preferred: &str) -> Option<u8> {
    let c = canonical(candidate)?;
    let p = canonical(Some(preferred))?;
    if c == p {
        return Some(0);
    }
    if primary(Some(&c)) != primary(Some(&p)) {
        return None;
    }
    Some(if c.contains('-') { 2 } else { 1 })
}

const BITMAP: &[&str] = &[
    "pgs",
    "pgssub",
    "hdmv_pgs_subtitle",
    "dvd_subtitle",
    "dvdsub",
    "vobsub",
    "dvb_subtitle",
    "dvbsub",
    "dvb_teletext",
];

fn source(t: &SubtitleTrack) -> &'static str {
    if t.external { "external" } else { "embedded" }
}

fn label(t: &SubtitleTrack) -> Option<&str> {
    t.title.as_deref().or(t.language.as_deref())
}

/// Lower is better: full beats forced, plain beats SDH, text beats bitmap, embedded beats external.
fn priority(t: &SubtitleTrack) -> u8 {
    (if t.forced { 16 } else { 0 })
        + (if t.hearing_impaired { 8 } else { 0 })
        + (if BITMAP.contains(&norm(t.codec.as_deref()).as_str()) {
            4
        } else {
            0
        })
        + u8::from(t.external)
}

fn matches_signature(t: &SubtitleTrack, s: &WatchSubtitleSignature) -> bool {
    norm(Some(source(t))) == norm(s.source.as_deref())
        && norm(t.language.as_deref()) == norm(s.language.as_deref())
        && norm(t.codec.as_deref()) == norm(s.codec.as_deref())
        && (norm(s.label.as_deref()).is_empty() || norm(label(t)) == norm(s.label.as_deref()))
        && t.forced == s.forced
        && t.hearing_impaired == s.hearing_impaired
}

fn signature_score(t: &SubtitleTrack, s: Option<&WatchSubtitleSignature>) -> u8 {
    let Some(s) = s else { return 0 };
    (if norm(Some(source(t))) == norm(s.source.as_deref()) {
        4
    } else {
        0
    }) + (if t.forced == s.forced { 2 } else { 0 })
        + (if t.hearing_impaired == s.hearing_impaired { 2 } else { 0 })
        + u8::from(norm(t.codec.as_deref()) == norm(s.codec.as_deref()))
        + u8::from(norm(label(t)) == norm(s.label.as_deref()))
}

fn best_for_language<'a>(
    tracks: impl Iterator<Item = &'a SubtitleTrack>,
    language: &str,
    signature: Option<&WatchSubtitleSignature>,
) -> Option<i64> {
    let mut best: Option<(&SubtitleTrack, u8, u8, u8)> = None;
    for t in tracks {
        let Some(rank) = match_rank(t.language.as_deref(), language) else {
            continue;
        };
        let score = signature_score(t, signature);
        let prio = priority(t);
        let better = match best {
            None => true,
            Some((_, r, s, p)) => rank < r || (rank == r && (score > s || (score == s && prio < p))),
        };
        if better {
            best = Some((t, rank, score, prio));
        }
    }
    best.and_then(|(t, ..)| t.index)
}

/// The subtitle to start with, from the server-resolved profile preferences (see `lib/play.ts` for the rules).
pub fn default_subtitle(w: &WatchDetail, v: &FileVersion, audio: Option<u32>) -> Option<i64> {
    let tracks: Vec<&SubtitleTrack> = v.subtitle_tracks.iter().filter(|t| t.index.is_some()).collect();
    if tracks.is_empty() {
        return None;
    }
    let mode = norm(Some(w.effective_subtitle_mode.as_deref().unwrap_or("auto")));
    let preferred = w.effective_subtitle_language.as_deref();
    let signature = w.effective_subtitle_track_signature.as_ref();
    let show_forced = w.effective_show_forced_subtitles.unwrap_or(true);
    let audio_lang = audio
        .and_then(|i| v.audio_tracks.get(i as usize))
        .and_then(|t| concrete(t.language.as_deref()));
    let forced_for_audio = || {
        audio_lang
            .as_deref()
            .filter(|_| show_forced)
            .and_then(|l| best_for_language(tracks.iter().copied().filter(|t| t.forced), l, None))
    };
    match mode.as_str() {
        "off" => forced_for_audio(),
        "always" => {
            if let Some(t) = signature.and_then(|s| tracks.iter().find(|t| matches_signature(t, s))) {
                return t.index;
            }
            preferred.and_then(|p| best_for_language(tracks.iter().copied(), p, signature))
        }
        "auto" => {
            if preferred == Some("") {
                return None;
            }
            match concrete(preferred) {
                Some(want) if !same_language(audio_lang.as_deref(), Some(&want)) => {
                    best_for_language(tracks.iter().copied(), &want, signature)
                }
                _ => forced_for_audio(),
            }
        }
        "forced_only" => {
            if preferred == Some("") {
                return None;
            }
            let want = concrete(preferred).or(audio_lang)?;
            best_for_language(tracks.iter().copied().filter(|t| t.forced), &want, None)
        }
        _ => None,
    }
}

/// Resume position: any nonzero stored position (watched items store 0).
pub fn resume_position(w: &WatchDetail) -> f64 {
    let p = w.user_data.as_ref().and_then(|u| u.position_seconds).unwrap_or(0.0);
    if p > 0.0 { p.floor() } else { 0.0 }
}

/// How far into the title `at` is, 0 to 1; an audiobook's versions are its parts.
pub fn share(w: &WatchDetail, at: f64) -> f32 {
    let parts = crate::audiobook::parts(&w.versions);
    let total = if w.kind == "audiobook" {
        crate::audiobook::duration(&parts)
    } else {
        default_version(w).map_or(0.0, |v| v.duration_seconds as f64)
    };
    if total > 0.0 {
        (at / total).clamp(0.0, 1.0) as f32
    } else {
        0.0
    }
}

pub fn default_choice(w: &WatchDetail) -> Option<Choice> {
    let v = default_version(w)?;
    let audio = default_audio(v);
    Some(Choice {
        file_id: v.file_id.clone(),
        audio_index: audio,
        subtitle_index: default_subtitle(w, v, audio),
    })
}

/// The start request's subtitle index for a catalog index: externals first, then embedded tracks in order
/// (`playback_v3.go@6791aac` classifySubtitleIndexV3), while the catalog numbers embedded tracks first.
pub fn protocol_subtitle_index(v: &FileVersion, catalog: Option<i64>) -> Option<i64> {
    let catalog = catalog?;
    let embedded: Vec<_> = v.subtitle_tracks.iter().filter(|t| !t.external).collect();
    let external: Vec<_> = v.subtitle_tracks.iter().filter(|t| t.external).collect();
    if let Some(e) = embedded.iter().position(|t| t.index == Some(catalog)) {
        return Some((external.len() + e) as i64);
    }
    external.iter().position(|t| t.index == Some(catalog)).map(|x| x as i64)
}

/// The title and second line the player shows ("Series", "S1:E2 · Episode").
pub fn media_lines(w: &WatchDetail) -> (String, Option<String>) {
    match (&w.series_title, w.season_number, w.episode_number) {
        (Some(series), Some(s), Some(e)) => (series.clone(), Some(format!("S{s}:E{e} · {}", w.title))),
        _ => (w.title.clone(), None),
    }
}

/// English and German names for the languages tracks usually carry; anything else shows its code.
const NAMES: &[(&str, &str, &str)] = &[
    ("en", "English", "Englisch"),
    ("de", "German", "Deutsch"),
    ("fr", "French", "Französisch"),
    ("es", "Spanish", "Spanisch"),
    ("it", "Italian", "Italienisch"),
    ("ja", "Japanese", "Japanisch"),
    ("pt", "Portuguese", "Portugiesisch"),
    ("ru", "Russian", "Russisch"),
    ("zh", "Chinese", "Chinesisch"),
    ("ko", "Korean", "Koreanisch"),
    ("nl", "Dutch", "Niederländisch"),
    ("sv", "Swedish", "Schwedisch"),
    ("no", "Norwegian", "Norwegisch"),
    ("nb", "Norwegian", "Norwegisch"),
    ("da", "Danish", "Dänisch"),
    ("fi", "Finnish", "Finnisch"),
    ("pl", "Polish", "Polnisch"),
    ("tr", "Turkish", "Türkisch"),
    ("ar", "Arabic", "Arabisch"),
    ("hi", "Hindi", "Hindi"),
    ("cs", "Czech", "Tschechisch"),
    ("el", "Greek", "Griechisch"),
    ("he", "Hebrew", "Hebräisch"),
    ("hu", "Hungarian", "Ungarisch"),
    ("th", "Thai", "Thailändisch"),
    ("uk", "Ukrainian", "Ukrainisch"),
    ("vi", "Vietnamese", "Vietnamesisch"),
    ("id", "Indonesian", "Indonesisch"),
    ("ro", "Romanian", "Rumänisch"),
    ("hr", "Croatian", "Kroatisch"),
    ("sr", "Serbian", "Serbisch"),
    ("sl", "Slovenian", "Slowenisch"),
    ("sk", "Slovak", "Slowakisch"),
    ("bg", "Bulgarian", "Bulgarisch"),
    ("ca", "Catalan", "Katalanisch"),
    ("ms", "Malay", "Malaiisch"),
    ("is", "Icelandic", "Isländisch"),
    ("et", "Estonian", "Estnisch"),
    ("lv", "Latvian", "Lettisch"),
    ("lt", "Lithuanian", "Litauisch"),
    ("fa", "Persian", "Persisch"),
];

/// "German", or the code in capitals when unknown; empty for no language.
pub fn language_name(code: Option<&str>) -> String {
    language_name_in(code, crate::pages::settings::ui_language_now() == "de")
}

fn language_name_in(code: Option<&str>, german: bool) -> String {
    let raw = code.unwrap_or_default().trim();
    if matches!(raw, "" | "und" | "zxx" | "mul") {
        return String::new();
    }
    let p = primary(Some(raw));
    NAMES
        .iter()
        .find(|(k, _, _)| *k == p)
        .map(|(_, en, de)| if german { *de } else { *en }.to_owned())
        .unwrap_or_else(|| {
            if raw.len() <= 3 {
                raw.to_uppercase()
            } else {
                raw.to_owned()
            }
        })
}

/// A track's menu line: language (or title), its own title when it adds something, and markers.
pub fn track_label(language: Option<&str>, title: Option<&str>, extras: &[&str]) -> String {
    let lang = language_name(language);
    let title = title.unwrap_or_default().trim();
    let head = if lang.is_empty() { title.to_owned() } else { lang };
    let mut parts = vec![if head.is_empty() {
        if crate::pages::settings::ui_language_now() == "de" {
            "Spur"
        } else {
            "Track"
        }
        .to_owned()
    } else {
        head.clone()
    }];
    // "German" says nothing new next to "Deutsch".
    let named = canonical(Some(title)).is_some_and(|t| Some(t) == canonical(Some(&head)));
    if !title.is_empty() && !title.eq_ignore_ascii_case(&head) && !named {
        parts.push(title.to_owned());
    }
    parts.extend(extras.iter().filter(|e| !e.is_empty()).map(|e| e.to_string()));
    parts.join(" · ")
}

/// "1:02:03" / "4:05".
pub fn format_time(total: f64) -> String {
    let s = total.max(0.0).floor() as u64;
    let (h, m, sec) = (s / 3600, (s % 3600) / 60, s % 60);
    if h > 0 {
        format!("{h}:{m:02}:{sec:02}")
    } else {
        format!("{m}:{sec:02}")
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)] // test code
mod tests {
    use super::*;
    use granary_silo_api::catalog::{AudioTrack, WatchRollup};

    fn sub(index: i64, lang: &str, forced: bool, external: bool) -> SubtitleTrack {
        SubtitleTrack {
            index: Some(index),
            language: Some(lang.into()),
            codec: Some("subrip".into()),
            forced,
            external,
            ..Default::default()
        }
    }

    fn version(audio: &[&str], subs: Vec<SubtitleTrack>) -> FileVersion {
        FileVersion {
            file_id: "f1".into(),
            audio_tracks: audio
                .iter()
                .map(|l| AudioTrack {
                    language: Some(l.to_string()),
                    ..Default::default()
                })
                .collect(),
            subtitle_tracks: subs,
            ..Default::default()
        }
    }

    fn watch(mode: &str, lang: Option<&str>, v: FileVersion) -> WatchDetail {
        WatchDetail {
            content_id: "m1".into(),
            effective_subtitle_mode: Some(mode.into()),
            effective_subtitle_language: lang.map(Into::into),
            versions: vec![v],
            ..Default::default()
        }
    }

    #[test]
    fn auto_picks_the_subtitle_language_when_the_audio_differs() {
        let v = version(&["jpn"], vec![sub(2, "ger", false, false), sub(3, "eng", false, false)]);
        let w = watch("auto", Some("en"), v);
        assert_eq!(default_choice(&w).unwrap().subtitle_index, Some(3));
    }

    #[test]
    fn auto_with_audio_in_the_language_shows_only_forced_ones() {
        let v = version(&["eng"], vec![sub(2, "eng", false, false), sub(3, "eng", true, false)]);
        let w = watch("auto", Some("en"), v.clone());
        assert_eq!(default_choice(&w).unwrap().subtitle_index, Some(3));
        let v = version(&["eng"], vec![sub(2, "eng", false, false)]);
        assert_eq!(
            default_choice(&watch("auto", Some("en"), v)).unwrap().subtitle_index,
            None
        );
    }

    #[test]
    fn off_and_explicit_none() {
        let v = version(&["eng"], vec![sub(2, "eng", false, false)]);
        assert_eq!(
            default_choice(&watch("off", Some("en"), v.clone()))
                .unwrap()
                .subtitle_index,
            None
        );
        let v2 = version(&["jpn"], vec![sub(2, "eng", false, false)]);
        assert_eq!(
            default_choice(&watch("auto", Some(""), v2)).unwrap().subtitle_index,
            None
        );
        assert_eq!(
            default_choice(&watch("whatever", Some("en"), v))
                .unwrap()
                .subtitle_index,
            None
        );
    }

    #[test]
    fn full_tracks_beat_forced_and_embedded_beats_external() {
        let v = version(
            &["jpn"],
            vec![
                sub(1, "en", true, false),
                sub(4, "en", false, true),
                sub(2, "en", false, false),
            ],
        );
        assert_eq!(
            default_choice(&watch("always", Some("eng"), v)).unwrap().subtitle_index,
            Some(2)
        );
    }

    #[test]
    fn the_last_version_and_resume_point_win() {
        let mut v2 = version(&["eng"], vec![]);
        v2.file_id = "f2".into();
        let mut w = watch("auto", None, version(&["eng"], vec![]));
        w.versions.push(v2);
        w.user_data = Some(WatchRollup {
            last_file_id: Some("f2".into()),
            position_seconds: Some(61.7),
            ..Default::default()
        });
        assert_eq!(default_choice(&w).unwrap().file_id, "f2");
        assert_eq!(resume_position(&w), 61.0);
    }

    #[test]
    fn the_loading_line_shows_the_share_of_the_title() {
        let mut w = watch("auto", None, version(&["eng"], vec![]));
        w.versions[0].duration_seconds = 200;
        assert_eq!(share(&w, 50.0), 0.25);
        assert_eq!(share(&w, 900.0), 1.0);
        w.versions[0].duration_seconds = 0;
        assert_eq!(share(&w, 50.0), 0.0, "length unknown");
        // A book is as long as its parts together.
        w.kind = "audiobook".into();
        w.versions[0].duration_seconds = 100;
        w.versions.push(w.versions[0].clone());
        assert_eq!(share(&w, 150.0), 0.75);
    }

    #[test]
    fn protocol_index_counts_externals_first() {
        let v = version(
            &[],
            vec![
                sub(0, "en", false, false),
                sub(1, "de", false, false),
                sub(5, "fr", false, true),
            ],
        );
        assert_eq!(protocol_subtitle_index(&v, Some(1)), Some(2));
        assert_eq!(protocol_subtitle_index(&v, Some(5)), Some(0));
        assert_eq!(protocol_subtitle_index(&v, Some(9)), None);
    }

    #[test]
    fn languages_compare_across_code_styles() {
        assert!(same_language(Some("eng"), Some("en-US")));
        assert!(same_language(Some("German"), Some("de")));
        assert!(same_language(Some("Japanese"), Some("jpn")));
        assert!(!same_language(Some("und"), Some("en")));
        assert_eq!(canonical(Some("pt_br")).as_deref(), Some("pt-BR"));
        assert_eq!(match_rank(Some("en-GB"), "en"), Some(2));
    }

    #[test]
    fn times_read_like_the_player() {
        assert_eq!(format_time(3723.0), "1:02:03");
        assert_eq!(format_time(245.0), "4:05");
    }

    #[test]
    fn track_labels_name_the_language() {
        assert_eq!(track_label(Some("ger"), Some("German"), &["5.1"]), "German · 5.1");
        assert_eq!(track_label(Some("ger"), Some("Deutsch"), &[]), "German");
        assert_eq!(
            track_label(Some("pt-BR"), Some("Portuguese (Brazil)"), &[]),
            "Portuguese · Portuguese (Brazil)"
        );
        assert_eq!(
            track_label(Some("por"), Some("Portuguese (Brazil)"), &[]),
            "Portuguese · Portuguese (Brazil)"
        );
        assert_eq!(
            track_label(Some("eng"), Some("Commentary"), &[]),
            "English · Commentary"
        );
        assert_eq!(track_label(Some("und"), None, &[]), "Track");
        assert_eq!(language_name_in(Some("tlh"), false), "TLH");
        assert_eq!(language_name_in(Some("ger"), true), "Deutsch");
    }
}
