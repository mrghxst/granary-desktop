//! Watch Together on the UI side, after the WebView's `TogetherProvider.tsx` and `lib/together.ts` (themselves after
//! `silo-server/web/src/player/hooks/useWatchTogether{RoomConnection,PlaybackSync}.ts@749db96a`): the room's
//! selection starts here at the room's position, the playback session is attached to the room, transport commands
//! run at their `execute_at` on the server's clock, readiness is acknowledged once the player settled, and the
//! viewer's own play/pause/seek become `transport_request`s (or are refused when only the host controls playback).
//! `together.rs` owns the socket; everything here runs on the UI thread.
use crate::app::{ctx, spawn, toast, toast_error};
use crate::nav::Route;
use crate::silo::CommandError;
use crate::{AppWindow, Party, PartyMember};
use serde::{Deserialize, Deserializer};
use slint::{ComponentHandle, ModelRc, SharedString, Timer, TimerMode, VecModel};
use std::cell::RefCell;

use std::time::Duration;

/// Pings come quickly until a few clock samples are in, then rarely.
const FAST_PINGS: u32 = 5;
const SLOW_PING_TICKS: u32 = 15;
/// The report timer ticks at the readiness retry rate; plain state reports go every third tick (1.5 s).
const TICK_MS: u64 = 500;
const REPORT_TICKS: u32 = 3;
/// A play command closer than this to where we already are does not seek.
const DRIFT_SECONDS: f64 = 0.75;

/// HTTP sends ids as strings, socket frames as numbers.
fn id<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(match serde_json::Value::deserialize(d)? {
        serde_json::Value::String(s) => s,
        serde_json::Value::Number(n) => n.to_string(),
        _ => String::new(),
    })
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct Member {
    display_name: String,
    is_host: bool,
    is_self: bool,
    connected: bool,
    is_ready: Option<bool>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct Room {
    #[serde(deserialize_with = "id")]
    room_id: String,
    phase: String,
    playback_state: String,
    selection_revision: i64,
    #[serde(deserialize_with = "id")]
    selected_content_id: String,
    #[serde(deserialize_with = "id")]
    selected_file_id: String,
    code: String,
    is_paused: bool,
    anchor_position_seconds: f64,
    anchor_updated_at: String,
    generation: i64,
    member_count: i64,
    self_role: String,
    self_can_control_transport: bool,
    self_ignore_wait: bool,
    attached_session_id: Option<String>,
    members: Option<Vec<Member>>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct Command {
    command_id: String,
    session_id: Option<String>,
    selection_revision: i64,
    action: String,
    position_seconds: f64,
    execute_at: String,
    playback_state: String,
}

/// Milliseconds since 1970 of an RFC 3339 time, fractions included.
fn unix_ms(t: &str) -> Option<f64> {
    let whole = crate::dates::unix_seconds(t)? as f64 * 1000.0;
    let frac = t
        .get(19..)
        .and_then(|r| r.strip_prefix('.'))
        .map(|r| r.chars().take_while(char::is_ascii_digit).collect::<String>())
        .filter(|d| !d.is_empty())
        .and_then(|d| format!("0.{d}").parse::<f64>().ok())
        .unwrap_or(0.0);
    Some(whole + frac * 1000.0)
}

fn now_ms() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64() * 1000.0)
        .unwrap_or(0.0)
}

/// One ping/pong exchange: the server clock minus ours (ms) and the round trip.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Sample {
    offset: f64,
    rtt: f64,
}

fn clock_sample(client_sent: f64, server_received: f64, server_sent: f64, client_received: f64) -> Option<Sample> {
    let rtt = client_received - client_sent - (server_sent - server_received);
    (rtt >= 0.0).then_some(Sample {
        offset: (server_received - client_sent + (server_sent - client_received)) / 2.0,
        rtt,
    })
}

/// The offset of the quickest recent sample (the least queueing).
fn clock_offset(samples: &[Sample]) -> Option<f64> {
    samples.iter().min_by(|a, b| a.rtt.total_cmp(&b.rtt)).map(|s| s.offset)
}

