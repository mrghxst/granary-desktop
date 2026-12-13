//! The player controls window over the video, and starting playback (the WebView build's `PlayerProvider` and
//! `PlayerView`, reduced to what the controls show).
use crate::app::{ctx, toast, toast_error};
use crate::catalog::{self, PlayRequest};
use crate::party;
use crate::play::{self, format_time, track_label};
use crate::playback::controller::SubtitleChoice;
use crate::playback::host::PlayerHost;
use crate::silo::{CommandError, SiloState};
use crate::{AppWindow, Choice, Player as PlayerGlobal, PlayerWindow};
use granary_silo_api::catalog::{Episode, WatchDetail};
use granary_silo_api::playback::SubtitleInventoryItem;
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::sync::atomic::{AtomicU64, Ordering};

/// The controls window's title; the backend hook makes the window with this title see-through.
pub const TITLE: &str = "Granary controls";

/// Keeps the controls window alive for the app's lifetime.
pub struct Player {
    _window: PlayerWindow,
}

/// What plays now, for the menus, previous/next and autoplay.
struct Now {
    server: String,
    watch: WatchDetail,
    file_id: String,
    audio: Option<u32>,
    /// `off`, `e<stream index>` or `x<track id>`.
    subtitle: String,
    episodes: Vec<Episode>,
    plan_subtitles: Vec<SubtitleInventoryItem>,
}

thread_local! {
    static WIN: RefCell<Option<slint::Weak<PlayerWindow>>> = const { RefCell::new(None) };
    static NOW: RefCell<Option<Now>> = const { RefCell::new(None) };
}

/// Bumped by every start; a slower earlier start that finishes later is dropped.
static STARTS: AtomicU64 = AtomicU64::new(0);

fn with_window(f: impl FnOnce(&PlayerWindow)) {
    if let Some(w) = WIN.with(|w| w.borrow().as_ref().and_then(slint::Weak::upgrade)) {
        f(&w);
    }
}

/// Run on the UI thread with the controls window.
fn on_player(f: impl FnOnce(&PlayerWindow) + Send + 'static) {
    let _ = slint::invoke_from_event_loop(move || {
        with_window(|w| {
            f(w);
            w.window().request_redraw();
        });
    });
}

fn host() -> crate::shim::State<'static, PlayerHost> {
    ctx().state::<PlayerHost>()
}

pub fn create(_main: &AppWindow) -> Result<Player, Box<dyn std::error::Error>> {
    let w = PlayerWindow::new()?;
    wire(&w);
    w.show()?;
    // winit makes the HWND once the event loop runs: wait for it, then hand the window to the host modules.
    let weak = w.as_weak();
    let timer = std::rc::Rc::new(slint::Timer::default());
    let keep = timer.clone();
    let started = std::time::Instant::now();
    timer.start(
        slint::TimerMode::Repeated,
        std::time::Duration::from_millis(16),
        move || {
            let Some(w) = weak.upgrade() else { return keep.stop() };
            if let Some(h) = crate::app::hwnd_of(w.window()) {
                crate::window::attach_overlay(h);
                keep.stop();
            } else if started.elapsed() > std::time::Duration::from_secs(5) {
                tracing::error!("player controls window has no handle");
                keep.stop();
            }
        },
    );
    WIN.with(|c| *c.borrow_mut() = Some(w.as_weak()));
    Ok(Player { _window: w })
}

