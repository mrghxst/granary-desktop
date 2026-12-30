//! One playback attempt (ADR-0008): negotiate with the server, load the plan into mpv, report sequenced progress,
//! stop exactly once, and recover from dropped connections. Driven by one task (see `playback::host`), so the
//! sequence counter and the stop id never race.
//!
//! Protocol rules followed here (silo-api.md §6 and §13, all `@6791aac`):
//! - start with the capability `installation_id` and a client-minted attempt id; refresh capabilities and retry once
//!   on `409 installation_changed`;
//! - progress samples carry strictly increasing sequence numbers and the **source** position
//!   (`Timeline::source_position`); a sample is sent when playback starts, on every pause/resume, after every seek,
//!   every [`PROGRESS_INTERVAL`] while playing and every [`PAUSED_HEARTBEAT`] while paused (server liveness: 45 s
//!   playing, 30 min paused);
//! - `410`/`404` end the attempt (the server stopped it); `409 progress_conflict` is never retried;
//! - stop is sent once with a UUID `stop_id` minted once and the final sample, retried on transient failures with the
//!   same id (a replay answers `replayed`).
use super::mint_id;
use super::relay::{MediaSource, Relay, Tapped};
use granary_player::subtap::SubTap;
use granary_player::user_conf::UserConf;
use granary_player::{EndReason, MpvEvent, Phase, PlayerBackend, PlayerState};
use granary_silo_api::caps::{HardwareDecoders, OutputFacts, client_capabilities, client_features, playback_context};
use granary_silo_api::media::{MediaTarget, resolve_media_url};
use granary_silo_api::playback::*;
use granary_silo_api::{ApiError, Session};
use serde::Serialize;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A skip counts from the last seek's target for at most this long, in case that seek lands somewhere else.
const SEEK_PENDING: Duration = Duration::from_secs(2);
pub const PROGRESS_INTERVAL: Duration = Duration::from_secs(10);
pub const PAUSED_HEARTBEAT: Duration = Duration::from_secs(5 * 60);
/// Reloads of the same session after a dropped connection before a new attempt is negotiated.
const RELOADS_PER_SESSION: u32 = 2;
/// An EOF this many seconds or more before the source's length is a failed stream, not the end (`finish_eof`).
const EARLY_EOF_SECONDS: f64 = 60.0;
/// New attempts after the reloads are exhausted.
const RENEGOTIATIONS: u32 = 1;
/// How long playback keeps trying while the server cannot be reached; the limits above are for one that answers.
const OUTAGE_MAX: Duration = Duration::from_secs(5 * 60);
/// After playing this long without a break, earlier drops no longer count against the limits above.
const STEADY: Duration = Duration::from_secs(60);
/// How long `stop` waits for the server stop before the UI moves on; delivery continues in the background with the
/// same stop id (phase-6 review M2).
const STOP_WAIT: Duration = Duration::from_secs(4);
/// How often a spare connection to the server is used while playing, so a jump finds one open.
const SPARE_EVERY: Duration = Duration::from_secs(30);
/// What the viewer can change on the running player that mpv would carry into every later file, and its normal value.
pub(super) const ADJUSTMENTS: &[(&str, &str)] = &[
    ("speed", "1"),
    ("video-zoom", "0"),
    ("video-aspect-override", "no"),
    ("sub-visibility", "yes"),
];

/// A progress sample in flight and its result (sent from a spawned task so a slow server never blocks the host).
type ProgressResult = (PlaybackProgressBody, Result<String, ApiError>);

/// The stop of the title before ([`Controller::leave`]) on its way: closes once it is delivered. Nobody waits for it
/// beyond [`STOP_WAIT`] after it was sent.
#[derive(Clone)]
pub struct Delivered {
    closes: tokio::sync::watch::Receiver<()>,
    until: tokio::time::Instant,
}

impl Delivered {
    fn new(closes: tokio::sync::watch::Receiver<()>) -> Self {
        let until = tokio::time::Instant::now() + STOP_WAIT;
        Self { closes, until }
    }
}

/// Wait for `before`, so a title's last position cannot reach the server after a newer one.
async fn after_stop(before: Option<Delivered>) {
    if let Some(mut stopped) = before {
        let _ = tokio::time::timeout_at(stopped.until, stopped.closes.changed()).await;
    }
}

/// What to play (from the UI's `PlayRequest`).
#[derive(Debug, Clone, PartialEq)]
pub struct StartArgs {
    pub item_id: String,
    pub file_id: String,
    pub profile_id: String,
    /// Source-timeline seconds; 0 = from the beginning.
    pub start_seconds: f64,
    /// Ordinal in the version's `audio_tracks`.
    pub audio_index: Option<u32>,
    /// `SubtitleTrack.index` (the probed stream index); `None` = off.
    pub subtitle_index: Option<i64>,
    /// `quality_preference`: `auto`, a resolution (`1080p`) or a rung label (`720p-medium`).
    pub quality: String,
    /// `playback.max_bitrate_kbps`, sent as `bandwidth_cap_kbps`.
    pub cap_kbps: Option<i64>,
    /// `learned_limit: ignore` on every request (`playback.buffering_quality_mode` = `never`).
    pub ignore_learned_limit: bool,
    /// The next part or an episode of the same series: speed, zoom, aspect and hidden subtitles stay as they are.
    pub keep_adjustments: bool,
    /// The position is saved by the app, not by the server (`progress_persistence: client`).
    pub client_progress: bool,
}

/// A viewer's quality pick or the buffering controller's lowering or restore (the buffering-quality design's
/// "Lower automatically" and "Ask first"), sent as a `quality_change` replan.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct QualityRequest {
    /// The new `quality_preference`.
    pub quality: String,
    /// A step-down estimate after buffering (with `source: observed_rebuffer`).
    pub estimate_kbps: Option<i64>,
    pub estimate_source: Option<String>,
    /// What the plan that kept buffering received.
    pub observed_kbps: Option<i64>,
    /// Restore quality: forget the learned limit (`learned_limit: clear`).
    pub clear_learned_limit: bool,
}

/// Facts about this machine for the capability declaration.
#[derive(Debug, Clone, Default)]
pub struct Environment {
    pub app_version: String,
    pub os_version: String,
    pub output: OutputFacts,
    pub hardware: HardwareDecoders,
    /// Channels of the Windows mix format for an mpv `audio-device` (`platform::audio_mix_channels`).
    pub audio_mix_channels: Option<fn(&str) -> Option<u32>>,
}

/// What the UI is told about the negotiated plan.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PlanInfo {
    pub session_id: String,
    pub plan_id: String,
    /// `original_http | progressive | hls`.
    pub delivery: String,
    pub decision_reason: String,
    /// The original file is streamed untouched.
    pub direct_play: bool,
    /// The stream goes through the loopback relay (server origin) rather than straight to mpv.
    pub relayed: bool,
    pub protocol: String,
    pub container: Option<String>,
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
    pub dynamic_range: Option<String>,
    pub degradation_warnings: Vec<String>,
    pub subtitles: Vec<SubtitleInventoryItem>,
    /// `track_id` of the subtitle the plan selected.
    pub selected_subtitle: Option<String>,
    /// The playback attempt (a recovery that starts again begins a new one).
    pub attempt_id: String,
    /// Counts every plan the player loads in this playback; an in-place update (a subtitle list refresh) keeps it.
    pub adoption: u64,
    /// Why this plan was loaded: `start`, `recovery`, `quality_change`, `track_change` or `seek_reanchor`.
    pub cause: String,
    /// The `quality_preference` this plan was asked for.
    pub quality_preference: String,
    /// The `available_qualities` entry the plan delivers (`plan_active_quality_v1`).
    pub active_quality: Option<String>,
    pub available_qualities: Vec<AvailableQuality>,
    /// The original file as the server probed it.
    pub source: PlaybackSource,
    /// What the player receives: the source with the recipe laid over it (size, bitrate, codecs, range).
    pub delivered: PlaybackSource,
    /// The delivered bitrate (the recipe's, else the source's).
    pub delivered_kbps: Option<i64>,
    /// The learned limit lowered this plan.
    pub bandwidth_limit: Option<BandwidthLimit>,
    /// What is done to the file: `video_to_h264`, `audio_to_aac`, `hdr_to_sdr_tonemap`, ...
    pub transformations: Vec<String>,
    /// The warnings with the server's own wording.
    pub warnings: Vec<DegradationWarning>,
    /// The viewer's cap (`bandwidth_cap_kbps`) this playback was planned under.
    pub cap_kbps: Option<i64>,
    /// The server takes buffering reports and learns limits (`buffering_quality_v1`).
    pub buffering_feature: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Notice {
    Plan(Box<PlanInfo>),
    Progress {
        sequence: i64,
        position: f64,
        paused: bool,
        outcome: String,
    },
    /// `fatal`: playback is over; otherwise informational (a reconnect, a refused sample).
    Error {
        code: String,
        message: String,
        fatal: bool,
    },
    /// The file played to its end.
    Ended,
    Stopped {
        outcome: Option<String>,
    },
}