/// Where the room is for a command at server time `now` (ms): a playing room moves on at 1x past `execute_at`.
fn command_position(c: &Command, now: f64) -> f64 {
    match unix_ms(&c.execute_at) {
        Some(at) if c.playback_state == "playing" && now > at => c.position_seconds + (now - at) / 1000.0,
        _ => c.position_seconds,
    }
}

/// Milliseconds until a command is due, on our clock.
fn command_delay(c: &Command, now_local: f64, offset: f64) -> f64 {
    unix_ms(&c.execute_at).map_or(0.0, |at| (at - offset - now_local).max(0.0))
}

/// Where the room is from a snapshot (its anchor, moving on at 1x while playing).
fn anchor_position(r: &Room, now: f64) -> f64 {
    match unix_ms(&r.anchor_updated_at) {
        Some(at) if r.playback_state == "playing" && !r.is_paused && now > at => {
            r.anchor_position_seconds + (now - at) / 1000.0
        }
        _ => r.anchor_position_seconds,
    }
}

/// How far from a seek's destination an acknowledgement may land (`realtime-api.md`, "Room playback readiness").
fn seek_tolerance(host: bool, ahead: bool) -> f64 {
    match (host, ahead) {
        (true, _) => 15.0,
        (false, true) => 1.0,
        (false, false) => 5.0,
    }
}

/// This viewer's member entry says it is ready (older servers list no members: assume not).
fn self_ready(r: &Room) -> bool {
    r.members
        .as_ref()
        .is_some_and(|m| m.iter().any(|m| m.is_self && m.is_ready == Some(true)))
}

/// The command this viewer may acknowledge now, if any.
fn ready_command<'a>(
    r: &Room,
    c: Option<&'a Command>,
    applied: Option<&str>,
    session: &str,
    settling: bool,
    position: f64,
) -> Option<&'a str> {
    let catching_up = r.self_ignore_wait;
    let attached = r.attached_session_id.as_deref().is_none_or(|a| a == session);
    if !attached || (r.playback_state != "waiting" && !catching_up) {
        return None;
    }
    let c = c?;
    let fits = (c.playback_state == r.playback_state || catching_up)
        && c.selection_revision == r.selection_revision
        && c.session_id.as_deref().is_none_or(|s| s == session)
        && applied == Some(c.command_id.as_str())
        && !settling;
    if !fits {
        return None;
    }
    if r.playback_state == "waiting" && c.action == "seek" {
        let off = position - c.position_seconds;
        if off.abs() > seek_tolerance(r.self_role == "host", off > 0.0) {
            return None;
        }
    }
    Some(&c.command_id)
}

#[derive(Default)]
struct State {
    room: Option<Room>,
    server: String,
    link: String,
    command: Option<Command>,
    offset: f64,
    samples: Vec<Sample>,
    applied: Option<String>,
    started: Option<String>,
    attached: Option<String>,
    epoch: u64,
    /// The playing session (from the player's plan), while a file plays.
    session: Option<String>,
    busy: bool,
    error: String,
    pings: u32,
    ticks: u32,
    ping: Timer,
    report: Timer,
    due: Timer,
    /// Whether each server offers Watch Together to this profile (asked once per server).
    offered: Option<bool>,
    profile_epoch: u64,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State {
        link: "closed".into(),
        ..State::default()
    });
}

fn with<T>(f: impl FnOnce(&mut State) -> T) -> T {
    STATE.with(|s| f(&mut s.borrow_mut()))
}

fn word(key: &str) -> SharedString {
    ctx()
        .win
        .upgrade()
        .map(|w| w.global::<Party>().invoke_word(key.into()))
        .unwrap_or_default()
}

fn send(frame: serde_json::Value) {
    crate::shim::async_runtime::spawn(async move {
        let _ = crate::together::together_send(ctx().state(), frame).await;
    });
}

/// The room's selection is what plays here (not something the viewer opened on the side).
fn on_selection(s: &State) -> bool {
    s.session.is_some()
        && s.room.as_ref().is_some_and(|r| {
            !r.selected_content_id.is_empty()
                && crate::player::playing_id().as_deref() == Some(r.selected_content_id.as_str())
        })
}

