//! The player host: one long-lived task owns the mpv instance, the media relay and the current [`Controller`]. UI
//! commands, mpv events (from the mpv event thread), media keys and a 2 Hz tick all arrive on one channel, so
//! playback state is never shared between threads.
use super::controller::{Controller, Delivered, Environment, Notice, Sink, StartArgs, SubtitleChoice};
use super::output::{Output, run_blocking};
use super::relay::Relay;
use granary_player::{MpvEvent, Phase, PlayerBackend, PropValue};
use granary_silo_api::Session;
use granary_silo_api::playback::PlaybackSource;
use serde::Serialize;
use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, oneshot};

pub const EVENT_STATE: &str = "player://state";
pub const EVENT_NOTICE: &str = "player://notice";
pub const EVENT_MEDIA_KEY: &str = "player://media-key";
const TICK: Duration = Duration::from_millis(500);
/// Position updates to the UI at most this often (pause, phase and volume changes go out at once).
const POSITION_EMIT: Duration = Duration::from_millis(250);
/// Display changes made for playback are kept this long after the player goes idle, so the next episode (autoplay,
/// up next) does not switch HDR/refresh off and on again; then they are restored (ADR-0006 amendment 1).
const RELEASE_GRACE: Duration = Duration::from_secs(10);
/// Window move events are coalesced; the owning monitor is checked this long after the last one.
const MOVE_SETTLE: Duration = Duration::from_millis(400);

/// Extra mpv properties observed for the UI and the logs (the state machine observes `OBSERVED`).
pub const UI_PROPERTIES: &[(&str, granary_player::state::ObserveFormat)] = {
    use granary_player::state::ObserveFormat::*;
    &[
        ("speed", Double),
        ("hwdec-current", Str),
        ("current-vo", Str),
        ("sub-delay", Double),
        ("sub-scale", Double),
        ("sub-visibility", Flag),
        ("aid", Str),
        ("sid", Str),
        ("video-aspect-override", Str),
        ("video-zoom", Double),
        ("video-params/gamma", Str),
        ("video-params/primaries", Str),
        ("video-params/aspect", Double),
    ]
};

/// Properties the UI may set (name → validator). Anything else is refused.
fn validate_property(name: &str, value: &str) -> Result<String, String> {
    let num = |lo: f64, hi: f64| -> Result<String, String> {
        let v: f64 = value.parse().map_err(|_| format!("{name}: not a number"))?;
        if v.is_finite() && (lo..=hi).contains(&v) {
            Ok(format!("{v}"))
        } else {
            Err(format!("{name}: out of range {lo}..{hi}"))
        }
    };
    let flag = || match value {
        "yes" | "no" => Ok(value.to_owned()),
        _ => Err(format!("{name}: yes or no")),
    };
    match name {
        "volume" => num(0.0, 150.0),
        "speed" => num(0.25, 4.0),
        "sub-delay" | "audio-delay" => num(-600.0, 600.0),
        "sub-scale" => num(0.3, 3.0),
        "sub-pos" => num(0.0, 150.0),
        "video-zoom" => num(-2.0, 2.0),
        "panscan" => num(0.0, 1.0),
        "mute" | "sub-visibility" | "deband" => flag(),
        "video-aspect-override" => match value {
            "no" | "-1" | "16:9" | "4:3" | "1.85:1" | "2.35:1" | "2.39:1" | "21:9" => Ok(value.to_owned()),
            _ => Err("aspect: unsupported value".into()),
        },
        _ => Err(format!("property {name} cannot be set")),
    }
}

/// Stats overlay (`i`): mpv properties read on demand.
const STATS: &[&str] = &[
    "time-pos",
    "audio-pts",
    "core-idle",
    "estimated-frame-number",
    "file-format",
    "video-codec",
    "video-params/w",
    "video-params/h",
    "video-params/pixelformat",
    "video-params/primaries",
    "video-params/gamma",
    "video-params/colormatrix",
    "video-params/sig-peak",
    "video-params/max-cll",
    "video-params/max-fall",
    "current-tracks/video/dolby-vision-profile",
    "current-tracks/video/dolby-vision-level",
    "video-out-params/primaries",
    "video-out-params/gamma",
    "video-target-params/primaries",
    "video-target-params/gamma",
    "video-target-params/max-luma",
    "target-peak",
    "target-contrast",
    "hdr-reference-white",
    "video-sync",
    "display-sync-active",
    "hwdec-current",
    "current-vo",
    "current-gpu-context",
    "container-fps",
    "estimated-vf-fps",
    "display-fps",
    "frame-drop-count",
    "decoder-frame-drop-count",
    "vo-delayed-frame-count",
    "avsync",
    "audio-codec-name",
    "audio-params/samplerate",
    "audio-params/channel-count",
    "audio-params/hr-channels",
    "current-ao",
    "audio-device",
    "audio-exclusive",
    "audio-spdif",
    "audio-channels",
    "audio-normalize-downmix",
    "video-bitrate",
    "audio-bitrate",
    "demuxer-cache-duration",
    "cache-speed",
];

/// Snapshot sent to the UI on every relevant change.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiState {
    /// A playback attempt is in progress (the player view is up).
    pub active: bool,
    pub item_id: Option<String>,
    pub file_id: Option<String>,
    pub phase: Option<Phase>,
    /// Source-timeline seconds.
    pub position: f64,
    pub duration: Option<f64>,
    pub paused: bool,
    pub buffering: bool,
    pub volume: f64,
    pub muted: bool,
    /// Other observed properties (`speed`, `hwdec-current`, `sub-delay`, ...).
    pub props: BTreeMap<String, serde_json::Value>,
}

/// Where the host sends things (Tauri in the app, a recorder in tests).
pub trait Ui: Send + Sync {
    fn emit(&self, event: &str, payload: serde_json::Value);
    /// Overlay/cursor policy and media controls follow playback.
    fn playing_changed(&self, active: bool, playing: bool, item: Option<&MediaItem>);
    fn position_changed(&self, _playing: bool, _position: f64, _duration: f64) {}
    /// The media controls' previous and next buttons.
    fn item_changed(&self, _item: &MediaItem) {}
}

/// What the Windows media flyout shows.
#[derive(Debug, Clone, Default, PartialEq, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MediaItem {
    pub title: String,
    pub subtitle: String,
    pub has_previous: bool,
    pub has_next: bool,
}

/// Creates the mpv backend on first use; events must be sent into the given channel.
pub type BackendFactory =
    Box<dyn Fn(mpsc::UnboundedSender<Cmd>) -> Result<Arc<dyn PlayerBackend>, String> + Send + Sync>;

pub enum Cmd {
    /// A title was clicked: make what every start needs while the server is asked about it.
    Warm,
    /// The previous and next title, found after the start.
    Neighbours {
        item_id: String,
        previous: bool,
        next: bool,
    },
    Play {
        session: Arc<Session>,
        args: StartArgs,
        item: MediaItem,
        reply: oneshot::Sender<Result<(), (String, String)>>,
    },
    /// Play a direct trailer stream through the local loopback relay without a Silo playback session.
    PlayDirect {
        stream: crate::trailer::TrailerStream,
        item: MediaItem,
        reply: oneshot::Sender<Result<(), (String, String)>>,
    },
    Stop {
        reply: Option<oneshot::Sender<()>>,
    },
    Pause(Option<bool>),
    Seek {
        seconds: f64,
        relative: bool,
        reply: oneshot::Sender<Result<(), String>>,
    },
    Set {
        name: String,
        value: String,
        reply: oneshot::Sender<Result<(), String>>,
    },
    Audio {
        index: u32,
        reply: oneshot::Sender<bool>,
    },
    Subtitle {
        choice: SubtitleChoice,
        reply: oneshot::Sender<Result<(), String>>,
    },
    /// A subtitle was added on the server: refresh the plan's subtitle list.
    RefreshSubtitles(oneshot::Sender<Result<Vec<granary_silo_api::playback::SubtitleInventoryItem>, String>>),
    Stats(oneshot::Sender<serde_json::Value>),
    /// The stream a seek-preview handle may open, if any (ADR-0009).
    PreviewSource(oneshot::Sender<Option<String>>),
    /// Seconds the main player has buffered ahead (`demuxer-cache-duration`), if playing.
    CacheAhead(oneshot::Sender<Option<f64>>),
    /// A quality pick, a lowering after buffering or a restore (`quality_change` replan).
    Quality {
        request: super::controller::QualityRequest,
        reply: oneshot::Sender<Result<(), String>>,
    },
    /// How media is arriving, for the buffering-quality controller in the UI.
    Network(oneshot::Sender<Option<NetworkReading>>),
    State(oneshot::Sender<UiState>),
    MediaKey(&'static str),
    Event(Instant, MpvEvent),
    /// mpv's event thread ended (the core shut down) at this moment.
    BackendGone(Instant),
    /// Settings were saved: apply the audio and display options live.
    SettingsChanged,
    /// The profile's subtitle appearance (a stored JSON value): for this file and the next ones.
    SubtitleStyle(String),
    /// The main window moved or changed DPI: re-check the monitor it is on.
    WindowMoved,
    /// Display options decided off the host task after a monitor move, for the playback with this generation.
    MovedOutput {
        generation: u64,
        options: Vec<(String, String)>,
    },
    /// The monitor's brightness differs from what the start of this playback assumed.
    CheckedOutput {
        generation: u64,
        options: Vec<(String, String)>,
    },
    /// `audio-device-list` (name, description) for the settings page.
    AudioDevices(oneshot::Sender<Vec<AudioDevice>>),
    /// App exit: stop playback and restore the display state at once.
    Shutdown(oneshot::Sender<()>),
}

impl Cmd {
    /// A play/pause request: `Some(None)` toggles.
    fn pause(&self) -> Option<Option<bool>> {
        match self {
            Self::Pause(to) => Some(*to),
            Self::MediaKey("play") => Some(Some(false)),
            Self::MediaKey("pause") => Some(Some(true)),
            _ => None,
        }
    }

