//! Streaming quality in the player (ADR-0014), after the WebView build's `QualityUI.tsx`, `useBufferingQuality.ts`
//! and `lib/quality.ts`: the play method chip (Direct Play, Direct Stream, Transcoding), the quality menu with what
//! plays and why, a quality pick for this playback, and the buffering controller (`buffering.rs`) fed with what mpv
//! reports, with its prompt and undo pill. Everything runs on the UI thread.
use crate::app::{ctx, toast_error};
use crate::buffering::{AdoptedPlan, Controller, Event, Mode, Output, PROMPT_MS, PillKind, Rung};
use crate::playback::controller::QualityRequest;
use crate::player::{toast, with_global};
use crate::{QualityRung, Reason};
use granary_silo_api::playback::{AvailableQuality, BandwidthLimit, DegradationWarning, PlaybackSource};
use serde::Deserialize;
use slint::{ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::time::{Duration, Instant};

/// Silence on a progressive stream that makes a wait an outage.
const OUTAGE_PROGRESSIVE_MS: f64 = 4_000.0;
/// The same on segmented delivery, where the server holds a segment request while it produces it.
const OUTAGE_SEGMENTED_MS: f64 = 15_000.0;
const NETWORK_POLL: Duration = Duration::from_secs(1);
/// Media arrival before a start wait can count as a slow link (the first second also holds the server opening it).
const START_EVIDENCE_MS: f64 = 3_000.0;

/// The plan notice's fields this view reads (`PlanInfo` in playback/controller.rs).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Plan {
    pub delivery: String,
    pub decision_reason: String,
    pub direct_play: bool,
    pub degradation_warnings: Vec<String>,
    pub attempt_id: String,
    pub adoption: u64,
    pub cause: String,
    pub quality_preference: String,
    pub active_quality: Option<String>,
    pub available_qualities: Vec<AvailableQuality>,
    pub source: PlaybackSource,
    pub delivered: PlaybackSource,
    pub delivered_kbps: Option<i64>,
    pub bandwidth_limit: Option<BandwidthLimit>,
    pub transformations: Vec<String>,
    pub warnings: Vec<DegradationWarning>,
    pub cap_kbps: Option<i64>,
}

/// A rate rounded down so a limit never overstates the link; empty when unknown.
pub fn format_kbps(kbps: Option<i64>) -> String {
    crate::pages::settings::kbps_label(kbps.unwrap_or(0))
}

/// "4K", "1080p", "720p", ... from a picture size: the server's resolution classes.
pub fn resolution_label(width: Option<i64>, height: Option<i64>) -> String {
    let Some(h) = height.filter(|h| *h > 0) else {
        return String::new();
    };
    let w = width.filter(|w| *w > 0).unwrap_or((h * 16 + 4) / 9);
    match (w, h) {
        (..=640, ..=360) => "360p",
        (..=854, ..=480) => "480p",
        (..=1280, ..=962) => "720p",
        (..=2560, ..=1440) => "1080p",
        (..=4096, ..=3072) => "4K",
        _ => "8K",
    }
    .into()
}

fn codec_label(c: Option<&str>) -> String {
    let Some(c) = c.filter(|c| !c.is_empty()) else {
        return String::new();
    };
    match c.to_lowercase().as_str() {
        "h264" | "avc" => "H.264",
        "hevc" | "h265" => "HEVC",
        "av1" => "AV1",
        "vp9" => "VP9",
        "mpeg2video" => "MPEG-2",
        "vc1" => "VC-1",
        "aac" => "AAC",
        "ac3" => "Dolby Digital",
        "eac3" => "Dolby Digital+",
        "truehd" => "TrueHD",
        "dts" => "DTS",
        "flac" => "FLAC",
        "opus" => "Opus",
        "mp3" => "MP3",
        _ => return c.to_uppercase(),
    }
    .into()
}