/// A Watch Party is joined: the room, not autoplay, decides what plays next.
pub fn active() -> bool {
    with(|s| s.room.is_some())
}

fn reset(s: &mut State) {
    s.room = None;
    s.command = None;
    s.applied = None;
    s.started = None;
    s.attached = None;
    s.samples.clear();
    s.offset = 0.0;
    s.ping.stop();
    s.report.stop();
    s.due.stop();
}

/// Socket frames and link status from `together.rs` (any thread).
pub fn on_event(payload: serde_json::Value) {
    let _ = slint::invoke_from_event_loop(move || {
        match payload.get("kind").and_then(|k| k.as_str()) {
            Some("status") => status(&payload),
            Some("frame") => frame(payload.get("frame").cloned().unwrap_or_default()),
            _ => {}
        }
        sync();
    });
}

fn status(p: &serde_json::Value) {
    process_status(p, ping);
}

fn process_status(p: &serde_json::Value, first_ping: impl FnOnce()) {
    let state = p.get("state").and_then(|v| v.as_str()).unwrap_or("closed").to_owned();
    let reason = p.get("reason").and_then(|v| v.as_str()).unwrap_or("left").to_owned();
    let was_playing = with(|s| {
        s.link.clone_from(&state);
        match state.as_str() {
            "connected" => {
                s.epoch += 1;
                s.pings = 0;
                s.ping.start(TimerMode::Repeated, Duration::from_secs(1), ping);
                false
            }
            "closed" => {
                let was = s.room.is_some() && s.session.is_some();
                reset(s);
                was
            }
            _ => false,
        }
    });
    if state == "connected" {
        first_ping();
    }
    if state != "closed" {
        return;
    }
    match reason.as_str() {
        "room_closed" => {
            toast(word("endedByHost"));
            if was_playing {
                crate::player::room_stop();
            }
        }
        "connection_replaced" => {
            toast(word("replaced"));
            if was_playing {
                crate::player::room_pause(true);
            }
        }
        "left" => {}
        _ => toast(word("lost")),
    }
}

fn frame(f: serde_json::Value) {
    match f.get("type").and_then(|t| t.as_str()) {
        Some("snapshot") => {
            let Some(next) = f
                .get("room")
                .cloned()
                .and_then(|r| serde_json::from_value::<Room>(r).ok())
            else {
                return;
            };
            with(|s| {
                let older = s
                    .room
                    .as_ref()
                    .is_some_and(|c| c.room_id == next.room_id && c.generation > next.generation);
                if s.room.as_ref().is_some_and(|c| c.room_id != next.room_id) {
                    s.command = None;
                }
                if !older {
                    s.room = Some(next);
                }
            });
        }
        Some("transport_command") => {
            if let Some(c) = f.get("command").cloned().and_then(|c| serde_json::from_value(c).ok()) {
                with(|s| s.command = Some(c));
            }
        }
        Some("pong") => {
            let at = |k: &str| f.get(k).and_then(|v| v.as_str()).and_then(unix_ms);
            if let (Some(a), Some(b), Some(c)) = (at("client_sent_at"), at("server_received_at"), at("server_sent_at"))
                && let Some(sample) = clock_sample(a, b, c, now_ms())
            {
                with(|s| {
                    s.samples.push(sample);
                    let excess = s.samples.len().saturating_sub(8);
                    s.samples.drain(..excess);
                    s.offset = clock_offset(&s.samples).unwrap_or(s.offset);
                });
            }
        }
        _ => {}
    }
}

fn ping() {
    let due = with(|s| {
        s.pings += 1;
        s.pings <= FAST_PINGS || s.pings % SLOW_PING_TICKS == 0
    });
    if due {
        let sent = iso_now();
        send(serde_json::json!({ "type": "ping", "client_sent_at": sent }));
    }
}

/// Now as RFC 3339 UTC with milliseconds.
fn iso_now() -> String {
    crate::dates::iso_ms(crate::dates::now_millis())
}