    /// May wait for the server, and is pointless once the viewer stops.
    fn gives_way_to_stop(&self) -> bool {
        matches!(
            self,
            Self::Play { .. }
                | Self::PlayDirect { .. }
                | Self::Seek { .. }
                | Self::Audio { .. }
                | Self::Subtitle { .. }
                | Self::RefreshSubtitles(_)
                | Self::Quality { .. }
        )
    }
}

/// How media is arriving now (mpv's demuxer cache): the buffering-quality controller tells a slow link from an outage
/// and measures the throughput a plan received.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkReading {
    /// Bytes per second the cache is filling at (`cache-speed`).
    pub cache_speed: Option<f64>,
    /// Seconds buffered past the playhead (`demuxer-cache-duration`).
    pub cache_ahead: Option<f64>,
    /// The demuxer has read everything it wants (`demuxer-cache-idle`).
    pub cache_idle: bool,
}

/// One mpv audio output device.
#[derive(Debug, Clone, PartialEq, Serialize, serde::Deserialize)]
pub struct AudioDevice {
    pub name: String,
    pub description: String,
}

/// Skips that waited for the server together become one: on a transcode each would ask for a plan of its own and play
/// it for a moment. A command that loads something else ends the run. `target` gives the place in the film a skip leads
/// to, so one that stops at the start or the end counts only as far as it went.
fn merge_seeks(mut cmd: Cmd, waiting: &mut VecDeque<Cmd>, target: impl Fn(f64, bool) -> f64) -> Cmd {
    if !matches!(cmd, Cmd::Seek { .. }) {
        return cmd;
    }
    let mut i = 0;
    while let Some(next) = waiting.get(i) {
        if !matches!(next, Cmd::Seek { .. }) {
            if next.gives_way_to_stop() {
                break;
            }
            i += 1;
            continue;
        }
        let Some(mut later) = waiting.remove(i) else { break };
        if let (
            Cmd::Seek {
                seconds: from,
                relative: was_relative,
                ..
            },
            Cmd::Seek { seconds, relative, .. },
        ) = (&cmd, &mut later)
            && *relative
        {
            *seconds = target(target(*from, *was_relative) + *seconds, false);
            *relative = false;
        }
        if let Cmd::Seek { reply, .. } = std::mem::replace(&mut cmd, later) {
            let _ = reply.send(Ok(()));
        }
    }
    cmd
}

#[derive(Clone)]
pub struct PlayerHost {
    tx: mpsc::UnboundedSender<Cmd>,
    output: Arc<Output>,
}

struct UiSink {
    ui: Arc<dyn Ui>,
    output: Arc<Output>,
    tx: mpsc::UnboundedSender<Cmd>,
    generation: u64,
}

impl Sink for UiSink {
    fn notice(&self, notice: Notice) {
        self.ui
            .emit(EVENT_NOTICE, serde_json::to_value(&notice).unwrap_or_default());
    }

    fn before_load(&self, source: &PlaybackSource) -> Vec<(String, String)> {
        let options = self.output.prepare(source);
        check_light_later(&self.output, &self.tx, self.generation);
        options
    }

    fn user_conf(&self) -> Arc<granary_player::user_conf::UserConf> {
        self.output.user_conf()
    }
}

/// Compare the brightness a playback started with to the monitor's own, once that reads right.
fn check_light_later(output: &Arc<Output>, tx: &mpsc::UnboundedSender<Cmd>, generation: u64) {
    let Some(due) = output.light_due() else { return };
    let (output, tx) = (output.clone(), tx.clone());
    crate::shim::async_runtime::spawn(async move {
        tokio::time::sleep(due + Duration::from_millis(50)).await;
        let options = run_blocking(|| output.check_light());
        if !options.is_empty() {
            let _ = tx.send(Cmd::CheckedOutput { generation, options });
        }
    });
}

/// Wait until a player is gone, its window included.
fn retire(old: Option<Arc<dyn PlayerBackend>>) {
    if let Some(old) = old {
        old.retire();
    }
}

struct DirectPlayback {
    state: granary_player::PlayerState,
    loaded_at: Instant,
    last_progress: Instant,
    loaded: bool,
}

struct Runner {
    ui: Arc<dyn Ui>,
    factory: BackendFactory,
    tx: mpsc::UnboundedSender<Cmd>,
    backend: Option<Arc<dyn PlayerBackend>>,
    /// Events from before belong to the player it replaced.
    backend_since: Instant,
    relay: Option<Arc<Relay>>,
    env: Arc<dyn Fn() -> Environment + Send + Sync>,
    controller: Option<Controller>,
    direct: Option<DirectPlayback>,
    output: Arc<Output>,
    item: MediaItem,
    state: UiState,
    last_emit: Instant,
    last_emitted: UiState,
    hwdec_logged: Option<String>,
    /// When the current play request arrived (time-to-first-frame, docs/perf.md).
    play_started: Option<Instant>,
    /// The player went idle at this moment (display changes are released after [`RELEASE_GRACE`]).
    idle_since: Option<Instant>,
    /// Re-check the window's monitor at this moment (coalesced move events).
    move_check_at: Option<Instant>,
    /// Display options that would change the picture while it is watched: set at the next jump.
    late_options: Vec<(String, String)>,
    /// Bumped by every play request; a monitor-move result for an older playback is dropped.
    generation: u64,
    /// The newest stop sent: no later playback reports before it has arrived, whatever was started in between.
    last_stop: Option<Delivered>,
}

impl PlayerHost {
    pub fn output(&self) -> &Arc<Output> {
        &self.output
    }

    /// Start the host task on the current tokio runtime.
    pub fn start(
        ui: Arc<dyn Ui>,
        factory: BackendFactory,
        env: Arc<dyn Fn() -> Environment + Send + Sync>,
        output: Arc<Output>,
    ) -> Self {
        let (tx, rx) = mpsc::unbounded_channel();
        let runner = Runner {
            ui,
            factory,
            tx: tx.clone(),
            backend: None,
            backend_since: Instant::now(),
            relay: None,
            env,
            controller: None,
            direct: None,
            output: output.clone(),
            item: MediaItem::default(),
            state: UiState::default(),
            last_emit: Instant::now(),
            last_emitted: UiState::default(),
            hwdec_logged: None,
            play_started: None,
            idle_since: None,
            move_check_at: None,
            late_options: Vec::new(),
            generation: 0,
            last_stop: None,
        };
        crate::shim::async_runtime::spawn(runner.run(rx));
        Self { tx, output }
    }

    pub fn send(&self, cmd: Cmd) {
        if self.tx.send(cmd).is_err() {
            tracing::error!("player host task is gone");
        }
    }

    pub async fn ask<T>(&self, make: impl FnOnce(oneshot::Sender<T>) -> Cmd) -> Option<T> {
        let (reply, rx) = oneshot::channel();
        self.send(make(reply));
        rx.await.ok()
    }

    /// Stop playback (server stop included), restore the display state and wait for it, at most `timeout`. Used on
    /// exit; when the host task is busy for longer, the display is restored from here.
    pub fn shutdown_blocking(&self, timeout: Duration) {
        let (reply, rx) = oneshot::channel();
        self.send(Cmd::Shutdown(reply));
        let done = crate::shim::async_runtime::block_on(async { tokio::time::timeout(timeout, rx).await.is_ok() });
        if !done {
            tracing::warn!("playback did not stop in time at exit");
            self.output.close();
        }
    }
}

impl Runner {
    async fn run(mut self, mut rx: mpsc::UnboundedReceiver<Cmd>) {
        let mut tick = tokio::time::interval(TICK);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        // Commands that arrived while another one waited for the server.
        let mut waiting = VecDeque::new();
        loop {
            // Nothing plays and nothing is due: no reason to wake up.
            let due = self.controller.is_some()
                || self.direct.is_some()
                || self.idle_since.is_some()
                || self.move_check_at.is_some();
            // `None` is a tick.
            let next = match waiting.pop_front() {
                Some(cmd) => Some(merge_seeks(cmd, &mut waiting, |s, relative| {
                    self.seek_target(s, relative)
                })),
                None => tokio::select! {
                    cmd = rx.recv() => match cmd {
                        Some(cmd) => Some(cmd),
                        None => break,
                    },
                    _ = tick.tick(), if due => None,
                },
            };
            if let Some(stop) = self.step(next, &mut rx, &mut waiting).await {
                self.cut_short(&mut waiting);
                self.handle(stop).await;
            }
        }
    }

