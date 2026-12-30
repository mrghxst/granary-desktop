//! User settings (`%APPDATA%\Granary\settings.json`). Every field has a default, unknown fields are dropped and values
//! are clamped/normalised on load and save, so a hand-edited or older file can never put the player into an invalid
//! state. Defaults target the primary setup (OLED desktop HDR monitor); TV/receiver features are opt-in.

use granary_silo_api::registry::{read_retrying, write_atomic};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// `system`, `en` or `de`.
    pub language: String,
    /// Theme ID (see `crate::themes::IDS`).
    pub theme: String,
    /// Quality tags (4K, HDR, audio) on poster cards.
    pub poster_tags: bool,
    /// Start in TV mode: full screen with a larger interface (opt-in, ADR-0018).
    pub tv_mode: bool,
    /// The Home banner and a title's artwork fill the page's width instead of a framed box (opt-in).
    pub edge_artwork: bool,
    /// Play a title's theme tune quietly on its page (opt-in, as on the server).
    pub theme_music: bool,
    /// Repeat the theme tune while the page is open.
    pub theme_music_loop: bool,
    /// Check for new versions and download them in the background; installing waits for "Restart to update".
    pub auto_update: bool,
    /// Also offer pre-releases (betas) as updates: the beta feed lists the newest release of any kind.
    pub update_beta: bool,
    pub player: PlayerSettings,
    pub display: DisplaySettings,
    pub audio: AudioSettings,
    pub subtitles: SubtitleSettings,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PlayerSettings {
    /// mpv `hwdec`: `auto-safe`, `auto-copy-safe` or `no`.
    pub hwdec: String,
    pub autoplay_next: bool,
    /// "Are you still watching?": automatic next episodes in a row before one waits for the viewer (0 = never, ..=20).
    pub still_watching_after: u32,
    /// Seconds per arrow-key seek (1..=120).
    pub seek_step: u32,
    /// Thumbnails over the seek bar, from the sources below.
    pub seek_previews: bool,
    /// Where previews come from, tried in this order (ADR-0011): the `server`'s own, `seekr` (needs a key),
    /// `local` decoding. Every id appears exactly once.
    pub preview_sources: Vec<PreviewSource>,
    /// The picture's colours glow into the black bars of wide films while the controls show (opt-in).
    pub ambient_letterbox: bool,
    /// Rendering quality (ADR-0012): `auto` (lighter on integrated GPUs), `fast`, `balanced`, `high` or `max`.
    pub render_quality: String,
    /// Video Super Resolution for SDR video below the monitor resolution (NVIDIA RTX, Intel Arc/Xe; opt-in).
    pub super_resolution: bool,
    /// NVIDIA RTX Video HDR for SDR video while Windows HDR is on (opt-in).
    pub rtx_hdr: bool,
    /// Dolby Vision metadata is used; off plays the HDR10/HLG base layer of profiles 7 and 8.
    pub dolby_vision: bool,
    /// The user's own `mpv.conf` is used (ADR-0002, amendment 3). Off until there is one ([`SettingsStore::load`]).
    pub user_conf: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PreviewSource {
    pub id: String,
    pub enabled: bool,
}

impl Default for PreviewSource {
    fn default() -> Self {
        Self {
            id: String::new(),
            enabled: true,
        }
    }
}

pub const PREVIEW_SOURCE_IDS: [&str; 3] = ["server", "seekr", "local"];

fn default_preview_sources() -> Vec<PreviewSource> {
    PREVIEW_SOURCE_IDS
        .iter()
        .map(|id| PreviewSource {
            id: (*id).to_owned(),
            enabled: true,
        })
        .collect()
}

impl PlayerSettings {
    /// Whether previews from this source are wanted (master switch included).
    pub fn preview_source_on(&self, id: &str) -> bool {
        self.seek_previews && self.preview_sources.iter().any(|s| s.id == id && s.enabled)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DisplaySettings {
    /// Windows HDR switching: `off`, `content` (HDR content only, default) or `always` (ADR-0006).
    pub hdr_mode: String,
    /// Refresh strategy: `auto` (VRR → fits → exact multiple → resample, default), `match` (match content exactly,
    /// TVs) or `never`.
    pub refresh: String,
    /// Per-monitor preferences keyed by the reboot-stable monitor device path.
    pub monitors: BTreeMap<String, MonitorSettings>,
}

/// Preferences for one monitor (Phase 7). Missing values use DXGI and the global strategy.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MonitorSettings {
    /// Friendly name when the entry was saved (shown in the UI; not used for matching).
    pub name: String,
    /// The monitor runs VRR (G-SYNC/FreeSync) for video: never switch its refresh (no Windows API reports VRR).
    pub vrr: bool,
    /// Peak luminance override in nits (80..=10000), e.g. from the HDR Calibration app.
    pub peak_nits: Option<f64>,
    /// Black level override in nits (0..=5); 0 = perfect black (OLED).
    pub black_nits: Option<f64>,
    /// `default` (global strategy), `auto`, `match` or `never`.
    pub refresh: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AudioSettings {
    pub passthrough: bool,
    /// Subset of `ac3`, `eac3`, `dts`, `dts-hd`, `truehd`.
    pub passthrough_codecs: Vec<String>,
    /// `auto` (device layout), `stereo` (downmix, default), `5.1` or `7.1`.
    pub channels: String,
    /// WASAPI exclusive mode (opt-in).
    pub exclusive: bool,
    /// mpv `audio-device` name; `auto` follows the Windows default device.
    pub device: String,
    /// Normalise the level of downmixes (5.1/7.1 → stereo) so they do not clip.
    pub normalize_downmix: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SubtitleSettings {
    /// mpv `sub-scale` (0.5..=2.0).
    pub scale: f64,
    pub prefer_sdh: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            language: "system".into(),
            theme: "midnight-cinema".into(),
            poster_tags: false,
            tv_mode: false,
            edge_artwork: false,
            theme_music: false,
            theme_music_loop: false,
            auto_update: true,
            update_beta: false,
            player: PlayerSettings::default(),
            display: DisplaySettings::default(),
            audio: AudioSettings::default(),
            subtitles: SubtitleSettings::default(),
        }
    }
}

impl Default for PlayerSettings {
    fn default() -> Self {
        Self {
            hwdec: "auto-safe".into(),
            autoplay_next: true,
            still_watching_after: 3,
            seek_step: 10,
            seek_previews: true,
            preview_sources: default_preview_sources(),
            ambient_letterbox: false,
            render_quality: "auto".into(),
            super_resolution: false,
            rtx_hdr: false,
            dolby_vision: true,
            user_conf: false,
        }
    }
}

impl Default for DisplaySettings {
    fn default() -> Self {
        Self {
            hdr_mode: "content".into(),
            refresh: "auto".into(),
            monitors: BTreeMap::new(),
        }
    }
}

impl Default for AudioSettings {
    fn default() -> Self {
        Self {
            passthrough: false,
            passthrough_codecs: vec!["ac3".into(), "eac3".into(), "dts".into()],
            channels: "stereo".into(),
            exclusive: false,
            device: "auto".into(),
            normalize_downmix: true,
        }
    }
}

impl Default for SubtitleSettings {
    fn default() -> Self {
        Self {
            scale: 1.0,
            prefer_sdh: false,
        }
    }
}

/// Per-monitor entries kept at most (keys beyond this, by sort order, are dropped).
const MAX_MONITORS: usize = 32;

fn one_of(value: &mut String, allowed: &[&str], fallback: &str) {
    if !allowed.contains(&value.as_str()) {
        *value = fallback.to_owned();
    }
}

impl Settings {
    /// Clamp every value into its valid range; invalid enum strings fall back to the default.
    pub fn normalized(mut self) -> Self {
        one_of(&mut self.language, &["system", "en", "de"], "system");
        one_of(&mut self.theme, crate::themes::IDS, "midnight-cinema");
        one_of(
            &mut self.player.hwdec,
            &["auto-safe", "auto-copy-safe", "no"],
            "auto-safe",
        );
        self.player.seek_step = self.player.seek_step.clamp(1, 120);
        self.player.still_watching_after = self.player.still_watching_after.min(20);
        one_of(
            &mut self.player.render_quality,
            &["auto", "fast", "balanced", "high", "max"],
            "auto",
        );
        // Keep the known sources in the saved order, once each; missing ones come in at their usual place, enabled.
        let mut sources: Vec<PreviewSource> = Vec::new();
        for s in std::mem::take(&mut self.player.preview_sources) {
            if PREVIEW_SOURCE_IDS.contains(&s.id.as_str()) && !sources.iter().any(|x| x.id == s.id) {
                sources.push(s);
            }
        }
        for (i, d) in default_preview_sources().into_iter().enumerate() {
            if !sources.iter().any(|x| x.id == d.id) {
                sources.insert(i.min(sources.len()), d);
            }
        }
        self.player.preview_sources = sources;
        one_of(&mut self.display.hdr_mode, &["off", "content", "always"], "content");
        one_of(&mut self.display.refresh, &["auto", "match", "never"], "auto");
        let valid_key = |k: &String| !k.is_empty() && k.len() <= 512 && !k.chars().any(char::is_control);
        self.display.monitors.retain(|k, _| valid_key(k));
        while self.display.monitors.len() > MAX_MONITORS {
            self.display.monitors.pop_last();
        }
        for m in self.display.monitors.values_mut() {
            m.name = m.name.chars().filter(|c| !c.is_control()).take(128).collect();
            m.peak_nits = m
                .peak_nits
                .filter(|p| p.is_finite() && (80.0..=10_000.0).contains(p))
                .map(f64::round);
            m.black_nits = m
                .black_nits
                .filter(|b| b.is_finite() && (0.0..=5.0).contains(b))
                .map(|b| (b * 10_000.0).round() / 10_000.0);
            one_of(&mut m.refresh, &["default", "auto", "match", "never"], "default");
        }
        one_of(&mut self.audio.channels, &["auto", "stereo", "5.1", "7.1"], "stereo");
        if self.audio.device.is_empty()
            || self.audio.device.len() > 512
            || self.audio.device.chars().any(char::is_control)
        {
            self.audio.device = "auto".into();
        }
        let codecs = ["ac3", "eac3", "dts", "dts-hd", "truehd"];
        let mut picked: Vec<String> = codecs
            .iter()
            .filter(|c| self.audio.passthrough_codecs.iter().any(|p| p == *c))
            .map(|c| (*c).to_owned())
            .collect();
        picked.dedup();
        self.audio.passthrough_codecs = picked;
        self.subtitles.scale = if self.subtitles.scale.is_finite() {
            (self.subtitles.scale.clamp(0.5, 2.0) * 10.0).round() / 10.0
        } else {
            1.0
        };
        self
    }
}

/// Settings file plus the in-memory copy commands read.
pub struct SettingsStore {
    path: PathBuf,
    current: Mutex<Settings>,
    /// The file exists but could not be read at start: never overwrite it with defaults.
    unreadable: bool,
}

impl SettingsStore {
    /// Load, falling back to defaults for a missing file; a corrupt file is kept as `settings.json.bad`. A file that
    /// cannot be read (locked by a virus scanner) also gives defaults, and nothing is saved until the next start.
    pub fn load(path: PathBuf) -> Self {
        let mut unreadable = false;
        let mut conf_chosen = false;
        let mut current = match read_retrying(&path) {
            Ok(Some(text)) => match serde_json::from_str::<Settings>(&text) {
                Ok(s) => {
                    conf_chosen = text.contains("\"userConf\"");
                    s.normalized()
                }
                Err(e) => {
                    tracing::warn!(error = %e, "settings.json unreadable; using defaults");
                    let _ = std::fs::rename(&path, path.with_extension("json.bad"));
                    Settings::default()
                }
            },
            Ok(None) => Settings::default(),
            Err(e) => {
                tracing::error!(error = %e, "settings.json cannot be read; using defaults, saving is off");
                unreadable = true;
                Settings::default()
            }
        };
        // Without a file the switch is off (3.10.0 saved it as on for everyone). A file from before there was a
        // switch stays in use.
        let conf = path.with_file_name("mpv.conf").is_file();
        current.player.user_conf = conf && (current.player.user_conf || !conf_chosen);
        Self {
            path,
            current: Mutex::new(current),
            unreadable,
        }
    }

    pub async fn get(&self) -> Settings {
        self.current()
    }

    /// Synchronous snapshot (the player host reads it from blocking display code).
    pub fn current(&self) -> Settings {
        match self.current.lock() {
            Ok(s) => s.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        }
    }

    pub async fn set(&self, next: Settings) -> std::io::Result<Settings> {
        if self.unreadable {
            return Err(std::io::Error::other("settings.json could not be read at start"));
        }
        let next = next.normalized();
        let mut cur = match self.current.lock() {
            Ok(c) => c,
            Err(poisoned) => poisoned.into_inner(),
        };
        let json = serde_json::to_vec_pretty(&next).map_err(std::io::Error::other)?;
        write_atomic(&self.path, &json)?;
        *cur = next.clone();
        Ok(next)
    }
}

pub async fn settings_set(
    store: crate::shim::State<'_, SettingsStore>,
    host: Option<crate::shim::State<'_, crate::playback::host::PlayerHost>>,
    settings: Settings,
) -> Result<Settings, crate::silo::CommandError> {
    let saved = store.set(settings).await.map_err(|e| {
        tracing::error!(error = %e, "could not save settings");
        crate::silo::CommandError::storage(e.to_string())
    })?;
    // Audio options apply live where mpv allows; the display policy applies from the next playback.
    if let Some(host) = host {
        host.send(crate::playback::host::Cmd::SettingsChanged);
    }
    Ok(saved)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_normalisation() {
        let s: Settings = serde_json::from_str(
            r#"{"language":"fr","theme":"true-black","player":{"seekStep":900,"hwdec":"vulkan"},
                "audio":{"passthroughCodecs":["truehd","bogus","ac3","ac3"],"channels":"9.2"},
                "subtitles":{"scale":7.77},"unknownFutureSetting":1}"#,
        )
        .unwrap();
        let s = s.normalized();
        assert_eq!(s.language, "system");
        assert_eq!(s.theme, "true-black");
        assert_eq!((s.player.hwdec.as_str(), s.player.seek_step), ("auto-safe", 120));
        assert!(s.player.autoplay_next, "missing nested fields keep their defaults");
        assert_eq!(s.audio.passthrough_codecs, vec!["ac3", "truehd"]);
        assert_eq!(s.audio.channels, "stereo");
        assert_eq!(s.audio.device, "auto");
        assert!(s.audio.normalize_downmix);
        assert_eq!(s.display.hdr_mode, "content");
        assert!((s.subtitles.scale - 2.0).abs() < f64::EPSILON);
        assert!(
            s.display.refresh == "auto" && !s.audio.passthrough && !s.audio.exclusive,
            "OLED-desktop defaults; receiver features opt-in"
        );
    }

    #[test]
    fn preview_sources_keep_order_and_fill_gaps() {
        let s: Settings = serde_json::from_str(
            r#"{"player":{"previewSources":[{"id":"local","enabled":true},{"id":"bogus"},
                {"id":"seekr","enabled":false},{"id":"local","enabled":false}]}}"#,
        )
        .unwrap();
        let s = s.normalized();
        let ids: Vec<(&str, bool)> = s
            .player
            .preview_sources
            .iter()
            .map(|p| (p.id.as_str(), p.enabled))
            .collect();
        assert_eq!(ids, vec![("server", true), ("local", true), ("seekr", false)]);
        assert!(s.player.preview_source_on("local") && !s.player.preview_source_on("seekr"));
        let d = Settings::default().normalized();
        let ids: Vec<&str> = d.player.preview_sources.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["server", "seekr", "local"]);
    }

    #[test]
    fn the_own_mpv_conf_is_off_until_there_is_one() {
        let dir = std::env::temp_dir().join(format!("granary-userconf-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (file, conf) = (dir.join("settings.json"), dir.join("mpv.conf"));
        let on = |saved: Option<&str>| {
            let _ = std::fs::remove_file(&file);
            if let Some(text) = saved {
                std::fs::write(&file, text).unwrap();
            }
            SettingsStore::load(file.clone()).current().player.user_conf
        };
        let (yes, no) = (r#"{"player":{"userConf":true}}"#, r#"{"player":{"userConf":false}}"#);
        assert!(!on(None) && !on(Some("{}")) && !on(Some(no)));
        assert!(!on(Some(yes)), "3.10.0 saved it as on without a file");
        std::fs::write(&conf, "").unwrap();
        assert!(on(Some("{}")) && on(None), "a file from before the switch stays in use");
        assert!(on(Some(yes)) && !on(Some(no)), "a choice is kept");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn monitor_preferences_are_clamped() {
        let s: Settings = serde_json::from_str(
            r#"{"display":{"hdrMode":"sometimes","refresh":"match","monitors":{
                "MON-A":{"name":"OLED","vrr":true,"peakNits":1013.4,"blackNits":0,"refresh":"x"},
                "bad":{"peakNits":20000,"blackNits":-1},"":{"vrr":true}}},"audio":{"device":""}}"#,
        )
        .unwrap();
        let s = s.normalized();
        assert_eq!(s.display.hdr_mode, "content");
        assert_eq!(s.display.refresh, "match");
        assert_eq!(s.display.monitors.len(), 2, "empty key dropped");
        let oled = &s.display.monitors["MON-A"];
        assert_eq!(
            (oled.peak_nits, oled.black_nits, oled.refresh.as_str()),
            (Some(1013.0), Some(0.0), "default")
        );
        assert!(oled.vrr);
        let bad = &s.display.monitors["bad"];
        assert_eq!((bad.peak_nits, bad.black_nits), (None, None));
        assert_eq!(s.audio.device, "auto");
    }

    #[tokio::test]
    async fn store_round_trip_and_corrupt_file() {
        let dir = std::env::temp_dir().join(format!("granary-settings-{}", std::process::id()));
        let path = dir.join("settings.json");
        let _ = std::fs::remove_dir_all(&dir);
        let store = SettingsStore::load(path.clone());
        assert_eq!(store.get().await, Settings::default());
        let s = Settings {
            theme: "true-black".into(),
            ..Settings::default()
        };
        store.set(s.clone()).await.unwrap();
        assert_eq!(SettingsStore::load(path.clone()).get().await.theme, "true-black");
        std::fs::write(&path, "{not json").unwrap();
        assert_eq!(SettingsStore::load(path.clone()).get().await, Settings::default());
        assert!(path.with_extension("json.bad").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn an_unreadable_file_is_never_overwritten() {
        let dir = std::env::temp_dir().join(format!("granary-settings-locked-{}", std::process::id()));
        let path = dir.join("settings.json");
        // A folder in its place fails every read, as a lock does.
        std::fs::create_dir_all(&path).unwrap();
        let store = SettingsStore::load(path.clone());
        assert_eq!(store.get().await, Settings::default());
        // Readable again, as after the scan: still not overwritten with the defaults.
        std::fs::remove_dir(&path).unwrap();
        std::fs::write(&path, "mine").unwrap();
        assert!(store.set(Settings::default()).await.is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "mine");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