/// Bring playback, the session link, the timers and the page in line with the room.
fn sync() {
    let start = with(|s| {
        let r = s.room.as_ref()?;
        if r.phase != "playing" || r.selected_content_id.is_empty() {
            return None;
        }
        let key = format!("{}:{}", r.room_id, r.selection_revision);
        if s.started.as_deref() == Some(key.as_str()) {
            return None;
        }
        s.started = Some(key);
        s.applied = None;
        Some((
            s.server.clone(),
            r.selected_content_id.clone(),
            Some(r.selected_file_id.clone()).filter(|f| !f.is_empty()),
            anchor_position(r, now_ms() + s.offset),
        ))
    });
    if let Some((server, content, file, at)) = start {
        crate::player::play_room(server, content, file, at);
    }
    let attach = with(|s| {
        let session = s.session.clone()?;
        if s.link != "connected" || !on_selection(s) {
            return None;
        }
        let key = format!("{}:{session}", s.epoch);
        (s.attached.as_deref() != Some(key.as_str())).then(|| {
            s.attached = Some(key);
            session
        })
    });
    if let Some(session) = attach {
        // The room moves on at 1x, whatever the viewer or an mpv.conf chose.
        crate::player::normal_speed();
        send(serde_json::json!({ "type": "attach_session", "session_id": session }));
    }
    with(|s| {
        let reporting = s.link == "connected" && on_selection(s);
        if !reporting {
            s.report.stop();
        } else if !s.report.running() {
            s.ticks = 0;
            s.report
                .start(TimerMode::Repeated, Duration::from_millis(TICK_MS), report);
        }
    });
    schedule();
    show();
}

/// Run the room's latest command at its `execute_at`.
fn schedule() {
    with(|s| {
        let ok = s.command.as_ref().is_some_and(|c| {
            s.applied.as_deref() != Some(c.command_id.as_str())
                && c.session_id
                    .as_ref()
                    .is_none_or(|id| s.session.as_deref() == Some(id.as_str()))
        }) && on_selection(s);
        let Some(c) = s.command.as_ref().filter(|_| ok) else {
            s.due.stop();
            return;
        };
        let delay = command_delay(c, now_ms(), s.offset);
        s.due
            .start(TimerMode::SingleShot, Duration::from_millis(delay as u64), apply);
    });
}

fn apply() {
    let Some((target, seek, paused, id)) = with(|s| {
        let c = s.command.as_ref()?;
        let target = command_position(c, now_ms() + s.offset);
        let here = crate::player::reading().map_or(0.0, |r| r.position);
        Some((
            target,
            c.action == "seek" || (here - target).abs() > DRIFT_SECONDS,
            c.playback_state != "playing",
            c.command_id.clone(),
        ))
    }) else {
        return;
    };
    if seek {
        crate::player::room_seek(target);
    }
    crate::player::room_pause(paused);
    with(|s| s.applied = Some(id));
}

/// State reports, and readiness acknowledgements while the room waits for us.
fn report() {
    let Some(r) = crate::player::reading() else {
        return;
    };
    let frame = with(|s| {
        let room = s.room.as_ref()?;
        let session = s.session.clone()?;
        s.ticks += 1;
        let position = r.position.max(0.0);
        let pending = (room.playback_state == "waiting" || room.self_ignore_wait) && !self_ready(room);
        if pending
            && let Some(id) = ready_command(
                room,
                s.command.as_ref(),
                s.applied.as_deref(),
                &session,
                r.settling,
                position,
            )
        {
            return Some(serde_json::json!({
                "type": if room.self_ignore_wait { "ready" } else { "state_report" },
                "session_id": session,
                "command_id": id,
                "position_seconds": position,
                "is_paused": r.paused,
                "is_ready": true,
            }));
        }
        // A stalled player reports where it stopped, not a decision: stay quiet until it moves again.
        if r.settling || (!pending && s.ticks % REPORT_TICKS != 0) {
            return None;
        }
        let mut f = serde_json::json!({
            "type": "state_report",
            "session_id": session,
            "position_seconds": position,
            "is_paused": r.paused,
        });
        if let Some(a) = &s.applied {
            f["command_id"] = a.clone().into();
        }
        Some(f)
    });
    if let Some(f) = frame {
        send(f);
    }
}