    /// Run one command (or a tick). While it waits for the server a stop ends it and is returned, and pause reaches
    /// the player at once; everything else waits its turn.
    async fn step(
        &mut self,
        cmd: Option<Cmd>,
        rx: &mut mpsc::UnboundedReceiver<Cmd>,
        waiting: &mut VecDeque<Cmd>,
    ) -> Option<Cmd> {
        if cmd.as_ref().is_some_and(|c| !c.gives_way_to_stop()) {
            if let Some(cmd) = cmd {
                self.handle(cmd).await;
            }
            return None;
        }
        // A title that is only starting has nothing to pause yet.
        let player = match cmd {
            Some(Cmd::Play { .. } | Cmd::PlayDirect { .. }) => None,
            _ => self.active_backend(),
        };
        let mut paused = self.state.paused;
        let work = async {
            match cmd {
                Some(cmd) => self.handle(cmd).await,
                None => self.tick().await,
            }
        };
        tokio::pin!(work);
        loop {
            tokio::select! {
                biased;
                () = &mut work => return None,
                cmd = rx.recv() => match cmd? {
                    stop @ (Cmd::Stop { .. } | Cmd::Shutdown(_) | Cmd::MediaKey("stop")) => return Some(stop),
                    other => match (other.pause(), &player) {
                        (Some(to), Some(player)) => {
                            paused = to.unwrap_or(!paused);
                            if let Err(e) = player.set_pause(paused) {
                                tracing::warn!(error = %e, "pause not applied");
                            }
                        }
                        _ => waiting.push_back(other),
                    },
                },
            }
        }
    }

    /// A stop ended a command that waited for the server: what was asked for before the stop is not wanted any more.
    fn cut_short(&mut self, waiting: &mut VecDeque<Cmd>) {
        tracing::info!("stopped while waiting for the server");
        waiting.retain(|c| !c.gives_way_to_stop());
        // The command may have been stopping the previous title: finish what that would have done.
        if self.controller.as_ref().is_none_or(Controller::is_finished) {
            if let Some(relay) = &self.relay {
                relay.clear();
            }
            let notice = Notice::Stopped { outcome: None };
            self.ui
                .emit(EVENT_NOTICE, serde_json::to_value(&notice).unwrap_or_default());
        }
    }

    async fn tick(&mut self) {
        // A dead CDN connection can leave mpv reconnecting indefinitely. Stop
        // the file and release both routes so the next click can start fresh.
        if let Some(d) = &mut self.direct {
            if d.state.paused && d.loaded {
                d.last_progress = Instant::now();
            } else if d.last_progress.elapsed() >= Duration::from_secs(20) {
                let notice = Notice::Error {
                    code: if d.loaded {
                        "playback_failed"
                    } else {
                        "trailer_open_failed"
                    }
                    .into(),
                    message: "Trailer playback timed out".into(),
                    fatal: true,
                };
                self.ui
                    .emit(EVENT_NOTICE, serde_json::to_value(&notice).unwrap_or_default());
                self.stop().await;
            }
        }
        if let Some(c) = self.controller.as_mut() {
            c.tick(Instant::now()).await;
        }
        self.after_controller();
        self.housekeeping(Instant::now());
        self.emit_state(false);
    }

    fn backend(&mut self) -> Result<Arc<dyn PlayerBackend>, String> {
        // An edited mpv.conf takes a new player, never under a running title.
        let idle = self.controller.is_none() && self.direct.is_none();
        if let Some(b) = &self.backend
            && !(idle && run_blocking(|| self.output.user_conf_changed()))
        {
            return Ok(b.clone());
        }
        let old = self.backend.take();
        let sound = ["volume", "mute"].map(|k| (k, old.as_ref().and_then(|b| b.get_property(k))));
        // One player at a time in the window.
        run_blocking(|| retire(old));
        self.backend_since = Instant::now();
        let b = run_blocking(|| (self.factory)(self.tx.clone()))?;
        let conf = self.output.user_conf();
        for (name, value) in sound {
            if let Some(v) = value.filter(|_| !conf.owned.contains_key(name)) {
                let _ = b.set_property(name, &v);
            }
        }
        self.backend = Some(b.clone());
        Ok(b)
    }

    async fn relay(&mut self) -> Result<Arc<Relay>, String> {
        if let Some(r) = &self.relay {
            return Ok(r.clone());
        }
        let r = Arc::new(Relay::start().await.map_err(|e| e.to_string())?);
        self.relay = Some(r.clone());
        Ok(r)
    }