fn range_label(r: Option<&str>) -> String {
    match r.unwrap_or_default().to_lowercase().as_str() {
        "" => String::new(),
        "sdr" => "SDR".into(),
        "hdr10" => "HDR10".into(),
        "hdr10plus" | "hdr10+" => "HDR10+".into(),
        "hlg" => "HLG".into(),
        "dolby_vision" | "dovi" => "Dolby Vision".into(),
        other => other.to_uppercase(),
    }
}

fn channels_label(n: Option<i64>) -> String {
    match n {
        None | Some(0) => String::new(),
        Some(1) => "mono".into(),
        Some(2) => "stereo".into(),
        Some(6) => "5.1".into(),
        Some(8) => "7.1".into(),
        Some(n) => format!("{n} ch"),
    }
}

fn join(parts: &[String]) -> String {
    parts
        .iter()
        .filter(|p| !p.is_empty())
        .cloned()
        .collect::<Vec<_>>()
        .join(" · ")
}

/// One line about a stream: "4K · HEVC · HDR10 · 19.1 Mbps".
fn stream_line(s: &PlaybackSource, kbps: Option<i64>) -> String {
    join(&[
        resolution_label(s.width, s.height),
        codec_label(s.video_codec.as_deref()),
        range_label(s.dynamic_range.as_deref()),
        format_kbps(kbps.or(s.bitrate_kbps)),
    ])
}

fn audio_line(s: &PlaybackSource) -> String {
    [codec_label(s.audio_codec.as_deref()), channels_label(s.audio_channels)]
        .into_iter()
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Method {
    DirectPlay,
    DirectStream,
    Transcode,
}

fn play_method(p: &Plan) -> Method {
    if p.direct_play || p.delivery == "original_http" {
        Method::DirectPlay
    } else if p.delivery.starts_with("server_transcode")
        || p.transformations
            .iter()
            .any(|t| t.starts_with("video_to") || t == "audio_to_aac")
    {
        Method::Transcode
    } else {
        Method::DirectStream
    }
}

fn converts_video(p: &Plan) -> bool {
    if p.transformations
        .iter()
        .any(|t| t.starts_with("video_to") || t == "hdr_to_sdr_tonemap")
    {
        return true;
    }
    let (a, b) = (&p.source, &p.delivered);
    (a.video_codec.is_some() && b.video_codec.is_some() && a.video_codec != b.video_codec)
        || matches!((a.height, b.height), (Some(x), Some(y)) if y < x)
}

/// The method's key: `direct_play`, `direct_stream`, `transcode` or `transcode_audio`.
fn method_key(p: &Plan) -> &'static str {
    match play_method(p) {
        Method::DirectPlay => "direct_play",
        Method::DirectStream => "direct_stream",
        Method::Transcode if converts_video(p) => "transcode",
        Method::Transcode => "transcode_audio",
    }
}

/// "1080p · 6 Mbps" for what the player receives.
fn delivered_summary(p: &Plan) -> String {
    let r = p.delivered.dynamic_range.as_deref().unwrap_or_default().to_lowercase();
    let hdr = match r.as_str() {
        "" | "sdr" => String::new(),
        "dolby_vision" | "dovi" => "DV".into(),
        "hdr10plus" => "HDR10+".into(),
        other => other.to_uppercase(),
    };
    join(&[
        resolution_label(p.delivered.width, p.delivered.height),
        hdr,
        format_kbps(p.delivered_kbps),
    ])
}

fn quality_name(p: &Plan, label: Option<&str>) -> String {
    let Some(l) = label.filter(|l| !l.is_empty()) else {
        return String::new();
    };
    p.available_qualities
        .iter()
        .find(|q| q.label == l)
        .and_then(|q| q.display_name.clone())
        .unwrap_or_else(|| l.to_owned())
}

fn reason(kind: &str, key: &str, a: String, b: String) -> Reason {
    Reason {
        kind: kind.into(),
        key: key.into(),
        a: a.into(),
        b: b.into(),
    }
}

