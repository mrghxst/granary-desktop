//! What the user's own `mpv.conf` sets (ADR-0002, amendment 3). mpv answers it, not a parser of ours: the file is loaded
//! into short-lived headless handles, so other names of an option, quotes, `no-` forms, profiles and nested files all
//! count exactly as they do in the player.
use crate::PlayerError;
use crate::backend::PlayerBackend;
use crate::mpv::Mpv;
use crate::options;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// The options Granary sets again for every title, each with a value that differs from [`options::desktop_baseline`]
/// and from mpv's default. `vf` is not here: Granary adds its filters after the ones of the file.
pub const MANAGED: &[(&str, &str)] = &[
    // Not one of Granary's own choices, which the presets carry already.
    ("hwdec", "vdpau"),
    ("target-peak", "333"),
    ("target-contrast", "333"),
    ("hdr-reference-white", "333"),
    ("video-sync", "display-desync"),
    ("video-sync-max-factor", "7"),
    ("display-fps-override", "33"),
    ("audio-device", "granary-probe"),
    ("audio-exclusive", "yes"),
    ("audio-spdif", "truehd"),
    ("audio-channels", "mono"),
    ("audio-normalize-downmix", "yes"),
    ("audio-fallback-to-null", "yes"),
    ("scale", "bicubic"),
    ("dscale", "bicubic"),
    ("cscale", "bicubic"),
    ("scale-antiring", "0.33"),
    ("dither", "no"),
    ("correct-downscaling", "no"),
    ("linear-downscaling", "no"),
    ("sigmoid-upscaling", "no"),
    ("deband", "no"),
    ("hdr-compute-peak", "no"),
    ("allow-delayed-peak-detect", "yes"),
    ("hdr-peak-percentile", "33"),
    ("hdr-contrast-recovery", "0.33"),
    ("sub-font", "granary-probe"),
    ("sub-font-size", "33"),
    ("sub-color", "#FF010203"),
    ("sub-border-style", "opaque-box"),
    ("sub-outline-size", "3.3"),
    ("sub-outline-color", "#FF010203"),
    ("sub-shadow-offset", "3.3"),
    // Two names of one option in mpv.
    ("sub-shadow-color", "#FF010203"),
    ("sub-back-color", "#FF010203"),
    ("sub-align-y", "top"),
    ("sub-pos", "33"),
    ("sub-scale", "3.3"),
    ("sub-visibility", "no"),
    ("sub-delay", "3.3"),
    ("speed", "1.33"),
    ("video-zoom", "0.33"),
    ("video-aspect-override", "1.33"),
    // Switched on for a moment around each jump.
    ("video-latency-hacks", "yes"),
    // Switched for a moment around a change of the audio track.
    ("gapless-audio", "yes"),
    // Carried over to a new player.
    ("volume", "33"),
    ("mute", "yes"),
    // Smaller for trailers.
    ("hr-seek", "no"),
    ("cache-pause-wait", "3.3"),
    ("cache-secs", "33"),
    ("demuxer-max-bytes", "33MiB"),
    ("demuxer-max-back-bytes", "33MiB"),
    ("stream-buffer-size", "33KiB"),
];

/// Keeps a probe from acting: no window, script, pipe or log file. Set after the user's file; nothing is ever played.
const QUIET: &[(&str, &str)] = &[
    ("config", "no"),
    ("terminal", "no"),
    ("idle", "yes"),
    ("force-window", "no"),
    ("scripts", ""),
    ("load-scripts", "no"),
    ("load-auto-profiles", "no"),
    ("load-stats-overlay", "no"),
    ("load-console", "no"),
    ("load-select", "no"),
    ("load-commands", "no"),
    ("load-positioning", "no"),
    ("load-context-menu", "no"),
    ("osc", "no"),
    ("ytdl", "no"),
    ("priority", "no"),
    ("media-controls", "no"),
    ("input-ipc-server", ""),
    ("input-ipc-client", ""),
    ("log-file", ""),
    ("dump-stats", ""),
    ("stream-record", ""),
];

/// The user's file as the player last read it. The default is "no file".
#[derive(Debug, Clone, Default, PartialEq)]
pub struct UserConf {
    /// The file, when it is used.
    pub file: Option<PathBuf>,
    pub modified: Option<SystemTime>,
    /// The [`MANAGED`] options it sets, with its values.
    pub owned: BTreeMap<String, String>,
    /// Every option it sets or changes.
    pub changes: BTreeMap<String, String>,
    /// Options it names that Granary keeps ([`options::forced`]).
    pub kept: Vec<String>,
    /// What mpv said about lines it could not use.
    pub problems: Vec<String>,
}

type Options = Vec<(String, String)>;

fn probe(presets: &Options, other: &[(&str, &str)], file: Option<&Path>) -> Result<(Mpv, Vec<String>), PlayerError> {
    let own = |l: &[(&str, &str)]| -> Options { l.iter().map(|(k, v)| ((*k).into(), (*v).into())).collect() };
    let mut o = presets.clone();
    o.extend(own(other));
    o.extend(file.map(options::include));
    o.extend(own(QUIET));
    Mpv::checked(&o)
}