    async fn handle(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::Warm => {
                if let Err(e) = self.backend() {
                    tracing::warn!(error = %e, "the player could not be made ahead");
                }
                let _ = self.relay().await;
                // Asks Windows for the hardware decoders once per run.
                let env = self.env.clone();
                tokio::task::spawn_blocking(move || env());
            }
            Cmd::Neighbours {
                item_id,
                previous,
                next,
            } => {
                if self.state.active && self.state.item_id.as_deref() == Some(item_id.as_str()) {
                    (self.item.has_previous, self.item.has_next) = (previous, next);
                    self.ui.item_changed(&self.item);
                }
            }
            Cmd::Play {
                session,
                args,
                item,
                reply,
            } => {
                let r = self.play(session, args, item).await;
                let _ = reply.send(r);
            }
            Cmd::PlayDirect { stream, item, reply } => {
                let r = self.play_direct(stream, item).await;
                let _ = reply.send(r);
            }
            Cmd::Stop { reply } => {
                self.stop().await;
                if let Some(r) = reply {
                    let _ = r.send(());
                }
            }
            Cmd::Pause(p) => {
                if let Some(b) = self.active_backend() {
                    let paused = p.unwrap_or(!self.state.paused);
                    if let Err(e) = b.set_pause(paused) {
                        tracing::warn!(error = %e, "pause not applied");
                    }
                }
            }
            Cmd::Seek {
                seconds,
                relative,
                reply,
            } => {
                self.set_late_options();
                let target = self.seek_target(seconds, relative);
                let r = if let Some(c) = self.controller.as_mut() {
                    c.seek(target).await.map_err(|e| e.to_string())
                } else if let (Some(_), Some(b)) = (self.direct.as_ref(), self.backend.as_ref()) {
                    b.seek_absolute(target).map_err(|e| e.to_string())
                } else {
                    Err("nothing is playing".into())
                };
                let _ = reply.send(r);
            }
            Cmd::Set { name, value, reply } => {
                let r = match (validate_property(&name, &value), self.active_backend()) {
                    (Ok(v), Some(b)) => b.set_property(&name, &v).map_err(|e| e.to_string()),
                    (Err(e), _) => Err(e),
                    (_, None) => Err("nothing is playing".into()),
                };
                let _ = reply.send(r);
            }
            Cmd::Audio { index, reply } => {
                let mut ok = true;
                if let Some(c) = self.controller.as_mut()
                    && let Err(e) = c.select_audio(index).await
                {
                    ok = false;
                    tracing::warn!(code = %e.code(), "audio track change failed");
                    let notice = Notice::Error {
                        code: e.code(),
                        message: e.to_string(),
                        fatal: false,
                    };
                    self.ui
                        .emit(EVENT_NOTICE, serde_json::to_value(&notice).unwrap_or_default());
                }
                let _ = reply.send(ok);
            }
            Cmd::Subtitle { choice, reply } => {
                let r = match self.controller.as_mut() {
                    Some(c) => c.select_subtitle(&choice).await.map_err(|e| e.to_string()),
                    None => Err("nothing is playing".into()),
                };
                let _ = reply.send(r);
            }
            Cmd::RefreshSubtitles(reply) => {
                let r = match self.controller.as_mut() {
                    Some(c) => c.refresh_subtitles().await.map_err(|e| e.to_string()),
                    None => Err("nothing is playing".into()),
                };
                let _ = reply.send(r);
            }
            Cmd::Stats(reply) => {
                let _ = reply.send(self.stats());
            }
            Cmd::PreviewSource(reply) => {
                let _ = reply.send(
                    self.controller
                        .as_ref()
                        .and_then(|c| c.preview_url().map(str::to_owned)),
                );
            }
            Cmd::CacheAhead(reply) => {
                // A full buffer (the demuxer idles) counts as unlimited: with a small buffer setting or a high
                // bitrate it may hold only a few seconds and still be all the player will ever read ahead.
                let ahead = self.active_backend().and_then(|b| {
                    if b.get_property("demuxer-cache-idle").as_deref() == Some("yes") {
                        return Some(f64::INFINITY);
                    }
                    b.get_property("demuxer-cache-duration")
                        .and_then(|v| v.parse::<f64>().ok())
                });
                let _ = reply.send(ahead);
            }
            Cmd::Quality { request, reply } => {
                let r = match self.controller.as_mut() {
                    Some(c) => c.change_quality(request).await.map_err(|e| e.to_string()),
                    None => Err("nothing is playing".into()),
                };
                let _ = reply.send(r);
            }
            Cmd::Network(reply) => {
                let reading = self.active_backend().map(|b| NetworkReading {
                    cache_speed: b.get_property("cache-speed").and_then(|v| v.parse().ok()),
                    cache_ahead: b.get_property("demuxer-cache-duration").and_then(|v| v.parse().ok()),
                    cache_idle: b.get_property("demuxer-cache-idle").as_deref() == Some("yes"),
                });
                let _ = reply.send(reading);
            }
            Cmd::State(reply) => {
                let _ = reply.send(self.state.clone());
            }
            Cmd::MediaKey(k) => match k {
                "play" => self.handle_pause(Some(false)),
                "pause" => self.handle_pause(Some(true)),
                "stop" => {
                    // The page drops a start of its own that has not reached the host yet.
                    self.ui.emit(EVENT_MEDIA_KEY, serde_json::json!("stop"));
                    self.stop().await;
                }
                other => self.ui.emit(EVENT_MEDIA_KEY, serde_json::json!(other)),
            },
            Cmd::Event(received, _) | Cmd::BackendGone(received) if received < self.backend_since => {}
            Cmd::Event(received, ev) => {
                // A replan may have loaded a replacement while these events waited in the queue.
                let fresh = self.controller.as_ref().is_none_or(|c| received >= c.loaded_at)
                    && self.direct.as_ref().is_none_or(|d| received >= d.loaded_at);
                if fresh {
                    self.on_event(ev).await;
                } else if let MpvEvent::Property { name, value } = &ev {
                    // Speed, zoom and the like belong to the player, not to a stream, and are reported once.
                    self.note_property(name, value);
                }
            }
            Cmd::BackendGone(_) => {
                tracing::error!("the player core shut down; it will be restarted for the next playback");
                if let Some(c) = self.controller.as_mut() {
                    c.on_event(&MpvEvent::Shutdown).await;
                }
                self.direct = None;
                if let Some(relay) = &self.relay {
                    relay.clear();
                }
                self.after_controller();
                let old = self.backend.take();
                run_blocking(|| retire(old));
                self.emit_state(true);
            }
            Cmd::SettingsChanged => {
                if let Some(b) = self.active_backend() {
                    // Phase-7 review M5: a changed HDR mode, refresh strategy or tone-mapping override takes effect now,
                    // not only at the next playback.
                    let output = self.output.clone();
                    let display = run_blocking(move || output.settings_changed()).unwrap_or_default();
                    self.late_options
                        .retain(|(late, _)| !display.iter().any(|(new, _)| new == late));
                    check_light_later(&self.output, &self.tx, self.generation);
                    for (name, value) in display.into_iter().chain(self.output.audio_now()) {
                        if let Err(e) = b.set_property(&name, &value) {
                            tracing::warn!(option = %name, error = %e, "option not applied live");
                        }
                    }
                }
            }
            Cmd::SubtitleStyle(json) => {
                let appearance = super::subtitle_style::SubtitleAppearance::parse(&json);
                let options = self.output.set_subtitle(appearance);
                if let Some(b) = self.active_backend() {
                    for (name, value) in options {
                        if let Err(e) = b.set_property(&name, &value) {
                            tracing::warn!(option = %name, error = %e, "subtitle option not applied");
                        }
                    }
                }
            }
            Cmd::WindowMoved => {
                if self.active_backend().is_some() {
                    self.move_check_at = Some(Instant::now() + MOVE_SETTLE);
                }
            }
            Cmd::MovedOutput { generation, options } => {
                if let Some(b) = self.active_backend().filter(|_| generation == self.generation) {
                    self.late_options.clear();
                    for (name, value) in options {
                        if let Err(e) = b.set_property(&name, &value) {
                            tracing::warn!(option = %name, error = %e, "display option not applied after move");
                        }
                    }
                }
            }
            Cmd::CheckedOutput { generation, options } => {
                // The check for the playback before may have found it out for this one.
                if generation == self.generation || self.output.uses(&options) {
                    self.late_options = options;
                    // No picture yet: nobody sees it change.
                    if self.play_started.is_some() {
                        self.set_late_options();
                    }
                }
            }
            Cmd::AudioDevices(reply) => {
                let _ = reply.send(self.audio_devices());
            }
            Cmd::Shutdown(reply) => {
                // Phase-7 review M2: the local work comes first (unload the picture, restore the display, both fast),
                // then the server stop in what is left of the exit budget. A display restore that never ran is the
                // worse outcome; a server stop that misses the budget keeps delivering until the process exits.
                if let Some(b) = self.active_backend()
                    && let Err(e) = b.stop()
                {
                    tracing::warn!(error = %e, "mpv stop failed at exit");
                }
                let output = self.output.clone();
                run_blocking(move || output.close());
                self.stop().await;
                self.idle_since = None;
                let _ = reply.send(());
            }
        }
    }

    /// Idle release of held display changes and coalesced monitor checks.
    fn housekeeping(&mut self, now: Instant) {
        if self.controller.is_none()
            && self.direct.is_none()
            && let Some(since) = self.idle_since
            && now.duration_since(since) >= RELEASE_GRACE
        {
            self.idle_since = None;
            let output = self.output.clone();
            run_blocking(move || output.release());
        }
        if let Some(at) = self.move_check_at
            && now >= at
        {
            self.move_check_at = None;
            if self.active_backend().is_some() {
                // Phase-7 review M6: an HDR switch can take seconds; run it off the host task so pause, seek and Stop
                // keep working, and apply the result only if the same playback is still running.
                let output = self.output.clone();
                let tx = self.tx.clone();
                let generation = self.generation;
                tokio::task::spawn_blocking(move || {
                    if let Some(options) = output.monitor_moved() {
                        let _ = tx.send(Cmd::MovedOutput { generation, options });
                        check_light_later(&output, &tx, generation);
                    }
                });
            }
        }
    }

    fn audio_devices(&mut self) -> Vec<AudioDevice> {
        let Ok(b) = self.backend() else {
            return Vec::new();
        };
        b.get_property("audio-device-list")
            .and_then(|json| serde_json::from_str::<Vec<AudioDevice>>(&json).ok())
            .unwrap_or_default()
    }

    /// Where in the film a skip leads: never before the start or past the end.
    fn seek_target(&self, seconds: f64, relative: bool) -> f64 {
        let (at, end) = match (&self.controller, &self.direct) {
            (Some(c), _) => (c.skip_origin(), c.source_duration()),
            (None, Some(d)) => (d.state.position, d.state.duration),
            (None, None) => (0.0, None),
        };
        let target = if relative { at + seconds } else { seconds };
        match end {
            Some(end) if end > 1.0 => target.clamp(0.0, end - 0.5),
            _ => target.max(0.0),
        }
    }

    fn set_late_options(&mut self) {
        // The user's mpv.conf may have changed since the check.
        let options = self.output.user_conf().over(std::mem::take(&mut self.late_options));
        if let Some(b) = self.active_backend() {
            for (name, value) in options {
                if let Err(e) = b.set_property(&name, &value) {
                    tracing::warn!(option = %name, error = %e, "display option not applied after the check");
                }
            }
        }
    }

    fn handle_pause(&mut self, paused: Option<bool>) {
        if let Some(b) = self.active_backend() {
            let _ = b.set_pause(paused.unwrap_or(!self.state.paused));
        }
    }

    fn active_backend(&self) -> Option<Arc<dyn PlayerBackend>> {
        (self.controller.is_some() || self.direct.is_some())
            .then(|| self.backend.clone())
            .flatten()
    }

    async fn play(&mut self, session: Arc<Session>, args: StartArgs, item: MediaItem) -> Result<(), (String, String)> {
        self.play_started = Some(Instant::now());
        self.generation = self.generation.wrapping_add(1);
        self.late_options.clear();
        // Stop the previous attempt but keep its display changes: the new plan reuses them when it has the same needs.
        if let Some(c) = self.controller.take() {
            self.last_stop = c.leave();
        }
        let before = self.last_stop.clone();
        if self.direct.take().is_some() {
            if let Some(b) = &self.backend {
                let _ = b.stop();
            }
            if let Some(r) = &self.relay {
                r.clear();
            }
        }
        self.idle_since = None;
        let fail = |code: &str, e: String| (code.to_owned(), e);
        let backend = self.backend().map_err(|e| fail("player_unavailable", e))?;
        let relay = self.relay().await.map_err(|e| fail("internal", e))?;
        let env = (self.env)();
        self.state = UiState {
            active: true,
            item_id: Some(args.item_id.clone()),
            file_id: Some(args.file_id.clone()),
            phase: Some(Phase::Loading),
            position: args.start_seconds,
            volume: self.state.volume,
            muted: self.state.muted,
            props: self.state.props.clone(),
            ..UiState::default()
        };
        self.item = item;
        self.ui.playing_changed(true, false, Some(&self.item));
        self.emit_state(true);
        let sink = Arc::new(UiSink {
            ui: self.ui.clone(),
            output: self.output.clone(),
            tx: self.tx.clone(),
            generation: self.generation,
        });
        match Controller::begin(session, backend, relay, sink, env, args, before).await {
            Ok(c) => {
                self.controller = Some(c);
                self.hwdec_logged = None;
                Ok(())
            }
            Err(e) => {
                tracing::warn!(code = %e.code(), error = %e, "playback could not start");
                self.state = UiState {
                    volume: self.state.volume,
                    muted: self.state.muted,
                    ..UiState::default()
                };
                self.ui.playing_changed(false, false, None);
                self.emit_state(true);
                self.idle_since = Some(Instant::now());
                Err((e.code(), e.to_string()))
            }
        }
    }

    async fn play_direct(
        &mut self,
        stream: crate::trailer::TrailerStream,
        item: MediaItem,
    ) -> Result<(), (String, String)> {
        self.play_started = Some(Instant::now());
        self.generation = self.generation.wrapping_add(1);
        self.late_options.clear();
        if let Some(c) = self.controller.take() {
            self.last_stop = c.leave();
        }
        if self.direct.take().is_some()
            && let Some(b) = &self.backend
        {
            let _ = b.stop();
        }
        self.idle_since = None;
        let fail = |code: &str, e: String| (code.to_owned(), e);
        let backend = self.backend().map_err(|e| fail("player_unavailable", e))?;
        let relay = self.relay().await.map_err(|e| fail("internal", e))?;
        relay.clear();

        let video_src = crate::trailer::TrailerSource::new(&stream.video, stream.user_agent.clone())
            .map_err(|e| fail("internal", e))?;
        let video_local = relay
            .register(video_src, &stream.video.url)
            .map_err(|e| fail("internal", e.to_string()))?;
        let audio_local = match &stream.audio {
            Some(a) => {
                let audio_src = crate::trailer::TrailerSource::new(a, stream.user_agent.clone())
                    .map_err(|e| fail("internal", e))?;
                Some(
                    relay
                        .register(audio_src, &a.url)
                        .map_err(|e| fail("internal", e.to_string()))?,
                )
            }
            None => None,
        };

        let output = self.output.clone();
        let options = run_blocking(move || output.prepare(&PlaybackSource::default()));
        for (name, value) in options {
            let _ = backend.set_property(&name, &value);
        }
        // As in `Controller::begin`: these are global in mpv, and only changes are reported.
        let reset = super::controller::ADJUSTMENTS.iter();
        let reset = reset.map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect();
        for (name, value) in self.output.user_conf().over(reset) {
            let _ = backend.set_property(&name, &value);
        }
        if let Some(v) = backend.get_property("volume").and_then(|v| v.parse().ok()) {
            self.state.volume = v;
        }
        self.state.muted = backend.get_property("mute").as_deref() == Some("yes");
        let _ = backend.set_pause(false);
        self.state = UiState {
            active: true,
            phase: Some(Phase::Loading),
            position: 0.0,
            volume: self.state.volume,
            muted: self.state.muted,
            props: self.state.props.clone(),
            ..UiState::default()
        };
        self.item = item;
        self.ui.playing_changed(true, false, Some(&self.item));
        self.emit_state(true);

        // Keep-open pauses the shared core at EOF, including a temporary EOF during a
        // seek. Let mpv release both trailer tracks and use END_FILE for completion.
        // The shared core is tuned for large remuxes. A trailer has a separate
        // audio demuxer and its own range cache, so limit read-ahead on both.
        let mut options = String::from("keep-open=no");
        let conf = self.output.user_conf();
        for (name, value) in [
            ("hr-seek", "yes"),
            ("cache-pause-wait", "1"),
            ("cache-secs", "12"),
            ("demuxer-max-bytes", "32MiB"),
            ("demuxer-max-back-bytes", "12MiB"),
            ("stream-buffer-size", "512KiB"),
        ] {
            if !conf.owned.contains_key(name) {
                options.push_str(&format!(",{name}={value}"));
            }
        }
        if let Some(audio) = audio_local {
            options.push_str(",audio-file=");
            options.push_str(&audio);
        }
        let loaded_at = Instant::now();
        let load_res = backend.command(&["loadfile", &video_local, "replace", "-1", &options]);
        if let Err(e) = load_res {
            relay.clear();
            self.state = UiState {
                volume: self.state.volume,
                muted: self.state.muted,
                ..UiState::default()
            };
            self.ui.playing_changed(false, false, None);
            self.emit_state(true);
            self.idle_since = Some(Instant::now());
            return Err(fail("playback_failed", e.to_string()));
        }
        let mut st = granary_player::PlayerState {
            volume: self.state.volume,
            muted: self.state.muted,
            ..Default::default()
        };
        st.load_requested();
        self.direct = Some(DirectPlayback {
            state: st,
            loaded_at,
            last_progress: loaded_at,
            loaded: false,
        });
        self.hwdec_logged = None;
        Ok(())
    }

    async fn stop(&mut self) {
        if let Some(mut c) = self.controller.take() {
            c.stop().await;
            self.last_stop = c.before;
        }
        if self.direct.take().is_some() {
            if let Some(b) = &self.backend {
                let _ = b.stop();
            }
            if let Some(r) = &self.relay {
                r.clear();
            }
        }
        self.after_controller();
    }

    /// Clean up once the controller or direct stream finished (stop, EOF, fatal error).
    fn after_controller(&mut self) {
        if self.controller.as_ref().is_some_and(Controller::is_finished) {
            self.last_stop = self.controller.take().and_then(|c| c.before);
        }
        if self.controller.is_none() && self.direct.is_none() && self.state.active {
            self.state.active = false;
            self.idle_since = Some(Instant::now());
            self.state.phase = Some(Phase::Idle);
            self.ui.playing_changed(false, false, None);
            self.emit_state(true);
        }
    }

    /// Keep an observed property for the UI.
    fn note_property(&mut self, name: &str, value: &PropValue) {
        if !UI_PROPERTIES.iter().any(|(n, _)| *n == name) {
            return;
        }
        let v = match value {
            PropValue::Flag(b) => serde_json::json!(b),
            PropValue::Int(i) => serde_json::json!(i),
            PropValue::Double(d) => serde_json::json!(d),
            PropValue::Str(s) => serde_json::json!(s),
            PropValue::None => serde_json::Value::Null,
        };
        if name == "hwdec-current"
            && let PropValue::Str(s) = value
            && self.hwdec_logged.as_deref().is_some_and(|l| l != s)
        {
            tracing::info!(hwdec_current = %s, "mpv hardware decoding changed");
            self.hwdec_logged = Some(s.clone());
        }
        self.state.props.insert(name.to_owned(), v);
    }

    async fn on_event(&mut self, ev: MpvEvent) {
        match &ev {
            MpvEvent::Log { prefix, level, text } => {
                let t = text.trim_end();
                match level.as_str() {
                    "fatal" | "error" => tracing::error!(target: "mpv", "[{prefix}] {t}"),
                    "warn" => tracing::warn!(target: "mpv", "[{prefix}] {t}"),
                    _ if prefix == "vd" || t.contains("hardware decoding") || t.contains("Using ") => {
                        tracing::info!(target: "mpv", "[{prefix}] {t}")
                    }
                    _ => {}
                }
                return;
            }
            MpvEvent::Property { name, value } => {
                self.note_property(name, value);
            }
            MpvEvent::FileLoaded | MpvEvent::VideoReconfig => {
                if matches!(ev, MpvEvent::FileLoaded)
                    && let Some(t) = self.play_started
                {
                    tracing::info!(since_play_ms = t.elapsed().as_millis() as u64, "file loaded");
                }
                #[cfg(windows)]
                {
                    let n = super::video::disable_mpv_children();
                    if n > 0 {
                        tracing::debug!(n, "mpv child windows disabled for input routing");
                    }
                }
            }
            // Once per session, at the first frame: the decoder of this file (a reused core keeps the property
            // value, so a change notification may never come).
            MpvEvent::PlaybackRestart
                if self.hwdec_logged.is_none() && (self.controller.is_some() || self.direct.is_some()) =>
            {
                let hw = self
                    .state
                    .props
                    .get("hwdec-current")
                    .and_then(|v| v.as_str())
                    .unwrap_or("no");
                tracing::info!(hwdec_current = %hw, "mpv hardware decoding");
                if let Some(t) = self.play_started.take() {
                    tracing::info!(time_to_first_frame_ms = t.elapsed().as_millis() as u64, "first frame");
                }
                self.hwdec_logged = Some(hw.to_owned());
            }
            _ => {}
        }
        if let Some(c) = self.controller.as_mut() {
            c.on_event(&ev).await;
            let s = c.state();
            let duration = c.source_duration();
            // FILE_LOADED precedes the first decoded frame. Keep the title card up until `hwdec_logged` marks it.
            let waiting = self.hwdec_logged.is_none() && !matches!(s.phase, Phase::Ended | Phase::Error | Phase::Idle);
            self.state.phase = Some(if waiting { Phase::Loading } else { s.phase });
            self.state.position = c.source_position();
            self.state.duration = duration;
            self.state.paused = s.paused;
            self.state.buffering = s.buffering;
            self.state.volume = s.volume;
            self.state.muted = s.muted;
        } else if let Some(d) = self.direct.as_mut() {
            if matches!(ev, MpvEvent::PlaybackRestart) {
                d.loaded = true;
            }
            // eof-reached can pulse while the demuxers resync. Only END_FILE
            // should tear down the routes that a pending seek still needs.
            if matches!(&ev, MpvEvent::Property { name, .. } if name == "eof-reached") {
                return;
            }
            let previous = d.state.position;
            d.state.apply(&ev);
            if d.state.position != previous || matches!(ev, MpvEvent::PlaybackRestart | MpvEvent::Seek) {
                d.last_progress = Instant::now();
            }
            self.state.phase = Some(if d.loaded { d.state.phase } else { Phase::Loading });
            self.state.position = d.state.position;
            self.state.duration = d.state.duration;
            self.state.paused = d.state.paused;
            self.state.buffering = d.state.buffering;
            self.state.volume = d.state.volume;
            self.state.muted = d.state.muted;
            if matches!(d.state.phase, Phase::Ended | Phase::Error | Phase::Idle) {
                if d.state.phase == Phase::Error || !d.loaded {
                    let code = if d.loaded {
                        "playback_failed"
                    } else {
                        "trailer_open_failed"
                    };
                    let notice = Notice::Error {
                        code: code.into(),
                        message: d
                            .state
                            .error
                            .clone()
                            .unwrap_or_else(|| "trailer playback failed".into()),
                        fatal: true,
                    };
                    self.ui
                        .emit(EVENT_NOTICE, serde_json::to_value(&notice).unwrap_or_default());
                }
                self.direct = None;
                if let Some(r) = &self.relay {
                    r.clear();
                }
            }
        }
        self.after_controller();
        self.emit_state(false);
    }

    fn stats(&self) -> serde_json::Value {
        let mut m = serde_json::Map::new();
        if let Some(b) = self.active_backend() {
            for p in STATS {
                if let Some(v) = b.get_property(p) {
                    m.insert((*p).to_owned(), serde_json::json!(v));
                }
            }
        }
        if let Some(c) = &self.controller {
            m.insert("session".into(), serde_json::json!(c.session_id()));
            let src = c.source();
            if let Some(r) = &src.dynamic_range {
                m.insert("source-dynamic-range".into(), serde_json::json!(r));
            }
            // Dolby Vision profile as the server probed it (container value from mpv is listed separately).
            if let Some(p) = src.dolby_vision_profile {
                m.insert("dolby-vision-profile".into(), serde_json::json!(format!("P{p}")));
            }
            if let Some(f) = src.frame_rate {
                m.insert("source-frame-rate".into(), serde_json::json!(format!("{f:.3}")));
            }
        }
        if m.get("video-params/colormatrix").and_then(|v| v.as_str()) == Some("dolbyvision") {
            m.insert("dolby-vision-rpu".into(), serde_json::json!("active"));
        }
        for (k, v) in self.output.summary() {
            m.insert(k, serde_json::json!(v));
        }
        serde_json::Value::Object(m)
    }

    fn emit_state(&mut self, force: bool) {
        let s = &self.state;
        let o = &self.last_emitted;
        let important = s.active != o.active
            || s.phase != o.phase
            || s.paused != o.paused
            || s.buffering != o.buffering
            || s.volume != o.volume
            || s.muted != o.muted
            || s.duration != o.duration
            || s.props != o.props;
        let moved = s.position != o.position && self.last_emit.elapsed() >= POSITION_EMIT;
        if !(force || important || moved) {
            return;
        }
        let playing = s.active && s.phase == Some(Phase::Playing);
        if s.active && (s.paused != o.paused || s.phase != o.phase) {
            self.ui.playing_changed(true, playing, None);
        }
        self.ui.position_changed(playing, s.position, s.duration.unwrap_or(0.0));
        self.ui.emit(EVENT_STATE, serde_json::to_value(s).unwrap_or_default());
        self.last_emitted = s.clone();
        self.last_emit = Instant::now();
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)] // test code
mod tests {
    use super::*;
    use granary_player::MockBackend;
    use granary_silo_api::Secret;
    use granary_silo_api::credentials::MemoryStore;
    use granary_silo_api::mock::MockSiloApi;
    use std::sync::Mutex;