fn wire(w: &PlayerWindow) {
    let p = w.global::<PlayerGlobal>();
    p.on_time_text(|s| format_time(f64::from(s)).into());
    p.on_toggle_pause(|| {
        if !party::gate(party::Request::TogglePause) {
            crate::playback::commands::player_pause(host(), None);
        }
    });
    p.on_seek(|s| {
        if !party::gate(party::Request::Seek(f64::from(s))) {
            room_seek(f64::from(s));
        }
    });
    p.on_skip(|s| {
        if !party::gate(party::Request::Skip(f64::from(s))) {
            run(async move { crate::playback::commands::player_seek(host(), f64::from(s), true).await });
        }
    });
    p.on_stop(|| {
        party::left_player();
        room_stop();
    });
    p.on_set_volume(|v| {
        set("volume", format!("{:.0}", v.clamp(0.0, 100.0)));
        set("mute", "no".into());
    });
    let weak = w.as_weak();
    p.on_toggle_mute(move || {
        let muted = weak.upgrade().is_some_and(|w| w.global::<PlayerGlobal>().get_muted());
        set("mute", if muted { "no" } else { "yes" }.into());
    });
    p.on_toggle_fullscreen(|| {
        if let Err(e) = crate::playback::commands::player_fullscreen(ctx().app.clone(), None) {
            toast_error(&e);
        }
    });
    p.on_choose_audio(|v| {
        if let Ok(i) = v.parse::<u32>() {
            crate::playback::commands::player_audio(host(), i);
            NOW.with(|n| {
                if let Some(n) = n.borrow_mut().as_mut() {
                    n.audio = Some(i);
                }
            });
            menus();
        }
    });
    p.on_choose_subtitle(|v| {
        let choice = if v == "off" {
            SubtitleChoice::Off
        } else if let Some(i) = v.strip_prefix('e').and_then(|i| i.parse().ok()) {
            SubtitleChoice::Embedded { stream_index: i }
        } else if let Some(id) = v.strip_prefix('x') {
            SubtitleChoice::External {
                track_id: id.to_owned(),
            }
        } else {
            return;
        };
        NOW.with(|n| {
            if let Some(n) = n.borrow_mut().as_mut() {
                n.subtitle = v.to_string();
            }
        });
        menus();
        run(async move { crate::playback::commands::player_subtitle(host(), choice).await });
    });
    p.on_previous(|| step(-1));
    p.on_next(|| step(1));
}

/// Run a player command; its failure is a toast.
fn run(fut: impl std::future::Future<Output = Result<(), CommandError>> + Send + 'static) {
    crate::shim::async_runtime::spawn(async move {
        if let Err(e) = fut.await {
            toast_error(&e);
        }
    });
}

fn set(name: &str, value: String) {
    let name = name.to_owned();
    run(async move { crate::playback::commands::player_set(host(), name, value).await });
}

/// Previous or next episode.
fn step(by: i32) {
    let target = NOW.with(|n| {
        let n = n.borrow();
        let n = n.as_ref()?;
        let i = n.episodes.iter().position(|e| e.content_id == n.watch.content_id)? as i32 + by;
        let e = n.episodes.get(usize::try_from(i).ok()?)?;
        Some(e.content_id.clone())
    });
    if let Some(id) = target {
        start(id, Start::default());
    }
}

#[derive(Default, Clone)]
struct Start {
    from_start: bool,
    /// Autoplay: nobody pressed Play, so a failure is told, not thrown.
    automatic: bool,
    /// Tracks picked on the title page; otherwise the profile's defaults.
    choice: Option<play::Choice>,
    /// A quality picked on the title page for this play only.
    quality: Option<String>,
    /// A Watch Party's selection: its file and where the room is.
    file: Option<String>,
    at: Option<f64>,
}

/// Play or resume an item (a card's or the detail page's Play button).
pub fn play(id: String, from_start: bool) {
    start(
        id,
        Start {
            from_start,
            ..Start::default()
        },
    );
}

/// Play a Watch Party's selection from where the room is.
pub fn play_room(server: String, id: String, file: Option<String>, at: f64) {
    if server != ctx().server() {
        return;
    }
    start(
        id,
        Start {
            file,
            at: Some(at),
            automatic: true,
            ..Start::default()
        },
    );
}

/// The title playing now (any title opened since start; a party checks it against its live session).
pub fn playing_id() -> Option<String> {
    NOW.with(|n| n.borrow().as_ref().map(|n| n.watch.content_id.clone()))
}

/// Where the player is, for the room.
pub struct Reading {
    pub position: f64,
    pub paused: bool,
    /// Loading, seeking or buffering.
    pub settling: bool,
}

pub fn reading() -> Option<Reading> {
    let mut out = None;
    with_window(|w| {
        let p = w.global::<PlayerGlobal>();
        out = Some(Reading {
            position: f64::from(p.get_position()),
            paused: p.get_paused(),
            settling: p.get_loading() || p.get_buffering(),
        });
    });
    out
}

/// Transport the room asks for (never gated).
pub fn room_seek(seconds: f64) {
    run(async move { crate::playback::commands::player_seek(host(), seconds, false).await });
}

pub fn room_pause(paused: bool) {
    crate::playback::commands::player_pause(host(), Some(paused));
}

pub fn room_stop() {
    run(async move { crate::playback::commands::player_stop(host()).await });
}

/// Play with the version and tracks picked on the title page.
pub fn play_choice(id: String, from_start: bool, choice: play::Choice, quality: Option<String>) {
    start(
        id,
        Start {
            from_start,
            choice: Some(choice),
            quality,
            ..Start::default()
        },
    );
}

