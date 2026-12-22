//! What the player remembers between runs (`player.json` in the config folder): whether the last playback ended in
//! full screen, and the audio and subtitle picks per series (the WebView build's `lib/trackMemory.ts`, kept there in
//! localStorage). Track positions differ from file to file, so a pick is stored as a description and matched against
//! the next episode's tracks. A lost or broken file only means the profile defaults apply again.
use crate::play::{Choice, default_subtitle, same_language};
use granary_silo_api::catalog::{AudioTrack, FileVersion, SubtitleTrack, WatchDetail};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;

static LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AudioPick {
    language: Option<String>,
    codec: Option<String>,
    channels: Option<i64>,
    title: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SubtitlePick {
    language: Option<String>,
    codec: Option<String>,
    title: Option<String>,
    forced: bool,
    hearing_impaired: bool,
}

/// `subtitle: Some(None)` means the viewer turned subtitles off; `None` means nothing was picked.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Picks {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    audio: Option<AudioPick>,
    #[serde(default, with = "off_or_pick", skip_serializing_if = "Option::is_none")]
    subtitle: Option<Option<SubtitlePick>>,
}

/// JSON `null` is "off", a missing field is "nothing picked".
mod off_or_pick {
    use super::SubtitlePick;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    pub fn serialize<S: Serializer>(v: &Option<Option<SubtitlePick>>, s: S) -> Result<S::Ok, S::Error> {
        v.as_ref().and_then(Option::as_ref).serialize(s)
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Option<SubtitlePick>>, D::Error> {
        Ok(Some(Option::<SubtitlePick>::deserialize(d)?))
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Memory {
    #[serde(default)]
    fullscreen: Option<bool>,
    /// `<server>.<series>` → picks.
    #[serde(default)]
    tracks: BTreeMap<String, Picks>,
}

fn path() -> std::path::PathBuf {
    crate::paths::config_dir().join("player.json")
}

fn load_from(path: &Path) -> std::io::Result<Memory> {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Memory::default()),
        Err(e) => return Err(e),
    };
    match serde_json::from_slice(&bytes) {
        Ok(m) => Ok(m),
        Err(e) => {
            let mut backup = path.as_os_str().to_os_string();
            backup.push(".corrupt");
            let backup = std::path::PathBuf::from(backup);
            let _ = std::fs::rename(path, &backup);
            tracing::warn!(error = %e, backup = %backup.display(), "corrupt player memory backed up");
            Ok(Memory::default())
        }
    }
}

fn save_to(path: &Path, m: &Memory) {
    if let Ok(json) = serde_json::to_vec_pretty(m)
        && let Err(e) = granary_silo_api::registry::write_atomic(path, &json)
    {
        tracing::warn!(error = %e, "player memory not saved");
    }
}

pub fn fullscreen() -> Option<bool> {
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    load_from(&path()).ok().and_then(|m| m.fullscreen)
}

pub fn set_fullscreen(on: bool) {
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let p = path();
    let Ok(mut m) = load_from(&p) else {
        tracing::warn!("player memory unreadable; skipping fullscreen save");
        return;
    };
    if m.fullscreen != Some(on) {
        m.fullscreen = Some(on);
        save_to(&p, &m);
    }
}

fn key(server: &str, series: &str) -> String {
    let profile = crate::app::ctx().state::<crate::silo::SiloState>().save_target(server);
    format!("{server}.{}.{series}", profile.map(|t| t.profile).unwrap_or_default())
}

fn title(t: Option<&String>, embedded: Option<&String>) -> Option<String> {
    t.or(embedded).cloned()
}

/// Remember what the viewer picked on an episode. `audio`/`subtitle` `None` leaves that pick as it was;
/// `subtitle: Some(None)` is "off".
pub fn remember(server: &str, w: &WatchDetail, v: &FileVersion, audio: Option<u32>, subtitle: Option<Option<i64>>) {
    let Some(series) = &w.series_id else { return };
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let p = path();
    let Ok(mut m) = load_from(&p) else {
        tracing::warn!("player memory unreadable; skipping track pick save");
        return;
    };
    let picks = m.tracks.entry(key(server, series)).or_default();
    record(picks, v, audio, subtitle);
    save_to(&p, &m);
}

fn record(picks: &mut Picks, v: &FileVersion, audio: Option<u32>, subtitle: Option<Option<i64>>) {
    if let Some(a) = audio.and_then(|i| v.audio_tracks.get(i as usize)) {
        picks.audio = Some(AudioPick {
            language: a.language.clone(),
            codec: a.codec.clone(),
            channels: a.channels,
            title: title(a.title.as_ref(), a.embedded_title.as_ref()),
        });
    }
    match subtitle {
        Some(None) => picks.subtitle = Some(None),
        Some(Some(i)) => {
            if let Some(s) = v.subtitle_tracks.iter().find(|t| t.index == Some(i)) {
                picks.subtitle = Some(Some(SubtitlePick {
                    language: s.language.clone(),
                    codec: s.codec.clone(),
                    title: title(s.title.as_ref(), s.embedded_title.as_ref()),
                    forced: s.forced,
                    hearing_impaired: s.hearing_impaired,
                }));
            }
        }
        None => {}
    }
}

fn best_audio(tracks: &[AudioTrack], p: &AudioPick) -> Option<u32> {
    let mut best = None;
    let mut best_score = -1;
    for (i, t) in tracks.iter().enumerate() {
        if !same_language(t.language.as_deref(), p.language.as_deref()) {
            continue;
        }
        let tt = title(t.title.as_ref(), t.embedded_title.as_ref());
        let score = i32::from(t.codec.is_some() && t.codec == p.codec) * 2
            + i32::from(t.channels.is_some() && t.channels == p.channels) * 2
            + i32::from(tt.is_some() && tt == p.title);
        if score > best_score {
            best = Some(i as u32);
            best_score = score;
        }
    }
    best
}

fn best_subtitle(tracks: &[SubtitleTrack], p: &SubtitlePick) -> Option<i64> {
    let mut best = None;
    let mut best_score = -1;
    for t in tracks {
        if t.index.is_none() || t.forced != p.forced || !same_language(t.language.as_deref(), p.language.as_deref()) {
            continue;
        }
        let tt = title(t.title.as_ref(), t.embedded_title.as_ref());
        let score = i32::from(t.hearing_impaired == p.hearing_impaired) * 4
            + i32::from(t.codec.is_some() && t.codec == p.codec) * 2
            + i32::from(tt.is_some() && tt == p.title);
        if score > best_score {
            best = t.index;
            best_score = score;
        }
    }
    best
}

/// The episode's choice with the series' remembered picks applied. A pick with no matching track falls back to the
/// default; subtitles "off" still keeps a forced track the defaults chose.
pub fn apply(server: &str, w: &WatchDetail, choice: Choice) -> Choice {
    let Some(series) = &w.series_id else { return choice };
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let picks = load_from(&path())
        .ok()
        .and_then(|mut m| {
            // Picks saved before 3.2 have no profile in their key.
            let old = m.tracks.remove(&format!("{server}.{series}"));
            m.tracks.remove(&key(server, series)).or(old)
        })
        .unwrap_or_default();
    apply_picks(&picks, w, choice)
}

fn apply_picks(picks: &Picks, w: &WatchDetail, choice: Choice) -> Choice {
    let Some(v) = w.versions.iter().find(|v| v.file_id == choice.file_id) else {
        return choice;
    };
    let audio = picks
        .audio
        .as_ref()
        .and_then(|p| best_audio(&v.audio_tracks, p))
        .or(choice.audio_index);
    let mut subtitle = if audio == choice.audio_index {
        choice.subtitle_index
    } else {
        default_subtitle(w, v, audio)
    };
    match &picks.subtitle {
        Some(None) => {
            let forced = v
                .subtitle_tracks
                .iter()
                .find(|t| t.index.is_some() && t.index == subtitle)
                .is_some_and(|t| t.forced);
            if !forced {
                subtitle = None;
            }
        }
        Some(Some(p)) => subtitle = best_subtitle(&v.subtitle_tracks, p).or(subtitle),
        None => {}
    }
    Choice {
        file_id: choice.file_id,
        audio_index: audio,
        subtitle_index: subtitle,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version() -> FileVersion {
        let audio = |lang: &str, codec: &str, ch: i64| AudioTrack {
            language: Some(lang.into()),
            codec: Some(codec.into()),
            channels: Some(ch),
            ..AudioTrack::default()
        };
        let sub = |i: i64, lang: &str, forced: bool, sdh: bool| SubtitleTrack {
            index: Some(i),
            language: Some(lang.into()),
            forced,
            hearing_impaired: sdh,
            ..SubtitleTrack::default()
        };
        FileVersion {
            file_id: "f".into(),
            audio_tracks: vec![audio("eng", "eac3", 6), audio("ger", "ac3", 6), audio("ger", "eac3", 2)],
            subtitle_tracks: vec![
                sub(0, "ger", true, false),
                sub(1, "eng", false, false),
                sub(2, "eng", false, true),
            ],
            ..FileVersion::default()
        }
    }

    #[test]
    fn picks_carry_over_by_description() {
        let v = version();
        let w = WatchDetail {
            series_id: Some("s".into()),
            versions: vec![v.clone()],
            ..WatchDetail::default()
        };
        let mut picks = Picks::default();
        record(&mut picks, &v, Some(2), Some(Some(2)));
        let start = Choice {
            file_id: "f".into(),
            audio_index: Some(0),
            subtitle_index: None,
        };
        let got = apply_picks(&picks, &w, start.clone());
        assert_eq!((got.audio_index, got.subtitle_index), (Some(2), Some(2)));
        // Off keeps a forced track, drops a normal one.
        record(&mut picks, &v, None, Some(None));
        let forced = Choice {
            subtitle_index: Some(0),
            ..start.clone()
        };
        assert_eq!(apply_picks(&picks, &w, forced).subtitle_index, Some(0));
        let normal = Choice {
            subtitle_index: Some(1),
            audio_index: Some(2),
            ..start
        };
        assert_eq!(apply_picks(&picks, &w, normal).subtitle_index, None);
        // Off survives a round trip as null; nothing picked stays missing.
        let json = serde_json::to_string(&picks).unwrap_or_default();
        assert!(json.contains("\"subtitle\":null"), "{json}");
        let back: Picks = serde_json::from_str(&json).unwrap_or_default();
        assert_eq!(back, picks);
        let empty: Picks = serde_json::from_str("{}").unwrap_or_default();
        assert_eq!(empty.subtitle, None);
    }

    #[test]
    fn corrupt_memory_file_is_backed_up_and_atomic_save_roundtrips() {
        let dir = std::env::temp_dir().join(format!("granary-mem-{}", uuid::Uuid::new_v4()));
        let p = dir.join("player.json");
        assert!(std::fs::create_dir_all(&dir).is_ok());
        assert!(std::fs::write(&p, "{not valid json").is_ok());
        assert_eq!(load_from(&p).ok().map(|m| m.fullscreen), Some(None));
        assert!(dir.join("player.json.corrupt").exists());
        let saved = Memory {
            fullscreen: Some(true),
            tracks: BTreeMap::new(),
        };
        save_to(&p, &saved);
        assert_eq!(load_from(&p).ok().and_then(|m| m.fullscreen), Some(true));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