    #[derive(Default)]
    struct Recorder {
        events: Mutex<Vec<(String, serde_json::Value)>>,
        playing: Mutex<Vec<(bool, bool)>>,
    }

    impl Ui for Recorder {
        fn emit(&self, event: &str, payload: serde_json::Value) {
            self.events.lock().unwrap().push((event.into(), payload));
        }
        fn playing_changed(&self, active: bool, playing: bool, _item: Option<&MediaItem>) {
            self.playing.lock().unwrap().push((active, playing));
        }
    }

    fn no_output() -> Arc<Output> {
        Arc::new(Output::new(
            None,
            std::env::temp_dir().join(format!("granary-host-none-{}.json", std::process::id())),
            granary_display::session::Timing::default(),
            Box::new(|| None),
            Box::new(|| {
                let mut s = crate::settings::Settings::default();
                s.player.user_conf = true;
                s
            }),
        ))
    }

    async fn demo_session() -> Session {
        let api = Arc::new(MockSiloApi::demo());
        let (session, _) = Session::login(
            api,
            Arc::new(MemoryStore::default()),
            "https://media.example.test",
            "srv",
            "alice",
            &Secret::new("pw"),
        )
        .await
        .unwrap();
        session.select_profile("1", None).await.unwrap();
        session
    }