fn start(id: String, opts: Start) {
    let server = ctx().server();
    if server.is_empty() {
        return;
    }
    let mine = STARTS.fetch_add(1, Ordering::SeqCst) + 1;
    with_window(|w| {
        let p = w.global::<PlayerGlobal>();
        p.set_loading(true);
        p.set_error(SharedString::default());
        p.set_hovered(0);
    });
    crate::shim::async_runtime::spawn(async move {
        let result = prepare_and_play(&server, &id, &opts, mine).await;
        on_player(|w| w.global::<PlayerGlobal>().set_loading(false));
        match result {
            Ok(true) => {}
            Ok(false) => on_player(|w| toast(w.global::<PlayerGlobal>().get_no_versions())),
            Err(e) if crate::app::reauth(&e) => {}
            Err(e) => {
                tracing::warn!(code = %e.code, automatic = opts.automatic, "playback did not start");
                toast_error(&e);
            }
        }
    });
}

async fn prepare_and_play(server: &str, id: &str, opts: &Start, mine: u64) -> Result<bool, CommandError> {
    let silo = ctx().state::<SiloState>();
    let w = catalog::watch_state(silo, server.to_owned(), id.to_owned()).await?;
    let picked = opts
        .choice
        .clone()
        .filter(|c| w.versions.iter().any(|v| v.file_id == c.file_id));
    let room_file = opts
        .file
        .as_ref()
        .and_then(|f| w.versions.iter().find(|v| &v.file_id == f));
    let picked = picked.or_else(|| {
        room_file.map(|v| {
            let audio = play::default_audio(v);
            play::Choice {
                file_id: v.file_id.clone(),
                audio_index: audio,
                subtitle_index: play::default_subtitle(&w, v, audio),
            }
        })
    });
    let Some(choice) = picked.or_else(|| play::default_choice(&w)) else {
        return Ok(false);
    };
    let Some(version) = w.versions.iter().find(|v| v.file_id == choice.file_id) else {
        return Ok(false);
    };
    let episodes = match (&w.series_id, w.season_number) {
        (Some(series), Some(season)) => episodes_around(server, series, season, &w.content_id).await,
        _ => Vec::new(),
    };
    let appearance = catalog::subtitle_appearance(silo, server.to_owned())
        .await
        .map(|a| a.effective_value)
        .unwrap_or_default();
    crate::playback::commands::player_subtitle_style(host(), appearance);
    if STARTS.load(Ordering::SeqCst) != mine {
        return Ok(true);
    }
    let prefs = crate::quality::quality_settings(silo, server.to_owned()).await.ok();
    let at = episodes.iter().position(|e| e.content_id == w.content_id);
    let has_previous = at.is_some_and(|i| i > 0);
    let has_next = at.is_some_and(|i| i + 1 < episodes.len());
    let keep_adjustments = NOW.with(|n| {
        n.borrow().as_ref().is_some_and(|n| {
            n.server == server
                && (n.watch.content_id == w.content_id || (w.series_id.is_some() && n.watch.series_id == w.series_id))
        })
    });
    let (title, subtitle) = play::media_lines(&w);
    let request = PlayRequest {
        server_id: server.to_owned(),
        item_id: w.content_id.clone(),
        file_id: choice.file_id.clone(),
        start_seconds: if let Some(at) = opts.at {
            at
        } else if opts.from_start {
            0.0
        } else {
            play::resume_position(&w)
        },
        audio_index: choice.audio_index,
        subtitle_index: play::protocol_subtitle_index(version, choice.subtitle_index),
        title: Some(title.clone()),
        subtitle: subtitle.clone(),
        has_previous,
        has_next,
        quality: opts
            .quality
            .clone()
            .or_else(|| prefs.as_ref().map(|p| p.preferred_quality.clone())),
        max_bitrate_kbps: prefs.as_ref().and_then(|p| p.max_bitrate_kbps),
        ignore_learned_limit: prefs.as_ref().and_then(|p| p.buffering_mode.as_deref()) == Some("never"),
        keep_adjustments,
    };
    let now = Now {
        server: server.to_owned(),
        file_id: choice.file_id.clone(),
        audio: choice.audio_index,
        subtitle: choice
            .subtitle_index
            .map_or_else(|| "off".to_owned(), |i| format!("e{i}")),
        episodes,
        plan_subtitles: Vec::new(),
        watch: w,
    };
    let (sub_line, has_prev, has_nxt) = (subtitle.unwrap_or_default(), has_previous, has_next);
    let _ = slint::invoke_from_event_loop(move || {
        NOW.with(|n| *n.borrow_mut() = Some(now));
        with_window(|w| {
            let p = w.global::<PlayerGlobal>();
            p.set_title(title.into());
            p.set_subtitle(sub_line.into());
            p.set_has_previous(has_prev);
            p.set_has_next(has_nxt);
            p.set_position(0.0);
            p.set_duration(0.0);
        });
        menus();
    });
    crate::playback::commands::player_play(host(), silo, request).await?;
    Ok(true)
}