/// The options a file names itself, for the few whose effect a probe must not have. Sections apply only when a profile
/// is used, so they do not count.
fn named(text: &str) -> impl Iterator<Item = (&str, &str)> {
    text.lines()
        .map(|l| l.trim_start_matches('\u{feff}').trim())
        .take_while(|l| !l.starts_with('['))
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| {
            let (name, value) = l.split_once('=').unwrap_or((l, ""));
            let name = name.trim().trim_start_matches("--");
            // A # starts a comment, unless the value is in quotes.
            let value = value.trim();
            let value = match value.chars().next() {
                Some(quote @ ('"' | '\'')) => value[1..].split(quote).next(),
                _ => value.split('#').next(),
            };
            (
                name.strip_prefix("no-").unwrap_or(name),
                value.unwrap_or_default().trim(),
            )
        })
}

/// mpv says why an option is refused, then where: `Error parsing option x (reason)`, `C:\\…\\mpv.conf:7: setting option
/// x='y' failed.`. One line for both: `mpv.conf:7  x (reason)`.
fn problems<'a>(said: impl Iterator<Item = &'a String>) -> Vec<String> {
    let mut out = Vec::new();
    let mut why: Option<&str> = None;
    for line in said {
        if let Some(reason) = line.strip_prefix("Error parsing option ") {
            out.extend(why.replace(reason).map(str::to_owned));
        } else if let (Some((place, _)), Some(reason)) = (line.split_once(": setting option "), why) {
            let place = place.rsplit(['\\', '/']).next().unwrap_or(place);
            out.push(format!("{place}  {reason}"));
            why = None;
        } else {
            out.push(line.clone());
        }
    }
    out.extend(why.map(str::to_owned));
    out
}

impl UserConf {
    /// Read `file` on top of `presets` ([`options::presets`]). A missing file is the default value; one that mpv does
    /// not start with is not used, and `problems` says why.
    pub fn read(file: &Path, presets: &Options) -> Self {
        let Ok(meta) = std::fs::metadata(file) else {
            return Self::default();
        };
        let mut conf = Self {
            file: Some(file.to_owned()),
            modified: meta.modified().ok(),
            ..Self::default()
        };
        if let Err(e) = conf.ask_mpv(file, presets) {
            conf.file = None;
            conf.problems = vec![e.to_string()];
        }
        conf
    }

    fn ask_mpv(&mut self, file: &Path, presets: &Options) -> Result<(), PlayerError> {
        let (without, before) = probe(presets, &[], None)?;
        let (with, said) = probe(presets, &[], Some(file))?;
        // The same file over other values: what it sets comes out the same both times. A list it only adds to does
        // not, but differs from the one without the file.
        let (over_others, _) = probe(presets, MANAGED, Some(file))?;
        self.problems = problems(said.iter().filter(|l| !before.contains(l)));
        for (name, _) in MANAGED {
            if let Some(v) = with.get_property(name)
                && (over_others.get_property(name).as_ref() == Some(&v)
                    || without.get_property(name).is_some_and(|w| w != v))
            {
                self.owned.insert((*name).to_owned(), v);
            }
        }
        for name in with.get_property("options").unwrap_or_default().split(',') {
            let option = format!("options/{name}");
            let value = with.get_property(&option);
            // An option with several names is listed under its own.
            if value != without.get_property(&option)
                && with.get_property(&format!("option-info/{name}/name")).as_deref() == Some(name)
            {
                self.changes.insert(name.to_owned(), value.unwrap_or_default());
            }
        }
        for (name, value) in &self.owned {
            if with.get_property(&format!("option-info/{name}/name")).as_deref() == Some(name) {
                self.changes.insert(name.clone(), value.clone());
            }
        }
        let forced = options::forced(0);
        let keeps = |name: &str| forced.iter().any(|(k, _)| k == name);
        let text = std::fs::read(file).unwrap_or_default();
        for (name, value) in named(&String::from_utf8_lossy(&text)) {
            if keeps(name) {
                if !self.kept.iter().any(|k| k == name) {
                    self.kept.push(name.to_owned());
                }
            } else if (name.starts_with("script") || QUIET.iter().any(|(k, _)| *k == name))
                && !self.problems.iter().any(|p| p.contains(&format!("  {name} (")))
            {
                self.changes.insert(name.to_owned(), value.to_owned());
            }
        }
        // Also those of a nested file.
        let nested: Vec<String> = self.changes.keys().filter(|k| keeps(k)).cloned().collect();
        for name in nested {
            self.changes.remove(&name);
            if !self.kept.contains(&name) {
                self.kept.push(name);
            }
        }
        Ok(())
    }

    /// `options` with the file's values in place of Granary's.
    pub fn over(&self, mut options: Options) -> Options {
        for (name, value) in &mut options {
            if let Some(v) = self.owned.get(name) {
                value.clone_from(v);
            }
        }
        options
    }
}
