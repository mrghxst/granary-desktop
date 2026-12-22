//! A title's theme tune on its page, as in the web app (`silo-server/web/src/lib/themeMusic.ts@749db96a`) and the
//! WebView build's `themeMusic.ts`: quiet (35 %), faded in and out, stopped when playback starts or the page is left.
//! The host fetches the audio (`catalog::theme_audio`); a second, audio-only libmpv handle plays it from memory.
use crate::app::ctx;
use granary_player::PlayerBackend;
use granary_player::mpv::{MemoryFiles, Mpv};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

const VOLUME: u32 = 35;
const FADE: Duration = Duration::from_millis(600);
const PROTOCOL: &str = "granary-theme";

struct Tune {
    mpv: Arc<Mpv>,
    files: Arc<MemoryFiles>,
}

/// The handle, made on the first tune and kept (an idle mpv costs little).
static TUNE: OnceLock<Option<Tune>> = OnceLock::new();
/// The tune playing or loading (`owner/theme`), empty for none.
static KEY: Mutex<String> = Mutex::new(String::new());
/// Serializes mpv loadfile/stop calls so a late load never races with stop(true).
static MPV_LOCK: Mutex<()> = Mutex::new(());
/// Bumped on every change: a fetch or fade that finishes late belongs to an older tune.
static GENERATION: AtomicU64 = AtomicU64::new(0);

fn tune() -> Option<&'static Tune> {
    TUNE.get_or_init(|| {
        let options: Vec<(String, String)> = [
            ("vid", "no"),
            ("video", "no"),
            ("audio-display", "no"),
            ("idle", "yes"),
            ("config", "no"),
            ("terminal", "no"),
            ("input-default-bindings", "no"),
            ("volume", "0"),
        ]
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect();
        let made = Mpv::new(&options).and_then(|mpv| {
            let files = Arc::new(MemoryFiles::default());
            mpv.add_memory_protocol(PROTOCOL, Arc::clone(&files))?;
            // Events are read and dropped so the queue never fills.
            mpv.spawn_events(|_| {})
                .map_err(|e| granary_player::PlayerError::Unavailable(e.to_string()))?;
            Ok(Tune { mpv, files })
        });
        made.map_err(|e| tracing::warn!(error = %e, "theme music: no audio player"))
            .ok()
    })
    .as_ref()
}

fn lock_key() -> std::sync::MutexGuard<'static, String> {
    KEY.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Raise or lower the volume in steps over [`FADE`]; gives up when another tune took over.
fn fade(t: &Tune, from: u32, to: u32, generation: u64) -> bool {
    const STEPS: u32 = 12;
    for i in 1..=STEPS {
        if GENERATION.load(Ordering::SeqCst) != generation {
            return false;
        }
        let v = from as f64 + (to as f64 - from as f64) * f64::from(i) / f64::from(STEPS);
        let _ = t.mpv.set_property("volume", &format!("{v:.0}"));
        std::thread::sleep(FADE / STEPS);
    }
    true
}

/// The page of a title opened (UI thread): play its first theme when the setting is on and nothing plays. Moving
/// between pages of one series keeps the tune going (they share an owner).
pub fn title(themes: Option<&granary_silo_api::catalog::ThemeSongSet>) {
    let settings = ctx().state::<crate::settings::SettingsStore>().current();
    let wanted = themes.and_then(|t| Some((t.owner_id.clone(), t.items.first()?.id.clone())));
    let Some((owner, theme)) = wanted.filter(|_| settings.theme_music && !crate::player::is_active()) else {
        stop(false);
        return;
    };
    let looped = settings.theme_music_loop;
    let key = format!("{owner}/{theme}");
    if *lock_key() == key {
        // Still loading: the thread that starts it uses the current setting.
        if let Some(t) = TUNE.get().and_then(Option::as_ref) {
            let _ = t.mpv.set_property("loop-file", if looped { "inf" } else { "no" });
        }
        return;
    }
    stop(false);
    *lock_key() = key;
    // A newer generation also ends the fade-out of the tune before.
    let generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    let server = ctx().server();
    crate::shim::async_runtime::spawn(async move {
        let bytes = match crate::catalog::theme_audio(ctx().state(), server, owner, theme).await {
            Ok(bytes) => bytes,
            // Themes are optional: a refused grant never disturbs the page.
            Err(e) => {
                tracing::debug!(error = %e.message, "theme music not available");
                return;
            }
        };
        if GENERATION.load(Ordering::SeqCst) != generation {
            return;
        }
        let _ = std::thread::Builder::new().name("theme-music".into()).spawn(move || {
            if GENERATION.load(Ordering::SeqCst) != generation {
                return;
            }
            let Some(t) = tune() else { return };
            let name = format!("{PROTOCOL}://{generation}");
            let loaded = {
                let _guard = MPV_LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if GENERATION.load(Ordering::SeqCst) != generation {
                    return;
                }
                t.files.insert(name.clone(), Arc::from(bytes));
                let _ = t.mpv.set_property("volume", "0");
                let _ = t.mpv.set_property("loop-file", if looped { "inf" } else { "no" });
                t.mpv.command(&["loadfile", &name]).is_ok()
            };
            if loaded {
                // Let the file open before fading in.
                std::thread::sleep(Duration::from_millis(150));
                fade(t, 0, VOLUME, generation);
            }
            t.files.remove(&name);
        });
    });
}

/// Stop the tune: faded out, or at once (playback is starting).
pub fn stop(now: bool) {
    let had = !std::mem::take(&mut *lock_key()).is_empty();
    let generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    if !had {
        return;
    }
    let Some(t) = TUNE.get().and_then(Option::as_ref) else {
        return;
    };
    let _ = std::thread::Builder::new().name("theme-fade".into()).spawn(move || {
        // Neither mpv's command queue nor the previous load may block a UI click.
        if now {
            let _guard = MPV_LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if GENERATION.load(Ordering::SeqCst) == generation {
                let _ = t.mpv.command(&["stop"]);
            }
            return;
        }
        let from = t
            .mpv
            .get_property("volume")
            .and_then(|v| v.parse::<f64>().ok())
            .map_or(VOLUME, |v| v.round().clamp(0.0, 100.0) as u32);
        if fade(t, from, 0, generation) {
            let _guard = MPV_LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if GENERATION.load(Ordering::SeqCst) == generation {
                let _ = t.mpv.command(&["stop"]);
            }
        }
    });
}