/// Episodes around the one playing: its season, plus the neighbouring season's last or first episode at a season
/// boundary (specials never cross). There is no next-up endpoint upstream (silo-api.md open question 9).
async fn episodes_around(server: &str, series: &str, season: i64, id: &str) -> Vec<Episode> {
    let silo = ctx().state::<SiloState>();
    let episodes_of = |s: i64| catalog::season_episodes(silo, server.to_owned(), series.to_owned(), s);
    let here = episodes_of(season).await.unwrap_or_default();
    let Some(i) = here.iter().position(|e| e.content_id == id) else {
        return here;
    };
    if i > 0 && i + 1 < here.len() {
        return here;
    }
    let mut seasons: Vec<i64> = catalog::series_seasons(silo, server.to_owned(), series.to_owned())
        .await
        .unwrap_or_default()
        .into_iter()
        .filter(|s| s.is_specials != Some(true))
        .map(|s| s.season_number)
        .collect();
    seasons.sort_unstable();
    let Some(k) = seasons.iter().position(|s| *s == season) else {
        return here;
    };
    let mut out = Vec::new();
    if i == 0
        && let Some(prev) = k.checked_sub(1).and_then(|k| seasons.get(k))
    {
        out.extend(episodes_of(*prev).await.unwrap_or_default().pop());
    }
    let last = i + 1 == here.len();
    out.extend(here);
    if last && let Some(next) = seasons.get(k + 1) {
        out.extend(episodes_of(*next).await.unwrap_or_default().into_iter().next());
    }
    out
}

/// Rebuild the audio and subtitle menus from what plays.
fn menus() {
    let Some(words) = WIN
        .with(|w| w.borrow().as_ref().and_then(slint::Weak::upgrade))
        .map(|w| {
            let p = w.global::<PlayerGlobal>();
            (
                p.get_word_off(),
                p.get_word_forced().to_string(),
                p.get_word_sdh().to_string(),
            )
        })
    else {
        return;
    };
    let (off, forced, sdh) = words;
    let (audio, subtitles) = NOW.with(|n| {
        let n = n.borrow();
        let Some(n) = n.as_ref() else {
            return (Vec::new(), Vec::new());
        };
        let Some(v) = n.watch.versions.iter().find(|v| v.file_id == n.file_id) else {
            return (Vec::new(), Vec::new());
        };
        let audio: Vec<Choice> = v
            .audio_tracks
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let channels = match t.channels {
                    Some(8) => "7.1",
                    Some(6) => "5.1",
                    Some(2) => "Stereo",
                    Some(1) => "Mono",
                    _ => "",
                };
                let codec = crate::cards::codec_name(t.codec.as_deref().unwrap_or_default());
                Choice {
                    value: i.to_string().into(),
                    label: track_label(t.language.as_deref(), t.title.as_deref(), &[&codec, channels]).into(),
                    selected: n.audio == Some(i as u32),
                }
            })
            .collect();
        let mut subs = vec![Choice {
            value: "off".into(),
            label: off,
            selected: n.subtitle == "off",
        }];
        if n.plan_subtitles.is_empty() {
            subs.extend(v.subtitle_tracks.iter().filter(|s| !s.external).filter_map(|s| {
                let key = format!("e{}", s.index?);
                Some(Choice {
                    label: track_label(
                        s.language.as_deref(),
                        s.title.as_deref().or(s.embedded_title.as_deref()),
                        &[
                            if s.forced { &forced } else { "" },
                            if s.hearing_impaired { &sdh } else { "" },
                        ],
                    )
                    .into(),
                    selected: n.subtitle == key,
                    value: key.into(),
                })
            }));
        } else {
            subs.extend(n.plan_subtitles.iter().map(|s| {
                let key = match (s.source.as_str(), s.stream_index) {
                    ("embedded", Some(i)) => format!("e{i}"),
                    _ => format!("x{}", s.track_id),
                };
                Choice {
                    label: track_label(
                        s.language.as_deref(),
                        s.label.as_deref(),
                        &[
                            if s.forced { &forced } else { "" },
                            if s.hearing_impaired { &sdh } else { "" },
                        ],
                    )
                    .into(),
                    selected: n.subtitle == key,
                    value: key.into(),
                }
            }));
        }
        (audio, subs)
    });
    with_window(|w| {
        let p = w.global::<PlayerGlobal>();
        p.set_audio(ModelRc::new(VecModel::from(audio)));
        p.set_subtitles(ModelRc::new(VecModel::from(subtitles)));
    });
}