pub trait Sink: Send + Sync {
    fn notice(&self, notice: Notice);
    /// Called once per negotiated plan, before mpv loads it (Phase 7): apply the display/audio output policy for
    /// this source and return the mpv options to set first. Blocking; the default sets nothing.
    fn before_load(&self, _source: &PlaybackSource) -> Vec<(String, String)> {
        Vec::new()
    }
    /// The user's `mpv.conf`; the default has none.
    fn user_conf(&self) -> Arc<UserConf> {
        Arc::default()
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ControllerError {
    #[error(transparent)]
    Api(#[from] ApiError),
    #[error("the server does not offer playback protocol v3 ({0})")]
    Unsupported(String),
    #[error("not playable: {0}")]
    NotPlayable(String),
    #[error("player: {0}")]
    Player(String),
}

fn needs_sign_in(e: &ApiError) -> bool {
    matches!(
        e,
        ApiError::SignedOut | ApiError::NotSignedIn | ApiError::ProfileRequired | ApiError::ProfileVerificationRequired
    )
}

impl ControllerError {
    pub fn code(&self) -> String {
        match self {
            Self::Api(e) => e.code().to_owned(),
            Self::Unsupported(_) => "playback_unsupported".into(),
            Self::NotPlayable(_) => "not_playable".into(),
            Self::Player(_) => "player_error".into(),
        }
    }
}

/// Subtitle choice from the UI menu.
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SubtitleChoice {
    Off,
    /// An embedded track by probed stream index.
    Embedded {
        stream_index: i64,
    },
    /// A server sidecar from the plan's inventory.
    External {
        track_id: String,
    },
}

pub struct Controller {
    session: Arc<Session>,
    backend: Arc<dyn PlayerBackend>,
    relay: Arc<Relay>,
    sink: Arc<dyn Sink>,
    env: Environment,
    args: StartArgs,
    caps: PlaybackCapabilities,
    installation_id: String,
    attempt_id: String,
    session_id: String,
    plan: PlaybackPlan,
    stream_url: String,
    /// The stream goes through the loopback relay.
    relayed: bool,
    pub(super) loaded_at: Instant,
    state: PlayerState,
    sequence: i64,
    last_progress: Option<Instant>,
    last_source_position: f64,
    /// The newest seek and when it was asked for, until it lands. mpv finishes the seek it is in first (up to 0.3 s) and
    /// reports the old position meanwhile.
    seek_target: Option<(f64, Instant)>,
    /// A place asked for while the file was still loading.
    seek_when_loaded: Option<f64>,
    /// Tracks applied for the current load.
    tracks_applied: bool,
    stop_id: Option<String>,
    stopped: bool,
    server_ended: bool,
    reloads: u32,
    renegotiations: u32,
    /// The server could not be reached: when to give up, and the attempts so far.
    outage: Option<(Instant, u32)>,
    /// The next attempt is one of those, which the limits do not count.
    waits: bool,
    /// Playing without a break since this moment, while drops are counted ([`STEADY`]).
    steady_since: Option<Instant>,
    retry_at: Option<Instant>,
    started_reported: bool,
    /// This server session has played: `last_source_position` belongs in its stop, also while the stream reloads.
    has_played: bool,
    /// When the spare connection was last used ([`SPARE_EVERY`]).
    spare_used: Option<Instant>,
    /// The newest stop on its way to the server: the title before this one, then this one's own.
    pub(super) before: Option<Delivered>,
    /// At most one progress sample in flight (sequence order is kept).
    progress_inflight: Option<tokio::task::JoinHandle<ProgressResult>>,
    /// A sample was asked for while one was in flight; send it when that one finishes.
    progress_due: bool,
    /// Playback is held, but not by the viewer: an audio switch until its resync seek lands, or an early end until the
    /// reload.
    resume_after_switch: bool,
    /// After an audio switch resumed: watch A/V sync for a few seconds and resync again if audio is missing or
    /// drifting (the remedy a viewer would otherwise apply by seeking).
    sync_check: Option<SyncCheck>,
    /// Direct play: the subtitle picked since the plan was loaded.
    subtitle_choice: Option<SubtitleChoice>,
    /// Sidecar subtitles already handed to mpv for this load (server URL, mpv track id).
    sidecars: Vec<(String, String)>,
    /// The start's separate subtitle file (server URL), added once it is downloaded.
    sidecar_due: Option<String>,
    /// Text subtitle lines of the playing file, collected from the relayed stream as mpv reads it.
    sub_tap: Arc<SubTap>,
    /// The server stream URL `sub_tap` belongs to (a reload of the same file keeps what was collected).
    sub_tap_for: String,
    /// An embedded text track shown from the collected lines instead of being selected in mpv.
    tapped: Option<TappedSub>,
    /// Sidecar subtitle files, downloaded in the background as soon as the plan names them (by server URL).
    sub_files: SubFiles,
    /// Whether this load's sidecars were queued for download (after the first frame, so startup has the line).
    sidecars_prefetched: bool,
    /// `gapless-audio` value to put back once an audio switch that kept the open audio device has landed.
    gapless_restore: Option<String>,
    /// The step-down estimate of the latest lowering after buffering, repeated on this attempt's own Auto replans
    /// (the buffering-quality design's "Later replans after a lowering"). Never stored.
    kept_estimate: Option<i64>,
    /// Plans loaded so far ([`PlanInfo::adoption`]).
    adoption: u64,
    /// Why the next plan is loaded ([`PlanInfo::cause`]).
    cause: &'static str,
}

/// A collected subtitle track handed to mpv ([`Controller::show_tapped`]).
#[derive(Debug)]
struct TappedSub {
    /// The embedded track it stands for (`SubtitleChoice::Embedded`).
    stream_index: i64,
    /// Its Matroska track number.
    number: u64,
    /// mpv's id of the added track.
    sid: String,
    generation: u64,
    /// Stream time read around the playback position when it was handed over, in ms.
    from_ms: i64,
    until_ms: i64,
    at: Instant,
    /// Since when nothing was read around the playback position.
    lost: Option<Instant>,
}

/// A collected track is renewed when playback comes this close to the end of the stream read when it was handed
/// over (the read-ahead is normally far longer).
const TAP_LEAD_MS: i64 = 30_000;
/// At most one renewal this often (each makes mpv parse the track again).
const TAP_REFRESH_GAP: Duration = Duration::from_secs(2);
/// Playing this long without collected lines for the spot, and since the track was handed over: use mpv's own track.
const TAP_LOST: Duration = Duration::from_secs(10);

/// How long selecting a sidecar subtitle waits for its background download before mpv is given the URL instead.
const SIDECAR_WAIT: Duration = Duration::from_secs(5);
/// Larger sidecar files are left to mpv (a subtitle file is rarely over a few MB, even heavily typeset ASS).
const SIDECAR_MAX: u64 = 16 << 20;
/// At most this many separate subtitle files are downloaded ahead per load.
const SIDECAR_AHEAD: usize = 8;

/// Sidecar subtitle downloads by server URL: one per file, shared by the background prefetch and a selection that
/// arrives while it runs. `None` inside means the download failed (mpv then reads the URL itself).
#[derive(Default, Clone)]
struct SubFiles(Arc<std::sync::Mutex<std::collections::HashMap<String, SubFile>>>);

type SubFile = Arc<tokio::sync::OnceCell<Option<Arc<[u8]>>>>;

impl SubFiles {
    fn cell(&self, raw: &str) -> SubFile {
        let mut map = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        Arc::clone(map.entry(raw.to_owned()).or_default())
    }
}

/// Download a sidecar subtitle (through the loopback relay for server files, which adds the credentials).
async fn download_subtitle(url: String) -> Option<Arc<[u8]>> {
    static CLIENT: std::sync::OnceLock<Option<reqwest::Client>> = std::sync::OnceLock::new();
    let client = CLIENT
        .get_or_init(|| {
            reqwest::Client::builder()
                .no_proxy()
                .connect_timeout(Duration::from_secs(10))
                .timeout(Duration::from_secs(30))
                .build()
                .ok()
        })
        .as_ref()?;
    let mut res = client.get(&url).send().await.ok()?.error_for_status().ok()?;
    if res.content_length().is_some_and(|n| n > SIDECAR_MAX) {
        return None;
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = res.chunk().await.ok()? {
        if (bytes.len() + chunk.len()) as u64 > SIDECAR_MAX {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    tracing::debug!(bytes = bytes.len(), "sidecar subtitle downloaded ahead");
    Some(Arc::from(bytes))
}

/// Lower-case hex, for mpv's `hex://` in-memory stream.
fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push(char::from(DIGITS[usize::from(b >> 4)]));
        out.push(char::from(DIGITS[usize::from(b & 15)]));
    }
    out
}

/// How long after an audio switch the sync watchdog runs, and how often it may resync.
const SYNC_CHECK_WINDOW: Duration = Duration::from_secs(8);
const SYNC_CHECK_RETRIES: u8 = 2;
/// Audio this far from the video clock (s) after a switch counts as out of sync.
const SYNC_TOLERANCE: f64 = 0.35;

#[derive(Debug, Clone, Copy, Default)]
struct SyncCheck {
    /// Set on the first tick after the resume.
    until: Option<Instant>,
    /// Consecutive out-of-sync samples.
    bad: u8,
    retries: u8,
}

/// Outcome of delivering a stop.
enum StopDelivery {
    Stopped(String),
    /// 404/410: the server already ended the session.
    Gone,
    Failed,
}

fn is_transient(e: &ApiError) -> bool {
    match e {
        ApiError::Http { status, .. } => *status >= 500 || *status == 408 || *status == 429,
        _ => !matches!(
            e,
            ApiError::SignedOut
                | ApiError::NotSignedIn
                | ApiError::ProfileRequired
                | ApiError::ProfileVerificationRequired
        ),
    }
}

/// No answer from the server itself: the line is down, or the proxy before it says so.
pub(super) fn unreachable(e: &ApiError) -> bool {
    matches!(e, ApiError::Unreachable(_) | ApiError::Timeout) || status_of(e).is_some_and(|s| (502..=504).contains(&s))
}

fn status_of(e: &ApiError) -> Option<u16> {
    match e {
        ApiError::Http { status, .. } => Some(*status),
        _ => None,
    }
}

impl Controller {
    /// Negotiate and load. On success mpv is loading the plan's stream.
    pub async fn begin(
        session: Arc<Session>,
        backend: Arc<dyn PlayerBackend>,
        relay: Arc<Relay>,
        sink: Arc<dyn Sink>,
        env: Environment,
        args: StartArgs,
        before: Option<Delivered>,
    ) -> Result<Self, ControllerError> {
        let caps = match session.prepared_capabilities().filter(PlaybackCapabilities::usable) {
            Some(caps) => caps,
            None => Self::capabilities(&session).await?,
        };
        let installation_id = caps.installation_id.clone().unwrap_or_default();
        let mut c = Self {
            session,
            backend,
            relay,
            sink,
            env,
            args,
            caps,
            installation_id,
            attempt_id: String::new(),
            session_id: String::new(),
            plan: PlaybackPlan::default(),
            stream_url: String::new(),
            relayed: false,
            loaded_at: Instant::now(),
            state: PlayerState::default(),
            sequence: 0,
            last_progress: None,
            last_source_position: 0.0,
            seek_target: None,
            seek_when_loaded: None,
            tracks_applied: false,
            subtitle_choice: None,
            resume_after_switch: false,
            sync_check: None,
            sidecars: Vec::new(),
            sidecar_due: None,
            sub_tap: SubTap::new(),
            sub_tap_for: String::new(),
            tapped: None,
            sub_files: SubFiles::default(),
            sidecars_prefetched: false,
            gapless_restore: None,
            kept_estimate: None,
            adoption: 0,
            cause: "start",
            stop_id: None,
            stopped: false,
            server_ended: false,
            reloads: 0,
            renegotiations: 0,
            outage: None,
            waits: false,
            steady_since: None,
            retry_at: None,
            started_reported: false,
            has_played: false,
            spare_used: None,
            before,
            progress_inflight: None,
            progress_due: false,
        };
        // `pause` is global in mpv and keep-open pauses at EOF: a reused core would start the next file paused while
        // the state machine (and the UI) believe it plays.
        if let Err(e) = c.backend.set_pause(false) {
            tracing::warn!(error = %e, "could not clear pause before loading");
        }
        // Volume and mute are global in mpv too, and only changes are reported: a reused core's values are read here, or
        // the UI would show 100 and unmuted.
        if let Some(v) = c.backend.get_property("volume").and_then(|v| v.parse().ok()) {
            c.state.volume = v;
        }
        c.state.muted = c.backend.get_property("mute").as_deref() == Some("yes");
        // The viewer's adjustments are global in mpv as well: an unrelated title starts without them.
        let kept = if c.args.keep_adjustments { &[] } else { ADJUSTMENTS };
        let reset = kept.iter().chain(&[("sub-delay", "0")]);
        for (name, value) in c
            .sink
            .user_conf()
            .over(reset.map(|(k, v)| ((*k).into(), (*v).into())).collect())
        {
            c.set(&name, &value);
        }
        let start = c.args.start_seconds;
        c.negotiate(start).await?;
        Ok(c)
    }

    async fn capabilities(session: &Session) -> Result<PlaybackCapabilities, ControllerError> {
        let caps = session.playback_capabilities().await?;
        if !caps.usable() {
            return Err(ControllerError::Unsupported(format!(
                "state {}, allowed {}, protocols {:?}, installation id {}",
                caps.state,
                caps.allowed,
                caps.protocol_versions,
                caps.installation_id.is_some()
            )));
        }
        Ok(caps)
    }

    /// The bandwidth members every request of this playback carries: the viewer's cap, `learned_limit: ignore` in
    /// `never` mode, and on Auto the kept step-down estimate.
    fn bandwidth(&self, features: &[String]) -> BandwidthFields {
        BandwidthFields {
            cap_kbps: self.args.cap_kbps,
            estimate_kbps: if self.args.quality == "auto" {
                self.kept_estimate
            } else {
                None
            },
            learned_limit: self.args.ignore_learned_limit.then(|| "ignore".to_owned()),
            ..BandwidthFields::default()
        }
        .for_features(features)
    }

    fn start_body(&self, start_seconds: f64) -> PlaybackStartBody {
        let client_features = client_features(&self.caps);
        PlaybackStartBody {
            installation_id: self.installation_id.clone(),
            protocol_version: PROTOCOL_VERSION,
            bandwidth: self.bandwidth(&client_features),
            client_features,
            file_id: self.args.file_id.clone(),
            profile_id: self.args.profile_id.clone(),
            playback_attempt_id: self.attempt_id.clone(),
            quality_preference: self.args.quality.clone(),
            subtitle_fidelity_preference: "preserve".into(),
            client_capabilities: client_capabilities(&self.env.hardware),
            client_playback_context: playback_context(&self.env.app_version, &self.env.os_version, &self.env.output),
            start_position: Some(start_seconds.max(0.0)),
            audio_track_index: self.args.audio_index.map(i64::from),
            subtitle_track_index: self.args.subtitle_index,
            // The user picked this version; never switch it behind their back (`fixed_media_file_v1`).
            allow_alternate_versions: Some(false),
            progress_persistence: self.args.client_progress.then(|| "client".to_owned()),
        }
    }

    /// Ask the server to start playing. When the viewer stops before it answered (this future is dropped), the
    /// session it then opens is ended again.
    async fn start_playback(&self, start_seconds: f64) -> Result<PlaybackDecision, ApiError> {
        let session = Arc::clone(&self.session);
        let body = self.start_body(start_seconds);
        let (tx, rx) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            let answer = session.start_playback(&body).await;
            if let Err(Ok(unwanted)) = tx.send(answer)
                && let Some((id, _)) = unwanted.playable()
            {
                tracing::info!("playback was stopped before it started; ending its session");
                let stop = PlaybackStopBody {
                    installation_id: body.installation_id.clone(),
                    stop_id: mint_id(),
                    sequence: None,
                    position: None,
                    is_paused: None,
                };
                deliver_stop(Arc::clone(&session), id.to_owned(), stop).await;
            }
        });
        rx.await
            .unwrap_or_else(|_| Err(ApiError::Internal("the start request was lost".into())))
    }

    /// Start a new attempt at `start_seconds` and load it.
    async fn negotiate(&mut self, start_seconds: f64) -> Result<(), ControllerError> {
        self.attempt_id = mint_id();
        // An answer for the old session says nothing about the new one (a late 404 would end it).
        if let Some(h) = self.progress_inflight.take() {
            h.abort();
        }
        // A new attempt discards the kept estimate (the server's learned limit, if any, still applies).
        self.kept_estimate = None;
        let decision = match self.start_playback(start_seconds).await {
            Err(e) if e.problem_id() == Some("installation_changed") => {
                tracing::warn!("installation changed; refreshing playback capabilities");
                self.caps = Self::capabilities(&self.session).await?;
                self.installation_id = self.caps.installation_id.clone().unwrap_or_default();
                self.attempt_id = mint_id();
                self.start_playback(start_seconds).await?
            }
            other => other?,
        };
        let Some((session_id, plan)) = decision.playable() else {
            let why = decision
                .terminal
                .as_ref()
                .map(|t| format!("{}: {}", t.reason, t.message))
                .unwrap_or_else(|| decision.outcome.clone());
            return Err(ControllerError::NotPlayable(why));
        };
        self.session_id = session_id.to_owned();
        self.plan = plan.clone();
        self.sequence = 0;
        self.stop_id = None;
        self.started_reported = false;
        self.has_played = false;
        self.last_progress = None;
        self.progress_due = false;
        self.stopped = false;
        self.server_ended = false;
        self.reloads = 0;
        // Until mpv reports playback, the position to resume from (and to report) is the requested start.
        self.last_source_position = start_seconds.max(0.0);
        if let Err(e) = self.load_plan() {
            if !self.server_ended && !self.session_id.is_empty() {
                let stop = PlaybackStopBody {
                    installation_id: self.installation_id.clone(),
                    stop_id: self.stop_id.get_or_insert_with(mint_id).clone(),
                    sequence: None,
                    position: None,
                    is_paused: None,
                };
                self.server_ended = true;
                tokio::spawn(deliver_stop(Arc::clone(&self.session), self.session_id.clone(), stop));
            }
            return Err(e);
        }
        Ok(())
    }

    /// Display and audio output for this source, decided before the first frame (HDR switched on, refresh set,
    /// tone-mapping target and audio options in place before `loadfile`).
    fn apply_output(&mut self) {
        let sink = Arc::clone(&self.sink);
        let source = self.plan.delivered();
        let options = super::output::run_blocking(move || sink.before_load(&source));
        for (name, value) in options {
            // The viewer's subtitle size holds for the whole playback; only a new one starts with the setting.
            if name == "sub-scale" && self.cause != "start" {
                continue;
            }
            if let Err(e) = self.backend.set_property(&name, &value) {
                tracing::warn!(option = %name, error = %e, "output option not applied");
            }
        }
    }

    /// The negotiated source (stats overlay: dynamic range, Dolby Vision profile).
    pub fn source(&self) -> &PlaybackSource {
        &self.plan.source
    }

    /// Resolve the stream URL (relay for the server origin, direct otherwise) and hand it to mpv.
    /// The log shows the plan URL's path and query *names* only (evidence of direct play without signatures).
    fn load_plan(&mut self) -> Result<(), ControllerError> {
        // This load is the retry too, when one was waiting; a playback already given up still stops.
        if self.reloads != u32::MAX {
            self.retry_at = None;
        }
        let server_url = self.plan.stream.url.clone();
        if self.sub_tap_for != server_url {
            self.sub_tap = SubTap::new();
            self.sub_tap_for.clone_from(&server_url);
        }
        let (url, relayed) = self.register(&server_url, true)?;
        if !self.plan.stream.headers.is_empty() {
            // Upstream always sends an empty map today (plan_v3.go@6791aac); nothing else would forward them.
            tracing::warn!(count = self.plan.stream.headers.len(), "plan stream headers ignored");
        }
        self.stream_url = url;
        self.relayed = relayed;
        self.subtitle_choice = None;
        self.sidecars_prefetched = false;
        self.adoption += 1;
        let info = self.plan_info(relayed);
        tracing::info!(
            session = %self.session_id,
            delivery = %info.delivery,
            reason = %info.decision_reason,
            direct_play = info.direct_play,
            quality = %info.quality_preference,
            active_quality = ?info.active_quality,
            delivered_kbps = ?info.delivered_kbps,
            cause = info.cause,
            relayed,
            stream = %url_shape(&server_url),
            "playback plan accepted"
        );
        let direct = info.direct_play;
        self.sink.notice(Notice::Plan(Box::new(info)));
        if relayed && direct {
            self.relay.open_ahead(&self.stream_url);
        }
        self.apply_output();
        self.load_stream(self.plan.timeline.player_start_seconds)
    }

    /// Load the stream into mpv; the tracks and added subtitle files of the previous load are gone.
    fn load_stream(&mut self, start: f64) -> Result<(), ControllerError> {
        self.seek_target = None;
        self.seek_when_loaded = None;
        self.tracks_applied = false;
        self.sidecars.clear();
        self.sidecar_due = None;
        self.tapped = None;
        self.sync_check = None;
        // Held for an audio switch, or paused by `keep-open` at an early end: not the viewer's pause.
        if std::mem::take(&mut self.resume_after_switch) {
            self.set("pause", "no");
            self.state.paused = false;
        }
        // Paused while the server was asked: the host tells mpv at once, and mpv's report is dropped as the old stream's.
        if let Some(p) = self.backend.get_property("pause") {
            self.state.paused = p == "yes";
        }
        self.state.load_requested();
        self.loaded_at = Instant::now();
        // mpv numbers audio tracks 1.. in demux order, the server's `audio_tracks` order. Other plans carry one track.
        let aid = self.args.audio_index.filter(|_| self.plan.is_direct()).map(|i| i + 1);
        self.backend
            .load(&self.stream_url, Some(start), aid)
            .map_err(|e| ControllerError::Player(e.to_string()))
    }

    fn media_url(&self, raw: &str) -> Result<(String, bool), ControllerError> {
        self.register(raw, false)
    }

    /// [`Self::media_url`]; `tap` passes the responses through the subtitle collector (the playing stream).
    fn register(&self, raw: &str, tap: bool) -> Result<(String, bool), ControllerError> {
        match resolve_media_url(self.session.origin(), raw)? {
            MediaTarget::Server(u) => {
                let mut source: Arc<dyn MediaSource> = Arc::new(Arc::clone(&self.session));
                if tap {
                    source = Arc::new(Tapped {
                        inner: source,
                        tap: Arc::clone(&self.sub_tap),
                    });
                }
                Ok((self.relay.register(source, &u)?, true))
            }
            MediaTarget::Foreign(u) => Ok((u, false)),
        }
    }

    fn plan_info(&self, relayed: bool) -> PlanInfo {
        let p = &self.plan;
        PlanInfo {
            session_id: self.session_id.clone(),
            plan_id: p.plan_id.clone(),
            delivery: p.delivery.clone(),
            decision_reason: p.decision_reason.clone(),
            direct_play: p.is_direct(),
            relayed,
            protocol: p.stream.protocol.clone(),
            container: p.stream.container.clone(),
            video_codec: p.source.video_codec.clone(),
            audio_codec: p.source.audio_codec.clone(),
            dynamic_range: p.source.dynamic_range.clone(),
            degradation_warnings: p.degradation_warnings.iter().map(|w| w.code.clone()).collect(),
            subtitles: p.subtitle.inventory.clone(),
            selected_subtitle: p.selected_tracks.subtitle.as_ref().and_then(|t| {
                let item = |s: &&SubtitleInventoryItem| s.track_id == t.id || t.index == Some(s.combined_index);
                p.subtitle.inventory.iter().find(item).map(|s| s.track_id.clone())
            }),
            attempt_id: self.attempt_id.clone(),
            adoption: self.adoption,
            cause: self.cause.to_owned(),
            quality_preference: self.args.quality.clone(),
            active_quality: p.active_quality.clone(),
            available_qualities: p.available_qualities.clone(),
            source: p.source.clone(),
            delivered: p.delivered(),
            delivered_kbps: p.delivered_kbps(),
            bandwidth_limit: p.bandwidth_limit.clone(),
            transformations: p.transformations.iter().map(|t| t.name.clone()).collect(),
            warnings: p.degradation_warnings.clone(),
            cap_kbps: self.args.cap_kbps,
            buffering_feature: self.caps.has_feature(BUFFERING_QUALITY_FEATURE),
        }
    }

    pub fn state(&self) -> &PlayerState {
        &self.state
    }

    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    /// The stream a seek-preview handle may open (ADR-0009): the original file over the local relay, direct play
    /// only (a transcode's timeline is produced on demand and seeking it would start server work).
    pub fn preview_url(&self) -> Option<&str> {
        (self.plan.is_direct() && !self.stopped && !self.stream_url.is_empty()).then_some(self.stream_url.as_str())
    }

    /// Source-timeline position of the player right now.
    pub fn source_position(&self) -> f64 {
        // mpv reports 0 until the first frame of a load; the place it starts at is what counts.
        if !self.started_reported {
            return self.last_source_position;
        }
        self.plan.timeline.source_position(self.state.position)
    }

    /// Where a skip starts from: the place asked for last while mpv is still on its way there, so quick presses add up.
    pub fn skip_origin(&self) -> f64 {
        match self.seek_target {
            Some((target, asked)) if asked.elapsed() < SEEK_PENDING => target,
            _ => self.source_position(),
        }
    }

    /// Length of the title. mpv knows best for the original file; of a transcode it may only know the part that is
    /// encoded so far, so there the source's length counts when it is longer.
    pub fn source_duration(&self) -> Option<f64> {
        let known = |d: &f64| d.is_finite() && *d > 0.0;
        let source = self.plan.source.duration_seconds.filter(known);
        let mpv = self.state.duration.filter(known);
        match mpv.map(|d| self.plan.timeline.source_position(d)) {
            Some(d) if self.plan.is_direct() => Some(d),
            Some(d) => Some(source.map_or(d, |s| s.max(d))),
            None => source,
        }
    }

    pub fn is_finished(&self) -> bool {
        self.stopped
    }

    /// Feed one mpv event.
    pub async fn on_event(&mut self, ev: &MpvEvent) {
        if self.stopped {
            return;
        }
        self.drain_progress().await;
        if self.stopped {
            return;
        }
        self.add_due_sidecar().await;
        let before = self.state.clone();
        self.state.apply(ev);
        // Only positions mpv reported after the first frame of this load count (phase-6 review M1): right after a
        // (re)load the position is 0 until the seek to the start lands.
        if self.started_reported && matches!(self.state.phase, Phase::Playing | Phase::Paused) {
            // A jump on its way counts already: mpv may show the old place first.
            self.last_source_position = self.skip_origin();
        }
        match ev {
            MpvEvent::FileLoaded => {
                self.restore_gapless();
                self.apply_tracks().await;
                self.reloads_succeeded();
                if let Some(target) = self.seek_when_loaded.take()
                    && let Err(e) = self.seek(target).await
                {
                    tracing::warn!(error = %e, "the jump asked for while loading failed");
                }
            }
            MpvEvent::PlaybackRestart => {
                // Where mpv is; `source_position` answers with the target itself until the first frame.
                let here = self.plan.timeline.source_position(self.state.position);
                if self.seek_target.is_some_and(|(target, _)| (here - target).abs() < 0.5) {
                    self.seek_target = None;
                }
                // The new audio chain is set up by now: the switch no longer needs the open device kept.
                self.restore_gapless();
                if std::mem::take(&mut self.resume_after_switch) {
                    self.set("pause", "no");
                    let retries = self.sync_check.map_or(0, |c| c.retries);
                    self.sync_check = Some(SyncCheck {
                        retries,
                        ..SyncCheck::default()
                    });
                }
                // Playback runs: download the sidecar subtitles now, never while the stream starts.
                if !self.sidecars_prefetched {
                    self.sidecars_prefetched = true;
                    self.prefetch_sidecars();
                }
                // First frame of the load, or a seek finished.
                if !self.started_reported || before.phase == Phase::Seeking {
                    self.started_reported = true;
                    self.has_played = true;
                    self.last_source_position = self.skip_origin();
                    self.request_progress();
                    // The jump may have taken the spare connection.
                    self.spare_used = None;
                }
            }
            MpvEvent::Property { name, .. } if name == "pause" => {
                if before.paused != self.state.paused && self.started_reported {
                    self.request_progress();
                }
            }
            MpvEvent::EndFile {
                reason: EndReason::Error(e),
            } => {
                tracing::warn!(error = %e, "stream ended with an error");
                self.schedule_recovery(e, self.stream_unreachable());
            }
            MpvEvent::EndFile { reason: EndReason::Eof } => self.finish_eof().await,
            MpvEvent::Shutdown => {
                self.sink.notice(Notice::Error {
                    code: "player_shutdown".into(),
                    message: "The player stopped unexpectedly.".into(),
                    fatal: true,
                });
                self.stop().await;
            }
            _ => {}
        }
        if before.phase != Phase::Ended && self.state.phase == Phase::Ended {
            self.finish_eof().await;
        }
    }

    /// Whether the stream broke off because the server did not answer the relay's last request.
    fn stream_unreachable(&self) -> bool {
        self.relayed && self.relay.unreachable(&self.stream_url)
    }

    fn reloads_succeeded(&mut self) {
        if self.retry_at.is_none() && self.reloads > 0 {
            tracing::info!(reloads = self.reloads, "stream reconnected");
        }
    }

    /// Called about twice a second by the runner.
    pub async fn tick(&mut self, now: Instant) {
        if self.stopped {
            return;
        }
        self.drain_progress().await;
        if self.stopped {
            return;
        }
        self.add_due_sidecar().await;
        if let Some(at) = self.retry_at
            && now >= at
        {
            self.retry_at = None;
            self.recover().await;
            return;
        }
        self.forgive_drops(now);
        self.check_sync(now);
        self.refresh_tapped(now);
        self.keep_spare(now);
        let interval = match self.state.phase {
            // A jump can take longer than the 45 s after which the server gives a silent player up.
            Phase::Playing | Phase::Buffering | Phase::Seeking => PROGRESS_INTERVAL,
            Phase::Paused => PAUSED_HEARTBEAT,
            _ => return,
        };
        if self.started_reported && self.last_progress.is_none_or(|t| now.duration_since(t) >= interval) {
            self.request_progress();
        }
    }

    /// Keep a connection open beside the playing one: a jump outside the buffer then starts without a new handshake.
    fn keep_spare(&mut self, now: Instant) {
        if self.relayed
            && self.started_reported
            && self.state.phase == Phase::Playing
            && self.spare_used.is_none_or(|t| now.duration_since(t) >= SPARE_EVERY)
        {
            self.spare_used = Some(now);
            let session = Arc::clone(&self.session);
            tokio::spawn(async move { session.keep_media_connection().await });
        }
    }

    fn forgive_drops(&mut self, now: Instant) {
        let playing = matches!(self.state.phase, Phase::Playing | Phase::Paused) && self.retry_at.is_none();
        if !playing || (self.reloads == 0 && self.renegotiations == 0 && self.outage.is_none()) {
            self.steady_since = None;
        } else if now.duration_since(*self.steady_since.get_or_insert(now)) >= STEADY {
            tracing::info!("the stream is steady again; reconnect limits reset");
            self.reloads = 0;
            self.renegotiations = 0;
            self.outage = None;
            self.steady_since = None;
        }
    }

    /// Select the plan's subtitle track once mpv has the track list (the audio track is an option of the load).
    async fn apply_tracks(&mut self) {
        if self.tracks_applied {
            return;
        }
        self.tracks_applied = true;
        // The same stream again after a drop: what the viewer picked since it was planned.
        if let Some(choice) = self.subtitle_choice.clone() {
            if let Err(e) = self.show_subtitle(&choice, Duration::ZERO).await {
                tracing::warn!(error = %e, "the chosen subtitle could not be selected again");
                self.set("sid", "no");
            }
            return;
        }
        let sub = self.plan.subtitle.clone();
        match (&sub.mode[..], &sub.embedded, &sub.artifact) {
            (_, Some(e), _) if sub.mode != "off" && sub.mode != "burn_in" => match self.mpv_sub_id(e.stream_index) {
                Some(sid) => self.set("sid", &sid),
                None => {
                    tracing::warn!(
                        stream_index = e.stream_index,
                        "embedded subtitle not in the mpv track list"
                    );
                    // Never leave mpv's own pick (a default-flagged track in any language) on screen.
                    self.set("sid", "no");
                }
            },
            (_, _, Some(a)) if sub.mode != "off" && sub.mode != "burn_in" => {
                if let Err(e) = self.add_sidecar(&a.url.clone(), Duration::ZERO).await {
                    tracing::warn!(error = %e, "subtitle sidecar could not be added");
                }
            }
            // Burned in (or off): never show a second copy.
            _ => self.set("sid", "no"),
        }
    }

    fn set(&self, name: &str, value: &str) {
        if let Err(e) = self.backend.set_property(name, value) {
            tracing::warn!(name, error = %e, "mpv property not applied");
        }
    }

    /// mpv's `sid` for the subtitle track whose FFmpeg stream index is `stream_index`.
    fn mpv_sub_id(&self, stream_index: i64) -> Option<String> {
        let count: usize = self.backend.get_property("track-list/count")?.parse().ok()?;
        (0..count).find_map(|n| {
            let get = |k: &str| self.backend.get_property(&format!("track-list/{n}/{k}"));
            (get("type").as_deref() == Some("sub") && get("ff-index").as_deref() == Some(&stream_index.to_string()))
                .then(|| get("id"))
                .flatten()
        })
    }

    /// Whether mpv subtitle track `sid` is a picture format (Blu-ray PGS, DVD, DVB).
    fn sub_is_picture(&self, sid: &str) -> bool {
        self.sub_field(sid, "codec")
            .is_some_and(|c| matches!(c.as_str(), "hdmv_pgs_subtitle" | "dvd_subtitle" | "dvb_subtitle"))
    }

    /// Start downloading the plan's separate subtitle files (external and downloaded ones), so selecting one later only
    /// parses it. Embedded tracks are never fetched ahead: the server extracts each one from the whole file, which on
    /// a large remux competes with the video stream (0.4.3 regression). mpv selects those inside the stream instead.
    fn prefetch_sidecars(&mut self) {
        let raws: Vec<String> = self
            .plan
            .subtitle
            .inventory
            .iter()
            .filter(|t| t.source != "embedded")
            .filter_map(|t| t.url.clone())
            .take(SIDECAR_AHEAD)
            .collect();
        for raw in raws {
            let Ok((url, _)) = self.media_url(&raw) else { continue };
            let cell = self.sub_files.cell(&raw);
            if cell.initialized() {
                continue;
            }
            tokio::spawn(async move {
                cell.get_or_init(|| download_subtitle(url)).await;
            });
        }
    }

    /// Show the sidecar subtitle at `raw` (a server URL): from memory when it was downloaded ahead, so mpv only parses
    /// it; a track added before is selected again instead of stacking another copy.
    /// Waits up to `wait` for a download still running. Zero at startup: the file is added when it is there
    /// ([`Self::add_due_sidecar`]), because mpv returns from `sub-add` only once it has opened the file, and the first
    /// frame and every command would wait for that.
    async fn add_sidecar(&mut self, raw: &str, wait: Duration) -> Result<(), ControllerError> {
        if let Some((_, sid)) = self.sidecars.iter().find(|(r, _)| r == raw) {
            let sid = sid.clone();
            self.set("sid", &sid);
            return Ok(());
        }
        let (url, _) = self.media_url(raw)?;
        let cell = self.sub_files.cell(raw);
        let fetch = url.clone();
        // Normally done long before; a download still running is waited for briefly, then mpv reads the URL itself.
        let file = match cell.get() {
            Some(done) => done.clone(),
            None if wait.is_zero() => {
                self.set("sid", "no");
                self.sidecar_due = Some(raw.to_owned());
                tokio::spawn(async move {
                    cell.get_or_init(|| download_subtitle(fetch)).await;
                });
                return Ok(());
            }
            None => tokio::time::timeout(wait, cell.get_or_init(|| download_subtitle(fetch)))
                .await
                .ok()
                .cloned()
                .flatten(),
        };
        let target = match &file {
            Some(bytes) => format!("hex://{}", hex(bytes)),
            None => url,
        };
        self.backend
            .command(&["sub-add", &target, "select"])
            .map_err(|e| ControllerError::Player(e.to_string()))?;
        if let Some(sid) = self.backend.get_property("sid").filter(|s| s != "no") {
            self.sidecars.push((raw.to_owned(), sid));
        }
        Ok(())
    }

    async fn add_due_sidecar(&mut self) {
        let ready = |raw: &String| self.sub_files.cell(raw).initialized();
        if self.sidecar_due.as_ref().is_some_and(ready)
            && let Some(raw) = self.sidecar_due.take()
            && let Err(e) = self.add_sidecar(&raw, Duration::ZERO).await
        {
            tracing::warn!(error = %e, "subtitle sidecar could not be added");
        }
    }

    /// UI subtitle menu. Direct play switches in mpv; a remux/transcode only carries the negotiated tracks, so the
    /// server re-plans with `track_change` (phase-6 review M3, `silo-api.md` §8).
    pub async fn select_subtitle(&mut self, choice: &SubtitleChoice) -> Result<(), ControllerError> {
        if !self.plan.is_direct() {
            let subtitle = self.subtitle_identity(choice)?;
            let audio = self.plan.selected_tracks.audio.clone();
            return self.track_change(SelectedTracks { audio, subtitle }).await;
        }
        self.show_subtitle(choice, SIDECAR_WAIT).await?;
        // Later plans and attempts ask for this one.
        if let Ok(identity) = self.subtitle_identity(choice) {
            self.args.subtitle_index = identity.as_ref().and_then(|t| t.index);
            self.plan.selected_tracks.subtitle = identity;
        }
        self.subtitle_choice = Some(choice.clone());
        Ok(())
    }

    /// Select `choice` in mpv (direct play).
    async fn show_subtitle(&mut self, choice: &SubtitleChoice, wait: Duration) -> Result<(), ControllerError> {
        self.sidecar_due = None;
        match choice {
            SubtitleChoice::Off => {
                self.set("sid", "no");
                self.drop_tapped();
            }
            SubtitleChoice::Embedded { stream_index } => {
                if self.tapped.as_ref().is_some_and(|t| t.stream_index == *stream_index) {
                    return Ok(());
                }
                let sid = self
                    .mpv_sub_id(*stream_index)
                    .ok_or_else(|| ControllerError::Player("subtitle track not in this stream".into()))?;
                // A text track whose lines passed through the relay: shown from them, with no refill and no seek.
                let number = self.sub_field(&sid, "src-id").and_then(|n| n.parse::<u64>().ok());
                if number.is_some_and(|n| self.show_tapped(*stream_index, n)) {
                    return Ok(());
                }
                tracing::info!(
                    stream_index,
                    "embedded subtitle selected in the player (its lines were not collected)"
                );
                // Re-selecting the current track would make mpv refill it from the stream for nothing.
                if self.backend.get_property("sid").as_deref() != Some(sid.as_str()) {
                    self.set("sid", &sid);
                    // mpv's own refresh for a newly selected stream drops the whole read-ahead, re-reads from 11 s
                    // back and then waits for a 3 s buffer, so on a network stream a text line shows late. Seeking to
                    // the current position restarts every stream from the index instead (Matroska subtitle preroll
                    // finds the text line already on screen), without that wait. Picture subtitles (PGS, DVD, DVB)
                    // carry no duration, so that preroll skips the picture on screen and nothing shows until the next
                    // line; mpv's refresh shows it in about a second.
                    if !self.sub_is_picture(&sid) {
                        self.seek_in_place();
                    }
                }
                self.drop_tapped();
            }
            SubtitleChoice::External { track_id } => {
                let url = self
                    .plan
                    .subtitle
                    .inventory
                    .iter()
                    .find(|t| &t.track_id == track_id)
                    .and_then(|t| t.url.clone())
                    .ok_or_else(|| ControllerError::Player("no such subtitle".into()))?;
                self.add_sidecar(&url, wait).await?;
                self.drop_tapped();
            }
        }
        Ok(())
    }

    /// mpv's playback position in ms.
    fn position_ms(&self) -> Option<i64> {
        let p: f64 = self.backend.get_property("time-pos")?.parse().ok()?;
        p.is_finite().then_some((p * 1000.0) as i64)
    }

    /// Field `key` of mpv subtitle track `sid` in the track list.
    fn sub_field(&self, sid: &str, key: &str) -> Option<String> {
        let count: usize = self.backend.get_property("track-list/count")?.parse().ok()?;
        (0..count).find_map(|n| {
            let get = |k: &str| self.backend.get_property(&format!("track-list/{n}/{k}"));
            (get("type").as_deref() == Some("sub") && get("id").as_deref() == Some(sid))
                .then(|| get(key))
                .flatten()
        })
    }

    /// Show embedded text track `number` (Matroska track number) from the lines collected so far, when the stream
    /// around the playback position was read. Replaces an earlier collected track.
    fn show_tapped(&mut self, stream_index: i64, number: u64) -> bool {
        let Some(at) = self.position_ms() else { return false };
        let Some(file) = self.sub_tap.file(number, at) else {
            return false;
        };
        if let Err(e) = self
            .backend
            .command(&["sub-add", &format!("hex://{}", hex(&file.bytes)), "select"])
        {
            tracing::warn!(error = %e, "collected subtitle could not be added");
            return false;
        }
        let Some(sid) = self.backend.get_property("sid").filter(|s| s != "no") else {
            return false;
        };
        let first = self.tapped.is_none();
        self.drop_tapped();
        if first {
            tracing::info!(
                stream_index,
                bytes = file.bytes.len(),
                read_until = file.until_ms / 1000,
                "embedded subtitle shown from the collected lines"
            );
        }
        self.tapped = Some(TappedSub {
            stream_index,
            number,
            sid,
            generation: file.generation,
            from_ms: file.from_ms,
            until_ms: file.until_ms,
            at: Instant::now(),
            lost: None,
        });
        true
    }

    /// Remove the collected track from mpv (another subtitle was chosen).
    fn drop_tapped(&mut self) {
        if let Some(t) = self.tapped.take()
            && let Err(e) = self.backend.command(&["sub-remove", &t.sid])
        {
            tracing::debug!(error = %e, "collected subtitle track already gone");
        }
    }

    /// Keep a collected track ahead of playback: hand mpv the lines read since, once playback comes within
    /// [`TAP_LEAD_MS`] of the end of what it has or leaves it (a seek), at most every [`TAP_REFRESH_GAP`].
    fn refresh_tapped(&mut self, now: Instant) {
        let position = self.position_ms();
        let Some(t) = &mut self.tapped else { return };
        if now.duration_since(t.at) < TAP_REFRESH_GAP
            || !matches!(self.state.phase, Phase::Playing | Phase::Paused | Phase::Buffering)
        {
            return;
        }
        let Some(at) = position else { return };
        if at >= t.from_ms && at.saturating_add(TAP_LEAD_MS) <= t.until_ms {
            t.lost = None;
            return;
        }
        let Some((generation, from, until)) = self.sub_tap.coverage(t.number, at) else {
            // Nothing collected here (the reader lost its place after a seek): mpv's own track takes over for good.
            if self.state.phase == Phase::Playing && now.duration_since(*t.lost.get_or_insert(now)) >= TAP_LOST {
                let stream_index = t.stream_index;
                if let Some(sid) = self.mpv_sub_id(stream_index) {
                    tracing::info!(
                        stream_index,
                        "collected subtitle lines ran out; using the player's own track"
                    );
                    self.set("sid", &sid);
                    self.drop_tapped();
                }
            }
            return;
        };
        let (stream_index, number, unchanged) = (t.stream_index, t.number, generation == t.generation);
        if unchanged {
            // No new lines: mpv already has everything; only the covered span grew.
            if let Some(t) = self.tapped.as_mut() {
                (t.from_ms, t.until_ms, t.at, t.lost) = (from, until, now, None);
            }
            return;
        }
        self.show_tapped(stream_index, number);
    }

    /// A subtitle was added on the server (a download, a translation): ask for the plan again with the same tracks, so
    /// the inventory lists it (`silo-server/docs/subtitles-api.md@749db96a`, "Announcing an added subtitle"). Direct
    /// play keeps the running stream when the new plan streams the same file; anything else loads the new plan.
    pub async fn refresh_subtitles(&mut self) -> Result<Vec<SubtitleInventoryItem>, ControllerError> {
        let position = self.source_position();
        let body = self.replan_body("track_change", position);
        let decision = self.session.replan_playback(&self.session_id, &body).await?;
        let Some((_, plan)) = decision.playable() else {
            return Err(ControllerError::NotPlayable(decision.outcome));
        };
        if self.plan.is_direct() && plan.is_direct() && plan.stream.url == self.plan.stream.url {
            self.plan = plan.clone();
            tracing::info!(
                subtitles = self.plan.subtitle.inventory.len(),
                "subtitle list refreshed"
            );
            self.sink.notice(Notice::Plan(Box::new(self.plan_info(self.relayed))));
            return Ok(self.plan.subtitle.inventory.clone());
        }
        tracing::info!(
            position = format!("{position:.1}"),
            "subtitle list refreshed; reloading"
        );
        self.cause = "track_change";
        self.plan = plan.clone();
        self.args.subtitle_index = self.plan.selected_tracks.subtitle.as_ref().and_then(|t| t.index);
        self.last_source_position = position.max(0.0);
        self.started_reported = false;
        self.load_plan()?;
        Ok(self.plan.subtitle.inventory.clone())
    }

    /// UI audio menu: direct play carries every track of the original file, so mpv switches locally; other plans
    /// re-plan with `track_change` (phase-6 review M3).
    pub async fn select_audio(&mut self, index: u32) -> Result<(), ControllerError> {
        if !self.plan.is_direct() {
            let current = self.plan.selected_tracks.audio.clone();
            let audio = Some(TrackIdentity {
                // Keep the server's id only when it names the same ordinal; an empty id selects by index.
                id: current
                    .filter(|t| t.index == Some(i64::from(index)))
                    .map(|t| t.id)
                    .unwrap_or_default(),
                index: Some(i64::from(index)),
            });
            let subtitle = self.plan.selected_tracks.subtitle.clone();
            // Before the load: the new plan may be direct play.
            let (old, plan) = (self.args.audio_index.replace(index), self.plan.plan_id.clone());
            let changed = self.track_change(SelectedTracks { audio, subtitle }).await;
            if changed.is_err() && self.plan.plan_id == plan {
                self.args.audio_index = old;
            }
            return changed;
        }
        let aid = (index + 1).to_string();
        if self.args.audio_index == Some(index) && self.backend.get_property("aid").as_deref() == Some(aid.as_str()) {
            return Ok(());
        }
        self.args.audio_index = Some(index);
        self.plan.selected_tracks.audio = Some(TrackIdentity {
            id: String::new(),
            index: Some(i64::from(index)),
        });
        self.sync_check = None;
        if self.keep_audio_output(&aid) {
            let current = self.backend.get_property("gapless-audio");
            let owned = self.sink.user_conf().owned.contains_key("gapless-audio");
            if !owned && current.as_deref() != Some("yes") {
                self.set("gapless-audio", "yes");
                self.gapless_restore = Some(current.unwrap_or_else(|| "weak".into()));
            }
        }
        self.resync_audio(Some(&aid));
        tracing::info!(index, "audio track switched in the player");
        Ok(())
    }

    /// A new audio track on a network stream makes mpv refill only that track while video runs on; audio then
    /// joins late and display-resample pulls it back with up to 12.5 % faster audio (heard as a speed-up), or it
    /// stays silent on slow sources. Instead: hold playback, (switch,) seek exactly to the same position so both
    /// streams preroll from one point, and resume when that seek lands (`PlaybackRestart`).
    fn resync_audio(&mut self, aid: Option<&str>) {
        let pos = self
            .backend
            .get_property("time-pos")
            .and_then(|p| p.parse::<f64>().ok());
        let was_playing = self.backend.get_property("pause").as_deref() == Some("no");
        if was_playing && pos.is_some() {
            self.set("pause", "yes");
        }
        if let Some(aid) = aid {
            self.set("aid", aid);
        }
        match pos.map(|p| self.backend.seek_absolute(p)) {
            Some(Ok(())) => self.resume_after_switch |= was_playing,
            Some(Err(e)) => {
                tracing::warn!(error = %e, "resync after the audio switch failed");
                if was_playing {
                    self.set("pause", "no");
                }
            }
            None => {}
        }
    }

    /// Re-seek to the current position (precise), for track changes mpv would otherwise refill slowly.
    fn seek_in_place(&self) {
        if !matches!(self.state.phase, Phase::Playing | Phase::Paused | Phase::Buffering) {
            return;
        }
        let Some(pos) = self
            .backend
            .get_property("time-pos")
            .and_then(|p| p.parse::<f64>().ok())
        else {
            return;
        };
        if let Err(e) = self.backend.seek_absolute(pos) {
            tracing::warn!(error = %e, "seek after the track switch failed");
        }
    }

    /// Whether the audio device already open can carry track `aid` as well as a new one would. With mpv's default
    /// (`gapless-audio=weak`) a track with another channel layout closes and reopens the Windows audio device: up to
    /// seconds of WASAPI setup, and a fresh stream that HDMI sinks and some drivers start late, heard as a gap after
    /// the picture is already moving. Keeping the device is lossless when the track has no more channels than the
    /// device was opened with, or when the device is already as wide as the Windows speaker setup (shared mode mixes
    /// everything down to that anyway). Bitstream passthrough and exclusive mode keep mpv's behaviour.
    fn keep_audio_output(&self, aid: &str) -> bool {
        let get = |k: &str| self.backend.get_property(k);
        let num = |k: &str| get(k).and_then(|v| v.parse::<u32>().ok());
        if get("audio-out-params/format").is_none_or(|f| f.starts_with("spdif")) {
            return false;
        }
        let Some(open) = num("audio-out-params/channel-count") else {
            return false;
        };
        let wanted = (0..num("track-list/count").unwrap_or(0)).find_map(|n| {
            let field = |k: &str| format!("track-list/{n}/{k}");
            (get(&field("type")).as_deref() == Some("audio") && get(&field("id")).as_deref() == Some(aid))
                .then(|| num(&field("demux-channel-count")))
                .flatten()
        });
        let Some(wanted) = wanted else { return false };
        if wanted <= open {
            return true;
        }
        get("audio-exclusive").as_deref() != Some("yes")
            && self
                .env
                .audio_mix_channels
                .and_then(|mix| mix(&get("audio-device").unwrap_or_default()))
                .is_some_and(|mix| open >= mix)
    }

    fn restore_gapless(&mut self) {
        if let Some(v) = self.gapless_restore.take() {
            self.set("gapless-audio", &v);
        }
    }

    /// Sync watchdog after an audio switch (see `sync_check`): two out-of-sync samples in a row (about a second)
    /// trigger another exact resync, at most `SYNC_CHECK_RETRIES` times within `SYNC_CHECK_WINDOW`.
    fn check_sync(&mut self, now: Instant) {
        let Some(mut c) = self.sync_check else { return };
        // The first tick after the resume only arms the window: audio needs a moment to start.
        let Some(until) = c.until else {
            c.until = Some(now + SYNC_CHECK_WINDOW);
            self.sync_check = Some(c);
            return;
        };
        if now >= until || self.resume_after_switch {
            self.sync_check = if now >= until { None } else { Some(c) };
            return;
        }
        if self.state.phase != Phase::Playing {
            self.sync_check = Some(c);
            return;
        }
        let num = |k: &str| self.backend.get_property(k).and_then(|v| v.parse::<f64>().ok());
        let audio_on = self
            .backend
            .get_property("aid")
            .is_some_and(|a| a != "no" && a != "false");
        if !audio_on {
            self.sync_check = None;
            return;
        }
        let off = match (num("time-pos"), num("audio-pts"), num("avsync")) {
            (Some(v), Some(a), sync) => (v - a).abs().max(sync.unwrap_or(0.0).abs()) > SYNC_TOLERANCE,
            // Playing with an audio track selected but no audio clock: audio never started.
            _ => true,
        };
        c.bad = if off { c.bad + 1 } else { 0 };
        if c.bad >= 2 {
            if c.retries >= SYNC_CHECK_RETRIES {
                tracing::warn!("audio still out of sync after resyncs; leaving it to the player");
                self.sync_check = None;
                return;
            }
            c.retries += 1;
            c.bad = 0;
            c.until = Some(now + SYNC_CHECK_WINDOW);
            tracing::warn!(attempt = c.retries, "audio out of sync after a track switch; resyncing");
            self.sync_check = Some(c);
            self.resync_audio(None);
            return;
        }
        self.sync_check = Some(c);
    }

    /// The protocol identity of a subtitle menu choice, from the plan's inventory (`None` = off).
    fn subtitle_identity(&self, choice: &SubtitleChoice) -> Result<Option<TrackIdentity>, ControllerError> {
        let inventory = &self.plan.subtitle.inventory;
        let item = match choice {
            SubtitleChoice::Off => return Ok(None),
            SubtitleChoice::Embedded { stream_index } => {
                inventory.iter().find(|t| t.stream_index == Some(*stream_index))
            }
            SubtitleChoice::External { track_id } => inventory.iter().find(|t| &t.track_id == track_id),
        };
        let item = item.ok_or_else(|| ControllerError::Player("no such subtitle".into()))?;
        Ok(Some(TrackIdentity {
            id: item.track_id.clone(),
            index: Some(item.combined_index),
        }))
    }

    /// Ask the server for a plan with other tracks and load it at the current position.
    async fn track_change(&mut self, selected: SelectedTracks) -> Result<(), ControllerError> {
        let position = self.source_position();
        let mut body = self.replan_body("track_change", position);
        body.selected_tracks = selected;
        let decision = self.session.replan_playback(&self.session_id, &body).await?;
        let Some((_, plan)) = decision.playable() else {
            return Err(ControllerError::NotPlayable(decision.outcome));
        };
        tracing::info!(
            position = format!("{position:.1}"),
            "tracks changed on the server; reloading"
        );
        self.cause = "track_change";
        self.plan = plan.clone();
        self.args.subtitle_index = self.plan.selected_tracks.subtitle.as_ref().and_then(|t| t.index);
        self.last_source_position = position.max(0.0);
        self.started_reported = false;
        self.load_plan()
    }

    /// Seek to a source-timeline position.
    pub async fn seek(&mut self, source_seconds: f64) -> Result<(), ControllerError> {
        let t = &self.plan.timeline;
        if t.can_seek_to(source_seconds) {
            let target = t.player_position(source_seconds);
            if self.retry_at.is_some() {
                // Nothing is loaded to seek in; the coming reload starts there.
                self.started_reported = false;
            } else if self.state.phase == Phase::Loading {
                self.seek_when_loaded = Some(source_seconds);
            } else {
                self.backend
                    .seek_absolute(target)
                    .map_err(|e| ControllerError::Player(e.to_string()))?;
            }
            self.last_source_position = source_seconds.max(0.0);
            self.seek_target = Some((self.last_source_position, Instant::now()));
            return Ok(());
        }
        // Outside the seek window (transcodes): ask the server to re-anchor and reload there.
        let body = self.replan_body("seek_reanchor", source_seconds);
        let answer = match self.retry_at {
            Some(_) => None,
            None => Some(self.session.replan_playback(&self.session_id, &body).await),
        };
        let decision = match answer {
            Some(Err(e)) if self.state.phase != Phase::Loading || !unreachable(&e) => return Err(e.into()),
            Some(Ok(decision)) => decision,
            // Reconnecting, and this plan cannot start there: the coming retry asks for a new one that does. A load on
            // its way that works out after all asks again.
            _ => {
                self.seek_when_loaded = Some(source_seconds);
                self.started_reported = false;
                self.last_source_position = source_seconds.max(0.0);
                self.reloads = self.reloads.max(RELOADS_PER_SESSION);
                return Ok(());
            }
        };
        let Some((_, plan)) = decision.playable() else {
            return Err(ControllerError::NotPlayable(decision.outcome));
        };
        self.cause = "seek_reanchor";
        self.plan = plan.clone();
        self.last_source_position = source_seconds.max(0.0);
        self.started_reported = false;
        self.load_plan()
    }

    /// A quality pick, a lowering after buffering or a restore: replan with `quality_change` and load the new plan.
    /// The pick holds for the rest of this playback (recoveries and later replans ask for it too).
    pub async fn change_quality(&mut self, req: QualityRequest) -> Result<(), ControllerError> {
        let quality = req.quality.trim().to_ascii_lowercase();
        let ok = !quality.is_empty()
            && quality.len() <= 40
            && quality.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
        if !ok {
            return Err(ControllerError::NotPlayable("invalid quality".into()));
        }
        let position = self.source_position();
        let mut body = self.replan_body("quality_change", position);
        body.quality_preference.clone_from(&quality);
        let lowering = req.estimate_source.as_deref() == Some("observed_rebuffer") && req.estimate_kbps.is_some();
        body.bandwidth = BandwidthFields {
            cap_kbps: self.args.cap_kbps,
            estimate_kbps: req.estimate_kbps,
            estimate_source: req.estimate_source.clone(),
            observed_kbps: req.observed_kbps,
            learned_limit: if req.clear_learned_limit {
                Some("clear".into())
            } else {
                self.args.ignore_learned_limit.then(|| "ignore".to_owned())
            },
        }
        .for_features(&body.client_features);
        // A lowering's estimate is kept from the moment it is sent; a pick or a restore discards it once its plan is
        // adopted, and changes nothing when it is refused.
        if lowering {
            self.kept_estimate = req.estimate_kbps;
        }
        let decision = self.session.replan_playback(&self.session_id, &body).await?;
        let Some((_, plan)) = decision.playable() else {
            return Err(ControllerError::NotPlayable(decision.outcome));
        };
        if !lowering {
            self.kept_estimate = None;
        }
        tracing::info!(
            position = format!("{position:.1}"),
            quality = %quality,
            estimate = ?body.bandwidth.estimate_kbps,
            source = ?body.bandwidth.estimate_source,
            clear = req.clear_learned_limit,
            "quality changed on the server; reloading"
        );
        self.args.quality = quality;
        self.cause = "quality_change";
        self.plan = plan.clone();
        self.last_source_position = position.max(0.0);
        self.started_reported = false;
        self.load_plan()
    }

    /// Tests: the seek-reanchor replan a seek outside the window sends.
    #[cfg(test)]
    async fn seek_reanchor_for_test(&mut self, source_seconds: f64) -> Result<(), ControllerError> {
        self.plan.timeline.can_seek_anywhere = false;
        self.plan.timeline.seek_window_end_seconds = Some(0.0);
        self.seek(source_seconds).await
    }

    fn replan_body(&self, operation: &str, position: f64) -> PlaybackReplanBody {
        PlaybackReplanBody {
            installation_id: self.installation_id.clone(),
            protocol_version: PROTOCOL_VERSION,
            operation: operation.into(),
            playback_attempt_id: self.attempt_id.clone(),
            replan_request_id: mint_id(),
            failed_plan_id: self.plan.plan_id.clone(),
            plan_attempt_id: mint_id(),
            plan_attempt_key: self.plan.plan_attempt_key.clone(),
            attempted_plan_keys: vec![self.plan.plan_attempt_key.clone()],
            attempt_count: 1,
            quality_preference: self.args.quality.clone(),
            position_seconds: position.max(0.0),
            selected_tracks: self.plan.selected_tracks.clone(),
            client_capabilities: client_capabilities(&self.env.hardware),
            client_playback_context: playback_context(&self.env.app_version, &self.env.os_version, &self.env.output),
            bandwidth: self.bandwidth(&client_features(&self.caps)),
            client_features: client_features(&self.caps),
            failure: None,
        }
    }

    /// Ask for a progress sample. It is sent from a spawned task; while one is in flight the next is marked due and
    /// sent as soon as the first finishes (phase-6 review M2).
    fn request_progress(&mut self) {
        if self.stopped || self.server_ended {
            return;
        }
        if self.progress_inflight.is_some() {
            self.progress_due = true;
            return;
        }
        self.progress_due = false;
        self.sequence += 1;
        let body = PlaybackProgressBody {
            installation_id: self.installation_id.clone(),
            sequence: self.sequence,
            // mpv's own position is no place to resume from until the jump has landed.
            position: if self.state.phase == Phase::Seeking {
                self.last_source_position
            } else {
                self.skip_origin()
            },
            is_paused: self.state.paused,
        };
        self.last_progress = Some(Instant::now());
        let session = Arc::clone(&self.session);
        let session_id = self.session_id.clone();
        let before = self.before.clone();
        self.progress_inflight = Some(tokio::spawn(async move {
            after_stop(before).await;
            let r = session.playback_progress(&session_id, &body).await.map(|m| m.outcome);
            (body, r)
        }));
    }

    /// Handle a finished progress sample (and send a due one).
    async fn drain_progress(&mut self) {
        if self.progress_inflight.as_ref().is_some_and(|h| h.is_finished())
            && let Some(h) = self.progress_inflight.take()
        {
            match h.await {
                Ok(r) => self.progress_done(r).await,
                Err(e) => tracing::warn!(error = %e, "progress task failed"),
            }
        }
        if self.progress_due && self.progress_inflight.is_none() && self.started_reported {
            self.request_progress();
        }
    }

    async fn progress_done(&mut self, (body, result): ProgressResult) {
        match result {
            Ok(outcome) => {
                tracing::info!(
                    sequence = body.sequence,
                    position = format!("{:.1}", body.position),
                    paused = body.is_paused,
                    outcome = %outcome,
                    "progress acknowledged"
                );
                self.sink.notice(Notice::Progress {
                    sequence: body.sequence,
                    position: body.position,
                    paused: body.is_paused,
                    outcome,
                });
            }
            // Expired (a long pause, a sleeping computer) or lost in a server restart: go on in a new session.
            // The player has given up already: the next tick stops it.
            Err(e) if status_of(&e) == Some(404) && self.reloads == u32::MAX => {
                tracing::debug!(code = e.code(), "late answer after the playback failed");
            }
            Err(e) if status_of(&e) == Some(404) => {
                tracing::warn!(code = e.code(), "the playback session is gone; starting another");
                self.server_ended = true;
                self.reloads = RELOADS_PER_SESSION;
                // The server answers, so there is nothing to wait for; when the attempts are used up, this says so.
                self.schedule_recovery("the playback session expired", false);
                self.retry_at = Some(Instant::now());
            }
            Err(e) if status_of(&e) == Some(410) => {
                tracing::warn!(code = e.code(), "the server ended the playback session");
                self.server_ended = true;
                self.sink.notice(Notice::Error {
                    code: "playback_session_ended".into(),
                    message: "The server ended this playback session.".into(),
                    fatal: true,
                });
                self.stop().await;
            }
            Err(e) if needs_sign_in(&e) => self.end_signed_out(&e).await,
            Err(e) => {
                // 409 progress_conflict must not be retried; transient failures catch up with the next sample.
                tracing::warn!(code = e.code(), sequence = body.sequence, "progress sample not applied");
                if let Some("installation_changed") = e.problem_id() {
                    self.sink.notice(Notice::Error {
                        code: "installation_changed".into(),
                        message: "The server was reconfigured; progress may not be saved for this playback.".into(),
                        fatal: false,
                    });
                }
            }
        }
    }

    /// Signed out elsewhere, or the profile's PIN changed: every further request fails the same way.
    async fn end_signed_out(&mut self, e: &ApiError) {
        tracing::warn!(code = e.code(), "the session ended during playback");
        self.server_ended = true;
        self.sink.notice(Notice::Error {
            code: e.code().into(),
            message: String::new(),
            fatal: true,
        });
        self.stop().await;
    }

    /// Tests: wait for every in-flight (and due) progress sample to be handled.
    #[cfg(test)]
    pub async fn settle(&mut self) {
        loop {
            if let Some(h) = self.progress_inflight.take() {
                if let Ok(r) = h.await {
                    self.progress_done(r).await;
                }
            } else if self.progress_due && self.started_reported && !self.stopped {
                self.request_progress();
            } else {
                break;
            }
        }
    }

    /// Load again, at once the first time. `unreachable`: the server gave no answer, so it is asked for up to
    /// [`OUTAGE_MAX`]; one that answers with errors gets a few attempts.
    fn schedule_recovery(&mut self, error: &str, unreachable: bool) {
        if self.stopped || self.retry_at.is_some() {
            return;
        }
        let mut attempt = self.reloads + self.renegotiations;
        let mut spent = self.reloads >= RELOADS_PER_SESSION && self.renegotiations >= RENEGOTIATIONS;
        self.waits = false;
        if unreachable {
            let (until, tries) = self.outage.get_or_insert((Instant::now() + OUTAGE_MAX, 0));
            spent = Instant::now() >= *until;
            attempt = *tries;
            *tries += 1;
            self.waits = !spent;
        }
        if spent {
            self.sink.notice(Notice::Error {
                code: "stream_failed".into(),
                message: format!("Playback failed: {error}"),
                fatal: true,
            });
            self.retry_at = Some(Instant::now());
            self.reloads = u32::MAX;
            return;
        }
        let delay = Duration::from_secs(if attempt == 0 { 0 } else { 1 << attempt.min(4) });
        self.sink.notice(Notice::Error {
            code: "reconnecting".into(),
            message: if delay.is_zero() {
                "Connection lost; reconnecting.".into()
            } else {
                format!("Connection lost; retrying in {} s.", delay.as_secs())
            },
            fatal: false,
        });
        self.retry_at = Some(Instant::now() + delay);
    }

    async fn recover(&mut self) {
        if self.reloads == u32::MAX {
            self.stop().await;
            return;
        }
        let resume = self.last_source_position;
        let counted = u32::from(!self.waits);
        if self.reloads < RELOADS_PER_SESSION {
            self.reloads += counted;
            tracing::info!(
                attempt = self.reloads,
                resume = format!("{resume:.1}"),
                "reloading the stream"
            );
            self.started_reported = false;
            let at = self.plan.timeline.player_position(resume);
            if let Err(e) = self.load_stream(at) {
                self.schedule_recovery(&e.to_string(), false);
            }
            return;
        }
        self.renegotiations += counted;
        tracing::info!(resume = format!("{resume:.1}"), "negotiating a new playback attempt");
        self.stop_server_session(STOP_WAIT).await;
        self.relay.clear();
        self.started_reported = false;
        self.cause = "recovery";
        match self.negotiate(resume).await {
            Err(ControllerError::Api(e)) if needs_sign_in(&e) => self.end_signed_out(&e).await,
            Err(e) => {
                self.reloads = RELOADS_PER_SESSION;
                self.schedule_recovery(&e.to_string(), matches!(&e, ControllerError::Api(e) if unreachable(e)));
            }
            Ok(_) => {}
        }
    }

    async fn finish_eof(&mut self) {
        if self.stopped {
            return;
        }
        // A stream the demuxer gave up on also ends as EOF (mpv: "treating it as fatal error"). Ending a minute or
        // more before the source's length is a failure, not the end: retry, and after the retries report an error,
        // instead of "ended", which would start the next episode or audiobook part and cascade through all of them.
        let at = self.source_position();
        let length = self.source_duration();
        if !self.started_reported || length.is_some_and(|l| l - at > EARLY_EOF_SECONDS) {
            tracing::warn!(
                position = format!("{at:.1}"),
                length = ?length,
                "stream ended early"
            );
            // `keep-open` paused mpv here; the reload goes on playing.
            self.resume_after_switch = true;
            self.schedule_recovery("the stream ended early", self.stream_unreachable());
            return;
        }
        tracing::info!("played to the end");
        self.stop().await;
        self.sink.notice(Notice::Ended);
    }

    /// Stop the attempt: unload mpv at once, then the final sample + stop (once, same stop id on retry). The UI waits
    /// at most [`STOP_WAIT`] for the server; delivery continues in the background after that.
    pub async fn stop(&mut self) {
        if self.stopped {
            return;
        }
        self.unload();
        let outcome = self.stop_server_session(STOP_WAIT).await;
        self.relay.clear();
        self.sink.notice(Notice::Stopped { outcome });
    }

    /// [`Self::stop`] when another title starts: nothing waits for the server. The next playback gets what this
    /// returns and reports nothing before the stop has arrived.
    pub fn leave(mut self) -> Option<Delivered> {
        if !self.stopped {
            self.unload();
            self.send_stop();
            self.relay.clear();
            self.sink.notice(Notice::Stopped { outcome: None });
        }
        self.before
    }

    fn unload(&mut self) {
        self.stopped = true;
        self.retry_at = None;
        if let Err(e) = self.backend.stop() {
            tracing::warn!(error = %e, "mpv stop failed");
        }
        // An audio switch that never landed: the next title must not keep this one's audio device.
        self.restore_gapless();
    }

    /// Send the stop for the current server session, waiting at most `wait`. Returns the outcome, `None` if it was
    /// not delivered (yet). A delivery still running after `wait` keeps going with the same stop id.
    async fn stop_server_session(&mut self, wait: Duration) -> Option<String> {
        let mut task = self.send_stop()?;
        match tokio::time::timeout(wait, &mut task).await {
            Ok(Ok(StopDelivery::Stopped(outcome))) => Some(outcome),
            Ok(Ok(StopDelivery::Gone | StopDelivery::Failed)) => None,
            Ok(Err(e)) => {
                tracing::warn!(error = %e, "stop task failed");
                None
            }
            Err(_) => {
                tracing::warn!("server stop still pending; delivering in the background");
                None
            }
        }
    }

    /// Start delivering the stop for the current server session; `None` when there is none to stop.
    fn send_stop(&mut self) -> Option<tokio::task::JoinHandle<StopDelivery>> {
        if self.server_ended || self.session_id.is_empty() {
            return None;
        }
        let stop_id = self.stop_id.get_or_insert_with(mint_id).clone();
        let (sequence, position) = if self.has_played || self.state.position > 0.0 {
            self.sequence += 1;
            (Some(self.sequence), Some(self.last_source_position.max(0.0)))
        } else {
            (None, None)
        };
        let body = PlaybackStopBody {
            installation_id: self.installation_id.clone(),
            stop_id,
            sequence,
            position,
            is_paused: sequence.map(|_| self.state.paused),
        };
        // This attempt's server session is over from the client's side either way.
        self.server_ended = true;
        let (session, session_id) = (Arc::clone(&self.session), self.session_id.clone());
        let (arrived, delivered) = tokio::sync::watch::channel(());
        let before = self.before.replace(Delivered::new(delivered));
        Some(tokio::spawn(async move {
            after_stop(before).await;
            let delivery = deliver_stop(session, session_id, body).await;
            drop(arrived);
            delivery
        }))
    }
}

/// Deliver one stop body: up to three attempts on transient failures, same stop id (a replay answers `replayed`).
async fn deliver_stop(session: Arc<Session>, session_id: String, body: PlaybackStopBody) -> StopDelivery {
    for attempt in 1..=3u64 {
        match session.stop_playback(&session_id, &body).await {
            Ok(m) => {
                tracing::info!(
                    outcome = %m.outcome,
                    position = ?body.position.map(|p| format!("{p:.1}")),
                    "playback stopped on the server"
                );
                return StopDelivery::Stopped(m.outcome);
            }
            Err(e) if matches!(status_of(&e), Some(404 | 410)) => return StopDelivery::Gone,
            Err(e) if is_transient(&e) && attempt < 3 => {
                tracing::warn!(code = e.code(), attempt, "stop failed; retrying with the same stop id");
                tokio::time::sleep(Duration::from_millis(500 * attempt)).await;
            }
            Err(e) => {
                tracing::warn!(code = e.code(), "stop could not be delivered");
                return StopDelivery::Failed;
            }
        }
    }
    StopDelivery::Failed
}

/// `/path?exp&sig`: the path and the query parameter names of a URL, never the values (signatures, tokens).
fn url_shape(raw: &str) -> String {
    let without_origin = raw.find("://").map_or(raw, |i| {
        let rest = &raw[i + 3..];
        rest.find('/').map_or("/", |p| &rest[p..])
    });
    let (path, query) = without_origin.split_once('?').unwrap_or((without_origin, ""));
    let names: Vec<&str> = query
        .split('&')
        .filter(|kv| !kv.is_empty())
        .map(|kv| kv.split_once('=').map_or(kv, |(k, _)| k))
        .collect();
    if names.is_empty() {
        path.to_owned()
    } else {
        format!("{path}?{}", names.join("&"))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)] // test code
mod tests {
    use super::*;
    use granary_player::{MockBackend, PropValue};
    use granary_silo_api::Secret;
    use granary_silo_api::credentials::MemoryStore;
    use granary_silo_api::mock::MockSiloApi;
    use std::sync::Mutex;

    #[test]
    fn url_shape_keeps_path_and_query_names_only() {
        assert_eq!(
            url_shape("https://h.example/api/v3/playback/media/f1?exp=1&sig=secret"),
            "/api/v3/playback/media/f1?exp&sig"
        );
        assert_eq!(url_shape("/media/x"), "/media/x");
        assert_eq!(url_shape("http://h"), "/");
    }

    #[derive(Default)]
    struct Notices(Mutex<Vec<Notice>>);

    impl Sink for Notices {
        fn notice(&self, n: Notice) {
            self.0.lock().unwrap().push(n);
        }
        fn before_load(&self, source: &PlaybackSource) -> Vec<(String, String)> {
            vec![("target-peak".into(), format!("src-{}", source.media_file_id.len()))]
        }
    }

    impl Notices {
        fn all(&self) -> Vec<Notice> {
            self.0.lock().unwrap().clone()
        }
    }

    struct Rig {
        api: Arc<MockSiloApi>,
        backend: Arc<MockBackend>,
        notices: Arc<Notices>,
        relay: Arc<Relay>,
        controller: Controller,
    }

    async fn rig(args: StartArgs) -> Rig {
        rig_on(MockBackend::default(), args).await
    }

    async fn rig_on(backend: MockBackend, args: StartArgs) -> Rig {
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
        let backend = Arc::new(backend);
        let notices = Arc::new(Notices::default());
        let relay = Arc::new(Relay::start().await.unwrap());
        let controller = Controller::begin(
            Arc::new(session),
            backend.clone(),
            relay.clone(),
            notices.clone(),
            Environment {
                app_version: "0.1.0".into(),
                os_version: "10.0.26200".into(),
                ..Environment::default()
            },
            args,
            None,
        )
        .await
        .unwrap();
        Rig {
            api,
            backend,
            notices,
            relay,
            controller,
        }
    }

    fn args() -> StartArgs {
        StartArgs {
            item_id: "m1".into(),
            file_id: "m1-f1".into(),
            profile_id: "1".into(),
            start_seconds: 30.0,
            audio_index: Some(1),
            subtitle_index: None,
            quality: "auto".into(),
            cap_kbps: None,
            ignore_learned_limit: false,
            keep_adjustments: false,
            client_progress: false,
        }
    }

    fn prop(name: &str, value: PropValue) -> MpvEvent {
        MpvEvent::Property {
            name: name.into(),
            value,
        }
    }

    async fn play_to(c: &mut Controller, pos: f64) {
        c.on_event(&prop("time-pos", PropValue::Double(pos))).await;
    }

    #[tokio::test]
    async fn negotiates_direct_play_through_the_relay_and_reports_progress() {
        let mut r = rig(args()).await;
        let calls = r.backend.calls();
        let load = calls.iter().find(|c| c.starts_with("cmd loadfile")).unwrap();
        // A reused core may still be paused from keep-open at the previous EOF: unpause before loading.
        let unpause = calls.iter().position(|c| c == "set pause=no");
        let load_at = calls.iter().position(|c| c.starts_with("cmd loadfile"));
        assert!(unpause.is_some() && unpause < load_at, "{calls:?}");
        // The output policy (HDR, refresh, tone mapping, audio) is in place before the first frame.
        let output = calls.iter().position(|c| c.starts_with("set target-peak=src-"));
        assert!(output.is_some() && output < load_at, "{calls:?}");
        assert!(
            load.contains(&format!("http://127.0.0.1:{}/r/", r.relay.port())),
            "{load}"
        );
        assert!(
            load.ends_with(" aid=2,start=30.000"),
            "audio ordinal 1 is aid 2, before the first frame: {load}"
        );
        assert!(!load.contains("api/v2"), "server path never reaches mpv: {load}");
        let Notice::Plan(plan) = &r.notices.all()[0] else {
            panic!("no plan notice")
        };
        assert!(plan.direct_play && plan.relayed && plan.delivery == "original_http");
        // The start body asked for the requested file, pinned, at the resume position.
        let log = r.api.playback_log();
        assert_eq!(log.starts[0].file_id, "m1-f1");
        assert_eq!(log.starts[0].start_position, Some(30.0));
        assert_eq!(log.starts[0].allow_alternate_versions, Some(false));

        let c = &mut r.controller;
        c.on_event(&MpvEvent::StartFile).await;
        c.on_event(&MpvEvent::FileLoaded).await;
        assert!(r.backend.calls().contains(&"set sid=no".to_owned()));
        play_to(c, 30.0).await;
        c.on_event(&MpvEvent::PlaybackRestart).await;
        c.settle().await;
        play_to(c, 35.5).await;
        c.on_event(&prop("pause", PropValue::Flag(true))).await;
        c.settle().await;
        c.on_event(&prop("pause", PropValue::Flag(false))).await;
        c.settle().await;
        // A seek reports once it has landed.
        c.seek(100.0).await.unwrap();
        c.on_event(&MpvEvent::Seek).await;
        play_to(c, 100.0).await;
        c.on_event(&MpvEvent::PlaybackRestart).await;
        c.settle().await;
        // Periodic sample only after the interval.
        c.tick(Instant::now()).await;
        c.settle().await;
        c.tick(Instant::now() + PROGRESS_INTERVAL).await;
        c.settle().await;

        let progress = r.api.playback_log().progress;
        let seqs: Vec<i64> = progress.iter().map(|p| p.1).collect();
        assert_eq!(seqs, [1, 2, 3, 4, 5]);
        assert!(progress.iter().all(|p| p.4 == "applied"));
        assert!(progress[1].3, "pause sample");
        assert!((progress[3].2 - 100.0).abs() < 1e-9, "post-seek position");

        c.stop().await;
        c.stop().await;
        let stops = r.api.playback_log().stops;
        assert_eq!(stops.len(), 1, "stop is sent once");
        assert_eq!(stops[0].1.sequence, Some(6));
        assert_eq!(stops[0].1.position, Some(100.0));
        assert_eq!(r.relay.route_count(), 0);
        assert!(r.backend.calls().last().unwrap() == "cmd stop");
        assert!(matches!(r.notices.all().last(), Some(Notice::Stopped { outcome: Some(o) }) if o == "stopped"));
    }

    #[tokio::test]
    async fn a_long_jump_keeps_the_session_alive() {
        let mut r = rig(args()).await;
        let c = &mut r.controller;
        c.on_event(&MpvEvent::FileLoaded).await;
        c.on_event(&MpvEvent::PlaybackRestart).await;
        play_to(c, 100.0).await;
        c.settle().await;
        let before = r.api.playback_log().progress.len();
        c.seek(500.0).await.unwrap();
        c.on_event(&MpvEvent::Seek).await;
        play_to(c, 101.0).await;
        c.tick(Instant::now() + PROGRESS_INTERVAL).await;
        c.settle().await;
        let progress = r.api.playback_log().progress;
        assert_eq!(progress.len(), before + 1);
        assert_eq!(progress[before].2, 500.0, "where it is going");
    }

    #[tokio::test]
    async fn quick_skips_add_up_while_mpv_is_still_seeking() {
        let mut r = rig(args()).await;
        let c = &mut r.controller;
        c.on_event(&MpvEvent::FileLoaded).await;
        c.on_event(&MpvEvent::PlaybackRestart).await;
        play_to(c, 100.0).await;
        for expected in [110.0, 120.0, 130.0] {
            c.seek(c.skip_origin() + 10.0).await.unwrap();
            assert_eq!(c.skip_origin(), expected);
            // mpv is still at the first target.
            c.on_event(&MpvEvent::Seek).await;
            play_to(c, 110.0).await;
        }
        c.on_event(&MpvEvent::PlaybackRestart).await;
        assert_eq!(c.skip_origin(), 130.0, "the first seek landed, the last one has not");
        play_to(c, 130.0).await;
        c.on_event(&MpvEvent::PlaybackRestart).await;
        play_to(c, 135.0).await;
        assert_eq!(c.skip_origin(), 135.0, "landed: from where it plays");
        // A reload at another place (here a transcode re-anchored by the server) replaces the seek in progress.
        c.seek(145.0).await.unwrap();
        c.seek_reanchor_for_test(70.0).await.unwrap();
        assert_eq!(c.skip_origin(), 70.0);
    }

    #[tokio::test]
    async fn eof_stops_with_the_final_position_and_reports_ended() {
        let mut r = rig(StartArgs {
            start_seconds: 0.0,
            ..args()
        })
        .await;
        let c = &mut r.controller;
        c.on_event(&MpvEvent::FileLoaded).await;
        c.on_event(&MpvEvent::PlaybackRestart).await;
        c.on_event(&prop("duration", PropValue::Double(10.0))).await;
        play_to(c, 9.96).await;
        c.on_event(&prop("eof-reached", PropValue::Flag(true))).await;
        assert!(c.is_finished());
        let stops = r.api.playback_log().stops;
        assert_eq!(stops.len(), 1);
        assert!((stops[0].1.position.unwrap() - 9.96).abs() < 1e-9);
        let n = r.notices.all();
        assert!(matches!(n[n.len() - 2], Notice::Stopped { .. }) && n[n.len() - 1] == Notice::Ended);
    }

    #[tokio::test]
    async fn a_reused_core_keeps_its_volume_and_mute() {
        let backend = MockBackend::default();
        backend.set_property("volume", "35.000000").unwrap();
        backend.set_property("mute", "yes").unwrap();
        let mut r = rig_on(backend, args()).await;
        let c = &mut r.controller;
        c.on_event(&MpvEvent::FileLoaded).await;
        assert_eq!((c.state().volume, c.state().muted), (35.0, true));
    }

    #[tokio::test]
    async fn eof_long_before_the_end_retries_instead_of_reporting_ended() {
        let mut r = rig(StartArgs {
            start_seconds: 0.0,
            ..args()
        })
        .await;
        let c = &mut r.controller;
        c.on_event(&MpvEvent::FileLoaded).await;
        c.on_event(&prop("duration", PropValue::Double(1800.0))).await;
        c.on_event(&MpvEvent::PlaybackRestart).await;
        play_to(c, 0.7).await;
        c.on_event(&MpvEvent::EndFile { reason: EndReason::Eof }).await;
        assert!(!c.is_finished(), "a failed stream is retried");
        let notices = r.notices.all();
        assert!(!notices.contains(&Notice::Ended), "{notices:?}");
        assert!(
            notices
                .iter()
                .any(|n| matches!(n, Notice::Error { code, fatal: false, .. } if code == "reconnecting"))
        );
    }

    #[tokio::test]
    async fn a_stream_that_ends_before_its_first_frame_is_not_a_finished_title() {
        let mut r = rig(args()).await;
        let c = &mut r.controller;
        c.plan.source.duration_seconds = None;
        c.on_event(&MpvEvent::EndFile { reason: EndReason::Eof }).await;
        assert!(!c.is_finished() && !r.notices.all().contains(&Notice::Ended));
    }

    #[tokio::test]
    async fn an_early_end_of_a_resumed_transcode_is_retried_and_goes_on_playing() {
        let mut r = rig(args()).await;
        let c = &mut r.controller;
        // Resumed at 1 h of a 2 h film: mpv counts from the resume point.
        c.plan.timeline.timeline_offset_seconds = 3600.0;
        c.on_event(&MpvEvent::FileLoaded).await;
        c.on_event(&prop("duration", PropValue::Double(3600.0))).await;
        c.on_event(&MpvEvent::PlaybackRestart).await;
        play_to(c, 600.0).await;
        c.on_event(&prop("eof-reached", PropValue::Flag(true))).await;
        c.on_event(&prop("pause", PropValue::Flag(true))).await; // keep-open
        assert!(!r.notices.all().contains(&Notice::Ended));
        let c = &mut r.controller;
        c.tick(Instant::now() + Duration::from_secs(120)).await;
        let calls = r.backend.calls();
        assert!(calls.last().unwrap().ends_with("start=600.000"), "{calls:?}");
        assert_eq!(calls[calls.len() - 2], "set pause=no");
        assert!(!r.controller.state().paused);
    }

    #[tokio::test]
    async fn a_quality_change_before_the_first_frame_keeps_the_resume_position() {
        let mut r = rig(args()).await;
        let c = &mut r.controller;
        c.on_event(&MpvEvent::FileLoaded).await;
        c.change_quality(QualityRequest {
            quality: "720p-medium".into(),
            ..QualityRequest::default()
        })
        .await
        .unwrap();
        assert_eq!(c.source_position(), 30.0);
    }

    #[tokio::test]
    async fn a_late_404_does_not_revive_a_failed_playback() {
        let mut r = rig(args()).await;
        let c = &mut r.controller;
        c.reloads = u32::MAX;
        c.progress_done((
            PlaybackProgressBody {
                installation_id: String::new(),
                sequence: 9,
                position: 1.0,
                is_paused: false,
            },
            Err(ApiError::Http {
                status: 404,
                problem: None,
                retry_after: None,
            }),
        ))
        .await;
        assert_eq!(c.reloads, u32::MAX);
    }

    #[tokio::test]
    async fn a_quality_change_does_not_revive_a_failed_playback() {
        let mut r = rig(args()).await;
        let c = &mut r.controller;
        (c.reloads, c.renegotiations) = (RELOADS_PER_SESSION, RENEGOTIATIONS);
        c.schedule_recovery("gone", false);
        let _ = c.change_quality(QualityRequest::default()).await;
        c.tick(Instant::now()).await;
        assert!(c.stopped);
    }

    #[tokio::test]
    async fn a_pause_survives_a_quality_change() {
        let mut r = rig(args()).await;
        let c = &mut r.controller;
        c.on_event(&MpvEvent::FileLoaded).await;
        c.on_event(&MpvEvent::PlaybackRestart).await;
        c.backend.set_pause(true).unwrap();
        c.on_event(&prop("pause", PropValue::Flag(true))).await;
        c.change_quality(QualityRequest {
            quality: "720p-medium".into(),
            ..QualityRequest::default()
        })
        .await
        .unwrap();
        // mpv does not report `pause` again.
        c.on_event(&MpvEvent::FileLoaded).await;
        assert!(c.state().paused);
        // The output is decided again for the new stream, before it loads.
        let calls = r.backend.calls();
        let load = calls.iter().rposition(|c| c.starts_with("cmd loadfile")).unwrap();
        let outputs = calls[..load]
            .iter()
            .filter(|c| c.starts_with("set target-peak="))
            .count();
        assert_eq!(outputs, 2, "{calls:?}");
    }

    #[tokio::test]
    async fn the_chosen_subtitle_survives_a_reload_and_later_plans() {
        let mut r = rig(args()).await;
        let c = &mut r.controller;
        c.on_event(&MpvEvent::FileLoaded).await;
        c.on_event(&MpvEvent::PlaybackRestart).await;
        c.settle().await;
        c.plan.subtitle.inventory = vec![SubtitleInventoryItem {
            track_id: "ext-1".into(),
            source: "external".into(),
            combined_index: 4,
            url: Some("http://127.0.0.1:9/s.srt".into()),
            ..SubtitleInventoryItem::default()
        }];
        // Downloaded already.
        c.sub_files
            .cell("http://127.0.0.1:9/s.srt")
            .get_or_init(|| async { Some(Arc::from(&b"1"[..])) })
            .await;
        r.backend.set_property("sid", "3").unwrap();
        let c = &mut r.controller;
        c.select_subtitle(&SubtitleChoice::External {
            track_id: "ext-1".into(),
        })
        .await
        .unwrap();
        assert_eq!(c.args.subtitle_index, Some(4));
        assert_eq!(
            c.replan_body("quality_change", 0.0)
                .selected_tracks
                .subtitle
                .and_then(|t| t.index),
            Some(4)
        );
        let adds = |r: &Rig| {
            r.backend
                .calls()
                .iter()
                .filter(|c| c.starts_with("cmd sub-add"))
                .count()
        };
        assert_eq!(adds(&r), 1);
        let c = &mut r.controller;
        c.on_event(&MpvEvent::EndFile {
            reason: EndReason::Error("network".into()),
        })
        .await;
        c.tick(Instant::now() + Duration::from_secs(120)).await;
        c.on_event(&MpvEvent::FileLoaded).await;
        assert_eq!(adds(&r), 2, "added again to the reloaded stream");
    }

    #[tokio::test]
    async fn a_late_answer_for_the_old_session_does_not_end_the_new_one() {
        let mut r = rig(args()).await;
        let c = &mut r.controller;
        c.on_event(&MpvEvent::FileLoaded).await;
        c.on_event(&MpvEvent::PlaybackRestart).await;
        c.settle().await;
        play_to(c, 42.0).await;
        c.reloads = RELOADS_PER_SESSION;
        let body = PlaybackProgressBody {
            installation_id: String::new(),
            sequence: 9,
            position: 1.0,
            is_paused: false,
        };
        c.progress_inflight = Some(tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(50)).await;
            (
                body,
                Err(ApiError::Http {
                    status: 404,
                    retry_after: None,
                    problem: None,
                }),
            )
        }));
        c.recover().await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        c.tick(Instant::now()).await;
        assert!(!c.is_finished(), "{:?}", r.notices.all());
    }

    #[tokio::test]
    async fn adjustments_are_reset_for_another_title_and_kept_within_a_series() {
        let reset = |r: &Rig| r.backend.calls().contains(&"set speed=1".to_owned());
        let other = rig(args()).await;
        assert!(reset(&other));
        let calls = other.backend.calls();
        assert!(calls.contains(&"set sub-visibility=yes".to_owned()), "{calls:?}");
        let same = rig(StartArgs {
            keep_adjustments: true,
            ..args()
        })
        .await;
        assert!(!reset(&same));
        assert!(same.backend.calls().contains(&"set sub-delay=0".to_owned()));
    }

    #[tokio::test]
    async fn a_transcode_that_stops_encoding_is_not_the_end_of_the_film() {
        let mut r = rig(args()).await;
        let c = &mut r.controller;
        c.plan.delivery = "server_transcode_hls".into();
        c.plan.source.duration_seconds = Some(7200.0);
        c.on_event(&MpvEvent::FileLoaded).await;
        // mpv only knows the segments that exist so far.
        c.on_event(&prop("duration", PropValue::Double(600.0))).await;
        assert_eq!(c.source_duration(), Some(7200.0));
        c.on_event(&MpvEvent::PlaybackRestart).await;
        play_to(c, 600.0).await;
        c.on_event(&MpvEvent::EndFile { reason: EndReason::Eof }).await;
        assert!(!c.is_finished());
        assert!(!r.notices.all().contains(&Notice::Ended));
    }

    #[tokio::test]
    async fn signing_out_elsewhere_stops_playback_and_says_why() {
        let mut r = rig(args()).await;
        let c = &mut r.controller;
        c.on_event(&MpvEvent::FileLoaded).await;
        c.on_event(&MpvEvent::PlaybackRestart).await;
        c.settle().await;
        r.api.revoke_all_sessions();
        r.api.expire_access_tokens();
        c.tick(Instant::now() + PROGRESS_INTERVAL).await;
        c.settle().await;
        assert!(c.is_finished());
        let notices = r.notices.all();
        assert!(
            notices
                .iter()
                .any(|n| matches!(n, Notice::Error { code, fatal: true, .. } if code == ApiError::SignedOut.code())),
            "{notices:?}"
        );
    }

    #[tokio::test]
    async fn server_ended_session_stops_without_a_stop_call() {
        let mut r = rig(args()).await;
        let c = &mut r.controller;
        c.on_event(&MpvEvent::FileLoaded).await;
        c.on_event(&MpvEvent::PlaybackRestart).await;
        c.settle().await;
        r.api.end_session(c.session_id());
        c.tick(Instant::now() + PROGRESS_INTERVAL).await;
        c.settle().await;
        assert!(c.is_finished());
        assert!(r.api.playback_log().stops.is_empty());
        assert!(
            r.notices
                .all()
                .iter()
                .any(|n| matches!(n, Notice::Error { code, fatal: true, .. } if code == "playback_session_ended"))
        );
    }

    #[tokio::test]
    async fn an_expired_session_goes_on_in_a_new_one_at_the_same_place() {
        let mut r = rig(StartArgs {
            client_progress: true,
            ..args()
        })
        .await;
        let c = &mut r.controller;
        c.on_event(&MpvEvent::FileLoaded).await;
        c.on_event(&MpvEvent::PlaybackRestart).await;
        c.settle().await;
        play_to(c, 42.0).await;
        // The viewer paused while the new session was asked for.
        c.backend.set_pause(true).unwrap();
        let body = PlaybackProgressBody {
            installation_id: String::new(),
            sequence: 9,
            position: 42.0,
            is_paused: false,
        };
        let gone = ApiError::Http {
            status: 404,
            retry_after: None,
            problem: None,
        };
        c.progress_done((body, Err(gone))).await;
        assert!(!c.is_finished());
        c.tick(Instant::now() + Duration::from_secs(60)).await;
        assert!(!c.is_finished() && c.state.paused);
        let log = r.api.playback_log();
        assert_eq!(log.starts.len(), 2);
        assert_eq!(log.starts[1].start_position, Some(42.0));
        assert_eq!(log.starts[1].progress_persistence.as_deref(), Some("client"));
    }

    #[tokio::test]
    async fn dropped_connection_reloads_then_renegotiates_at_the_last_position() {
        let mut r = rig(args()).await;
        let c = &mut r.controller;
        c.on_event(&MpvEvent::FileLoaded).await;
        c.on_event(&MpvEvent::PlaybackRestart).await;
        play_to(c, 42.0).await;
        let first_session = c.session_id().to_owned();
        let fail = MpvEvent::EndFile {
            reason: EndReason::Error("network".into()),
        };
        let far = || Instant::now() + Duration::from_secs(120);
        for _ in 0..RELOADS_PER_SESSION {
            c.on_event(&fail).await;
            c.tick(far()).await;
        }
        let loads: Vec<String> = r
            .backend
            .calls()
            .into_iter()
            .filter(|c| c.starts_with("cmd loadfile"))
            .collect();
        assert_eq!(loads.len(), 3);
        assert!(loads[1].ends_with("start=42.000") && loads[2].ends_with("start=42.000"));
        // Third failure: the old session is stopped and a new attempt starts at 42 s.
        c.on_event(&fail).await;
        c.tick(far()).await;
        assert_ne!(c.session_id(), first_session);
        let log = r.api.playback_log();
        assert_eq!(log.starts.len(), 2);
        assert_eq!(log.starts[1].start_position, Some(42.0));
        assert_eq!(log.stops[0].0, first_session);
        // A further failure after everything is used up is fatal.
        c.on_event(&MpvEvent::FileLoaded).await;
        for _ in 0..=RELOADS_PER_SESSION {
            c.on_event(&fail).await;
            c.tick(far()).await;
        }
        assert!(c.is_finished());
        assert!(
            r.notices
                .all()
                .iter()
                .any(|n| matches!(n, Notice::Error { code, fatal: true, .. } if code == "stream_failed"))
        );
    }

    fn loads(r: &Rig) -> Vec<String> {
        let calls = r.backend.calls().into_iter();
        calls.filter(|c| c.starts_with("cmd loadfile")).collect()
    }

    fn network_error() -> MpvEvent {
        MpvEvent::EndFile {
            reason: EndReason::Error("network".into()),
        }
    }

    #[tokio::test]
    async fn an_unreachable_server_is_retried_for_minutes_at_the_same_place() {
        let mut r = rig(args()).await;
        let c = &mut r.controller;
        c.on_event(&MpvEvent::FileLoaded).await;
        c.on_event(&MpvEvent::PlaybackRestart).await;
        play_to(c, 42.0).await;
        c.settle().await;
        r.relay.set_unreachable(&c.stream_url);
        c.on_event(&network_error()).await;
        c.tick(Instant::now()).await;
        assert_eq!(loads(&r).len(), 2, "the first reload does not wait");
        let c = &mut r.controller;
        for _ in 0..10 {
            c.on_event(&network_error()).await;
            c.tick(Instant::now()).await;
            assert!(c.retry_at.is_some(), "later ones do");
            c.tick(Instant::now() + Duration::from_secs(17)).await;
        }
        assert!(!c.is_finished());
        assert_eq!((c.reloads, c.renegotiations), (0, 0));
        // A place picked while waiting is where it goes on.
        c.on_event(&network_error()).await;
        c.seek(600.0).await.unwrap();
        assert_eq!(c.skip_origin(), 600.0);
        c.tick(Instant::now() + Duration::from_secs(17)).await;
        let all = loads(&r);
        assert_eq!(all.len(), 13);
        assert!(all[1..12].iter().all(|l| l.ends_with("start=42.000")), "{all:?}");
        assert!(all[12].ends_with("start=600.000"), "{}", all[12]);
        // Still nothing after the longest wait, whether it is silent or answers 5xx.
        let c = &mut r.controller;
        c.outage = Some((Instant::now(), 12));
        c.on_event(&network_error()).await;
        c.tick(Instant::now()).await;
        assert!(c.is_finished());
        let failed = |n: &Notice| matches!(n, Notice::Error { code, fatal: true, .. } if code == "stream_failed");
        assert!(r.notices.all().iter().any(failed));
    }

    #[tokio::test]
    async fn an_outage_is_over_once_playback_is_steady() {
        let mut r = rig(args()).await;
        let c = &mut r.controller;
        r.relay.set_unreachable(&c.stream_url);
        c.on_event(&network_error()).await;
        c.tick(Instant::now()).await;
        c.on_event(&MpvEvent::FileLoaded).await;
        c.on_event(&MpvEvent::PlaybackRestart).await;
        let now = Instant::now();
        c.tick(now).await;
        assert!(c.outage.is_some(), "one frame proves nothing");
        c.tick(now + STEADY).await;
        assert!(c.outage.is_none());
    }

    #[test]
    fn only_a_missing_answer_counts_as_unreachable() {
        let http = |status| ApiError::Http {
            status,
            problem: None,
            retry_after: None,
        };
        assert!(unreachable(&ApiError::Timeout) && unreachable(&http(503)));
        assert!(!unreachable(&http(404)) && !unreachable(&http(410)) && !unreachable(&ApiError::SignedOut));
    }

    #[tokio::test]
    async fn a_jump_while_the_file_loads_is_made_once_it_is_loaded() {
        let mut r = rig(args()).await;
        let c = &mut r.controller;
        c.on_event(&MpvEvent::StartFile).await;
        c.seek(100.0).await.unwrap();
        c.seek(c.skip_origin() + 10.0).await.unwrap();
        let seeks = |r: &Rig| -> Vec<String> {
            let calls = r.backend.calls().into_iter();
            calls.filter(|c| c.starts_with("cmd seek")).collect()
        };
        assert!(seeks(&r).is_empty(), "mpv has nothing to seek in yet");
        r.controller.on_event(&MpvEvent::FileLoaded).await;
        assert_eq!(seeks(&r), ["cmd seek 110.000 absolute"]);
        // mpv shows the start first and jumps after that; a drop on the way goes on at the place asked for.
        let c = &mut r.controller;
        c.on_event(&MpvEvent::PlaybackRestart).await;
        play_to(c, 30.1).await;
        c.settle().await;
        assert_eq!(r.api.playback_log().progress[0].2, 110.0);
        c.on_event(&MpvEvent::Seek).await;
        c.on_event(&network_error()).await;
        c.tick(Instant::now()).await;
        assert!(loads(&r)[1].ends_with("start=110.000"));
        // A load that fails instead starts again at the place asked for.
        let mut r = rig(args()).await;
        r.controller.seek(100.0).await.unwrap();
        r.controller.on_event(&network_error()).await;
        r.controller.tick(Instant::now()).await;
        assert!(loads(&r)[1].ends_with("start=100.000"));
        r.controller.on_event(&MpvEvent::FileLoaded).await;
        assert!(seeks(&r).is_empty(), "it is there already");
    }

    #[tokio::test]
    async fn stopping_while_reconnecting_keeps_the_position() {
        let mut r = rig(args()).await;
        let c = &mut r.controller;
        c.on_event(&MpvEvent::FileLoaded).await;
        c.on_event(&MpvEvent::PlaybackRestart).await;
        play_to(c, 42.0).await;
        c.on_event(&network_error()).await;
        c.tick(Instant::now()).await;
        c.stop().await;
        assert_eq!(r.api.playback_log().stops[0].1.position, Some(42.0));
        // One that never showed a picture has no position to save.
        let mut r = rig(args()).await;
        r.controller.stop().await;
        assert_eq!(r.api.playback_log().stops[0].1.position, None);
    }

    #[tokio::test]
    async fn a_title_without_a_stop_of_its_own_passes_the_older_one_on() {
        let mut r = rig(args()).await;
        let (older, pending) = tokio::sync::watch::channel(());
        r.controller.before = Some(Delivered::new(pending));
        r.controller.server_ended = true;
        let passed = r.controller.leave().unwrap();
        assert!(passed.closes.has_changed().is_ok(), "still on its way");
        drop(older);
        assert!(passed.closes.has_changed().is_err());
    }

    #[tokio::test]
    async fn leaving_during_an_audio_switch_puts_the_gapless_setting_back() {
        let mut r = rig(args()).await;
        r.controller.gapless_restore = Some("weak".into());
        r.controller.leave();
        assert_eq!(r.backend.calls().last().unwrap(), "set gapless-audio=weak");
    }

    #[tokio::test]
    async fn a_reload_keeps_the_picked_audio_track_and_other_plans_leave_it_to_mpv() {
        let mut r = rig(args()).await;
        let c = &mut r.controller;
        c.on_event(&MpvEvent::FileLoaded).await;
        c.select_audio(0).await.unwrap();
        c.on_event(&network_error()).await;
        c.tick(Instant::now()).await;
        c.plan.delivery = "server_transcode_hls".into();
        c.on_event(&network_error()).await;
        c.tick(Instant::now() + Duration::from_secs(17)).await;
        let all = loads(&r);
        assert!(all[1].contains(" aid=1,") && all[2].contains(" aid=auto,"), "{all:?}");
    }

    #[tokio::test]
    async fn leaving_for_the_same_title_starts_at_once_and_reports_after_the_old_stop() {
        let mut r = rig(args()).await;
        let c = &mut r.controller;
        c.on_event(&MpvEvent::FileLoaded).await;
        c.on_event(&MpvEvent::PlaybackRestart).await;
        play_to(c, 500.0).await;
        c.settle().await;
        let session = Arc::clone(&c.session);
        let old = c.session_id().to_owned();
        let before = r.controller.leave();
        assert_eq!(r.backend.calls().last().unwrap(), "cmd stop");
        assert!(r.api.playback_log().stops.is_empty(), "nobody waited for the server");

        let again = StartArgs {
            start_seconds: 0.0,
            ..args()
        };
        let env = Environment::default();
        let mut c = Controller::begin(
            session,
            r.backend.clone(),
            r.relay.clone(),
            r.notices.clone(),
            env,
            again,
            before,
        )
        .await
        .unwrap();
        c.on_event(&MpvEvent::FileLoaded).await;
        c.on_event(&MpvEvent::PlaybackRestart).await;
        play_to(&mut c, 3.0).await;
        c.settle().await;
        let log = r.api.playback_log();
        assert_eq!(log.starts[1].start_position, Some(0.0));
        assert_eq!(
            (log.stops[0].0.as_str(), log.stops[0].1.position),
            (old.as_str(), Some(500.0))
        );

        // The old stop hangs: neither a sample nor this title's own stop overtakes it.
        let samples = log.progress.len();
        let (old, pending) = tokio::sync::watch::channel(());
        c.before = Some(Delivered::new(pending));
        c.request_progress();
        let own = c.send_stop().unwrap();
        tokio::time::sleep(Duration::from_millis(50)).await;
        let log = r.api.playback_log();
        assert_eq!((log.progress.len(), log.stops.len()), (samples, 1));
        drop(old);
        assert!(own.await.is_ok());
        assert_eq!(r.api.playback_log().stops.len(), 2);
    }

    #[tokio::test]
    async fn drops_far_apart_never_use_up_the_reconnects() {
        let mut r = rig(args()).await;
        let c = &mut r.controller;
        let fail = MpvEvent::EndFile {
            reason: EndReason::Error("network".into()),
        };
        let mut now = Instant::now();
        for drop in 0..8 {
            c.on_event(&MpvEvent::FileLoaded).await;
            c.on_event(&MpvEvent::PlaybackRestart).await;
            play_to(c, 42.0).await;
            c.tick(now).await;
            now += STEADY;
            c.tick(now).await;
            c.on_event(&fail).await;
            now += Duration::from_secs(120);
            c.tick(now).await;
            assert!(!c.is_finished(), "drop {drop}");
        }
        assert_eq!(r.api.playback_log().starts.len(), 1, "a reload is enough each time");
    }

    #[tokio::test]
    async fn a_load_that_fails_before_playback_reloads_at_the_requested_start() {
        // Phase-6 review M1: the resume point must not fall back to 0 when the first load fails.
        let mut r = rig(StartArgs {
            start_seconds: 600.0,
            ..args()
        })
        .await;
        let c = &mut r.controller;
        c.on_event(&MpvEvent::StartFile).await;
        c.on_event(&MpvEvent::FileLoaded).await;
        // mpv reports position 0 before the start seek lands, then the connection drops.
        c.on_event(&prop("time-pos", PropValue::Double(0.0))).await;
        c.on_event(&MpvEvent::EndFile {
            reason: EndReason::Error("network".into()),
        })
        .await;
        c.tick(Instant::now() + Duration::from_secs(120)).await;
        let loads: Vec<String> = r
            .backend
            .calls()
            .into_iter()
            .filter(|c| c.starts_with("cmd loadfile"))
            .collect();
        assert_eq!(loads.len(), 2, "{loads:?}");
        assert!(loads[1].ends_with("start=600.000"), "{}", loads[1]);
    }

    #[tokio::test]
    async fn stop_unloads_mpv_before_waiting_for_the_server() {
        // Phase-6 review M2: the picture goes away at once; the server stop follows.
        let mut r = rig(args()).await;
        let c = &mut r.controller;
        c.on_event(&MpvEvent::FileLoaded).await;
        c.on_event(&MpvEvent::PlaybackRestart).await;
        play_to(c, 31.0).await;
        c.settle().await;
        c.stop().await;
        let calls = r.backend.calls();
        assert!(calls.iter().any(|c| c == "cmd stop"), "{calls:?}");
        assert_eq!(r.api.playback_log().stops.len(), 1);
    }

    #[tokio::test]
    async fn embedded_subtitle_is_selected_by_stream_index() {
        // Protocol ordinal 1 = the second embedded track (no externals), stream index 3 in the mock's version.
        let r = rig(StartArgs {
            subtitle_index: Some(1),
            ..args()
        })
        .await;
        for (k, v) in [
            ("track-list/count", "3"),
            ("track-list/0/type", "video"),
            ("track-list/1/type", "sub"),
            ("track-list/1/ff-index", "2"),
            ("track-list/1/id", "1"),
            ("track-list/2/type", "sub"),
            ("track-list/2/ff-index", "3"),
            ("track-list/2/id", "2"),
        ] {
            r.backend.properties.lock().unwrap().push((k.into(), v.into()));
        }
        let mut c = r.controller;
        c.on_event(&MpvEvent::FileLoaded).await;
        assert!(
            r.backend.calls().contains(&"set sid=2".to_owned()),
            "{:?}",
            r.backend.calls()
        );
        c.select_subtitle(&SubtitleChoice::Embedded { stream_index: 2 })
            .await
            .unwrap();
        assert!(r.backend.calls().contains(&"set sid=1".to_owned()));
        c.select_subtitle(&SubtitleChoice::Off).await.unwrap();
        assert!(
            c.select_subtitle(&SubtitleChoice::Embedded { stream_index: 9 })
                .await
                .is_err()
        );
        c.select_audio(0).await.unwrap();
        assert_eq!(r.backend.calls().last().unwrap(), "set aid=1");
        assert!(r.api.playback_log().replans.is_empty(), "direct play switches locally");
    }

    #[tokio::test]
    async fn unmatched_embedded_subtitle_turns_subtitles_off() {
        let r = rig(StartArgs {
            subtitle_index: Some(1),
            ..args()
        })
        .await;
        r.backend
            .properties
            .lock()
            .unwrap()
            .push(("track-list/count".into(), "0".into()));
        let mut c = r.controller;
        c.on_event(&MpvEvent::FileLoaded).await;
        assert_eq!(r.backend.calls().last().unwrap(), "set sid=no");
    }

    #[tokio::test]
    async fn audio_switch_resyncs_again_when_audio_does_not_start() {
        let r = rig(args()).await;
        let mut c = r.controller;
        c.on_event(&MpvEvent::FileLoaded).await;
        c.on_event(&MpvEvent::PlaybackRestart).await;
        r.backend.set_property("time-pos", "50.000").unwrap();
        r.backend.set_property("pause", "no").unwrap();
        c.on_event(&prop("pause", PropValue::Flag(false))).await;
        play_to(&mut c, 50.0).await;
        let seeks = |r: &MockBackend| r.calls().iter().filter(|c| c.starts_with("cmd seek")).count();

        c.select_audio(0).await.unwrap();
        let calls = r.backend.calls();
        assert_eq!(
            &calls[calls.len() - 3..],
            ["set pause=yes", "set aid=1", "cmd seek 50.000 absolute"]
        );
        c.on_event(&MpvEvent::Seek).await;
        c.on_event(&MpvEvent::PlaybackRestart).await;
        assert_eq!(
            r.backend.calls().last().unwrap(),
            "set pause=no",
            "resumes when the seek lands"
        );

        // Audio never starts (no audio clock): the watchdog arms, then resyncs after two bad samples.
        let t0 = Instant::now();
        let ms = Duration::from_millis;
        c.tick(t0).await;
        c.tick(t0 + ms(500)).await;
        assert_eq!(seeks(&r.backend), 1, "one bad sample is not enough");
        c.tick(t0 + ms(1000)).await;
        assert_eq!(seeks(&r.backend), 2, "resynced");
        c.on_event(&MpvEvent::Seek).await;
        c.on_event(&MpvEvent::PlaybackRestart).await;

        // Now in sync: no further resyncs, and the window ends.
        r.backend.set_property("audio-pts", "50.020").unwrap();
        r.backend.set_property("avsync", "0.010").unwrap();
        for i in 0..30 {
            c.tick(t0 + ms(1500 + 500 * i)).await;
        }
        assert_eq!(seeks(&r.backend), 2);
        assert!(c.sync_check.is_none(), "watchdog window closed");
    }

    #[tokio::test]
    async fn embedded_text_subtitle_switch_uses_the_collected_lines() {
        use super::super::relay::test_mkv;
        let r = rig(args()).await;
        for (k, v) in [
            ("track-list/count", "2"),
            ("track-list/0/type", "sub"),
            ("track-list/0/ff-index", "2"),
            ("track-list/0/id", "1"),
            ("track-list/0/src-id", "3"),
            ("track-list/1/type", "sub"),
            ("track-list/1/ff-index", "3"),
            ("track-list/1/id", "2"),
            ("track-list/1/src-id", "4"),
        ] {
            r.backend.set_property(k, v).unwrap();
        }
        let mut c = r.controller;
        c.on_event(&MpvEvent::FileLoaded).await;
        c.on_event(&MpvEvent::PlaybackRestart).await;
        r.backend.set_property("time-pos", "0.400").unwrap();
        play_to(&mut c, 0.4).await;
        // mpv streamed the first cluster through the relay.
        c.sub_tap.reader().feed(&test_mkv(&[(0, 500, "Hello")]));
        // The id mpv gives the next added track (the mock adds none itself).
        r.backend.set_property("sid", "5").unwrap();
        let since = |n: usize| r.backend.calls()[n..].to_vec();
        let n = r.backend.calls().len();
        c.select_subtitle(&SubtitleChoice::Embedded { stream_index: 2 })
            .await
            .unwrap();
        let first = hex(b"1\r\n00:00:00,500 --> 00:00:02,000\r\nHello\r\n\r\n");
        assert_eq!(
            since(n),
            [format!("cmd sub-add hex://{first} select")],
            "no track change in mpv, no seek"
        );
        c.select_subtitle(&SubtitleChoice::Embedded { stream_index: 2 })
            .await
            .unwrap();
        assert_eq!(since(n).len(), 1, "the same track again: nothing to do");

        // Nothing new read: the shown track stays.
        let t0 = Instant::now();
        r.backend.set_property("time-pos", "0.450").unwrap();
        c.tick(t0 + Duration::from_secs(3)).await;
        let subs = |n: usize| {
            since(n)
                .into_iter()
                .filter(|c| c.starts_with("cmd sub-"))
                .collect::<Vec<_>>()
        };
        assert_eq!(subs(n).len(), 1);
        // mpv read on (a later line): the track is renewed with it, then the old copy removed.
        c.sub_tap
            .reader()
            .feed(&test_mkv(&[(0, 500, "Hello"), (20, 0, "Later")]));
        r.backend.set_property("sid", "6").unwrap();
        c.tick(t0 + Duration::from_secs(6)).await;
        let both = hex(
            b"1\r\n00:00:00,500 --> 00:00:02,000\r\nHello\r\n\r\n2\r\n00:00:20,000 --> 00:00:21,500\r\nLater\r\n\r\n",
        );
        assert_eq!(
            subs(n)[1..],
            [
                format!("cmd sub-add hex://{both} select"),
                "cmd sub-remove 5".to_owned()
            ]
        );

        // Track 4 was never collected (a picture track, say): mpv selects it itself, and the collected copy goes.
        let n = r.backend.calls().len();
        c.select_subtitle(&SubtitleChoice::Embedded { stream_index: 3 })
            .await
            .unwrap();
        assert_eq!(since(n), ["set sid=2", "cmd seek 0.450 absolute", "cmd sub-remove 6"]);
    }

    #[tokio::test]
    async fn embedded_subtitle_switch_seeks_in_place_while_playing() {
        let r = rig(args()).await;
        for (k, v) in [
            ("track-list/count", "2"),
            ("track-list/0/type", "sub"),
            ("track-list/0/ff-index", "2"),
            ("track-list/0/id", "1"),
            ("track-list/1/type", "sub"),
            ("track-list/1/ff-index", "3"),
            ("track-list/1/id", "2"),
        ] {
            r.backend.set_property(k, v).unwrap();
        }
        let mut c = r.controller;
        c.on_event(&MpvEvent::FileLoaded).await;
        c.on_event(&MpvEvent::PlaybackRestart).await;
        r.backend.set_property("time-pos", "42.500").unwrap();
        play_to(&mut c, 42.5).await;
        c.select_subtitle(&SubtitleChoice::Embedded { stream_index: 3 })
            .await
            .unwrap();
        let calls = r.backend.calls();
        assert_eq!(&calls[calls.len() - 2..], ["set sid=2", "cmd seek 42.500 absolute"]);
        // A picture track: mpv's own refresh shows the picture on screen; a seek would lose it.
        r.backend
            .set_property("track-list/0/codec", "hdmv_pgs_subtitle")
            .unwrap();
        c.select_subtitle(&SubtitleChoice::Embedded { stream_index: 2 })
            .await
            .unwrap();
        assert_eq!(r.backend.calls().last().unwrap(), "set sid=1");
        c.select_subtitle(&SubtitleChoice::Embedded { stream_index: 3 })
            .await
            .unwrap();
        // The same track again: nothing to refill, no seek.
        let n = r.backend.calls().len();
        c.select_subtitle(&SubtitleChoice::Embedded { stream_index: 3 })
            .await
            .unwrap();
        assert_eq!(r.backend.calls().len(), n);
        // Off is instant in mpv: no seek either.
        c.select_subtitle(&SubtitleChoice::Off).await.unwrap();
        assert_eq!(r.backend.calls().last().unwrap(), "set sid=no");
    }

    #[tokio::test]
    async fn audio_switch_keeps_the_open_device_when_it_loses_nothing() {
        let r = rig(StartArgs {
            audio_index: Some(0),
            ..args()
        })
        .await;
        for (k, v) in [
            ("track-list/count", "3"),
            ("track-list/0/type", "audio"),
            ("track-list/0/id", "1"),
            ("track-list/0/demux-channel-count", "6"),
            ("track-list/1/type", "audio"),
            ("track-list/1/id", "2"),
            ("track-list/1/demux-channel-count", "2"),
            ("track-list/2/type", "audio"),
            ("track-list/2/id", "3"),
            ("track-list/2/demux-channel-count", "8"),
            ("audio-out-params/format", "floatp"),
            ("audio-out-params/channel-count", "6"),
            ("gapless-audio", "weak"),
            ("time-pos", "10.000"),
            ("pause", "no"),
        ] {
            r.backend.set_property(k, v).unwrap();
        }
        let mut c = r.controller;
        c.on_event(&MpvEvent::FileLoaded).await;
        c.on_event(&MpvEvent::PlaybackRestart).await;
        play_to(&mut c, 10.0).await;

        // 5.1 device, stereo track: kept for the switch, mpv's setting back once the seek lands.
        c.select_audio(1).await.unwrap();
        let calls = r.backend.calls();
        assert_eq!(
            &calls[calls.len() - 4..],
            [
                "set gapless-audio=yes",
                "set pause=yes",
                "set aid=2",
                "cmd seek 10.000 absolute"
            ]
        );
        c.on_event(&MpvEvent::PlaybackRestart).await;
        assert!(r.backend.calls().contains(&"set gapless-audio=weak".to_owned()));
        r.backend.set_property("gapless-audio", "weak").unwrap();

        // 7.1 track on a 5.1-opened device: reopening gains channels unless Windows mixes to 5.1 anyway.
        let gapless = |r: &MockBackend| r.calls().iter().filter(|c| *c == "set gapless-audio=yes").count();
        c.select_audio(2).await.unwrap();
        assert_eq!(gapless(&r.backend), 1, "no mix format known: let mpv reopen");
        c.on_event(&MpvEvent::PlaybackRestart).await;
        c.env.audio_mix_channels = Some(|_| Some(6));
        c.select_audio(0).await.unwrap();
        c.on_event(&MpvEvent::PlaybackRestart).await;
        c.select_audio(2).await.unwrap();
        assert_eq!(gapless(&r.backend), 3, "speaker setup is 5.1: nothing to gain");

        // Passthrough must match the bitstream: mpv decides.
        c.on_event(&MpvEvent::PlaybackRestart).await;
        r.backend.set_property("audio-out-params/format", "spdif-ac3").unwrap();
        c.select_audio(1).await.unwrap();
        assert_eq!(gapless(&r.backend), 3);
    }

    #[tokio::test]
    async fn track_switches_on_a_transcode_replan_with_track_change() {
        // Phase-6 review M3: a remux/transcode carries only the negotiated tracks.
        let mut r = rig(args()).await;
        let c = &mut r.controller;
        c.plan.delivery = "server_transcode_hls".into();
        c.plan.subtitle.inventory = vec![SubtitleInventoryItem {
            track_id: "emb-3".into(),
            combined_index: 4,
            stream_index: Some(3),
            ..SubtitleInventoryItem::default()
        }];
        c.on_event(&MpvEvent::FileLoaded).await;
        c.on_event(&MpvEvent::PlaybackRestart).await;
        play_to(c, 50.0).await;
        let loads = |r: &Rig| {
            r.backend
                .calls()
                .iter()
                .filter(|c| c.starts_with("cmd loadfile"))
                .count()
        };
        let before = loads(&r);

        let c = &mut r.controller;
        c.select_audio(1).await.unwrap();
        let log = r.api.playback_log();
        assert_eq!(log.replans.len(), 1);
        let body = &log.replans[0];
        assert_eq!(body.operation, "track_change");
        assert!(body.failure.is_none());
        assert_eq!(body.selected_tracks.audio.as_ref().and_then(|t| t.index), Some(1));
        assert!((body.position_seconds - 50.0).abs() < 1e-9);
        assert_eq!(loads(&r), before + 1, "the new plan is loaded");
        let load = r.backend.calls().into_iter().rfind(|c| c.starts_with("cmd loadfile"));
        assert!(
            load.is_some_and(|l| l.contains(" aid=2,")),
            "the new plan is direct play and starts with the picked track"
        );
        assert!(
            !r.backend.calls().contains(&"set aid=2".to_owned()),
            "no local aid switch"
        );

        // The new plan from the mock is direct; force another transcode and pick the embedded subtitle.
        let c = &mut r.controller;
        c.plan.delivery = "server_transcode_hls".into();
        c.plan.subtitle.inventory = vec![SubtitleInventoryItem {
            track_id: "emb-3".into(),
            combined_index: 4,
            stream_index: Some(3),
            ..SubtitleInventoryItem::default()
        }];
        c.select_subtitle(&SubtitleChoice::Embedded { stream_index: 3 })
            .await
            .unwrap();
        let log = r.api.playback_log();
        let sub = log.replans[1].selected_tracks.subtitle.clone().unwrap();
        assert_eq!((sub.id.as_str(), sub.index), ("emb-3", Some(4)));
        assert_eq!(
            log.replans[1].selected_tracks.audio.as_ref().and_then(|t| t.index),
            Some(1),
            "audio choice kept"
        );
        // Unknown tracks fail without a request.
        let c = &mut r.controller;
        c.plan.delivery = "server_transcode_hls".into();
        assert!(
            c.select_subtitle(&SubtitleChoice::Embedded { stream_index: 9 })
                .await
                .is_err()
        );
        assert_eq!(r.api.playback_log().replans.len(), 2);
    }

    #[tokio::test]
    async fn quality_changes_replan_and_a_lowering_estimate_is_kept_for_later_replans() {
        // ADR-0014: a pick and a lowering go out as `quality_change`; the lowering's estimate rides on this attempt's
        // own Auto replans without a source, a pick or a restore drops it, and every request carries the cap.
        let mut r = rig(StartArgs {
            cap_kbps: Some(30_000),
            ..args()
        })
        .await;
        let start = r.api.playback_log().starts[0].clone();
        assert_eq!(start.quality_preference, "auto");
        assert_eq!(start.bandwidth.cap_kbps, Some(30_000));
        assert!(start.client_features.iter().any(|f| f == BUFFERING_QUALITY_FEATURE));
        let plans = |r: &Rig| -> Vec<PlanInfo> {
            r.notices
                .all()
                .into_iter()
                .filter_map(|n| match n {
                    Notice::Plan(p) => Some(*p),
                    _ => None,
                })
                .collect()
        };
        let first = plans(&r).pop().unwrap();
        assert!(first.direct_play && first.cause == "start" && first.adoption == 1);
        assert!(first.available_qualities.iter().any(|q| q.label == "1080p-high"));
        assert_eq!(first.delivered_kbps, Some(19_173));

        let c = &mut r.controller;
        c.on_event(&MpvEvent::FileLoaded).await;
        c.on_event(&MpvEvent::PlaybackRestart).await;
        play_to(c, 50.0).await;
        // A lowering after buffering.
        c.change_quality(QualityRequest {
            quality: "auto".into(),
            estimate_kbps: Some(13_421),
            estimate_source: Some("observed_rebuffer".into()),
            observed_kbps: Some(9_000),
            clear_learned_limit: false,
        })
        .await
        .unwrap();
        let lowered = plans(&r).pop().unwrap();
        assert_eq!((lowered.cause.as_str(), lowered.adoption), ("quality_change", 2));
        assert!(!lowered.direct_play);
        assert_eq!(lowered.delivery, "server_transcode_hls");
        assert!(lowered.delivered_kbps.unwrap() < 19_173);
        assert_eq!(lowered.delivered.dynamic_range.as_deref(), Some("sdr"));
        assert!(lowered.transformations.iter().any(|t| t == "hdr_to_sdr_tonemap"));
        let log = r.api.playback_log();
        let q = &log.replans[0];
        assert_eq!(q.operation, "quality_change");
        assert_eq!(
            (
                q.bandwidth.estimate_kbps,
                q.bandwidth.estimate_source.as_deref(),
                q.bandwidth.observed_kbps
            ),
            (Some(13_421), Some("observed_rebuffer"), Some(9_000))
        );
        // The client's own Auto replan repeats the estimate without a source.
        r.controller.seek_reanchor_for_test(60.0).await.unwrap();
        let log = r.api.playback_log();
        let again = &log.replans[1];
        assert_eq!(again.operation, "seek_reanchor");
        assert_eq!(
            (
                again.bandwidth.estimate_kbps,
                again.bandwidth.estimate_source.as_deref()
            ),
            (Some(13_421), None)
        );
        assert_eq!(again.bandwidth.cap_kbps, Some(30_000));
        // A pick: no estimate, and later replans keep the picked quality.
        r.controller
            .change_quality(QualityRequest {
                quality: "720p-medium".into(),
                ..QualityRequest::default()
            })
            .await
            .unwrap();
        let picked = plans(&r).pop().unwrap();
        assert_eq!(picked.quality_preference, "720p-medium");
        assert_eq!(picked.active_quality.as_deref(), Some("720p-medium"));
        assert_eq!(picked.delivered.height, Some(720));
        r.controller.seek_reanchor_for_test(70.0).await.unwrap();
        let log = r.api.playback_log();
        let after_pick = log.replans.last().unwrap();
        assert_eq!(after_pick.quality_preference, "720p-medium");
        assert_eq!(after_pick.bandwidth.estimate_kbps, None);
        // Restore quality clears the learned limit.
        r.controller
            .change_quality(QualityRequest {
                quality: "auto".into(),
                clear_learned_limit: true,
                ..QualityRequest::default()
            })
            .await
            .unwrap();
        let log = r.api.playback_log();
        assert_eq!(
            log.replans.last().unwrap().bandwidth.learned_limit.as_deref(),
            Some("clear")
        );
        assert!(plans(&r).pop().unwrap().direct_play, "back to the original file");
        // A malformed quality is refused without a request.
        let n = r.api.playback_log().replans.len();
        assert!(
            r.controller
                .change_quality(QualityRequest {
                    quality: "720p medium".into(),
                    ..QualityRequest::default()
                })
                .await
                .is_err()
        );
        assert_eq!(r.api.playback_log().replans.len(), n);
    }

    #[tokio::test]
    async fn refreshing_subtitles_keeps_a_direct_stream_and_reloads_otherwise() {
        let mut r = rig(args()).await;
        let loads = |r: &Rig| {
            r.backend
                .calls()
                .iter()
                .filter(|c| c.starts_with("cmd loadfile"))
                .count()
        };
        let before = loads(&r);
        r.controller.refresh_subtitles().await.unwrap();
        let log = r.api.playback_log();
        assert_eq!(log.replans.last().map(|b| b.operation.as_str()), Some("track_change"));
        assert_eq!(loads(&r), before, "direct play of the same stream keeps playing");
        assert!(
            matches!(r.notices.all().last(), Some(Notice::Plan(_))),
            "the UI gets the new list"
        );
        // Anything but direct play of the same stream loads the new plan.
        r.controller.plan.delivery = "server_transcode_hls".into();
        r.controller.refresh_subtitles().await.unwrap();
        assert_eq!(loads(&r), before + 1);
    }

    #[tokio::test]
    async fn sidecar_subtitles_are_downloaded_ahead_and_added_from_memory() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let served = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = Arc::clone(&served);
        tokio::spawn(async move {
            while let Ok((mut s, _)) = listener.accept().await {
                count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let mut buf = [0u8; 2048];
                let _ = s.read(&mut buf).await;
                let body = "1\r\n00:00:01,000 --> 00:00:02,000\r\nHi\r\n";
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = s.write_all(format!("{head}{body}").as_bytes()).await;
            }
        });
        let mut r = rig(args()).await;
        let c = &mut r.controller;
        c.plan.subtitle.inventory = vec![
            SubtitleInventoryItem {
                track_id: "ext-1".into(),
                source: "external".into(),
                url: Some(format!("http://127.0.0.1:{port}/sub.srt")),
                ..SubtitleInventoryItem::default()
            },
            // Embedded: the server would extract it from the whole file, so it is never fetched ahead.
            SubtitleInventoryItem {
                track_id: "emb-2".into(),
                source: "embedded".into(),
                url: Some(format!("http://127.0.0.1:{port}/2.vtt")),
                ..SubtitleInventoryItem::default()
            },
        ];
        // The start asks for it: nothing waits, and it is added as soon as it is there.
        let raw = format!("http://127.0.0.1:{port}/sub.srt");
        c.add_sidecar(&raw, Duration::ZERO).await.unwrap();
        c.tick(Instant::now()).await;
        assert!(!r.backend.calls().iter().any(|c| c.starts_with("cmd sub-add")));
        let c = &mut r.controller;
        c.prefetch_sidecars();
        tokio::time::sleep(Duration::from_millis(200)).await;
        r.backend.set_property("sid", "3").unwrap();
        c.tick(Instant::now()).await;
        let calls = r.backend.calls();
        let add = calls.iter().find(|c| c.starts_with("cmd sub-add")).unwrap();
        assert!(add.starts_with("cmd sub-add hex://310d0a"), "{add}");
        assert!(add.ends_with(" select"), "{add}");
        // Picked again: the loaded track is selected, nothing is downloaded or added again.
        let c = &mut r.controller;
        c.select_subtitle(&SubtitleChoice::External {
            track_id: "ext-1".into(),
        })
        .await
        .unwrap();
        let adds = r
            .backend
            .calls()
            .iter()
            .filter(|c| c.starts_with("cmd sub-add"))
            .count();
        assert_eq!(adds, 1);
        assert!(r.backend.calls().ends_with(&["set sid=3".to_owned()]));
        assert_eq!(
            served.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "one download, shared"
        );
    }
}