/// What the viewer asked the player to do.
pub enum Request {
    TogglePause,
    Seek(f64),
    Skip(f64),
}

/// The viewer's own play/pause/seek go to the room while the room's selection plays. True when the room took it;
/// without the room link the player acts on its own and the room corrects it once the link is back.
pub fn gate(req: Request) -> bool {
    let decided = with(|s| {
        let room = s.room.as_ref()?;
        if !on_selection(s) || s.link != "connected" {
            return None;
        }
        Some(room.self_can_control_transport)
    });
    let Some(allowed) = decided else {
        return false;
    };
    if !allowed {
        toast(word("hostControls"));
        return true;
    }
    let Some(r) = crate::player::reading() else {
        return false;
    };
    let frame = match req {
        Request::TogglePause => {
            let paused = !r.paused;
            serde_json::json!({
                "type": "transport_request",
                "action": if paused { "pause" } else { "play" },
                "position_seconds": r.position.max(0.0),
                "is_paused": paused,
            })
        }
        Request::Seek(to) | Request::Skip(to) => {
            let to = if matches!(req, Request::Skip(_)) {
                r.position + to
            } else {
                to
            };
            serde_json::json!({
                "type": "transport_request",
                "action": "seek",
                "position_seconds": to.max(0.0),
                "is_paused": r.paused,
            })
        }
    };
    send(frame);
    true
}

/// The player's plan (a session started) or its end (`None`).
pub fn on_session(session: Option<String>) {
    with(|s| s.session = session);
    sync();
}

/// Leaving the player, the profile or the server leaves the room.
pub fn leave_active() {
    if active() {
        leave();
    }
}

pub fn leave() {
    with(reset);
    show();
    crate::app::save(crate::app::Save::Party, async move {
        let c = ctx();
        if let Err(e) = crate::together::together_leave(c.app.clone(), c.state(), c.state()).await {
            tracing::warn!(code = %e.code, "leaving the room failed");
        }
    });
}

fn entered(session: u64, result: Result<crate::together::RoomView, CommandError>) {
    // Another server or profile by now (`together.rs` closed the room): what it is doing is not this answer's concern.
    if session != crate::app::session_id() {
        return;
    }
    with(|s| s.busy = false);
    match result {
        Ok(view) => {
            with(|s| {
                s.error.clear();
                let room: Option<Room> = serde_json::from_value(view.room).ok();
                // The new room's socket can be faster than this answer: keep its clock, command and newer snapshot.
                let known = |r: &Room| room.as_ref().is_some_and(|n| n.room_id == r.room_id);
                if s.room.as_ref().is_some_and(|r| !known(r)) {
                    reset(s);
                    if s.link == "connected" {
                        s.pings = 0;
                        s.ping.start(TimerMode::Repeated, Duration::from_secs(1), ping);
                    }
                }
                if s.room.is_none() {
                    s.room = room;
                }
            });
            sync();
        }
        Err(e) if crate::app::reauth(&e) => show(),
        Err(e) => {
            if crate::app::current() == Some(Route::WatchParty) {
                if let Some(w) = ctx().win.upgrade() {
                    set_error(&w, &e);
                }
                show();
            } else {
                toast_error(&e);
            }
        }
    }
}

fn set_error(w: &AppWindow, e: &CommandError) {
    let detail = crate::app::error_detail(e);
    let text = w
        .global::<crate::Errors>()
        .invoke_message(e.code.clone().into(), detail.into());
    with(|s| s.error = text.to_string());
}

/// Start a party for a title (its More menu); the room's selection then plays.
pub fn start(content: String) {
    // A second click must not open a second room.
    if with(|s| std::mem::replace(&mut s.busy, true)) {
        return;
    }
    let (server, session) = (ctx().server(), crate::app::session_id());
    // Before the answer: the room's socket can be faster and start the title.
    with(|s| s.server.clone_from(&server));
    spawn(
        async move {
            let c = ctx();
            crate::together::together_start(c.app.clone(), c.state(), c.state(), server, content, None).await
        },
        move |_, r| entered(session, r),
    );
}