/// Player and Watch Together events from the host (any thread).
pub fn on_event(event: &str, payload: serde_json::Value) {
    match event {
        crate::playback::host::EVENT_STATE => state(payload),
        crate::playback::host::EVENT_NOTICE => notice(payload),
        crate::playback::commands::EVENT_WINDOW => {
            let full = payload
                .get("fullscreen")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false);
            on_player(move |w| w.global::<PlayerGlobal>().set_fullscreen(full));
        }
        crate::playback::commands::EVENT_ACTIVITY => on_player(|w| w.invoke_activity()),
        _ => tracing::debug!(event, "player event without a listener"),
    }
}

fn state(p: serde_json::Value) {
    let num = |k: &str| p.get(k).and_then(serde_json::Value::as_f64);
    let flag = |k: &str| p.get(k).and_then(serde_json::Value::as_bool).unwrap_or(false);
    let (position, duration) = (num("position").unwrap_or(0.0), num("duration").unwrap_or(0.0));
    let (volume, paused, buffering, muted) = (
        num("volume").unwrap_or(100.0),
        flag("paused"),
        flag("buffering"),
        flag("muted"),
    );
    on_player(move |w| {
        let p = w.global::<PlayerGlobal>();
        p.set_position(position as f32);
        p.set_duration(duration as f32);
        p.set_paused(paused);
        p.set_buffering(buffering);
        p.set_volume(volume as f32);
        p.set_muted(muted);
        p.set_position_text(format_time(position).into());
        p.set_remaining_text(if duration > 0.0 {
            format!("-{}", format_time(duration - position)).into()
        } else {
            SharedString::default()
        });
        if position > 0.0 {
            p.set_loading(false);
        }
    });
}

fn notice(p: serde_json::Value) {
    match p.get("kind").and_then(|k| k.as_str()).unwrap_or_default() {
        "plan" => {
            let subs: Vec<SubtitleInventoryItem> = p
                .get("subtitles")
                .cloned()
                .and_then(|v| serde_json::from_value(v).ok())
                .unwrap_or_default();
            let session = p.get("session_id").and_then(|v| v.as_str()).map(str::to_owned);
            let _ = slint::invoke_from_event_loop(move || {
                NOW.with(|n| {
                    if let Some(n) = n.borrow_mut().as_mut() {
                        n.plan_subtitles = subs;
                    }
                });
                menus();
                party::on_session(session);
            });
        }
        "error" => {
            let code = p.get("code").and_then(|v| v.as_str()).unwrap_or_default().to_owned();
            let message = p.get("message").and_then(|v| v.as_str()).unwrap_or_default().to_owned();
            let fatal = p.get("fatal").and_then(serde_json::Value::as_bool).unwrap_or(false);
            let (c, m) = (code.clone(), message.clone());
            crate::app::on_ui(move |main| {
                let text = main.global::<crate::Errors>().invoke_message(c.into(), m.into());
                if fatal {
                    on_player(move |w| {
                        let p = w.global::<PlayerGlobal>();
                        p.set_error(text);
                        p.set_loading(false);
                    });
                } else {
                    toast(text);
                }
            });
        }
        "ended" => {
            let _ = slint::invoke_from_event_loop(ended);
            crate::events::refresh_soon(std::time::Duration::from_secs(1), std::time::Duration::from_secs(5));
        }
        "stopped" => {
            let _ = slint::invoke_from_event_loop(|| party::on_session(None));
            crate::events::refresh_soon(std::time::Duration::from_secs(1), std::time::Duration::from_secs(5));
        }
        _ => {}
    }
}

/// Autoplay: the next episode, or an audiobook's next part, starts when the file ends.
fn ended() {
    let autoplay = ctx()
        .state::<crate::settings::SettingsStore>()
        .current()
        .player
        .autoplay_next;
    let next = NOW.with(|n| {
        let n = n.borrow();
        let n = n.as_ref()?;
        let i = n.episodes.iter().position(|e| e.content_id == n.watch.content_id)?;
        n.episodes.get(i + 1).map(|e| e.content_id.clone())
    });
    // shortcut: no "Are you still watching?" prompt or sleep timer yet; autoplay runs on until the season ends.
    if autoplay
        && !party::active()
        && let Some(id) = next
    {
        start(
            id,
            Start {
                automatic: true,
                ..Start::default()
            },
        );
    }
}