/// Why the plan plays the way it does: the server's reason, what was changed, and what the server warned about.
/// Keys are translated by the UI (`Player.reason-text`); server warning text without a key is shown as written.
fn explain(p: &Plan) -> Vec<Reason> {
    let method = play_method(p);
    let mut out = Vec::new();
    let why = match p.decision_reason.as_str() {
        "quality_fixed_rung" => Some("picked"),
        "quality_bandwidth_cap" => Some("cap"),
        "quality_bandwidth_limit" => Some("bandwidth"),
        "quality_device_limit" => Some("device"),
        "container_normalization" => Some("container"),
        "hls_packaging_required" => Some("packaging"),
        "audio_adaptation" => Some("audio"),
        "subtitle_burn_in_required" => Some("burn_in"),
        "client_managed_dynamic_range" | "client_dv8_base_layer" | "client_dv7_to_hdr10" | "client_dv7_to_dv81" => {
            Some("client_range")
        }
        "evidence_insufficient_for_direct" | "copy_exhausted" => Some("unconfirmed"),
        _ => None,
    };
    let direct = matches!(
        p.decision_reason.as_str(),
        "direct_play" | "validated_original_playback" | "quality_auto_source" | "quality_original" | ""
    );
    match why {
        Some("cap") => out.push(reason(
            "why",
            "cap",
            format_kbps(p.cap_kbps),
            format_kbps(p.source.bitrate_kbps),
        )),
        Some(k) => out.push(reason(
            "why",
            k,
            quality_name(p, p.active_quality.as_deref().or(Some(&p.quality_preference))),
            String::new(),
        )),
        None if method == Method::DirectPlay || direct => out.push(reason(
            "why",
            if p.quality_preference == "auto" {
                "auto_original"
            } else {
                "original"
            },
            String::new(),
            String::new(),
        )),
        None => out.push(reason("why", "other", p.decision_reason.clone(), String::new())),
    }
    if let Some(l) = &p.bandwidth_limit {
        out.push(reason("why", "learned", format_kbps(Some(l.kbps)), String::new()));
    }
    let mut changes = 0;
    if method != Method::DirectPlay {
        let from = resolution_label(p.source.width, p.source.height);
        let to = resolution_label(p.delivered.width, p.delivered.height);
        if !from.is_empty() && !to.is_empty() && from != to {
            out.push(reason("change", "resolution", from, to));
            changes += 1;
        }
        let (fk, tk) = (p.source.bitrate_kbps.unwrap_or(0), p.delivered_kbps.unwrap_or(0));
        if fk > 0 && tk > 0 && (tk as f64) < fk as f64 * 0.95 {
            out.push(reason(
                "change",
                "bitrate",
                format_kbps(Some(fk)),
                format_kbps(Some(tk)),
            ));
            changes += 1;
        }
    }
    for t in &p.transformations {
        let key = match t.as_str() {
            "video_to_h264" => "video_h264",
            "video_to_hevc" => "video_hevc",
            "audio_to_aac" => "audio_aac",
            "hdr_to_sdr_tonemap" => "tone_map",
            "server_dv7_to_hdr10" | "client_dv7_to_hdr10" => "dv_to_hdr10",
            "server_dv7_to_dv81" | "client_dv7_to_dv81" => "dv_to_dv81",
            _ => "other",
        };
        out.push(reason("change", key, t.clone(), String::new()));
        changes += 1;
    }
    if method == Method::DirectStream && changes == 0 {
        out.push(reason("change", "remux", String::new(), String::new()));
    }
    for w in &p.warnings {
        // A warning that only repeats a listed change (the tone mapping) is not shown twice.
        if w.code == "hdr_tone_mapped" && p.transformations.iter().any(|t| t == "hdr_to_sdr_tonemap") {
            continue;
        }
        let key = match w.code.as_str() {
            "subtitle_burn_in" => "burn_in",
            "bandwidth_cap_applied" => "cap",
            "quality_reduction_unavailable" => "no_lower",
            "quality_preference_normalized" => "normalized",
            "hdr_range_assumed_hdr10" => "assumed_hdr10",
            "dolby_vision_enhancement_layer_discarded" => "dv_layer",
            "dolby_vision_strip_unsupported_by_source" => "dv_strip",
            _ => "raw",
        };
        let raw = if w.message.is_empty() {
            w.code.clone()
        } else {
            w.message.clone()
        };
        out.push(reason("warning", key, raw, String::new()));
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Status {
    None,
    Playing,
    Paused,
    Seeking,
    Loading,
    Waiting,
    Other,
}

#[derive(Default)]
struct Net {
    last_data_at: f64,
    bytes: f64,
    ms: f64,
    outage: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Awaiting {
    Controller,
    Pick,
}

struct View {
    epoch: Instant,
    controller: Option<Controller>,
    /// The title the controller belongs to; its answer and notices belong to the title.
    title: String,
    enabled: bool,
    mode: Mode,
    plan: Option<Plan>,
    adoption: String,
    attempt: String,
    status: Status,
    plan_played: bool,
    awaiting: Option<Awaiting>,
    net: std::rc::Rc<RefCell<Net>>,
    delivered: std::rc::Rc<std::cell::Cell<f64>>,
    obscured: bool,
    announced: String,
    last_method: String,
    deadline: Option<slint::Timer>,
    poll: Option<slint::Timer>,
    pill_tick: Option<slint::Timer>,
}

thread_local! {
    static VIEW: RefCell<View> = RefCell::new(View {
        epoch: Instant::now(),
        controller: None,
        title: String::new(),
        enabled: false,
        mode: Mode::Always,
        plan: None,
        adoption: String::new(),
        attempt: String::new(),
        status: Status::None,
        plan_played: false,
        awaiting: None,
        net: std::rc::Rc::default(),
        delivered: std::rc::Rc::default(),
        obscured: false,
        announced: String::new(),
        last_method: String::new(),
        deadline: None,
        poll: None,
        pill_tick: None,
    });
}

fn now_ms() -> f64 {
    VIEW.with(|v| v.borrow().epoch.elapsed().as_secs_f64() * 1000.0)
}

/// A playback of `title` starts. `enabled`: a video outside a Watch Party (the controller does not act in rooms).
pub fn begin(title: &str, enabled: bool, mode: Mode) {
    VIEW.with(|v| {
        let mut v = v.borrow_mut();
        v.mode = mode;
        if v.title == title && v.enabled == enabled {
            if let Some(c) = &mut v.controller {
                c.set_mode(mode);
            }
            return;
        }
        v.title = title.to_owned();
        v.enabled = enabled;
        v.adoption.clear();
        v.attempt.clear();
        v.status = Status::None;
        v.controller = enabled.then(|| {
            let mut c = Controller::new(mode);
            let net = v.net.clone();
            let throughput = move || {
                let n = net.borrow();
                (n.ms >= 1000.0).then(|| n.bytes * 8.0 / n.ms)
            };
            let net = v.net.clone();
            let delivered = v.delivered.clone();
            c.start_evidence = Box::new(move || {
                let n = net.borrow();
                let k = (n.ms >= START_EVIDENCE_MS).then(|| n.bytes * 8.0 / n.ms);
                let d = delivered.get();
                k.is_some_and(|k| d > 0.0 && k < d)
            });
            c.throughput = Box::new(throughput);
            c
        });
    });
    render();
}

/// Playback is over.
pub fn end() {
    VIEW.with(|v| {
        let mut v = v.borrow_mut();
        v.controller = None;
        v.awaiting = None;
        v.announced.clear();
        v.last_method.clear();
        v.title.clear();
        v.plan = None;
        v.poll = None;
        v.deadline = None;
        v.pill_tick = None;
        v.status = Status::None;
    });
    with_global(|p| {
        p.set_method(SharedString::default());
        p.set_pill(SharedString::default());
    });
}

fn handle(e: Event) {
    let now = now_ms();
    let out = VIEW.with(|v| {
        let mut v = v.borrow_mut();
        let Some(c) = &mut v.controller else { return Vec::new() };
        c.handle(e, now);
        c.take_output()
    });
    outputs(out);
}

fn outputs(out: Vec<Output>) {
    for o in out {
        match o {
            Output::Notice { key } => {
                let summary = VIEW.with(|v| v.borrow().plan.as_ref().map(delivered_summary).unwrap_or_default());
                let method = VIEW.with(|v| v.borrow().plan.as_ref().map(method_key).unwrap_or_default());
                with_global(|p| toast(p.invoke_notice_text(key.into(), method.into(), summary.into())));
            }
            Output::Replan { body } => {
                VIEW.with(|v| v.borrow_mut().awaiting = Some(Awaiting::Controller));
                let request = QualityRequest {
                    quality: body.quality_preference,
                    estimate_kbps: body.bandwidth_estimate_kbps,
                    estimate_source: body.bandwidth_estimate_source,
                    observed_kbps: body.observed_throughput_kbps,
                    clear_learned_limit: body.learned_limit.as_deref() == Some("clear"),
                };
                send(request, false);
            }
            Output::PromptShown | Output::UndoShown => {}
        }
    }
    render();
}

/// A replan to the host; a failure tells the controller (or refuses the pick).
fn send(request: QualityRequest, pick: bool) {
    let attempt = VIEW.with(|v| v.borrow().attempt.clone());
    crate::shim::async_runtime::spawn(async move {
        let host = ctx().state::<crate::playback::host::PlayerHost>();
        if let Err(e) = crate::playback::commands::player_quality(host, request).await {
            let _ = slint::invoke_from_event_loop(move || {
                // Another playback by now: the failure is not its own.
                if VIEW.with(|v| v.borrow().controller.is_none() || v.borrow().attempt != attempt) {
                    return;
                }
                toast_error(&e);
                VIEW.with(|v| v.borrow_mut().awaiting = None);
                handle(if pick { Event::PickRefused } else { Event::ReplanFailed });
            });
        }
    });
}

/// A new plan (or an in-place update of one): the chip, the menu, the controller and the announcement.
pub fn on_plan(json: &serde_json::Value) {
    let Ok(plan) = serde_json::from_value::<Plan>(json.clone()) else {
        return;
    };
    let key = format!("{}:{}", plan.attempt_id, plan.adoption);
    let fresh = VIEW.with(|v| {
        let mut v = v.borrow_mut();
        v.delivered.set(plan.delivered_kbps.unwrap_or(0) as f64);
        v.plan = Some(plan.clone());
        v.adoption != key
    });
    show_plan(&plan);
    announce(&plan, &key);
    if !fresh {
        return;
    }
    let now = now_ms();
    let (attempt_changed, waiting) = VIEW.with(|v| {
        let mut v = v.borrow_mut();
        let changed = !v.attempt.is_empty() && v.attempt != plan.attempt_id;
        v.attempt = plan.attempt_id.clone();
        v.adoption = key.clone();
        *v.net.borrow_mut() = Net {
            last_data_at: now,
            ..Net::default()
        };
        v.plan_played = false;
        v.status = Status::None;
        (changed, v.awaiting.take())
    });
    if attempt_changed {
        handle(Event::NewAttempt);
    }
    let adopted = AdoptedPlan {
        plan_id: key,
        delivered_kbps: plan.delivered_kbps.unwrap_or(0) as f64,
        quality: plan.quality_preference.clone(),
        active_quality: plan.active_quality.clone(),
        available_qualities: plan
            .available_qualities
            .iter()
            .map(|q| Rung {
                label: q.label.clone(),
                bitrate_kbps: q.bitrate_kbps.map(|k| k as f64),
            })
            .collect(),
        degradation_warnings: plan.degradation_warnings.clone(),
    };
    match (plan.cause.as_str(), waiting) {
        ("quality_change", Some(Awaiting::Pick)) => {
            handle(Event::QualityChanged);
            handle(Event::PlanAdopted {
                plan: adopted,
                controller_initiated: None,
            });
        }
        ("quality_change", Some(Awaiting::Controller)) => handle(Event::PlanAdopted {
            plan: adopted,
            controller_initiated: None,
        }),
        _ => handle(Event::PlanAdopted {
            plan: adopted,
            controller_initiated: Some(false),
        }),
    }
    ensure_poll();
}

/// How it plays, once per loaded plan: every conversion says so with its reason; Direct Play is announced when a
/// playback starts or comes back to it.
fn announce(plan: &Plan, key: &str) {
    let method = method_key(plan);
    let changed = VIEW.with(|v| {
        let mut v = v.borrow_mut();
        if v.announced == key {
            return None;
        }
        v.announced = key.to_owned();
        let changed = v.last_method != method;
        v.last_method = method.to_owned();
        Some(changed)
    });
    let Some(changed) = changed else { return };
    let summary = delivered_summary(plan);
    let first = explain(plan).into_iter().next();
    with_global(|p| {
        let head = p.invoke_method_text(method.into(), summary.into());
        if method != "direct_play" {
            let why = first
                .map(|r| p.invoke_reason_text(r.kind, r.key, r.a, r.b))
                .unwrap_or_default();
            toast(if why.is_empty() {
                head
            } else {
                format!("{head} — {why}").into()
            });
        } else if changed {
            toast(head);
        } else {
            let warnings: Vec<_> = explain(plan)
                .into_iter()
                .filter(|r| r.kind == "warning")
                .map(|r| p.invoke_reason_text(r.kind, r.key, r.a, r.b).to_string())
                .collect();
            if !warnings.is_empty() {
                toast(warnings.join(" · "));
            }
        }
    });
}

fn show_plan(plan: &Plan) {
    let method = method_key(plan);
    let res = {
        let r = resolution_label(plan.delivered.width, plan.delivered.height);
        if !r.is_empty() {
            r
        } else if plan.quality_preference == "auto" {
            "Auto".into()
        } else {
            plan.quality_preference.clone()
        }
    };
    let pref = if plan.quality_preference.is_empty() {
        "auto"
    } else {
        plan.quality_preference.as_str()
    };
    let rungs: Vec<QualityRung> = plan
        .available_qualities
        .iter()
        .map(|q| QualityRung {
            label: q.label.clone().into(),
            name: q.display_name.clone().unwrap_or_else(|| q.label.clone()).into(),
            original: q.preserves_source,
            rate: format_kbps(q.bitrate_kbps).into(),
            selected: pref == q.label,
        })
        .collect();
    let (hint, hint_value) = match (&plan.bandwidth_limit, plan.cap_kbps) {
        (Some(l), _) => ("limited", format_kbps(Some(l.kbps))),
        (None, Some(c)) if c > 0 => ("capped", format_kbps(Some(c))),
        _ => ("", String::new()),
    };
    let now_rung = if pref == "auto" {
        quality_name(plan, plan.active_quality.as_deref())
    } else {
        String::new()
    };
    let reasons = explain(plan);
    let direct = play_method(plan) == Method::DirectPlay;
    with_global(|p| {
        p.set_method(method.into());
        p.set_method_summary(delivered_summary(plan).into());
        p.set_res(res.into());
        p.set_q_original(stream_line(&plan.source, None).into());
        p.set_q_original_audio(audio_line(&plan.source).into());
        p.set_q_playing(if direct {
            SharedString::default()
        } else {
            stream_line(&plan.delivered, plan.delivered_kbps).into()
        });
        p.set_q_playing_audio(if direct {
            SharedString::default()
        } else {
            audio_line(&plan.delivered).into()
        });
        p.set_reasons(ModelRc::new(VecModel::from(reasons)));
        p.set_rungs(ModelRc::new(VecModel::from(rungs)));
        p.set_auto_selected(pref == "auto");
        p.set_auto_hint(hint.into());
        p.set_auto_value(hint_value.into());
        p.set_now_rung(now_rung.into());
        p.set_in_party(crate::party::active());
    });
}

/// Player state reports become the controller's media events.
pub fn on_state(active: bool, paused: bool, phase: &str, buffering: bool) {
    let next = if !active {
        Status::None
    } else if paused {
        Status::Paused
    } else if phase == "seeking" {
        Status::Seeking
    } else if phase == "loading" {
        Status::Loading
    } else if buffering || phase == "buffering" {
        Status::Waiting
    } else if phase == "playing" {
        Status::Playing
    } else {
        Status::Other
    };
    let (prev, played) = VIEW.with(|v| {
        let mut v = v.borrow_mut();
        let prev = v.status;
        v.status = next;
        if next == Status::Playing {
            v.plan_played = true;
        }
        (prev, v.plan_played)
    });
    if next == prev {
        return;
    }
    match next {
        Status::Playing => handle(Event::Playing),
        Status::Paused | Status::Other => handle(Event::Pause),
        Status::Seeking => {
            handle(Event::Seek);
            handle(Event::Waiting {
                cause: Some("seek".into()),
            });
        }
        // A reload of a source that played; before that, the start's own wait.
        Status::Loading => handle(Event::Waiting {
            cause: played.then(|| "reload".into()),
        }),
        Status::Waiting => handle(Event::Waiting { cause: None }),
        Status::None => {}
    }
}

/// The pill cannot be seen: a menu, another prompt or the mini player covers it.
pub fn set_obscured(obscured: bool) {
    let changed = VIEW.with(|v| {
        let mut v = v.borrow_mut();
        let changed = v.obscured != obscured;
        v.obscured = obscured;
        changed
    });
    if changed {
        handle(if obscured {
            Event::PillObscured
        } else {
            Event::PillUnobscured
        });
    }
}

/// How media arrives: outages and the plan's throughput, from mpv's cache once a second.
fn ensure_poll() {
    let running = VIEW.with(|v| v.borrow().poll.is_some() || v.borrow().controller.is_none());
    if running {
        return;
    }
    let timer = slint::Timer::default();
    timer.start(slint::TimerMode::Repeated, NETWORK_POLL, || {
        // Paused: no outage to watch for, and the pause does not count as silence.
        let paused = VIEW.with(|v| {
            let v = v.borrow();
            let paused = matches!(v.status, Status::Paused);
            if paused {
                v.net.borrow_mut().last_data_at = now_ms();
            }
            paused
        });
        if paused {
            return;
        }
        crate::shim::async_runtime::spawn(async {
            let host = ctx().state::<crate::playback::host::PlayerHost>();
            let Ok(Some(r)) = crate::playback::commands::player_network(host).await else {
                return;
            };
            let _ = slint::invoke_from_event_loop(move || {
                let now = now_ms();
                let event = VIEW.with(|v| {
                    let v = v.borrow();
                    let limit = match &v.plan {
                        Some(p) if p.delivery.contains("hls") => OUTAGE_SEGMENTED_MS,
                        _ => OUTAGE_PROGRESSIVE_MS,
                    };
                    let waiting = matches!(v.status, Status::Waiting | Status::Loading);
                    let mut n = v.net.borrow_mut();
                    let speed = r.cache_speed.unwrap_or(0.0);
                    if speed > 0.0 {
                        n.bytes += speed * NETWORK_POLL.as_secs_f64();
                        n.ms += NETWORK_POLL.as_secs_f64() * 1000.0;
                    }
                    // A demuxer that has all it wants is not a silent link.
                    if speed > 0.0 || r.cache_idle {
                        n.last_data_at = now;
                    }
                    if !n.outage && waiting && now - n.last_data_at >= limit {
                        n.outage = true;
                        Some(Event::TransportErrorStart)
                    } else if n.outage && speed > 0.0 {
                        n.outage = false;
                        Some(Event::TransportErrorEnd)
                    } else {
                        None
                    }
                });
                if let Some(e) = event {
                    handle(e);
                }
            });
        });
    });
    VIEW.with(|v| v.borrow_mut().poll = Some(timer));
}

/// Show the pill and keep the controller's timers running.
fn render() {
    let now = now_ms();
    let (pill, busy, deadline) = VIEW.with(|v| {
        let v = v.borrow();
        match &v.controller {
            Some(c) => (c.visible_pill(now), c.busy(), c.next_deadline()),
            None => (None, false, None),
        }
    });
    with_global(|p| {
        p.set_quality_busy(busy);
        match pill {
            Some((kind, left)) => {
                p.set_pill(if kind == PillKind::Prompt { "prompt" } else { "undo" }.into());
                p.set_pill_left((left / PROMPT_MS).clamp(0.0, 1.0) as f32);
            }
            None => p.set_pill(SharedString::default()),
        }
    });
    let deadline_timer = deadline.map(|d| {
        let t = slint::Timer::default();
        let wait = Duration::from_millis((d - now).max(0.0) as u64 + 5);
        t.start(slint::TimerMode::SingleShot, wait, || {
            let now = now_ms();
            let out = VIEW.with(|v| {
                let mut v = v.borrow_mut();
                let Some(c) = &mut v.controller else { return Vec::new() };
                c.advance(now);
                c.take_output()
            });
            outputs(out);
        });
        t
    });
    let tick = pill.map(|_| {
        let t = slint::Timer::default();
        t.start(slint::TimerMode::Repeated, Duration::from_millis(250), || {
            let now = now_ms();
            let pill = VIEW.with(|v| v.borrow().controller.as_ref().and_then(|c| c.visible_pill(now)));
            with_global(|p| {
                if let Some((_, left)) = pill {
                    p.set_pill_left((left / PROMPT_MS).clamp(0.0, 1.0) as f32);
                }
            });
        });
        t
    });
    VIEW.with(|v| {
        let mut v = v.borrow_mut();
        v.deadline = deadline_timer;
        if tick.is_none() || v.pill_tick.is_none() {
            v.pill_tick = tick;
        }
    });
}

/// The pill's buttons: `lower`, `keep`, `restore`, `back`.
pub fn pill_act(kind: &str) {
    handle(match kind {
        "lower" => Event::SelectLower,
        "keep" => Event::SelectKeep,
        "restore" => Event::SelectRestore,
        _ => Event::Back,
    });
}

/// A pick from the quality menu: holds for this playback only.
pub fn pick(label: &str) {
    tracing::info!(quality = label, "quality picked");
    handle(Event::PickSent);
    VIEW.with(|v| v.borrow_mut().awaiting = Some(Awaiting::Pick));
    send(
        QualityRequest {
            quality: label.to_owned(),
            estimate_kbps: None,
            estimate_source: None,
            observed_kbps: None,
            clear_learned_limit: false,
        },
        true,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels() {
        assert_eq!(format_kbps(Some(950)), "950 kbps");
        assert_eq!(format_kbps(Some(6_000)), "6 Mbps");
        assert_eq!(format_kbps(Some(19_150)), "19 Mbps");
        assert_eq!(format_kbps(Some(5_480)), "5.4 Mbps");
        assert_eq!(resolution_label(Some(3840), Some(1600)), "4K");
        assert_eq!(resolution_label(Some(1920), Some(800)), "1080p");
        assert_eq!(resolution_label(None, Some(720)), "720p");
        let mut p = Plan {
            delivery: "server_transcode_hls".into(),
            transformations: vec!["audio_to_aac".into()],
            ..Plan::default()
        };
        assert_eq!(method_key(&p), "transcode_audio");
        p.transformations.push("video_to_h264".into());
        assert_eq!(method_key(&p), "transcode");
        p.delivery = "original_http".into();
        assert_eq!(method_key(&p), "direct_play");
        let remux = Plan {
            delivery: "remux_hls".into(),
            quality_preference: "auto".into(),
            ..Plan::default()
        };
        assert_eq!(method_key(&remux), "direct_stream");
        let keys: Vec<String> = explain(&remux)
            .iter()
            .map(|r| format!("{}.{}", r.kind, r.key))
            .collect();
        assert_eq!(keys, ["why.auto_original", "change.remux"].map(String::from));
    }
}
