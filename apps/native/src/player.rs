//! The player controls window over the video, and starting playback (the WebView build's `PlayerProvider` and
//! `PlayerView`): transport, track menus with remembered picks, speed, picture, subtitle delay and size, chapters and
//! markers on the seek bar, skip intro/recap/credits, the up-next countdown and "Are you still watching?", the sleep
//! timer, stats, the mini player, the key map and full screen remembered between playbacks.
use crate::app::{ctx, toast_error};
use crate::catalog::{self, PlayRequest};
use crate::party;
use crate::play::{self, format_time, track_label};
use crate::playback::controller::SubtitleChoice;
use crate::playback::host::PlayerHost;
use crate::silo::{CommandError, SiloState};
use crate::{AppWindow, BookMark, Choice, Player as PlayerGlobal, PlayerWindow, Span};
use granary_silo_api::catalog::{Episode, FileVersion, MarkerOccurrence, WatchDetail};
use granary_silo_api::playback::SubtitleInventoryItem;
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// The controls window's title; the backend hook makes the window with this title see-through.
pub const TITLE: &str = "Granary controls";

/// The up-next countdown, in media seconds.
const UP_NEXT_SECONDS: f64 = 10.0;
/// More than this much video after the credits is an epilogue worth watching.
const EPILOGUE_SECONDS: f64 = 30.0;
const SPEEDS: [f64; 7] = [0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0];
const ASPECTS: [&str; 4] = ["no", "16:9", "4:3", "2.35:1"];
/// How long a message over the video stays.
const TOAST: Duration = Duration::from_secs(5);

/// Keeps the controls window alive for the app's lifetime.
pub struct Player {
    _window: PlayerWindow,
}

/// What plays now, for the menus, previous/next and autoplay.
struct Now {
    save_target: Option<crate::silo::SaveTarget>,
    server: String,
    watch: WatchDetail,
    file_id: String,
    audio: Option<u32>,
    /// `off`, `e<stream index>` or `x<track id>`.
    subtitle: String,
    shuffle_id: Option<String>,
    episodes: Vec<Episode>,
    plan_subtitles: Vec<SubtitleInventoryItem>,
}