    #[tokio::test]
    async fn display_changes_are_held_after_stop_and_restored_at_shutdown() {
        use granary_display::mock::MockDisplayController;
        use granary_display::{DisplayController, Rational};
        let ctrl = Arc::new(MockDisplayController::single(false, Rational::new(60, 1)));
        let dir = std::env::temp_dir().join(format!("granary-host-display-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut settings = crate::settings::Settings::default();
        settings.display.hdr_mode = "always".into(); // the demo plan is SDR
        let output = Arc::new(Output::new(
            Some(ctrl.clone() as super::super::output::Ctrl),
            dir.join(granary_display::marker::FILE_NAME),
            granary_display::session::Timing {
                hdr_timeout: Duration::ZERO,
                settle: Duration::ZERO,
            },
            Box::new(|| Some(r"\\.\DISPLAY1".to_owned())),
            Box::new(move || settings.clone()),
        ));
        let backend = Arc::new(MockBackend::default());
        let b2 = backend.clone();
        let host = PlayerHost::start(
            Arc::new(Recorder::default()),
            Box::new(move |_tx| Ok(b2.clone() as Arc<dyn PlayerBackend>)),
            Arc::new(Environment::default),
            output,
        );
        let session = Arc::new(demo_session().await);
        let args = demo_args();
        let r = host
            .ask(|reply| Cmd::Play {
                session,
                args,
                item: MediaItem::default(),
                reply,
            })
            .await
            .unwrap();
        assert!(r.is_ok(), "{r:?}");
        assert!(
            ctrl.display(&ctrl.id()).unwrap().hdr_enabled,
            "HDR on before the first frame"
        );
        let calls = backend.calls();
        let opt = calls.iter().position(|c| c.starts_with("set audio-channels=stereo"));
        let load = calls.iter().position(|c| c.starts_with("cmd loadfile"));
        assert!(opt.is_some() && opt < load, "{calls:?}");
        host.ask(|r| Cmd::Stop { reply: Some(r) }).await.unwrap();
        assert!(
            ctrl.display(&ctrl.id()).unwrap().hdr_enabled,
            "held during the idle grace (next episode)"
        );
        host.ask(Cmd::Shutdown).await.unwrap();
        assert!(!ctrl.display(&ctrl.id()).unwrap().hdr_enabled, "restored at exit");
        assert!(!dir.join(granary_display::marker::FILE_NAME).exists());
    }

    fn demo_args() -> StartArgs {
        StartArgs {
            item_id: "m1".into(),
            file_id: "m1-f1".into(),
            profile_id: "1".into(),
            start_seconds: 0.0,
            audio_index: None,
            subtitle_index: None,
            quality: "auto".into(),
            cap_kbps: None,
            ignore_learned_limit: false,
            keep_adjustments: false,
            client_progress: false,
        }
    }

    /// Wait until `done`, for at most two seconds.
    async fn eventually(what: &str, done: impl Fn() -> bool) {
        for _ in 0..200 {
            if done() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("{what}");
    }

    #[tokio::test]
    async fn skips_that_waited_together_are_one_jump() {
        let seek = |seconds, relative| {
            let (reply, done) = oneshot::channel();
            let cmd = Cmd::Seek {
                seconds,
                relative,
                reply,
            };
            (cmd, done)
        };
        let target = |cmd: &Cmd| match cmd {
            Cmd::Seek { seconds, relative, .. } => (*seconds, *relative),
            _ => panic!("not a seek"),
        };
        // At 100 s of a film of 700 s.
        let place = |s: f64, relative| (if relative { 100.0 + s } else { s }).clamp(0.0, 700.0);
        let (first, done) = seek(10.0, true);
        let mut waiting = VecDeque::from([
            Cmd::Event(Instant::now(), MpvEvent::Seek),
            seek(10.0, true).0,
            seek(-30.0, true).0,
        ]);
        let one = merge_seeks(first, &mut waiting, place);
        assert_eq!(target(&one), (90.0, false));
        assert!(done.await.unwrap().is_ok());
        assert_eq!(waiting.len(), 1, "the event stays");

        let mut waiting = VecDeque::from([
            seek(600.0, false).0,
            seek(10.0, true).0,
            Cmd::RefreshSubtitles(oneshot::channel().0),
            seek(5.0, true).0,
        ]);
        let one = merge_seeks(one, &mut waiting, place);
        assert_eq!(target(&one), (610.0, false), "a place, then a skip from there");
        assert_eq!(waiting.len(), 2, "what comes after another change is its own jump");

        let mut waiting = VecDeque::from([seek(10.0, true).0]);
        let one = merge_seeks(seek(-130.0, true).0, &mut waiting, place);
        assert_eq!(target(&one), (10.0, false), "back to the start, then on from there");
    }

    #[derive(Default)]
    struct Buttons(Mutex<Vec<(bool, bool)>>);

    impl Ui for Buttons {
        fn emit(&self, _: &str, _: serde_json::Value) {}
        fn playing_changed(&self, _: bool, _: bool, _: Option<&MediaItem>) {}
        fn item_changed(&self, item: &MediaItem) {
            self.0.lock().unwrap().push((item.has_previous, item.has_next));
        }
    }

    #[tokio::test]
    async fn a_click_makes_the_player_and_the_neighbours_may_come_later() {
        let made = Arc::new(Mutex::new(0));
        let count = made.clone();
        let ui = Arc::new(Buttons::default());
        let host = PlayerHost::start(
            ui.clone(),
            Box::new(move |_tx| {
                *count.lock().unwrap() += 1;
                Ok(Arc::new(MockBackend::default()) as Arc<dyn PlayerBackend>)
            }),
            Arc::new(Environment::default),
            no_output(),
        );
        host.send(Cmd::Warm);
        assert!(!host.ask(Cmd::State).await.unwrap().active);
        assert_eq!(*made.lock().unwrap(), 1, "made before the start is asked for");
        let session = Arc::new(demo_session().await);
        let r = host
            .ask(|reply| Cmd::Play {
                session,
                args: demo_args(),
                item: MediaItem::default(),
                reply,
            })
            .await
            .unwrap();
        assert!(r.is_ok(), "{r:?}");
        assert_eq!(*made.lock().unwrap(), 1);
        for item_id in ["another", "m1"] {
            host.send(Cmd::Neighbours {
                item_id: item_id.into(),
                previous: false,
                next: true,
            });
        }
        host.ask(Cmd::State).await.unwrap();
        assert_eq!(*ui.0.lock().unwrap(), [(false, true)], "only for the title that plays");
    }

    #[tokio::test]
    async fn an_edited_mpv_conf_takes_a_new_player_between_titles() {
        use granary_player::user_conf::UserConf;
        let file: Arc<Mutex<UserConf>> = Arc::default();
        let (read, edit) = (file.clone(), move |name: &str| {
            file.lock().unwrap().owned.insert(name.into(), "50".into());
        });
        let output = Arc::into_inner(no_output()).unwrap();
        let output = Arc::new(output.with_user_conf(Box::new(move || read.lock().unwrap().clone())));
        let made: Arc<Mutex<Vec<Arc<MockBackend>>>> = Arc::default();
        let (all, conf) = (made.clone(), output.clone());
        let host = PlayerHost::start(
            Arc::new(Recorder::default()),
            Box::new(move |_tx| {
                let read = conf.read_user_conf();
                conf.set_user_conf(read.clone(), read);
                let b = Arc::new(MockBackend::default());
                all.lock().unwrap().push(b.clone());
                Ok(b as Arc<dyn PlayerBackend>)
            }),
            Arc::new(Environment::default),
            output,
        );
        let players = async || {
            host.send(Cmd::Warm);
            host.ask(Cmd::State).await.unwrap();
            made.lock().unwrap().clone()
        };
        let before = Instant::now();
        players().await[0].set_property("volume", "40").unwrap();
        assert_eq!(players().await.len(), 1, "the file is as it was");

        edit("scale");
        let two = players().await;
        assert_eq!(two.len(), 2);
        assert!(two[0].calls().contains(&"retire".into()));
        assert_eq!(two[1].get_property("volume").as_deref(), Some("40"), "carried over");
        host.send(Cmd::BackendGone(before));
        assert_eq!(players().await.len(), 2, "the end of the first player");

        edit("volume");
        assert_eq!(players().await[2].get_property("volume"), None, "the file's own");
        host.send(Cmd::BackendGone(Instant::now()));
        assert_eq!(players().await.len(), 4, "the core ended by itself");

        let session = Arc::new(demo_session().await);
        let play = |reply| Cmd::Play {
            session,
            args: demo_args(),
            item: MediaItem::default(),
            reply,
        };
        assert!(host.ask(play).await.unwrap().is_ok());
        edit("dscale");
        assert_eq!(players().await.len(), 4, "not under a running title");
    }

    #[tokio::test]
    async fn stop_and_pause_do_not_wait_for_a_slow_server() {
        let api = Arc::new(MockSiloApi::demo());
        let store = Arc::new(MemoryStore::default());
        let origin = "https://media.example.test";
        let (session, _) = Session::login(api.clone(), store, origin, "srv", "alice", &Secret::new("pw"))
            .await
            .unwrap();
        session.select_profile("1", None).await.unwrap();
        let session = Arc::new(session);
        let backend = Arc::new(MockBackend::default());
        let b2 = backend.clone();
        let host = PlayerHost::start(
            Arc::new(Recorder::default()),
            Box::new(move |_tx| Ok(b2.clone() as Arc<dyn PlayerBackend>)),
            Arc::new(Environment::default),
            no_output(),
        );
        let slow = Duration::from_millis(800);
        let play = |reply| Cmd::Play {
            session: session.clone(),
            args: demo_args(),
            item: MediaItem::default(),
            reply,
        };

        // Stop while the title is still starting: at once, nothing plays, and the session the server opens is ended.
        api.set_playback_delay(slow);
        let (reply, start) = oneshot::channel();
        host.send(play(reply));
        tokio::time::sleep(Duration::from_millis(50)).await;
        let asked = Instant::now();
        host.ask(|r| Cmd::Stop { reply: Some(r) }).await.unwrap();
        assert!(asked.elapsed() < slow / 2, "{:?}", asked.elapsed());
        assert!(start.await.is_err(), "the start was dropped");
        assert!(!host.ask(Cmd::State).await.unwrap().active);
        eventually("the late session is ended", || api.playback_log().stops.len() == 1).await;
        assert!(!backend.calls().iter().any(|c| c.starts_with("cmd loadfile")));

        // Pause and stop while a quality change waits; a seek asked for before the stop is dropped.
        api.set_playback_delay(Duration::ZERO);
        assert!(host.ask(play).await.unwrap().is_ok());
        host.send(Cmd::Event(Instant::now(), MpvEvent::FileLoaded));
        host.send(Cmd::Event(Instant::now(), MpvEvent::PlaybackRestart));
        host.ask(Cmd::State).await.unwrap();
        api.set_playback_delay(slow);
        let (reply, quality) = oneshot::channel();
        host.send(Cmd::Quality {
            request: super::super::controller::QualityRequest {
                quality: "720p".into(),
                ..Default::default()
            },
            reply,
        });
        tokio::time::sleep(Duration::from_millis(50)).await;
        let asked = Instant::now();
        let before = backend.calls().len();
        host.send(Cmd::Pause(Some(true)));
        eventually("paused", || {
            backend.calls()[before..].iter().any(|c| c.contains("pause"))
        })
        .await;
        let (reply, seek) = oneshot::channel();
        host.send(Cmd::Seek {
            seconds: 5.0,
            relative: false,
            reply,
        });
        host.ask(|r| Cmd::Stop { reply: Some(r) }).await.unwrap();
        assert!(asked.elapsed() < slow / 2, "{:?}", asked.elapsed());
        assert!(quality.await.is_err() && seek.await.is_err());
        assert!(!host.ask(Cmd::State).await.unwrap().active);
        assert_eq!(api.playback_log().stops.len(), 2);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_display_is_restored_at_exit_even_when_the_host_is_busy() {
        use granary_display::mock::MockDisplayController;
        use granary_display::{DisplayController, Rational};
        let ctrl = Arc::new(MockDisplayController::single(false, Rational::new(60, 1)));
        let dir = std::env::temp_dir().join(format!("granary-host-busy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut settings = crate::settings::Settings::default();
        settings.display.hdr_mode = "always".into();
        let output = Arc::new(Output::new(
            Some(ctrl.clone() as super::super::output::Ctrl),
            dir.join(granary_display::marker::FILE_NAME),
            granary_display::session::Timing {
                hdr_timeout: Duration::ZERO,
                settle: Duration::ZERO,
            },
            Box::new(|| Some(r"\\.\DISPLAY1".to_owned())),
            Box::new(move || settings.clone()),
        ));
        output.prepare(&PlaybackSource::default());
        assert!(ctrl.display(&ctrl.id()).unwrap().hdr_enabled);
        let host = PlayerHost::start(
            Arc::new(Recorder::default()),
            Box::new(|_tx| {
                std::thread::sleep(Duration::from_millis(1500));
                Err("busy".into())
            }),
            Arc::new(Environment::default),
            output.clone(),
        );
        let (reply, _busy) = oneshot::channel();
        host.send(Cmd::AudioDevices(reply));
        std::thread::spawn(move || host.shutdown_blocking(Duration::from_millis(200)))
            .join()
            .unwrap();
        assert!(!ctrl.display(&ctrl.id()).unwrap().hdr_enabled, "restored");
        output.prepare(&PlaybackSource::default());
        assert!(
            !ctrl.display(&ctrl.id()).unwrap().hdr_enabled,
            "a late start changes nothing"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_whitelisted_properties_with_valid_values() {
        assert_eq!(validate_property("volume", "80").unwrap(), "80");
        assert!(validate_property("volume", "151").is_err());
        assert!(validate_property("volume", "NaN").is_err());
        assert_eq!(validate_property("mute", "yes").unwrap(), "yes");
        assert!(validate_property("mute", "1").is_err());
        assert!(validate_property("video-aspect-override", "16:9").is_ok());
        assert!(validate_property("video-aspect-override", "7:1").is_err());
        assert!(validate_property("sub-delay", "-1.5").is_ok());
        for bad in [
            "script",
            "stream-open-filename",
            "input-ipc-server",
            "screenshot-directory",
        ] {
            assert!(validate_property(bad, "x").is_err(), "{bad}");
        }
    }

    #[cfg(windows)]
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "requires live YouTube and libmpv-2.dll beside the test executable"]
    async fn trailer_live_mpv_replay() {
        use granary_player::mpv::Mpv;
        let key = std::env::var("GRANARY_TEST_YOUTUBE_ID").unwrap_or_else(|_| "aqz-KE-bpKQ".into());
        let stream = crate::trailer::resolve(&key).await.unwrap();
        assert!(stream.audio.is_some());
        let opts = [
            ("vo", "null"),
            ("ao", "null"),
            ("config", "no"),
            ("idle", "yes"),
            ("cache", "yes"),
            ("keep-open", "yes"),
            ("ytdl", "no"),
        ]
        .map(|(k, v)| (k.to_owned(), v.to_owned()));
        let mpv = Mpv::new(&opts).unwrap();
        let b = mpv.clone();
        let host = PlayerHost::start(
            Arc::new(Recorder::default()),
            Box::new(move |tx| {
                for (name, format) in granary_player::state::OBSERVED {
                    b.observe(name, *format).unwrap();
                }
                b.spawn_events(move |ev| {
                    let _ = tx.send(Cmd::Event(Instant::now(), ev));
                })
                .unwrap();
                Ok(b.clone() as Arc<dyn PlayerBackend>)
            }),
            Arc::new(Environment::default),
            no_output(),
        );
        let first = if key == "aqz-KE-bpKQ" {
            [0., 120., 10., 220., 35.]
        } else {
            [0., 80., 10., 110., 35.]
        };
        for targets in [&first[..], &[0., 60.][..]] {
            host.ask(|reply| Cmd::PlayDirect {
                stream: stream.clone(),
                item: MediaItem::default(),
                reply,
            })
            .await
            .unwrap()
            .unwrap();
            for &seconds in targets {
                if seconds > 0. {
                    host.ask(|reply| Cmd::Seek {
                        seconds,
                        relative: false,
                        reply,
                    })
                    .await
                    .unwrap()
                    .unwrap();
                }
                let start = Instant::now();
                loop {
                    let state = host.ask(Cmd::State).await.unwrap();
                    if state.position > seconds + 0.4 && state.position < seconds + 4. && !state.paused {
                        eprintln!(
                            "reached {}s in {:?}, height {:?}",
                            state.position,
                            start.elapsed(),
                            mpv.get_property("height")
                        );
                        assert!(mpv.get_property("audio-codec-name").is_some());
                        break;
                    }
                    assert!(
                        state.active && start.elapsed() < Duration::from_secs(30),
                        "target {seconds}, position {}, phase {:?}",
                        state.position,
                        state.phase
                    );
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            }
            for paused in [true, false] {
                host.send(Cmd::Pause(Some(paused)));
                let start = Instant::now();
                while host.ask(Cmd::State).await.unwrap().paused != paused {
                    assert!(start.elapsed() < Duration::from_secs(3));
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
            }
            host.ask(|reply| Cmd::Stop { reply: Some(reply) }).await.unwrap();
        }
        mpv.quit();
    }

    #[tokio::test]
    async fn trailer_survives_seek_eof_and_can_reopen() {
        use crate::trailer::{TrailerStream, TrailerTrack};
        let backend = Arc::new(MockBackend::default());
        let b = backend.clone();
        let host = PlayerHost::start(
            Arc::new(Recorder::default()),
            Box::new(move |_| Ok(b.clone() as Arc<dyn PlayerBackend>)),
            Arc::new(Environment::default),
            no_output(),
        );
        let track = TrailerTrack {
            url: "https://example.test/video".into(),
            content_length: Some(1000),
            content_type: None,
        };
        for _ in 0..2 {
            host.ask(|reply| Cmd::PlayDirect {
                stream: TrailerStream {
                    video: track.clone(),
                    audio: Some(track.clone()),
                    user_agent: None,
                },
                item: MediaItem::default(),
                reply,
            })
            .await
            .unwrap()
            .unwrap();
            host.send(Cmd::Event(Instant::now(), MpvEvent::FileLoaded));
            assert_eq!(host.ask(Cmd::State).await.unwrap().phase, Some(Phase::Loading));
            host.send(Cmd::Event(Instant::now(), MpvEvent::PlaybackRestart));
            assert_eq!(host.ask(Cmd::State).await.unwrap().phase, Some(Phase::Playing));
            for seconds in [45.0, 5.0, 90.0] {
                host.ask(|reply| Cmd::Seek {
                    seconds,
                    relative: false,
                    reply,
                })
                .await
                .unwrap()
                .unwrap();
                host.send(Cmd::Event(Instant::now(), MpvEvent::Seek));
                host.send(Cmd::Event(
                    Instant::now(),
                    MpvEvent::Property {
                        name: "eof-reached".into(),
                        value: PropValue::Flag(true),
                    },
                ));
                host.send(Cmd::Event(Instant::now(), MpvEvent::PlaybackRestart));
                assert_eq!(host.ask(Cmd::State).await.unwrap().phase, Some(Phase::Playing));
            }
            host.send(Cmd::Event(
                Instant::now(),
                MpvEvent::EndFile {
                    reason: granary_player::EndReason::Eof,
                },
            ));
            assert!(!host.ask(Cmd::State).await.unwrap().active);
        }
        assert_eq!(backend.calls().iter().filter(|c| c.contains("keep-open=no")).count(), 2);
    }

    #[tokio::test]
    async fn host_plays_reports_and_stops() {
        let api = Arc::new(MockSiloApi::demo());
        let (session, _) = Session::login(
            api.clone(),
            Arc::new(MemoryStore::default()),
            "https://media.example.test",
            "srv",
            "alice",
            &Secret::new("pw"),
        )
        .await
        .unwrap();
        session.select_profile("1", None).await.unwrap();
        let ui = Arc::new(Recorder::default());
        let backend = Arc::new(MockBackend::default());
        let b2 = backend.clone();
        let host = PlayerHost::start(
            ui.clone(),
            Box::new(move |_tx| Ok(b2.clone() as Arc<dyn PlayerBackend>)),
            Arc::new(Environment::default),
            no_output(),
        );
        let args = demo_args();
        let stale = Instant::now();
        let r = host
            .ask(|reply| Cmd::Play {
                session: Arc::new(session),
                args,
                item: MediaItem::default(),
                reply,
            })
            .await
            .unwrap();
        assert!(r.is_ok(), "{r:?}");
        host.send(Cmd::Event(stale, MpvEvent::FileLoaded));
        assert_eq!(host.ask(Cmd::State).await.unwrap().phase, Some(Phase::Loading));
        // The file is open, and there is no picture yet.
        host.send(Cmd::Event(Instant::now(), MpvEvent::FileLoaded));
        assert_eq!(host.ask(Cmd::State).await.unwrap().phase, Some(Phase::Loading));
        for ev in [
            MpvEvent::PlaybackRestart,
            MpvEvent::Property {
                name: "time-pos".into(),
                value: PropValue::Double(4.0),
            },
            MpvEvent::Property {
                name: "hwdec-current".into(),
                value: PropValue::Str("d3d11va".into()),
            },
        ] {
            host.send(Cmd::Event(Instant::now(), ev));
        }
        let state = host.ask(Cmd::State).await.unwrap();
        assert!(state.active);
        assert_eq!(state.position, 4.0);
        assert_eq!(state.props["hwdec-current"], "d3d11va");
        let r = host
            .ask(|reply| Cmd::Set {
                name: "script".into(),
                value: "x.lua".into(),
                reply,
            })
            .await
            .unwrap();
        assert!(r.is_err());
        host.ask(|r| Cmd::Stop { reply: Some(r) }).await.unwrap();
        let state = host.ask(Cmd::State).await.unwrap();
        assert!(!state.active);
        let log = api.playback_log();
        assert_eq!(log.progress.len(), 1);
        assert_eq!(log.stops.len(), 1);
        let events = ui.events.lock().unwrap();
        assert!(events.iter().any(|(e, p)| e == EVENT_NOTICE && p["kind"] == "plan"));
        assert!(events.iter().any(|(e, p)| e == EVENT_NOTICE && p["kind"] == "stopped"));
        assert_eq!(ui.playing.lock().unwrap().last(), Some(&(false, false)));
    }
}