fn join(code: String) {
    let (server, session) = (ctx().server(), crate::app::session_id());
    if with(|s| std::mem::replace(&mut s.busy, true)) {
        return;
    }
    with(|s| {
        s.error.clear();
        s.server.clone_from(&server);
    });
    show();
    spawn(
        async move {
            let c = ctx();
            crate::together::together_join(c.app.clone(), c.state(), c.state(), server, code).await
        },
        move |_, r| entered(session, r),
    );
}

pub fn profile_changed() {
    with(|s| {
        s.profile_epoch += 1;
        s.offered = None;
        s.busy = false;
    });
}

/// Whether the current server offers Watch Together to this profile; asks once and calls back with the answer.
pub fn offered(then: impl FnOnce(&AppWindow, Result<bool, CommandError>) + Send + 'static) {
    let server = ctx().server();
    if let Some(known) = with(|s| s.offered) {
        if let Some(w) = ctx().win.upgrade() {
            then(&w, Ok(known));
        }
        return;
    }
    let epoch = with(|s| s.profile_epoch);
    let s2 = server.clone();
    spawn(
        async move { crate::together::together_capabilities(ctx().state(), s2).await },
        move |w, r| {
            if server != ctx().server() || epoch != with(|s| s.profile_epoch) {
                return;
            }
            let r = r.map(|c| c.state == "available" && c.allowed);
            if let Ok(yes) = r {
                with(|s| s.offered = Some(yes));
            }
            then(w, r);
        },
    );
}

/// Fill the page from the party state.
fn show() {
    let Some(w) = ctx().win.upgrade() else {
        return;
    };
    let p = w.global::<Party>();
    let code = with(|s| s.room.as_ref().map(|r| r.code.clone())).unwrap_or_default();
    crate::player::with_global(|p| p.set_party_code(code.into()));
    with(|s| {
        p.set_busy(s.busy);
        p.set_error(s.error.clone().into());
        p.set_link(s.link.clone().into());
        let Some(r) = &s.room else {
            p.set_in_room(false);
            return;
        };
        p.set_in_room(true);
        p.set_code(r.code.clone().into());
        p.set_count(r.member_count as i32);
        p.set_host(r.self_role == "host");
        p.set_lobby(r.phase == "lobby");
        let members: Vec<PartyMember> = r
            .members
            .iter()
            .flatten()
            .map(|m| PartyMember {
                name: m.display_name.clone().into(),
                host: m.is_host,
                connected: m.connected,
            })
            .collect();
        p.set_members(ModelRc::new(VecModel::from(members)));
    });
}

pub fn load(w: &AppWindow) {
    let p = w.global::<Party>();
    p.set_loading(true);
    with(|s| s.error.clear());
    show();
    offered(|w, r| {
        let p = w.global::<Party>();
        if let Err(e) = &r {
            set_error(w, e);
            show();
        }
        p.set_offered(r.unwrap_or(false));
        p.set_loading(false);
    });
}

pub fn wire(w: &AppWindow) {
    let p = w.global::<Party>();
    p.on_join(|code| join(code.trim().to_uppercase()));
    p.on_leave(leave);
}

#[cfg(test)]
#[allow(clippy::unwrap_used)] // test code
mod tests {
    use super::*;

    fn cmd(action: &str, state: &str, pos: f64, at: &str) -> Command {
        Command {
            command_id: "c1".into(),
            selection_revision: 1,
            action: action.into(),
            position_seconds: pos,
            execute_at: at.into(),
            playback_state: state.into(),
            ..Command::default()
        }
    }

    #[test]
    fn connection_releases_state_before_clock_sync() {
        let mut called = false;
        process_status(&serde_json::json!({"state":"connected"}), || {
            with(|s| {
                assert_eq!(s.link, "connected");
                assert_eq!(s.pings, 0);
            });
            called = true;
        });
        assert!(called);
        process_status(&serde_json::json!({"state":"closed"}), || {
            panic!("closed connection pinged")
        });
        with(|s| assert_eq!(s.link, "closed"));
    }