impl Now {
    fn version(&self) -> Option<&FileVersion> {
        self.watch.versions.iter().find(|v| v.file_id == self.file_id)
    }
    fn neighbour(&self, by: isize) -> Option<&Episode> {
        let i = self
            .episodes
            .iter()
            .position(|e| e.content_id == self.watch.content_id)?;
        self.episodes.get(i.checked_add_signed(by)?)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Sleep {
    Off,
    /// Counts down only while the video plays.
    Time(Duration),
    /// Stop at the end of this episode.
    Episode,
}

/// Player state the UI thread keeps between host reports.
struct Live {
    active: bool,
    phase: String,
    position: f64,
    duration: f64,
    volume: f64,
    muted: bool,
    speed: f64,
    sub_delay: f64,
    sub_scale: f64,
    sub_visible: bool,
    aspect: String,
    zoom: f64,
    /// The duration the seek bar's chapter ticks were laid out for.
    laid_out: f64,
    sleep: Sleep,
    sleep_seen: Option<Instant>,
    /// Up next: where the countdown started, cancelled by the viewer, already fired.
    anchor: Option<f64>,
    cancelled: bool,
    fired: bool,
    /// A new file is starting: an `ended` from the one before must not start the next episode.
    starting: bool,
    /// Automatic next episodes in a row since the viewer last started something.
    streak: u32,
    /// The window state while browsing, put back when playback ends.
    browse_fullscreen: bool,
    mini: bool,
    fullscreen: bool,
    /// Hold a user-released seek target briefly so the seek bar never snaps back while mpv seeks (0.7.6 useSeekHold).
    seek_hold: Option<(f64, Instant)>,
    book_hold: Option<(f64, Instant)>,
    /// The last plan, for the stats overlay.
    plan: Option<serde_json::Value>,
    /// Active YouTube trailer key while opening, so an mpv open error can fall back to the browser.
    trailer_key: Option<String>,
    toast_gen: u64,
}

impl Default for Live {
    fn default() -> Self {
        Self {
            active: false,
            phase: String::new(),
            position: 0.0,
            duration: 0.0,
            volume: 100.0,
            muted: false,
            speed: 1.0,
            sub_delay: 0.0,
            sub_scale: 1.0,
            sub_visible: true,
            aspect: "no".into(),
            zoom: 0.0,
            laid_out: -1.0,
            sleep: Sleep::Off,
            sleep_seen: None,
            anchor: None,
            cancelled: false,
            fired: false,
            starting: false,
            streak: 0,
            browse_fullscreen: false,
            mini: false,
            fullscreen: false,
            seek_hold: None,
            book_hold: None,
            plan: None,
            trailer_key: None,
            toast_gen: 0,
        }
    }
}

thread_local! {
    static WIN: RefCell<Option<slint::Weak<PlayerWindow>>> = const { RefCell::new(None) };
    static NOW: RefCell<Option<Now>> = const { RefCell::new(None) };
    static LIVE: RefCell<Live> = RefCell::new(Live::default());
    static STATS: RefCell<Option<slint::Timer>> = const { RefCell::new(None) };
    static STATS_BUSY: Cell<bool> = const { Cell::new(false) };
}

/// Bumped by every start; a slower earlier start that finishes later is dropped.
pub(crate) fn generation() -> u64 {
    STARTS.load(Ordering::SeqCst)
}
pub(crate) fn is_playing_atomic() -> bool {
    ACTIVE.load(Ordering::SeqCst)
}
static STARTS: AtomicU64 = AtomicU64::new(0);

type Waiting<T> = tokio::task::JoinHandle<T>;
/// The subtitle look and the quality settings a start needs.
type StartSettings = Waiting<(
    Result<granary_silo_api::catalog::SubtitleAppearanceSetting, CommandError>,
    Result<crate::quality::QualitySettings, CommandError>,
)>;

/// What starting the next title needs from the server, asked for while its countdown runs.
struct Ahead {
    server: String,
    id: String,
    session: u64,
    at: Instant,
    watch: Waiting<Result<WatchDetail, CommandError>>,
    settings: StartSettings,
}

static AHEAD: std::sync::Mutex<Option<Ahead>> = std::sync::Mutex::new(None);
/// Answers older than this are asked for again (a countdown held by a pause).
const AHEAD_FOR: Duration = Duration::from_secs(30);

impl Ahead {
    fn fits(&self, server: &str, id: &str, session: u64) -> bool {
        self.server == server && self.id == id && self.session == session && self.at.elapsed() < AHEAD_FOR
    }
}

fn start_settings(server: String) -> StartSettings {
    crate::shim::async_runtime::spawn(async move {
        let silo = ctx().state::<SiloState>();
        let capabilities = silo.with_session(&server, |s| async move {
            s.prepare_capabilities().await;
            Ok(())
        });
        let (appearance, quality, _) = tokio::join!(
            catalog::subtitle_appearance(silo, server.clone()),
            crate::quality::quality_settings(silo, server.clone()),
            capabilities,
        );
        (appearance, quality)
    })
}

/// Ask for everything `id` needs to start, once per countdown. UI thread.
fn prepare_ahead(id: &str) {
    let (server, session) = (ctx().server(), crate::app::session_id());
    let mut ahead = AHEAD.lock().unwrap_or_else(|e| e.into_inner());
    if ahead.as_ref().is_some_and(|a| a.fits(&server, id, session)) {
        return;
    }
    let (from, title, scale) = (server.clone(), id.to_owned(), ctx().scale());
    let watch = crate::shim::async_runtime::spawn(async move {
        let w = catalog::watch_state(ctx().state::<SiloState>(), from.clone(), title).await?;
        if let Some(reference) = w.backdrop_url.clone() {
            // The start finds the picture in memory.
            tokio::spawn(async move {
                let (w, h) = ((1600. * scale) as u32, (900. * scale) as u32);
                crate::art::foreground(&ctx().app, &from, &reference, w, h).await;
            });
        }
        Ok(w)
    });
    *ahead = Some(Ahead {
        settings: start_settings(server.clone()),
        server,
        id: id.to_owned(),
        session,
        at: Instant::now(),
        watch,
    });
}

/// The countdown was cancelled, or the viewer started something: what was asked for ahead may be out of date.
fn forget_ahead() {
    *AHEAD.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// The answers of [`prepare_ahead`], if they are for this title and all right.
async fn prepared(server: &str, id: &str) -> Option<(WatchDetail, StartSettings)> {
    let ahead = AHEAD.lock().unwrap_or_else(|e| e.into_inner()).take();
    let ahead = ahead.filter(|a| a.fits(server, id, crate::app::session_id()))?;
    Some((ahead.watch.await.ok()?.ok()?, ahead.settings))
}
static ACTIVE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) fn with_window(f: impl FnOnce(&PlayerWindow)) {
    if let Some(w) = WIN.with(|w| w.borrow().as_ref().and_then(slint::Weak::upgrade)) {
        f(&w);
    }
}

pub(crate) fn with_global(f: impl FnOnce(PlayerGlobal<'_>)) {
    with_window(|w| f(w.global::<PlayerGlobal>()));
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

/// What an adjustment goes back to: the value of the user's `mpv.conf`, or Granary's.
fn preset(name: &str, value: f64, (min, max): (f64, f64)) -> String {
    let conf = host().output().user_conf();
    let own = conf.owned.get(name).and_then(|v| v.parse().ok());
    format!("{}", own.unwrap_or(value).clamp(min, max))
}

fn settings() -> crate::settings::Settings {
    ctx().state::<crate::settings::SettingsStore>().current()
}

pub fn sync_theme(main: &AppWindow) {
    let theme = main.global::<crate::Theme>();
    let scale = theme.get_text_scale();
    let contrast = theme.get_high_contrast();
    let reduced = theme.get_reduce_motion();
    let id = theme.get_theme_id().to_string();
    on_player(move |w| {
        let t = w.global::<crate::Theme>();
        crate::themes::apply(&t, &id);
        t.set_reduce_motion(reduced);
        t.set_text_scale(scale);
        t.set_high_contrast(contrast);
    });
}

pub fn create(main: &AppWindow) -> Result<Player, Box<dyn std::error::Error>> {
    main.global::<PlayerGlobal>().on_stop(cancel_launch);
    let w = PlayerWindow::new()?;
    wire(&w);
    // Setup runs once the window exists and before its first frame. The software renderer has no such step and needs none.
    let weak = w.as_weak();
    let _ = w.window().set_rendering_notifier(move |state, _| {
        if matches!(state, slint::RenderingState::RenderingSetup)
            && let Some(h) = weak.upgrade().and_then(|w| crate::app::hwnd_of(w.window()))
        {
            crate::window::keep_see_through(h);
        }
    });
    w.show()?;
    // winit makes the HWND once the event loop runs: wait for it, then hand the window to the host modules.
    let weak = w.as_weak();
    let timer = std::rc::Rc::new(slint::Timer::default());
    let keep = timer.clone();
    let started = Instant::now();
    timer.start(slint::TimerMode::Repeated, Duration::from_millis(16), move || {
        let Some(w) = weak.upgrade() else { return keep.stop() };
        if let Some(h) = crate::app::hwnd_of(w.window()) {
            crate::window::attach_overlay(h);
            watch(&w);
            keep.stop();
        } else if started.elapsed() > Duration::from_secs(5) {
            tracing::error!("player controls window has no handle");
            keep.stop();
        }
    });
    WIN.with(|c| *c.borrow_mut() = Some(w.as_weak()));
    sync_theme(main);
    Ok(Player { _window: w })
}

/// The controls window follows the main one's size: keep its TV scale, and hear the mouse and a remote's Back key.
fn watch(w: &PlayerWindow) {
    use slint::winit_030::{EventResult, WinitWindowAccessor, winit::event::WindowEvent};
    let weak = w.as_weak();
    w.window().on_winit_window_event(move |window, event| {
        if matches!(event, WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. }) {
            // Once Slint knows the new size.
            let weak = weak.clone();
            slint::Timer::single_shot(Duration::ZERO, move || {
                if let Some(w) = weak.upgrade() {
                    crate::tv::fit(w.window());
                }
            });
        }
        if crate::tv::window_event(window, event, || action("escape")) {
            EventResult::PreventDefault
        } else {
            EventResult::Propagate
        }
    });
}

/// Open or close one of the player's menus.
pub(crate) fn toggle_menu(name: &str) {
    with_window(|w| {
        w.invoke_activity();
        let p = w.global::<PlayerGlobal>();
        if !p.get_help_open() && !p.get_launching() {
            let open = p.get_menu() == name;
            p.set_menu(if open { "" } else { name }.into());
        }
    });
}

/// The main button with no control focused: answer what the player offers, else pause.
pub(crate) fn confirm() {
    with_global(|p| {
        if p.get_asking() || p.get_up_next() >= 0 {
            p.invoke_next();
        } else if !p.get_skip_kind().is_empty() {
            p.invoke_skip_marker();
        } else {
            p.invoke_toggle_pause();
        }
    });
}

/// Move the keyboard focus as Tab or Shift+Tab does: the arrow keys in the player's menus.
pub(crate) fn step_focus(w: &PlayerWindow, forward: bool) {
    use slint::platform::{Key, WindowEvent};
    let text = SharedString::from(char::from(if forward { Key::Tab } else { Key::Backtab }));
    w.window()
        .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
    w.window().dispatch_event(WindowEvent::KeyReleased { text });
}

fn wire(w: &PlayerWindow) {
    w.global::<crate::ChoiceSearch>()
        .on_filtered(crate::pages::filter_choices);
    let p = w.global::<PlayerGlobal>();
    p.on_preview_chapter(|seconds, book| {
        NOW.with(|now| {
            let now = now.borrow();
            let Some(n) = now.as_ref() else {
                return SharedString::default();
            };
            let at = f64::from(seconds);
            if n.watch.kind == "audiobook" {
                return (0..book.row_count())
                    .rev()
                    .filter_map(|i| book.row_data(i))
                    .find(|c| c.start <= seconds)
                    .map(|c| c.title)
                    .unwrap_or_default();
            }
            n.version()
                .and_then(|v| v.chapters.iter().rev().find(|c| c.start_seconds <= at))
                .map(|c| c.title.clone().into())
                .unwrap_or_default()
        })
    });
    p.on_time_text(|s| format_time(f64::from(s)).into());
    p.on_toggle_pause(|| action("toggle-pause"));
    p.on_seek(|s| seek_to(f64::from(s)));
    p.on_skip(|s| skip_by(f64::from(s)));
    p.on_stop(|| action("stop"));
    p.on_set_volume(|v| {
        set("volume", format!("{:.0}", v.clamp(0.0, 100.0)));
        set("mute", "no".into());
    });
    p.on_toggle_mute(|| action("mute"));
    p.on_toggle_fullscreen(|| action("fullscreen"));
    p.on_choose_audio(|v| {
        if let Ok(i) = v.parse::<u32>() {
            choose_audio(i);
        }
    });
    p.on_choose_subtitle(|v| choose_subtitle(&v));
    p.on_previous(|| action("previous-episode"));
    p.on_next(|| action("next-episode"));
    p.on_action(|a| action(&a));
    p.on_key(|text, shift, ctrl| {
        let Some(name) = key_name(&text, shift, ctrl) else {
            return false;
        };
        let mut handled = None;
        with_window(|w| handled = crate::tv::player_key(w, &name));
        if let Some(handled) = handled {
            return handled;
        }
        match action_for(&name) {
            Some(a) => {
                action(a);
                true
            }
            None => false,
        }
    });
    p.on_step_focus(|forward| {
        // After the key press this answers is dealt with.
        slint::Timer::single_shot(Duration::ZERO, move || with_window(|w| step_focus(w, forward)));
    });
    p.on_set_prop(|name, value| set(&name, value.to_string()));
    p.on_set_sleep(|m| {
        let sleep = match m {
            0 => Sleep::Off,
            m if m < 0 => Sleep::Episode,
            m => Sleep::Time(Duration::from_secs(u64::from(m.unsigned_abs()) * 60)),
        };
        set_sleep(sleep);
    });
    p.on_skip_marker(|| {
        let to = LIVE.with(|l| {
            let l = l.borrow();
            NOW.with(|n| {
                let n = n.borrow();
                let v = n.as_ref()?.version()?;
                active_marker(&v.marker_segments, l.position).map(|m| m.end_seconds)
            })
        });
        if let Some(to) = to {
            seek_to(to);
        }
    });
    p.on_pick_quality(|l| crate::quality_view::pick(&l));
    p.on_pill_act(|k| crate::quality_view::pill_act(&k));
    crate::subtitle_tools::wire(&p);
    p.on_want_preview(|s| {
        let duration = with_global_ret(|p| f64::from(p.get_duration()));
        crate::seek_preview::want(f64::from(s), duration);
    });
    p.on_cancel_up_next(|| {
        LIVE.with(|l| l.borrow_mut().cancelled = true);
        forget_ahead();
        tick();
    });
    p.on_book_seek(|s| book_seek(f64::from(s)));
    p.on_book_chapter(book_chapter);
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

pub(crate) fn normal_speed() {
    set("speed", "1".into());
}

fn seek_to(seconds: f64) {
    let target = seconds.max(0.0);
    if !party::gate(party::Request::Seek(target)) {
        LIVE.with(|l| {
            let mut l = l.borrow_mut();
            let clamped = if l.duration > 0.0 {
                target.min(l.duration)
            } else {
                target
            };
            l.position = clamped;
            // Late CDN ranges can leave the previous time-pos visible for
            // several seconds. Release as soon as mpv confirms the new target.
            let hold = if l.trailer_key.is_some() { 6000 } else { 1500 };
            l.seek_hold = Some((clamped, Instant::now() + Duration::from_millis(hold)));
        });
        let dur = LIVE.with(|l| l.borrow().duration);
        with_global(|p| {
            let clamped = if dur > 0.0 { target.min(dur) } else { target };
            p.set_position(clamped as f32);
            p.set_position_text(format_time(clamped).into());
        });
        if LIVE.with(|l| l.borrow().trailer_key.is_some()) {
            // Coalesce repeated key presses before mpv opens new audio and video ranges.
            thread_local! { static SEEK: slint::Timer = slint::Timer::default(); }
            let mine = generation();
            SEEK.with(|timer| {
                timer.start(slint::TimerMode::SingleShot, Duration::from_millis(85), move || {
                    if generation() == mine && LIVE.with(|l| l.borrow().active) {
                        room_seek(if dur > 0.0 { target.min(dur) } else { target });
                    }
                })
            });
        } else {
            room_seek(target);
        }
    }
}

fn skip_by(seconds: f64) {
    if let Some(pos) = LIVE.with(|l| {
        let l = l.borrow();
        l.trailer_key.as_ref().map(|_| l.position)
    }) {
        seek_to(pos + seconds);
    } else if !party::gate(party::Request::Skip(seconds)) {
        run(async move { crate::playback::commands::player_seek(host(), ctx().state(), seconds, true).await });
    }
}

/// The key map: mpv-like defaults, as in the WebView player (`KEYMAP` in lib/player.ts).
const KEYMAP: &[(&[&str], &str)] = &[
    (&["Space", "p", "k"], "toggle-pause"),
    (&["ArrowLeft"], "seek-back"),
    (&["ArrowRight"], "seek-forward"),
    (&["Shift+ArrowLeft"], "seek-back-small"),
    (&["Shift+ArrowRight"], "seek-forward-small"),
    (&["ArrowDown"], "seek-back-large"),
    (&["ArrowUp"], "seek-forward-large"),
    (&["PageDown"], "chapter-previous"),
    (&["PageUp"], "chapter-next"),
    (&["9", "/"], "volume-down"),
    (&["0", "*"], "volume-up"),
    (&["m"], "mute"),
    (&["f", "Enter"], "fullscreen"),
    (&["Escape"], "escape"),
    (&["q"], "stop"),
    (&["["], "speed-down"),
    (&["]"], "speed-up"),
    (&["Backspace"], "speed-reset"),
    (&["z"], "sub-delay-down"),
    (&["x", "Z"], "sub-delay-up"),
    (&["v"], "sub-toggle"),
    (&["j"], "sub-cycle"),
    (&["#", "a"], "audio-cycle"),
    (&["A"], "aspect-cycle"),
    (&["i", "I"], "stats"),
    (&["T"], "mini"),
    (&[">", "N"], "next-episode"),
    (&["<", "P"], "previous-episode"),
    (&["o"], "show-controls"),
    (&["?", "F1"], "help"),
];

fn action_for(name: &str) -> Option<&'static str> {
    KEYMAP.iter().find(|(keys, _)| keys.contains(&name)).map(|(_, a)| *a)
}

/// Key name for a Slint key event: `Space`, `Shift+ArrowLeft`, `x`, `Z`, `?`.
fn key_name(text: &str, shift: bool, ctrl: bool) -> Option<String> {
    use slint::platform::Key as K;
    let c = text.chars().next()?;
    let named = [
        (K::Backspace, "Backspace"),
        (K::Return, "Enter"),
        (K::Escape, "Escape"),
        (K::PageUp, "PageUp"),
        (K::PageDown, "PageDown"),
        (K::LeftArrow, "ArrowLeft"),
        (K::UpArrow, "ArrowUp"),
        (K::RightArrow, "ArrowRight"),
        (K::DownArrow, "ArrowDown"),
        (K::F1, "F1"),
    ];
    let name = match named.iter().find(|(k, _)| char::from(*k) == c) {
        // Shift only matters for keys whose text does not already change with it.
        Some((_, n)) if shift && *n != "Backspace" && *n != "Enter" && *n != "Escape" => format!("Shift+{n}"),
        Some((_, n)) => (*n).to_owned(),
        None if c == ' ' => "Space".to_owned(),
        None => text.to_owned(),
    };
    Some(if ctrl { format!("Ctrl+{name}") } else { name })
}

/// Key name for a key that reached the video window: the layout character wins, else the virtual key (US layout).
fn key_from_activity(vk: Option<u64>, ch: Option<&str>, shift: bool) -> Option<String> {
    if let Some(ch) = ch.filter(|c| !c.is_empty()) {
        return Some(if ch == " " { "Space".into() } else { ch.to_owned() });
    }
    let vk = vk?;
    let named = match vk {
        0x08 => Some("Backspace"),
        0x0d => Some("Enter"),
        0x1b => Some("Escape"),
        0x20 => Some("Space"),
        0x21 => Some("PageUp"),
        0x22 => Some("PageDown"),
        0x25 => Some("ArrowLeft"),
        0x26 => Some("ArrowUp"),
        0x27 => Some("ArrowRight"),
        0x28 => Some("ArrowDown"),
        0x70 => Some("F1"),
        0x6a => Some("*"),
        0x6f => Some("/"),
        _ => None,
    };
    if let Some(k) = named {
        return Some(if shift && k.len() > 1 && k != "Space" {
            format!("Shift+{k}")
        } else {
            k.to_owned()
        });
    }
    let c = char::from_u32(u32::try_from(vk).ok()?)?;
    match vk {
        0x41..=0x5a => Some(if shift {
            c.to_string()
        } else {
            c.to_ascii_lowercase().to_string()
        }),
        0x33 if shift => Some("#".into()),
        0x30..=0x39 => Some(c.to_string()),
        0xdb => Some(if shift { "{" } else { "[" }.into()),
        0xdd => Some(if shift { "}" } else { "]" }.into()),
        0xbe => Some(if shift { ">" } else { "." }.into()),
        0xbc => Some(if shift { "<" } else { "," }.into()),
        0xbf => Some(if shift { "?" } else { "/" }.into()),
        _ => None,
    }
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

/// A named player action (key map, buttons, the right-click menu).
pub(crate) fn action(a: &str) {
    let (position, volume, muted, speed, sub_delay, sub_visible, aspect, mini, fullscreen) = LIVE.with(|l| {
        let l = l.borrow();
        (
            l.position,
            l.volume,
            l.muted,
            l.speed,
            l.sub_delay,
            l.sub_visible,
            l.aspect.clone(),
            l.mini,
            l.fullscreen,
        )
    });
    let step = f64::from(settings().player.seek_step.max(1));
    // A book skips 30 s and moves by chapters across its parts.
    if let Some((.., at)) = book_now() {
        let to = match a {
            "seek-back" => Some(at - 30.0),
            "seek-forward" => Some(at + 30.0),
            "seek-back-large" => Some(at - 60.0),
            "seek-forward-large" => Some(at + 60.0),
            _ => None,
        };
        if let Some(to) = to {
            book_seek(to);
            return;
        }
        if a == "chapter-previous" || a == "chapter-next" {
            book_chapter(a == "chapter-next");
            return;
        }
    }
    match a {
        "toggle-pause" => {
            if !party::gate(party::Request::TogglePause) {
                crate::playback::commands::player_pause(host(), None);
            }
        }
        "seek-back" => skip_by(-step),
        "seek-forward" => skip_by(step),
        "seek-back-small" => skip_by(-1.0),
        "seek-forward-small" => skip_by(1.0),
        "seek-back-large" => skip_by(-60.0),
        "seek-forward-large" => skip_by(60.0),
        "chapter-previous" | "chapter-next" => {
            let starts = NOW.with(|n| {
                n.borrow()
                    .as_ref()
                    .and_then(Now::version)
                    .map(|v| v.chapters.iter().map(|c| c.start_seconds).collect::<Vec<_>>())
                    .unwrap_or_default()
            });
            match chapter_target(&starts, position, a == "chapter-next") {
                Some(t) => seek_to(t),
                None if a == "chapter-previous" => seek_to(0.0),
                None => {}
            }
        }
        "volume-down" | "volume-up" => {
            let by = if a == "volume-up" { 5.0 } else { -5.0 };
            set("volume", format!("{:.0}", (volume + by).clamp(0.0, 100.0)));
            if muted {
                set("mute", "no".into());
            }
        }
        "mute" => set("mute", if muted { "no" } else { "yes" }.into()),
        "fullscreen" => {
            if let Err(e) = crate::playback::commands::player_fullscreen(ctx().app.clone(), None) {
                toast_error(&e);
            }
        }
        "escape" => {
            let closed = with_global_ret(|p| {
                if p.get_help_open() {
                    p.set_help_open(false);
                } else if p.get_context_open() {
                    p.set_context_open(false);
                } else if !p.get_menu().is_empty() {
                    p.set_menu(SharedString::default());
                } else {
                    return false;
                }
                true
            });
            if closed {
            } else if fullscreen && !crate::tv::remote() {
                action("fullscreen");
            } else if mini {
                action("mini");
            } else {
                action("stop");
            }
        }
        "stop" if LIVE.with(|l| l.borrow().starting) => cancel_launch(),
        "stop" => {
            set_sleep(Sleep::Off);
            party::leave_active();
            room_stop();
        }
        "speed-down" | "speed-up" => {
            let i = SPEEDS.iter().position(|s| *s >= speed - 0.001).unwrap_or(SPEEDS.len());
            let next = if a == "speed-up" {
                let j = if SPEEDS.get(i).is_some_and(|s| (s - speed).abs() < 0.001) {
                    i + 1
                } else {
                    i
                };
                SPEEDS.get(j).copied().unwrap_or(speed)
            } else {
                i.checked_sub(1).and_then(|j| SPEEDS.get(j)).copied().unwrap_or(speed)
            };
            set("speed", format!("{}", next.clamp(0.25, 4.0)));
        }
        "speed-reset" if party::active() => normal_speed(),
        "speed-reset" => set("speed", preset("speed", 1.0, (0.25, 4.0))),
        "sub-delay-down" => set("sub-delay", format!("{}", round1(sub_delay - 0.1))),
        "sub-delay-up" => set("sub-delay", format!("{}", round1(sub_delay + 0.1))),
        "sub-scale-reset" => set("sub-scale", preset("sub-scale", settings().subtitles.scale, (0.3, 3.0))),
        "sub-toggle" => set("sub-visibility", if sub_visible { "no" } else { "yes" }.into()),
        "sub-cycle" => {
            let next = with_global_ret(|p| cycle(&p.get_subtitles()));
            if let Some((value, label)) = next {
                choose_subtitle(&value);
                let word = with_global_ret(|p| p.get_word_subtitles());
                toast(format!("{word}: {label}"));
            }
        }
        "audio-cycle" => {
            let next = with_global_ret(|p| {
                let list = p.get_audio();
                if list.row_count() > 1 { cycle(&list) } else { None }
            });
            if let Some((value, label)) = next
                && let Ok(i) = value.parse::<u32>()
            {
                choose_audio(i);
                let word = with_global_ret(|p| p.get_word_audio());
                toast(format!("{word}: {label}"));
            }
        }
        "aspect-cycle" => {
            let i = ASPECTS
                .iter()
                .position(|x| *x == aspect)
                .map_or(0, |i| (i + 1) % ASPECTS.len());
            let next = ASPECTS[i];
            set("video-aspect-override", next.into());
            let (word, auto) = with_global_ret(|p| (p.get_word_aspect(), p.get_word_auto()));
            toast(format!("{word}: {}", if next == "no" { auto.as_str() } else { next }));
        }
        "stats" => toggle_stats(),
        "mini" => match crate::playback::commands::player_mini(ctx().app.clone(), !mini) {
            Ok(s) => window_changed(s.fullscreen, s.mini),
            Err(e) => toast_error(&e),
        },
        "next-episode" | "previous-episode" => {
            let by = if a == "next-episode" { 1 } else { -1 };
            let target = NOW.with(|n| n.borrow().as_ref()?.neighbour(by).map(|e| e.content_id.clone()));
            if let Some(id) = target {
                start(id, next_options(false));
            }
        }
        "show-controls" => with_window(|w| w.invoke_activity()),
        "help" => with_global(|p| p.set_help_open(!p.get_help_open())),
        _ => tracing::debug!(action = a, "unknown player action"),
    }
}

fn with_global_ret<T: Default>(f: impl FnOnce(PlayerGlobal<'_>) -> T) -> T {
    let mut out = T::default();
    with_global(|p| out = f(p));
    out
}

/// The choice after the selected one, round.
fn cycle(list: &ModelRc<Choice>) -> Option<(String, String)> {
    let n = list.row_count();
    if n == 0 {
        return None;
    }
    let i = list.iter().position(|c| c.selected).map_or(0, |i| (i + 1) % n);
    list.row_data(i).map(|c| (c.value.to_string(), c.label.to_string()))
}

/// Next/previous chapter start (previous restarts the current chapter after 3 s, like mpv).
fn chapter_target(starts: &[f64], position: f64, forward: bool) -> Option<f64> {
    let mut s = starts.to_vec();
    s.sort_by(f64::total_cmp);
    if forward {
        s.into_iter().find(|t| *t > position + 0.5)
    } else {
        s.into_iter().rev().find(|t| *t < position - 3.0)
    }
}

fn active_marker(markers: &[MarkerOccurrence], position: f64) -> Option<&MarkerOccurrence> {
    markers
        .iter()
        .find(|m| position >= m.start_seconds && position < m.end_seconds - 0.25)
}

fn is_final_credits(m: &MarkerOccurrence, duration: f64) -> bool {
    m.kind == "credits" && m.end_seconds >= duration - EPILOGUE_SECONDS
}

/// Media time the up-next countdown starts: the final credits, else 20 s before the end; never later than end − 12 s.
fn up_next_start(markers: &[MarkerOccurrence], duration: f64) -> f64 {
    let credits = markers
        .iter()
        .filter(|m| is_final_credits(m, duration))
        .map(|m| m.start_seconds)
        .max_by(f64::total_cmp);
    credits
        .unwrap_or(duration - 20.0)
        .min(duration - (UP_NEXT_SECONDS + 2.0))
}

fn choose_audio(i: u32) {
    let before = NOW.with(|n| {
        let mut n = n.borrow_mut();
        let n = n.as_mut()?;
        if let Some(v) = n.version() {
            crate::memory::remember(&n.server, &n.watch, v, Some(i), None);
        }
        n.audio.replace(i)
    });
    menus();
    let mine = generation();
    crate::shim::async_runtime::spawn(async move {
        if !crate::playback::commands::player_audio(host(), i).await {
            undo_pick(mine, move |n| {
                if n.audio == Some(i) {
                    n.audio = before;
                }
            });
        }
    });
}

/// A track change failed: the menu shows what still plays, unless another title or track was picked meanwhile.
fn undo_pick(mine: u64, undo: impl FnOnce(&mut Now) + Send + 'static) {
    crate::app::on_ui(move |_| {
        if generation() == mine {
            NOW.with(|n| n.borrow_mut().as_mut().map(undo));
            menus();
        }
    });
}

fn choose_subtitle(v: &str) {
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
    // An external file has no stable description to match on the next episode: only embedded and off carry over.
    let remembered = match &choice {
        SubtitleChoice::Off => Some(None),
        SubtitleChoice::Embedded { stream_index } => Some(Some(*stream_index)),
        SubtitleChoice::External { .. } => None,
    };
    let visible = LIVE.with(|l| l.borrow().sub_visible);
    if !matches!(choice, SubtitleChoice::Off) && !visible {
        set("sub-visibility", "yes".into());
    }
    let before = NOW.with(|n| {
        let mut n = n.borrow_mut();
        let n = n.as_mut()?;
        if let (Some(pick), Some(ver)) = (remembered, n.version()) {
            crate::memory::remember(&n.server, &n.watch, ver, None, Some(pick));
        }
        Some(std::mem::replace(&mut n.subtitle, v.to_owned()))
    });
    menus();
    let (mine, picked) = (generation(), v.to_owned());
    run(async move {
        let r = crate::playback::commands::player_subtitle(host(), choice).await;
        if r.is_err()
            && let Some(before) = before
        {
            undo_pick(mine, move |n| {
                if n.subtitle == picked {
                    n.subtitle = before;
                }
            });
        }
        r
    });
}

fn set_sleep(s: Sleep) {
    LIVE.with(|l| {
        let mut l = l.borrow_mut();
        l.sleep = s;
        l.sleep_seen = None;
    });
    show_sleep();
}

fn show_sleep() {
    let s = LIVE.with(|l| l.borrow().sleep);
    with_global(|p| {
        let (kind, left) = match s {
            Sleep::Off => ("off", String::new()),
            Sleep::Time(d) => ("time", sleep_countdown(d)),
            Sleep::Episode => ("episode", String::new()),
        };
        p.set_sleep_kind(kind.into());
        p.set_sleep_left(left.into());
    });
}

/// `m:ss`, or `h:mm:ss` from an hour on.
fn sleep_countdown(d: Duration) -> String {
    let total = d.as_millis().div_ceil(1000) as u64;
    let (h, m, s) = (total / 3600, (total % 3600) / 60, total % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// A message over the video (the main window's toast is hidden under it while something plays).
pub fn toast(text: impl Into<SharedString>) {
    let text = text.into();
    let _ = slint::invoke_from_event_loop(move || {
        let generation = LIVE.with(|l| {
            let mut l = l.borrow_mut();
            l.toast_gen += 1;
            l.toast_gen
        });
        with_global(|p| p.set_toast(text));
        slint::Timer::single_shot(TOAST, move || {
            if LIVE.with(|l| l.borrow().toast_gen) == generation {
                with_global(|p| p.set_toast(SharedString::default()));
            }
        });
    });
}

/// An app message, repeated over the video while something plays.
pub fn mirror(text: SharedString) {
    let _ = slint::invoke_from_event_loop(move || {
        if LIVE.with(|l| l.borrow().active) {
            toast(text);
        }
    });
}

fn toggle_stats() {
    let open = with_global_ret(|p| {
        let open = !p.get_stats_open();
        p.set_stats_open(open);
        open
    });
    STATS.with(|t| {
        let mut t = t.borrow_mut();
        if !open {
            *t = None;
            return;
        }
        let timer = slint::Timer::default();
        timer.start(slint::TimerMode::Repeated, Duration::from_secs(1), load_stats);
        *t = Some(timer);
    });
    if open {
        load_stats();
    }
}

fn load_stats() {
    if STATS_BUSY.with(|b| b.replace(true)) {
        return;
    }
    let plan = LIVE.with(|l| l.borrow().plan.clone());
    crate::shim::async_runtime::spawn(async move {
        let preview = ctx().state::<crate::playback::preview::PreviewState>();
        let stats = crate::playback::commands::player_stats(host(), preview)
            .await
            .unwrap_or_default();
        let mut lines = plan.as_ref().map(plan_lines).unwrap_or_default();
        if let Some(map) = stats.as_object() {
            lines.extend(map.iter().map(|(k, v)| match v {
                serde_json::Value::String(s) => format!("{k}: {s}"),
                other => format!("{k}: {other}"),
            }));
        }
        let _ = slint::invoke_from_event_loop(move || {
            STATS_BUSY.with(|b| b.set(false));
            let lines: Vec<SharedString> = lines.into_iter().map(SharedString::from).collect();
            with_global(|p| p.set_stats(ModelRc::new(VecModel::from(lines))));
        });
    });
}

/// The plan's lines at the top of the stats (as in the WebView player).
fn plan_lines(plan: &serde_json::Value) -> Vec<String> {
    let s = |k: &str| plan.get(k).and_then(|v| v.as_str()).unwrap_or("?").to_owned();
    let mut out = vec![
        format!("method: {} · {}", s("delivery"), s("decision_reason")),
        format!(
            "{} · {} / {} · {}",
            s("container"),
            s("video_codec"),
            s("audio_codec"),
            plan.get("dynamic_range").and_then(|v| v.as_str()).unwrap_or("SDR")
        ),
        format!(
            "quality: {}{} · cause {}",
            s("quality_preference"),
            plan.get("active_quality")
                .and_then(|v| v.as_str())
                .map(|q| format!(" → {q}"))
                .unwrap_or_default(),
            s("cause")
        ),
    ];
    if let Some(t) = plan
        .get("transformations")
        .and_then(|v| v.as_array())
        .filter(|t| !t.is_empty())
    {
        let t: Vec<&str> = t.iter().filter_map(|v| v.as_str()).collect();
        out.push(format!("changes: {}", t.join(", ")));
    }
    out
}

#[derive(Default, Clone)]
struct Start {
    // A library id for creation, or a queue id and its current title for advance.
    shuffle: Option<(String, Option<String>)>,
    from_start: bool,
    /// Autoplay: nobody pressed Play, so a failure is told, not thrown.
    automatic: bool,
    /// Tracks picked on the title page; otherwise the profile's defaults and the series' remembered picks.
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

/// Play from a point of the title (an audiobook chapter: book seconds).
pub fn play_at(id: String, at: f64) {
    start(
        id,
        Start {
            at: Some(at),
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

fn cancel_launch() {
    STARTS.fetch_add(1, Ordering::SeqCst);
    LIVE.with(|l| {
        let mut l = l.borrow_mut();
        l.starting = false;
        l.trailer_key = None;
    });
    if let Some(main) = ctx().win.upgrade() {
        main.global::<PlayerGlobal>().set_launching(false);
    }
    with_global(|p| {
        p.set_launching(false);
        p.set_loading(false);
    });
    set_sleep(Sleep::Off);
    party::leave_active();
    host().send(crate::playback::host::Cmd::Stop { reply: None });
}

#[derive(Default)]
pub struct LaunchTitle {
    pub title: String,
    pub poster: Option<String>,
    pub backdrop: Option<String>,
    pub logo: Option<String>,
}

fn begin_launch(id: &str, trailer: Option<String>, card: Option<&crate::Card>, mine: u64) {
    let server = ctx().server();
    let page = crate::pages::item::launch_title(id, trailer.is_some());
    let use_page = page.is_some();
    let mut info = page
        .or_else(|| {
            let c = crate::cards::item(card.map_or(id, |c| c.id.as_str()))?;
            Some(LaunchTitle {
                title: c.series_title.unwrap_or(c.title),
                poster: c.series_poster_url.or(c.poster_url),
                backdrop: c.backdrop_url,
                logo: c.logo_url,
            })
        })
        .unwrap_or_default();
    if trailer.is_some() && info.backdrop.is_none() {
        info.backdrop = Some(format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg"));
    }
    // Called on the UI thread. Seed both windows before either can paint.
    if let Some(main) = ctx().win.upgrade() {
        let item = main.global::<crate::Item>();
        let preview = |reference: &Option<String>| {
            reference
                .as_deref()
                .and_then(|r| crate::art::preview(&server, r))
                .map(slint::Image::from_rgba8)
                .unwrap_or_default()
        };
        // The image can still be on screen after the decoded LRU has evicted it.
        let poster = if let Some(c) = card.filter(|c| c.has_image && !c.wide) {
            c.image.clone()
        } else if use_page && item.get_has_poster() {
            item.get_poster()
        } else {
            preview(&info.poster)
        };
        let logo = if use_page && item.get_has_logo() {
            item.get_logo()
        } else {
            preview(&info.logo)
        };
        let backdrop = if let Some(c) = card.filter(|c| c.has_image && c.wide) {
            c.image.clone()
        } else if use_page && item.get_backdrop().size().width > 0 {
            item.get_backdrop()
        } else {
            preview(&info.backdrop)
        };
        let init = |p: PlayerGlobal<'_>| {
            p.set_launch_title(info.title.as_str().into());
            p.set_launch_subtitle(trailer.as_deref().unwrap_or_default().into());
            p.set_launch_poster(poster.clone());
            p.set_launch_logo(logo.clone());
            p.set_launch_art(backdrop.clone());
            p.set_has_launch_art(backdrop.size().width > 0);
            p.set_launching(true);
        };
        init(main.global::<PlayerGlobal>());
        with_global(init);
        let px = |v: f32| (v * ctx().scale()) as u32;
        for (reference, image, w, h, slot) in [
            (info.poster, poster, 280., 420., 1),
            (info.backdrop, backdrop, 1600., 900., 0),
            (info.logo, logo, 416., 104., 2),
        ] {
            if (image.size().width == 0 || (slot == 0 && !use_page && image.size().width < 960))
                && let Some(reference) = reference
            {
                launch_art(&server, reference, px(w), px(h), slot, mine);
            }
        }
        main.window().request_redraw();
    }
}

fn launch_art(server: &str, reference: String, w: u32, h: u32, slot: u8, mine: u64) {
    let (server, app) = (server.to_owned(), ctx().app.clone());
    crate::shim::async_runtime::spawn(async move {
        let Some(px) = crate::art::foreground(&app, &server, &reference, w, h).await else {
            return;
        };
        crate::app::on_ui(move |main| {
            if generation() != mine {
                return;
            }
            let image = slint::Image::from_rgba8(px);
            let apply = |p: PlayerGlobal<'_>| {
                if !p.get_launching() {
                    return;
                }
                match slot {
                    1 => p.set_launch_poster(image.clone()),
                    2 => p.set_launch_logo(image.clone()),
                    _ => {
                        p.set_launch_art(image.clone());
                        p.set_has_launch_art(true);
                    }
                }
            };
            apply(main.global::<PlayerGlobal>());
            with_global(apply);
        });
    });
}

/// Something is playing or loading.
pub fn is_active() -> bool {
    LIVE.with(|l| l.borrow().active)
}

/// The title playing now (any title opened since start; a party checks it against its live session).
pub fn playing_id() -> Option<String> {
    NOW.with(|n| n.borrow().as_ref().map(|n| n.watch.content_id.clone()))
}

/// The playing file, when the server has seek-bar previews of it.
pub fn server_previews() -> Option<String> {
    NOW.with(|n| {
        let n = n.borrow();
        let v = n.as_ref()?.version()?;
        v.trickplay_available.then(|| v.file_id.clone())
    })
}

/// The playing file for subtitle search and translation: server, file id, the subtitle track on now (the one a
/// translation starts from) and the position.
pub(crate) fn subtitle_context() -> Option<(String, String, Option<SubtitleInventoryItem>, f64)> {
    let position = LIVE.with(|l| l.borrow().position);
    NOW.with(|n| {
        let n = n.borrow();
        let n = n.as_ref()?;
        let on = n.plan_subtitles.iter().find(|s| n.subtitle == subtitle_key(s)).cloned();
        Some((n.server.clone(), n.file_id.clone(), on, position))
    })
}

fn subtitle_key(s: &SubtitleInventoryItem) -> String {
    match (s.source.as_str(), s.stream_index) {
        ("embedded", Some(i)) => format!("e{i}"),
        _ => format!("x{}", s.track_id),
    }
}

/// A subtitle was stored on the server for the playing file: refresh the plan's list and switch to it.
pub(crate) fn pick_stored(stored_id: String) {
    let mine = generation();
    crate::shim::async_runtime::spawn(async move {
        match crate::playback::commands::player_subtitles_refresh(host()).await {
            Ok(list) => {
                let _ = slint::invoke_from_event_loop(move || {
                    if generation() != mine {
                        return;
                    }
                    let key = list
                        .iter()
                        .find(|s| s.stored_subtitle_id.is_some_and(|id| id.to_string() == stored_id))
                        .map(subtitle_key);
                    NOW.with(|n| {
                        if let Some(n) = n.borrow_mut().as_mut() {
                            n.plan_subtitles = list;
                        }
                    });
                    match key {
                        Some(k) => choose_subtitle(&k),
                        None => menus(),
                    }
                });
            }
            Err(e) => crate::app::toast_error(&e),
        }
    });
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
    run(async move { crate::playback::commands::player_seek(host(), ctx().state(), seconds, false).await });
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

/// Play a YouTube trailer natively inside Granary's player, falling back to the browser if unavailable.
pub fn play_trailer(key: String, title: String) {
    if !crate::trailer::valid_key(&key) {
        crate::app::toast_error(&CommandError::invalid("not a YouTube video id".into()));
        return;
    }
    crate::theme_music::stop(true);
    crate::quality_view::end();
    let mine = STARTS.fetch_add(1, Ordering::SeqCst) + 1;
    flush_book();
    NOW.with(|n| *n.borrow_mut() = None);
    crate::seek_preview::reset();
    LIVE.with(|l| {
        let mut l = l.borrow_mut();
        l.streak = 0;
        l.starting = true;
        l.anchor = None;
        l.cancelled = false;
        l.fired = false;
        l.laid_out = -1.0;
        l.plan = None;
        l.seek_hold = None;
        l.position = 0.0;
        l.duration = 0.0;
        l.trailer_key = Some(key.clone());
    });
    let shown_title = if title.is_empty() {
        "Trailer".to_owned()
    } else {
        title.clone()
    };
    begin_launch(&key, Some(shown_title.clone()), None, mine);
    let overlay_title = shown_title.clone();
    with_global(move |p| {
        p.set_title(overlay_title.into());
        p.set_subtitle(SharedString::default());
        p.set_loading(true);
        p.set_error(SharedString::default());
        p.set_hovered(0);
        p.set_menu(SharedString::default());
        p.set_up_next(-1);
        p.set_asking(false);
        p.set_skip_kind(SharedString::default());
        p.set_show_next(false);
        p.set_book(false);
        p.set_audio(ModelRc::default());
        p.set_subtitles(ModelRc::default());
        p.set_chapter(SharedString::default());
        p.set_has_previous(false);
        p.set_has_next(false);
    });
    crate::shim::async_runtime::spawn(async move {
        let resolved = tokio::select! {
            result = crate::trailer::resolve(&key) => result,
            () = async {
                while generation() == mine {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            } => return,
        };
        if STARTS.load(Ordering::SeqCst) != mine {
            return;
        }
        let started = match resolved {
            Ok(stream) => {
                let item = crate::playback::host::MediaItem {
                    title: shown_title,
                    subtitle: String::new(),
                    has_previous: false,
                    has_next: false,
                };
                match host()
                    .ask(|reply| crate::playback::host::Cmd::PlayDirect { stream, item, reply })
                    .await
                {
                    Some(Ok(())) => Ok(()),
                    Some(Err((_, msg))) => Err(msg),
                    None => Err("player host stopped".into()),
                }
            }
            Err(e) => Err(e),
        };
        if STARTS.load(Ordering::SeqCst) != mine {
            return;
        }
        launched(mine, started.is_err());
        if let Err(err) = started {
            tracing::warn!(error = %err, "native trailer playback failed; opening in browser");
            if let Err(e) = crate::about::open_trailer(key) {
                crate::app::toast_error(&e);
            }
        }
    });
}

/// A start is through: the host reports the new title from here on, or it could not start.
fn launched(mine: u64, failed: bool) {
    crate::app::on_ui(move |main| {
        if generation() != mine {
            return;
        }
        let shown = LIVE.with(|l| {
            let mut l = l.borrow_mut();
            l.starting = false;
            matches!(l.phase.as_str(), "playing" | "paused")
        });
        main.global::<PlayerGlobal>().set_launching(false);
        with_window(|w| {
            let p = w.global::<PlayerGlobal>();
            p.set_loading(false);
            if failed || shown {
                p.set_launching(false);
            }
            w.window().request_redraw();
        });
    });
}

pub fn shuffle_library(library: String) {
    if !party::active() {
        start(
            String::new(),
            Start {
                shuffle: Some((library, None)),
                ..Start::default()
            },
        );
    }
}

fn next_options(automatic: bool) -> Start {
    let shuffle = NOW.with(|n| {
        let n = n.borrow();
        let now = n.as_ref()?;
        (now.server == ctx().server()).then_some(())?;
        Some((now.shuffle_id.clone()?, Some(now.watch.content_id.clone())))
    });
    Start {
        shuffle,
        automatic,
        ..Start::default()
    }
}

pub fn play_card(card: crate::Card, from_start: bool) {
    start_with_card(
        card.play_id.to_string(),
        Start {
            from_start,
            ..Start::default()
        },
        Some(&card),
    );
}

fn start(id: String, opts: Start) {
    start_with_card(id, opts, None);
}

fn start_with_card(id: String, opts: Start, card: Option<&crate::Card>) {
    let server = ctx().server();
    if server.is_empty() {
        return;
    }
    let previous = NOW.with(|n| {
        n.borrow()
            .as_ref()
            .filter(|n| n.server == server && (opts.automatic || is_active()))
            .map(|n| (n.watch.content_id.clone(), n.watch.series_id.clone()))
    });
    if !opts.automatic {
        forget_ahead();
    }
    let mine = STARTS.fetch_add(1, Ordering::SeqCst) + 1;
    LIVE.with(|l| {
        let mut l = l.borrow_mut();
        l.streak = if opts.automatic { l.streak + 1 } else { 0 };
        // "This episode" is over when the viewer picks something else.
        if !opts.automatic && l.sleep == Sleep::Episode {
            l.sleep = Sleep::Off;
        }
        l.starting = true;
        l.anchor = None;
        l.cancelled = false;
        l.fired = false;
        l.laid_out = -1.0;
        l.trailer_key = None;
    });
    show_sleep();
    begin_launch(&id, None, card, mine);
    with_global(|p| {
        p.set_loading(true);
        p.set_error(SharedString::default());
        p.set_hovered(0);
        p.set_menu(SharedString::default());
        p.set_up_next(-1);
        p.set_asking(false);
        p.set_skip_kind(SharedString::default());
        p.set_show_next(false);
    });
    host().send(crate::playback::host::Cmd::Warm);
    crate::shim::async_runtime::spawn(async move {
        let result = prepare_and_play(&server, &id, &opts, mine, previous).await;
        if STARTS.load(Ordering::SeqCst) != mine {
            return;
        }
        launched(mine, !matches!(result, Ok(true)));
        match result {
            Ok(true) => {}
            Ok(false) => on_player(|w| crate::app::toast(w.global::<PlayerGlobal>().get_no_versions())),
            Err(e) if crate::app::reauth(&e) => {}
            Err(e) => {
                tracing::warn!(code = %e.code, automatic = opts.automatic, "playback did not start");
                toast_error(&e);
            }
        }
    });
}

async fn prepare_and_play(
    server: &str,
    id: &str,
    opts: &Start,
    mine: u64,
    previous: Option<(String, Option<String>)>,
) -> Result<bool, CommandError> {
    crate::theme_music::stop(true);
    let silo = ctx().state::<SiloState>();
    let queue = if let Some((key, from)) = opts.shuffle.clone() {
        Some(
            silo.with_session(
                server,
                |session| async move { session.shuffle(&key, from.as_deref()).await },
            )
            .await?,
        )
    } else {
        None
    };
    let id = queue.as_ref().map_or(id, |q| q.current.content_id.as_str());
    let (w, settings) = match prepared(server, id).await {
        Some(ready) => ready,
        None => {
            // These do not depend on the title: asked for along with it, so the start waits for one answer less.
            let settings = start_settings(server.to_owned());
            (
                catalog::watch_state(silo, server.to_owned(), id.to_owned()).await?,
                settings,
            )
        }
    };
    let (heading, sub) = play::media_lines(&w);
    crate::app::on_ui(move |main| {
        if generation() == mine {
            let apply = |p: PlayerGlobal<'_>| {
                p.set_launch_title(heading.as_str().into());
                p.set_launch_subtitle(sub.as_deref().unwrap_or_default().into());
            };
            apply(main.global::<PlayerGlobal>());
            with_global(apply);
        }
    });
    if let Some(reference) = w.backdrop_url.clone() {
        let server = server.to_owned();
        crate::app::on_ui(move |main| {
            if generation() == mine && !main.global::<PlayerGlobal>().get_has_launch_art() {
                let scale = ctx().scale();
                launch_art(
                    &server,
                    reference,
                    (1600. * scale) as u32,
                    (900. * scale) as u32,
                    0,
                    mine,
                );
            }
        });
    }
    // An audiobook's versions are its parts: the book position picks the part and the place in it.
    let mut opts = opts.clone();
    if w.kind == "audiobook" && opts.file.is_none() {
        let at = opts.at.unwrap_or_else(|| {
            if opts.from_start {
                0.0
            } else {
                play::resume_position(&w)
            }
        });
        if let Some((i, local)) = crate::audiobook::part_at(&crate::audiobook::parts(&w.versions), at) {
            opts.file = Some(w.versions[i].file_id.clone());
            opts.at = Some(local);
            opts.choice = None;
        }
    }
    let opts = &opts;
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
            crate::memory::apply(
                server,
                &w,
                play::Choice {
                    file_id: v.file_id.clone(),
                    audio_index: audio,
                    subtitle_index: play::default_subtitle(&w, v, audio),
                },
            )
        })
    });
    let Some(choice) = picked.or_else(|| play::default_choice(&w).map(|c| crate::memory::apply(server, &w, c))) else {
        return Ok(false);
    };
    let Some(version) = w.versions.iter().find(|v| v.file_id == choice.file_id) else {
        return Ok(false);
    };
    let episodes = queue.as_ref().map_or_else(Vec::new, |q| {
        [&q.current, &q.next]
            .map(|item| Episode {
                content_id: item.content_id.clone(),
                title: item.title.clone(),
                ..Episode::default()
            })
            .to_vec()
    });
    // Up to four answers, needed for the previous and next buttons only: the start does not wait for them.
    let season = match (&queue, &w.series_id, w.season_number) {
        (None, Some(series), Some(season)) => {
            let (server, series, id) = (server.to_owned(), series.clone(), w.content_id.clone());
            Some(tokio::spawn(async move {
                episodes_around(&server, &series, season, &id).await
            }))
        }
        _ => None,
    };
    let (appearance, prefs) = settings.await.map_or((None, None), |(a, p)| (a.ok(), p.ok()));
    let appearance = appearance.map(|a| a.effective_value).unwrap_or_default();
    if STARTS.load(Ordering::SeqCst) != mine {
        return Ok(true);
    }
    crate::playback::commands::player_subtitle_style(host(), appearance);
    let (has_previous, has_next, next_title) = neighbours(&episodes, &w.content_id);
    let keep_adjustments =
        previous.is_some_and(|(id, series)| id == w.content_id || (series.is_some() && series == w.series_id));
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
        client_progress: w.kind == "audiobook",
    };
    let now = Now {
        save_target: ctx().state::<SiloState>().save_target(server),
        server: server.to_owned(),
        file_id: choice.file_id.clone(),
        audio: choice.audio_index,
        subtitle: choice
            .subtitle_index
            .map_or_else(|| "off".to_owned(), |i| format!("e{i}")),
        shuffle_id: queue.map(|q| q.id),
        episodes,
        plan_subtitles: Vec::new(),
        watch: w,
    };
    let (sub_line, has_prev, has_nxt) = (subtitle.unwrap_or_default(), has_previous, has_next);
    let mode = crate::buffering::Mode::parse(prefs.as_ref().and_then(|p| p.buffering_mode.as_deref()));
    let title_id = now.watch.content_id.clone();
    let playing = title_id.clone();

    let book = (now.watch.kind == "audiobook").then(|| {
        let parts = crate::audiobook::parts(&now.watch.versions);
        crate::audiobook::chapters(&now.watch.versions, &parts)
            .into_iter()
            .map(|c| BookMark {
                title: c.title.into(),
                start: c.start as f32,
            })
            .collect::<Vec<_>>()
    });
    if book.is_some() {
        book_details(server.to_owned(), title_id.clone());
    }
    let _ = slint::invoke_from_event_loop(move || {
        if STARTS.load(Ordering::SeqCst) != mine {
            return;
        }
        crate::quality_view::begin(&title_id, !party::active() && book.is_none(), mode);
        crate::seek_preview::reset();
        let same = playing_id().as_deref() == Some(title_id.as_str());
        if !same {
            flush_book();
        }
        NOW.with(|n| *n.borrow_mut() = Some(now));
        with_global(|p| {
            p.set_find_busy(false);
            p.set_translate_status("".into());
            p.set_launching(true);
            p.set_book(book.is_some());
            if !same {
                p.set_has_book_cover(false);
                p.set_book_authors(SharedString::default());
                p.set_book_narrators(SharedString::default());
                p.set_book_list_open(false);
            }
            p.set_book_chapters(ModelRc::new(VecModel::from(book.unwrap_or_default())));
        });
        LIVE.with(|l| {
            let mut l = l.borrow_mut();
            l.plan = None;
            l.position = 0.0;
        });
        with_global(|p| {
            p.set_title(title.into());
            p.set_subtitle(sub_line.into());
            p.set_has_previous(has_prev);
            p.set_has_next(has_nxt);
            p.set_next_title(next_title.into());
            p.set_position(0.0);
            p.set_duration(0.0);
            p.set_ticks(ModelRc::default());
            p.set_spans(ModelRc::default());
            p.set_chapter(SharedString::default());
        });
        menus();
    });
    crate::playback::commands::player_play(host(), silo, request, || STARTS.load(Ordering::SeqCst) == mine).await?;
    if let Some(season) = season {
        tokio::spawn(async move {
            if let Ok(episodes) = season.await {
                let _ = slint::invoke_from_event_loop(move || show_neighbours(mine, playing, episodes));
            }
        });
    }
    Ok(true)
}

/// Whether there is a title before and after `id`, and the name of the one after.
fn neighbours(episodes: &[Episode], id: &str) -> (bool, bool, String) {
    let at = episodes.iter().position(|e| e.content_id == id);
    let next = at.and_then(|i| episodes.get(i + 1));
    (
        at.is_some_and(|i| i > 0),
        next.is_some(),
        next.map(|e| e.title.clone()).unwrap_or_default(),
    )
}

fn show_neighbours(mine: u64, item_id: String, episodes: Vec<Episode>) {
    if STARTS.load(Ordering::SeqCst) != mine {
        return;
    }
    let (previous, next, title) = neighbours(&episodes, &item_id);
    NOW.with(|n| {
        if let Some(n) = n.borrow_mut().as_mut() {
            n.episodes = episodes;
        }
    });
    with_global(|p| {
        p.set_has_previous(previous);
        p.set_has_next(next);
        p.set_next_title(title.into());
    });
    host().send(crate::playback::host::Cmd::Neighbours {
        item_id,
        previous,
        next,
    });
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
        let Some(v) = n.version() else {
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
                let key = subtitle_key(s);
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
    with_global(|p| {
        p.set_audio(ModelRc::new(VecModel::from(audio)));
        p.set_subtitles(ModelRc::new(VecModel::from(subtitles)));
    });
}

/// Player and Watch Together events from the host (any thread).
pub fn on_event(event: &str, payload: serde_json::Value) {
    match event {
        crate::playback::host::EVENT_STATE => {
            let _ = slint::invoke_from_event_loop(move || state(&payload));
        }
        crate::playback::host::EVENT_NOTICE => notice(payload),
        crate::playback::host::EVENT_MEDIA_KEY => {
            let key = payload.as_str().unwrap_or_default().to_owned();
            let _ = slint::invoke_from_event_loop(move || match key.as_str() {
                "next" => action("next-episode"),
                "previous" => action("previous-episode"),
                "fast_forward" => action("seek-forward"),
                "rewind" => action("seek-back"),
                "stop" if LIVE.with(|l| l.borrow().starting) => cancel_launch(),
                // The host stops the playback itself.
                "stop" => {
                    set_sleep(Sleep::Off);
                    party::leave_active();
                }
                _ => {}
            });
        }
        crate::playback::commands::EVENT_WINDOW => {
            let flag = |k: &str| payload.get(k).and_then(serde_json::Value::as_bool).unwrap_or(false);
            let (full, mini) = (flag("fullscreen"), flag("mini"));
            let _ = slint::invoke_from_event_loop(move || window_changed(full, mini));
        }
        crate::playback::commands::EVENT_ACTIVITY => {
            let _ = slint::invoke_from_event_loop(move || activity(&payload));
        }
        _ => tracing::debug!(event, "player event without a listener"),
    }
}

/// Input that reached the video window instead of the controls.
fn activity(a: &serde_json::Value) {
    with_window(|w| w.invoke_activity());
    let flag = |k: &str| a.get(k).and_then(serde_json::Value::as_bool).unwrap_or(false);
    match a.get("kind").and_then(|v| v.as_str()).unwrap_or_default() {
        "key" => {
            let name = key_from_activity(
                a.get("vk").and_then(serde_json::Value::as_u64),
                a.get("ch").and_then(|v| v.as_str()),
                flag("shift"),
            );
            let name = name.map(|n| if flag("ctrl") { format!("Ctrl+{n}") } else { n });
            if let Some(act) = name.as_deref().and_then(action_for) {
                action(act);
            }
        }
        "dblclick" => action("fullscreen"),
        "wheel" => {
            let up = a.get("delta").and_then(serde_json::Value::as_f64).unwrap_or(0.0) > 0.0;
            action(if up { "volume-up" } else { "volume-down" });
        }
        _ => {}
    }
}

/// Fullscreen is remembered for videos only.
fn is_book() -> bool {
    NOW.with(|n| n.borrow().as_ref().is_some_and(|n| n.watch.kind == "audiobook"))
}

fn window_changed(full: bool, mini: bool) {
    let active = LIVE.with(|l| {
        let mut l = l.borrow_mut();
        l.fullscreen = full;
        l.mini = mini;
        l.active
    });
    // The next playback starts the way this one is left (never the mini player).
    if active && !mini && !is_book() && !crate::tv::on() {
        crate::memory::set_fullscreen(full);
    }
    with_global(|p| {
        p.set_fullscreen(full);
        // Controls that go away under the pointer never report that it left.
        if p.get_mini() != mini {
            p.set_hovered(0);
        }
        p.set_mini(mini);
    });
}

/// Playback began or ended: the player and the library keep their own window state.
fn active_changed(active: bool) {
    ACTIVE.store(active, Ordering::SeqCst);
    let (browse, full, mini) = LIVE.with(|l| {
        let mut l = l.borrow_mut();
        if active {
            l.browse_fullscreen = l.fullscreen;
        }
        (l.browse_fullscreen, l.fullscreen, l.mini)
    });
    let app = ctx().app.clone();
    if active {
        if let Some(want) = crate::memory::fullscreen()
            && !crate::tv::on()
            && want != full
            && !mini
            && !is_book()
            && let Err(e) = crate::playback::commands::player_fullscreen(app, Some(want))
        {
            toast_error(&e);
        }
        return;
    }
    if mini {
        let _ = crate::playback::commands::player_mini(app.clone(), false);
    }
    if full != browse {
        let _ = crate::playback::commands::player_fullscreen(app, Some(browse));
    }
    STATS.with(|t| *t.borrow_mut() = None);
    crate::quality_view::end();
    crate::seek_preview::reset();
    with_global(|p| {
        p.set_stats_open(false);
        p.set_help_open(false);
        p.set_menu(SharedString::default());
        p.set_context_open(false);
        p.set_hovered(0);
    });
    LIVE.with(|l| {
        let mut l = l.borrow_mut();
        l.seek_hold = None;
        l.book_hold = None;
        l.trailer_key = None;
    });
}

/// The host's report is about this file.
fn reports(p: &serde_json::Value, file: &str) -> bool {
    p.get("fileId").and_then(|v| v.as_str()) == Some(file)
}

fn state(p: &serde_json::Value) {
    let num = |k: &str| p.get(k).and_then(serde_json::Value::as_f64);
    let flag = |k: &str| p.get(k).and_then(serde_json::Value::as_bool).unwrap_or(false);
    let props = p.get("props");
    let prop_num = |k: &str| props.and_then(|v| v.get(k)).and_then(serde_json::Value::as_f64);
    let prop_str = |k: &str| props.and_then(|v| v.get(k)).and_then(|v| v.as_str()).map(str::to_owned);
    let (mut position, duration) = (num("position").unwrap_or(0.0), num("duration").unwrap_or(0.0));
    // While a title is starting, the host still reports the one before: its place must not count for the new one.
    if NOW.with(|n| {
        let n = n.borrow();
        n.as_ref().is_some_and(|n| !reports(p, &n.file_id))
    }) {
        if flag("active") {
            return;
        }
        position = 0.0;
    }
    let video_aspect = prop_num("video-params/aspect").unwrap_or(0.0);
    let (volume, paused, buffering, muted, active) = (
        num("volume").unwrap_or(100.0),
        flag("paused"),
        flag("buffering"),
        flag("muted"),
        flag("active"),
    );
    let phase = p.get("phase").and_then(|v| v.as_str()).unwrap_or_default().to_owned();
    let phase_shown = phase.clone();
    // mpv reports its automatic aspect as a negative number; the menu knows it as `no`.
    let aspect = prop_str("video-aspect-override")
        .filter(|a| a != "no" && !a.parse::<f64>().is_ok_and(|n| n < 0.0))
        .unwrap_or_else(|| "no".into());
    let starting = LIVE.with(|l| l.borrow().starting);
    let (was_active, shown_position) = LIVE.with(|l| {
        let mut l = l.borrow_mut();
        let was = l.active;
        l.active = active;
        let now = Instant::now();
        let effective_pos = match l.seek_hold {
            Some((target, until)) if now < until && (position - target).abs() > 1.5 => target,
            Some(_) => {
                l.seek_hold = None;
                position
            }
            None => position,
        };
        l.position = effective_pos;
        l.duration = duration;
        l.volume = volume;
        l.muted = muted;
        l.speed = prop_num("speed").unwrap_or(l.speed);
        l.sub_delay = prop_num("sub-delay").unwrap_or(l.sub_delay);
        l.sub_scale = prop_num("sub-scale").unwrap_or(l.sub_scale);
        if let Some(v) = props
            .and_then(|v| v.get("sub-visibility"))
            .and_then(serde_json::Value::as_bool)
        {
            l.sub_visible = v;
        }
        l.aspect = aspect;
        l.zoom = prop_num("video-zoom").unwrap_or(l.zoom);
        // The sleep timer counts down while the video plays and pauses it when it runs out.
        let playing = active && phase == "playing";
        if let Sleep::Time(left) = l.sleep {
            if playing {
                let spent = l.sleep_seen.map_or(Duration::ZERO, |t| now - t);
                if spent >= left {
                    l.sleep = Sleep::Off;
                    l.sleep_seen = None;
                    drop(l);
                    crate::playback::commands::player_pause(host(), Some(true));
                    with_global(|p| toast(p.get_word_sleep_paused()));
                    return (was, effective_pos);
                }
                l.sleep = Sleep::Time(left - spent);
                l.sleep_seen = Some(now);
            } else {
                l.sleep_seen = None;
            }
        }
        l.phase = phase;
        (was, effective_pos)
    });
    show_sleep();
    let (speed, sub_delay, sub_scale, aspect, zoom) = LIVE.with(|l| {
        let l = l.borrow();
        (l.speed, l.sub_delay, l.sub_scale, l.aspect.clone(), l.zoom)
    });
    with_global(|p| {
        p.set_position(shown_position as f32);
        p.set_duration(duration as f32);
        p.set_paused(paused);
        p.set_buffering(buffering);
        p.set_volume(volume as f32);
        p.set_muted(muted);
        p.set_speed(speed as f32);
        p.set_sub_delay(sub_delay as f32);
        p.set_sub_scale(sub_scale as f32);
        p.set_aspect(aspect.into());
        p.set_zoom(zoom as f32);
        p.set_position_text(format_time(shown_position).into());
        if position > 0.0 && !starting {
            p.set_loading(false);
        }
        if !starting && (!active || matches!(phase_shown.as_str(), "playing" | "paused")) {
            p.set_launching(false);
        }
        p.set_video_aspect(video_aspect as f32);
    });
    let phase_now = LIVE.with(|l| l.borrow().phase.clone());
    // The ambient letterbox needs mpv's own aspect (no override or zoom) and seek previews on.
    // Ambient bands are drawn only while the movie controls are on screen.
    // Avoid seeking and decoding additional frames during uninterrupted playback.
    let ambient = active
        && LIVE.with(|l| l.borrow().trailer_key.is_none())
        && video_aspect > 0.0
        && with_global_ret(|p| p.get_bars() && !p.get_book())
        && {
            let s = ctx().state::<crate::settings::SettingsStore>().current();
            s.player.ambient_letterbox && s.player.seek_previews
        }
        && LIVE.with(|l| {
            let l = l.borrow();
            l.aspect == "no" && l.zoom == 0.0
        });
    crate::seek_preview::ambient(position, ambient);
    crate::quality_view::on_state(active, paused, &phase_now, buffering);
    if active != was_active {
        active_changed(active);
    }
    tick();
    if position > 0.0 {
        book_progress(Some(position), paused, false);
    }
}

thread_local! {
    /// The last book position save, and whether the book was paused then.
    static BOOK_SAVE: RefCell<(Option<Instant>, bool)> = const { RefCell::new((None, false)) };
}

pub fn flush_book() {
    let position = LIVE.with(|l| l.borrow().position);
    if position > 0.0 {
        book_progress(Some(position), true, true);
    }
}

/// An audiobook's position across its parts (`syncProgress`): every 10 s while playing, when it pauses, and when a
/// part ends or the player stops (`force`). `None` is the end of the part playing.
fn book_progress(position: Option<f64>, paused: bool, force: bool) {
    let Some((server, id, at, total)) = NOW.with(|n| {
        let n = n.borrow();
        let n = n.as_ref().filter(|n| n.watch.kind == "audiobook")?;
        let parts = crate::audiobook::parts(&n.watch.versions);
        let part = parts[n.watch.versions.iter().position(|v| v.file_id == n.file_id)?];
        let at = position.map_or(part.end, |p| part.start + p.min(part.end - part.start));
        Some((
            n.save_target.clone()?,
            n.watch.content_id.clone(),
            at,
            crate::audiobook::duration(&parts),
        ))
    }) else {
        return;
    };
    let due = BOOK_SAVE.with(|b| {
        let mut b = b.borrow_mut();
        let due = force || (paused && !b.1) || (!paused && b.0.is_none_or(|t| t.elapsed() >= Duration::from_secs(10)));
        b.1 = paused;
        if due {
            b.0 = Some(Instant::now());
        }
        due
    });
    if due && total > 0.0 {
        crate::app::save(crate::app::Save::Audio, async move {
            if let Err(e) = catalog::title_progress(server, id, at, total).await {
                tracing::debug!(code = %e.code, "book position not saved");
            }
        });
    }
}

/// The audiobook playing: its id, parts, chapters, the part playing and the book second now.
type BookNow = (
    String,
    Vec<crate::audiobook::Part>,
    Vec<crate::audiobook::BookChapter>,
    usize,
    f64,
);

fn book_now() -> Option<BookNow> {
    let position = LIVE.with(|l| l.borrow().position);
    NOW.with(|n| {
        let n = n.borrow();
        let n = n.as_ref().filter(|n| n.watch.kind == "audiobook")?;
        let parts = crate::audiobook::parts(&n.watch.versions);
        let i = n.watch.versions.iter().position(|v| v.file_id == n.file_id)?;
        let at = (parts[i].start + position.max(0.0)).min(crate::audiobook::duration(&parts));
        let chapters = crate::audiobook::chapters(&n.watch.versions, &parts);
        Some((n.watch.content_id.clone(), parts, chapters, i, at))
    })
}

/// Seek the book: inside the part playing, or start the part that holds `to`.
fn book_seek(to: f64) {
    let Some((id, parts, chapters, i, _)) = book_now() else {
        return;
    };
    let to = to.clamp(0.0, (crate::audiobook::duration(&parts) - 1.0).max(0.0));
    LIVE.with(|l| {
        l.borrow_mut().book_hold = Some((to, Instant::now() + Duration::from_millis(2000)));
    });
    let current = crate::audiobook::chapter_at(&chapters, to).map_or(-1, |c| c as i32);
    with_global(|p| {
        p.set_book_at(to as f32);
        p.set_book_current(current);
    });
    match crate::audiobook::part_at(&parts, to) {
        Some((part, local)) if part == i => seek_to(local),
        Some(_) => play_at(id, to),
        None => {}
    }
}

/// The next chapter, or back to this chapter's start (the one before within its first 3 s).
fn book_chapter(forward: bool) {
    let Some((_, _, chapters, _, at)) = book_now() else {
        return;
    };
    let starts: Vec<f64> = chapters.iter().map(|c| c.start).collect();
    match chapter_target(&starts, at, forward) {
        Some(t) => book_seek(t),
        None if !forward => book_seek(0.0),
        None => {}
    }
}

/// The book's cover, its blurred backdrop (the cover a few pixels wide, stretched), authors and narrators.
fn book_details(server: String, id: String) {
    let app = ctx().app.clone();
    crate::shim::async_runtime::spawn(async move {
        let Ok(d) = catalog::catalog_item(ctx().state::<SiloState>(), server.clone(), id.clone()).await else {
            return;
        };
        let names = |l: &[granary_silo_api::catalog::AudiobookPerson]| {
            l.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join(", ")
        };
        let (authors, narrators) = d
            .audiobook
            .as_ref()
            .map(|b| (names(&b.authors), names(&b.narrators)))
            .unwrap_or_default();
        let poster = d.poster_url.unwrap_or_default();
        let cover = crate::art::load(&app, &server, &poster, 640, 640).await;
        let glow = crate::art::load(&app, &server, &poster, 12, 12).await;
        let _ = slint::invoke_from_event_loop(move || {
            if playing_id().as_deref() != Some(id.as_str()) {
                return;
            }
            with_global(|p| {
                p.set_book_authors(authors.into());
                p.set_book_narrators(narrators.into());
                if let (Some(cover), Some(glow)) = (cover, glow) {
                    p.set_book_cover(slint::Image::from_rgba8(cover));
                    p.set_book_glow(slint::Image::from_rgba8(glow));
                    p.set_has_book_cover(true);
                }
            });
        });
    });
}

/// The audiobook screen's position, part and chapter, after each report.
fn book_tick() {
    let Some((_, parts, chapters, i, raw_at)) = book_now() else {
        return;
    };
    let at = LIVE.with(|l| {
        let mut l = l.borrow_mut();
        let now = Instant::now();
        match l.book_hold {
            Some((target, until)) if now < until && (raw_at - target).abs() > 2.0 => target,
            Some(_) => {
                l.book_hold = None;
                raw_at
            }
            None => raw_at,
        }
    });
    let current = crate::audiobook::chapter_at(&chapters, at).map_or(-1, |c| c as i32);
    with_global(|p| {
        p.set_book_at(at as f32);
        p.set_book_total(crate::audiobook::duration(&parts) as f32);
        p.set_book_part(i as i32 + 1);
        p.set_book_parts(parts.len() as i32);
        p.set_book_current(current);
    });
}

/// Seek bar marks, the chapter playing, skip buttons and the up-next countdown, after each report.
fn tick() {
    book_tick();
    let s = settings();
    let party = party::active();
    let (position, duration, playing, laid_out, sleep, streak, starting) = LIVE.with(|l| {
        let l = l.borrow();
        (
            l.position,
            l.duration,
            l.phase == "playing",
            l.laid_out,
            l.sleep,
            l.streak,
            // The next title is on its way: the old one's reports must not offer it again.
            l.starting,
        )
    });
    let layout = duration > 0.0 && (duration - laid_out).abs() > 0.5;
    let Some((chapter, ticks, markers, next)) = NOW.with(|n| {
        let n = n.borrow();
        let n = n.as_ref()?;
        let v = n.version()?;
        Some((
            v.chapters
                .iter()
                .rev()
                .find(|c| c.start_seconds <= position)
                .map(|c| c.title.clone())
                .unwrap_or_default(),
            layout.then(|| {
                v.chapters
                    .iter()
                    .map(|c| c.start_seconds)
                    .filter(|s| *s > 0.0 && *s < duration)
                    .map(|s| (s / duration) as f32)
                    .collect::<Vec<_>>()
            }),
            v.marker_segments.clone(),
            n.neighbour(1).map(|e| e.content_id.clone()),
        ))
    }) else {
        return;
    };
    if let Some(ticks) = ticks {
        LIVE.with(|l| l.borrow_mut().laid_out = duration);
        let spans: Vec<Span> = markers
            .iter()
            .map(|m| Span {
                from: (m.start_seconds / duration).clamp(0.0, 1.0) as f32,
                to: (m.end_seconds / duration).clamp(0.0, 1.0) as f32,
            })
            .collect();
        with_global(|p| {
            p.set_ticks(ModelRc::new(VecModel::from(ticks)));
            p.set_spans(ModelRc::new(VecModel::from(spans)));
        });
    }
    let from = up_next_start(&markers, duration);
    let in_window = duration > 0.0 && position >= from && position < duration;
    let (counting, asking, remaining, start_next) = LIVE.with(|l| {
        let mut l = l.borrow_mut();
        let wanted = next.is_some() && s.player.autoplay_next && !l.cancelled && in_window && !party && !starting;
        let due = s.player.still_watching_after > 0 && streak >= s.player.still_watching_after;
        let held = due || sleep == Sleep::Episode;
        if l.anchor.is_some() && position < from {
            l.anchor = None;
        }
        if l.anchor.is_none() && wanted && !held && playing && duration > 60.0 {
            l.anchor = Some(position);
        }
        let counting = wanted && !held && l.anchor.is_some();
        let asking = wanted && due && sleep != Sleep::Episode && duration > 60.0;
        let remaining = match (counting, l.anchor) {
            (true, Some(a)) => (UP_NEXT_SECONDS - (position - a)).ceil().clamp(0.0, UP_NEXT_SECONDS),
            _ => UP_NEXT_SECONDS,
        };
        let fire = counting && remaining <= 0.0 && !l.fired;
        if fire {
            l.fired = true;
        }
        (counting, asking, remaining as i32, fire)
    });
    let marker = active_marker(&markers, position).filter(|_| !starting);
    let skip = match marker {
        Some(m) if m.kind == "intro" || m.kind == "recap" => m.kind.as_str(),
        Some(m) if m.kind == "credits" && (next.is_none() || !is_final_credits(m, duration)) => "credits",
        _ => "",
    };
    let show_next = next.is_some()
        && !starting
        && !counting
        && !asking
        && (marker.is_some_and(|m| m.kind == "credits") || in_window);
    let covered = with_global_ret(|p| !p.get_menu().is_empty() || p.get_help_open() || p.get_mini())
        || !skip.is_empty()
        || show_next
        || counting
        || asking;
    crate::quality_view::set_obscured(covered);
    with_global(|p| {
        p.set_chapter(chapter.into());
        p.set_skip_kind(skip.into());
        p.set_show_next(show_next);
        p.set_up_next(if counting { remaining } else { -1 });
        p.set_asking(asking);
    });
    if counting
        && !start_next
        && let Some(id) = &next
    {
        prepare_ahead(id);
    }
    if start_next && let Some(id) = next {
        start(id, next_options(true));
    }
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
            let text = |k: &str| p.get(k).and_then(|v| v.as_str()).unwrap_or_default().to_owned();
            // The start request numbers subtitles differently from the plan (and from this list).
            let chosen = text("selected_subtitle");
            let chosen = subs.iter().find(|s| s.track_id == chosen).map(subtitle_key);
            let chosen = chosen.filter(|_| text("cause") == "start");
            let _ = slint::invoke_from_event_loop(move || {
                NOW.with(|n| {
                    if let Some(n) = n.borrow_mut().as_mut() {
                        n.plan_subtitles = subs;
                        if let Some(key) = chosen {
                            n.subtitle = key;
                        }
                    }
                });
                if !is_book() {
                    crate::seek_preview::warm();
                }
                crate::quality_view::on_plan(&p);
                LIVE.with(|l| l.borrow_mut().plan = Some(p));
                menus();
                party::on_session(session);
            });
        }
        "error" => {
            let code = p.get("code").and_then(|v| v.as_str()).unwrap_or_default().to_owned();
            let message = p.get("message").and_then(|v| v.as_str()).unwrap_or_default().to_owned();
            let fatal = p.get("fatal").and_then(serde_json::Value::as_bool).unwrap_or(false);
            if code == "trailer_open_failed" {
                crate::app::on_ui(move |_| {
                    let key = LIVE.with(|l| {
                        let mut l = l.borrow_mut();
                        l.starting = false;
                        l.trailer_key.take()
                    });
                    on_player(|w| {
                        let p = w.global::<PlayerGlobal>();
                        p.set_launching(false);
                        p.set_loading(false);
                    });
                    if let Some(key) = key {
                        tracing::warn!(error = %message, "trailer stream failed to open in mpv; opening in browser");
                        if let Err(e) = crate::about::open_trailer(key) {
                            crate::app::toast_error(&e);
                        }
                    }
                });
                return;
            }
            if fatal && crate::app::reauth(&CommandError::plain(&code, message.clone())) {
                return;
            }
            let (c, m) = (code.clone(), message.clone());
            crate::app::on_ui(move |main| {
                let text = main.global::<crate::Errors>().invoke_message(c.into(), m.into());
                if fatal {
                    set_sleep(Sleep::Off);
                    // The player window closes with the playback: say it where the viewer ends up.
                    crate::app::toast(text.clone());
                    on_player(move |w| {
                        let p = w.global::<PlayerGlobal>();
                        p.set_launching(false);
                        p.set_error(text);
                        p.set_loading(false);
                    });
                } else {
                    crate::app::toast(text);
                }
            });
        }
        "ended" => {
            let _ = slint::invoke_from_event_loop(|| {
                book_progress(None, true, true);
                ended();
            });
            crate::events::refresh_soon(Duration::from_secs(1), Duration::from_secs(5));
        }
        "stopped" => {
            let _ = slint::invoke_from_event_loop(|| {
                let position = with_global_ret(|p| f64::from(p.get_position()));
                if position > 0.0 {
                    book_progress(Some(position), true, true);
                }
                party::on_session(None);
            });
            crate::events::refresh_soon(Duration::from_secs(1), Duration::from_secs(5));
        }
        _ => {}
    }
}

/// Autoplay: the next episode starts when the file ends, unless the countdown already started it, the viewer
/// cancelled it, the sleep timer is set to this episode or "Are you still watching?" is due.
fn ended() {
    // An audiobook goes on with its next part (the sleep timer's "this episode" stops at the end of a part).
    let next_part = NOW.with(|n| {
        let n = n.borrow();
        let n = n.as_ref().filter(|n| n.watch.kind == "audiobook")?;
        let i = n.watch.versions.iter().position(|v| v.file_id == n.file_id)?;
        Some((
            n.watch.content_id.clone(),
            n.watch.versions.get(i + 1).map(|v| v.file_id.clone()),
        ))
    });
    if let Some((id, next)) = next_part {
        let stop = LIVE.with(|l| {
            let l = l.borrow();
            l.starting || l.cancelled || l.sleep == Sleep::Episode
        });
        match next {
            Some(file) if !stop && !party::active() => start(
                id,
                Start {
                    file: Some(file),
                    at: Some(0.0),
                    automatic: true,
                    ..Start::default()
                },
            ),
            _ => set_sleep(Sleep::Off),
        }
        return;
    }
    let s = settings();
    let (go, streak) = LIVE.with(|l| {
        let l = l.borrow();
        let due = s.player.still_watching_after > 0 && l.streak >= s.player.still_watching_after;
        (
            !l.starting && !l.fired && !l.cancelled && l.sleep != Sleep::Episode && !due,
            l.streak,
        )
    });
    let next = NOW.with(|n| n.borrow().as_ref()?.neighbour(1).map(|e| e.content_id.clone()));
    tracing::debug!(go, streak, "playback ended");
    if s.player.autoplay_next
        && go
        && !party::active()
        && let Some(id) = next
    {
        start(id, next_options(true));
    } else if !LIVE.with(|l| l.borrow().starting) {
        set_sleep(Sleep::Off);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marker(kind: &str, start: f64, end: f64) -> MarkerOccurrence {
        MarkerOccurrence {
            kind: kind.into(),
            start_seconds: start,
            end_seconds: end,
        }
    }

    #[test]
    fn up_next_starts_at_final_credits_only() {
        assert_eq!(up_next_start(&[], 1000.0), 980.0);
        assert_eq!(up_next_start(&[marker("credits", 900.0, 995.0)], 1000.0), 900.0);
        // Credits with an epilogue after them do not start the countdown.
        assert_eq!(up_next_start(&[marker("credits", 800.0, 900.0)], 1000.0), 980.0);
        // Never later than end − 12 s.
        assert_eq!(up_next_start(&[marker("credits", 995.0, 1000.0)], 1000.0), 988.0);
    }

    #[test]
    fn answers_fetched_ahead_are_for_one_title_and_profile_and_soon_too_old() {
        let spawn = |code: &'static str| CommandError::plain(code, String::new());
        let mut ahead = Ahead {
            server: "srv".into(),
            id: "e2".into(),
            session: 3,
            at: Instant::now(),
            watch: crate::shim::async_runtime::spawn(async move { Err(spawn("a")) }),
            settings: crate::shim::async_runtime::spawn(async move { (Err(spawn("b")), Err(spawn("c"))) }),
        };
        assert!(ahead.fits("srv", "e2", 3));
        assert!(!ahead.fits("srv", "e3", 3) && !ahead.fits("other", "e2", 3) && !ahead.fits("srv", "e2", 4));
        if let Some(old) = Instant::now().checked_sub(AHEAD_FOR) {
            ahead.at = old;
            assert!(!ahead.fits("srv", "e2", 3));
        }
    }

    #[test]
    fn neighbours_of_an_episode() {
        let list = ["a", "b"].map(|id| Episode {
            content_id: id.into(),
            title: format!("Title {id}"),
            ..Episode::default()
        });
        assert_eq!(neighbours(&list, "a"), (false, true, "Title b".into()));
        assert_eq!(neighbours(&list, "b"), (true, false, String::new()));
        assert_eq!(neighbours(&list, "c"), (false, false, String::new()));
    }

    #[test]
    fn a_report_belongs_to_the_file_it_names() {
        let report = |file: Option<&str>| {
            serde_json::to_value(crate::playback::host::UiState {
                active: true,
                file_id: file.map(str::to_owned),
                ..Default::default()
            })
            .unwrap_or_default()
        };
        assert!(reports(&report(Some("7")), "7"));
        assert!(!reports(&report(Some("7")), "8"));
        assert!(!reports(&report(None), "8"));
    }

    #[test]
    fn chapters_and_keys() {
        let starts = [0.0, 100.0, 200.0];
        assert_eq!(chapter_target(&starts, 150.0, true), Some(200.0));
        assert_eq!(chapter_target(&starts, 150.0, false), Some(100.0));
        assert_eq!(chapter_target(&starts, 101.0, false), Some(0.0));
        assert_eq!(chapter_target(&starts, 250.0, true), None);
        assert_eq!(action_for("Shift+ArrowLeft"), Some("seek-back-small"));
        assert_eq!(action_for("Z"), Some("sub-delay-up"));
        assert_eq!(
            key_from_activity(Some(0x25), None, true).as_deref(),
            Some("Shift+ArrowLeft")
        );
        assert_eq!(key_from_activity(Some(0x41), None, false).as_deref(), Some("a"));
        assert_eq!(key_from_activity(None, Some("#"), true).as_deref(), Some("#"));
        let left = char::from(slint::platform::Key::LeftArrow).to_string();
        assert_eq!(key_name(&left, false, false).as_deref(), Some("ArrowLeft"));
        assert_eq!(key_name(" ", false, false).as_deref(), Some("Space"));
        assert_eq!(sleep_countdown(Duration::from_millis(3_661_000)), "1:01:01");
        assert_eq!(sleep_countdown(Duration::from_millis(59_001)), "1:00");
    }
}