    #[test]
    fn a_new_room_does_not_run_the_old_rooms_command() {
        let room = |id: &str| serde_json::json!({"type": "snapshot", "room": {"room_id": id}});
        frame(room("1"));
        with(|s| s.command = Some(cmd("pause", "paused", 10.0, "")));
        frame(room("1"));
        assert!(with(|s| s.command.is_some()));
        frame(room("2"));
        assert!(with(|s| s.command.is_none()));
        with(reset);
    }

    #[test]
    fn profile_change_drops_allowed_and_denied_capabilities() {
        for answer in [false, true] {
            let epoch = with(|s| {
                s.offered = Some(answer);
                s.profile_epoch
            });
            profile_changed();
            assert_eq!(with(|s| (s.profile_epoch, s.offered)), (epoch + 1, None));
        }
    }

    #[test]
    fn clock_and_positions_follow_the_web_client() {
        // Server 100 ms ahead, 20 ms each way, 5 ms in the server.
        let s = clock_sample(1000.0, 1120.0, 1125.0, 1045.0).unwrap();
        assert_eq!(
            s,
            Sample {
                offset: 100.0,
                rtt: 40.0
            }
        );
        assert!(clock_sample(1000.0, 1120.0, 1125.0, 990.0).is_none());
        let quick = Sample { offset: 7.0, rtt: 5.0 };
        assert_eq!(clock_offset(&[s, quick]), Some(7.0));
        assert_eq!(clock_offset(&[]), None);

        let at = "2026-12-13T12:00:00.500Z";
        let t = unix_ms(at).unwrap();
        assert_eq!(t % 1000.0, 500.0);
        let play = cmd("play", "playing", 10.0, at);
        assert_eq!(command_position(&play, t + 2000.0), 12.0);
        assert_eq!(command_position(&play, t - 2000.0), 10.0);
        assert_eq!(command_position(&cmd("pause", "paused", 10.0, at), t + 2000.0), 10.0);
        assert_eq!(command_delay(&play, t - 1000.0, 200.0), 800.0);
        assert_eq!(command_delay(&play, t + 5.0, 0.0), 0.0);
        assert!(iso_now().ends_with('Z') && unix_ms(&iso_now()).is_some());

        let room = Room {
            playback_state: "playing".into(),
            anchor_position_seconds: 30.0,
            anchor_updated_at: at.into(),
            ..Room::default()
        };
        assert_eq!(anchor_position(&room, t + 1500.0), 31.5);
        assert_eq!(
            anchor_position(
                &Room {
                    is_paused: true,
                    ..room
                },
                t + 1500.0
            ),
            30.0
        );
    }

    #[test]
    fn readiness_waits_for_the_applied_command_near_its_target() {
        let room = Room {
            playback_state: "waiting".into(),
            selection_revision: 1,
            self_role: "guest".into(),
            ..Room::default()
        };
        let seek = cmd("seek", "waiting", 100.0, "2026-12-13T12:00:00Z");
        let ok = |applied, settling, pos| ready_command(&room, Some(&seek), applied, "s1", settling, pos);
        assert_eq!(ok(Some("c1"), false, 100.5), Some("c1"));
        assert_eq!(ok(None, false, 100.0), None, "not applied yet");
        assert_eq!(ok(Some("c1"), true, 100.0), None, "settling");
        assert_eq!(ok(Some("c1"), false, 101.5), None, "a guest ahead by more than 1 s");
        assert_eq!(ok(Some("c1"), false, 96.0), Some("c1"), "behind by up to 5 s");
        let other = Room {
            attached_session_id: Some("s2".into()),
            ..room.clone()
        };
        assert_eq!(ready_command(&other, Some(&seek), Some("c1"), "s1", false, 100.0), None);
        let snap: Room = serde_json::from_value(serde_json::json!({
            "room_id": 7, "selected_content_id": 42, "code": "ABC", "members": [{"is_self": true, "is_ready": true}]
        }))
        .unwrap();
        assert_eq!((snap.room_id.as_str(), snap.selected_content_id.as_str()), ("7", "42"));
        assert!(self_ready(&snap));
    }
}
