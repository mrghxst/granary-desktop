//! Lowering quality when playback keeps buffering: the client controller of
//! `silo-server/docs/design/2026-10-17-buffering-quality.md@749db96a` (ADR-0014), ported from the WebView build's
//! `lib/bufferingQuality.ts`. A pure state machine on an injected monotonic clock (milliseconds): media events go in
//! (`handle`), timers fire through `advance` at `next_deadline`, and decisions come out as `Output`s. The tests
//! replay every case of the design's conformance vectors (`fixtures/buffering-quality-v1.json`).
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Never,
    Ask,
    Always,
}

impl Mode {
    pub fn parse(s: Option<&str>) -> Self {
        match s {
            Some("never") => Self::Never,
            Some("ask") => Self::Ask,
            _ => Self::Always,
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Rung {
    pub label: String,
    #[serde(default)]
    pub bitrate_kbps: Option<f64>,
}

/// One adoption of a playback plan, as the controller needs it.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct AdoptedPlan {
    /// A local adoption identity (a server plan id can repeat).
    pub plan_id: String,
    /// What the player receives; 0 when unknown.
    #[serde(default)]
    pub delivered_kbps: f64,
    /// The `quality_preference` the plan was asked for.
    pub quality: String,
    #[serde(default)]
    pub active_quality: Option<String>,
    #[serde(default)]
    pub available_qualities: Vec<Rung>,
    #[serde(default)]
    pub degradation_warnings: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    PlanAdopted {
        plan: AdoptedPlan,
        #[serde(default, rename = "controllerInitiated")]
        controller_initiated: Option<bool>,
    },
    Playing,
    Waiting {
        #[serde(default)]
        cause: Option<String>,
    },
    Pause,
    Seek,
    TransportErrorStart,
    TransportErrorEnd,
    ReplanFailed,
    SelectLower,
    SelectKeep,
    SelectRestore,
    Back,
    PillObscured,
    PillUnobscured,
    ClientReplan {
        operation: String,
    },
    QualityChanged,
    PickSent,
    PickRefused,
    NewAttempt,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ReplanBody {
    pub operation: String,
    pub quality_preference: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bandwidth_estimate_kbps: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bandwidth_estimate_source: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub observed_throughput_kbps: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub learned_limit: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Output {
    Replan { body: ReplanBody },
    PromptShown,
    UndoShown,
    Notice { key: String },
}

const STARTUP_GRACE_MS: f64 = 10_000.0;
const STALL_MIN_MS: f64 = 1_000.0;
const STALLS_BEFORE_TRIGGER: usize = 2;
const STALL_WINDOW_MS: f64 = 120_000.0;
const LONG_STALL_MS: f64 = 6_000.0;
pub const PROMPT_MS: f64 = 15_000.0;
const REOFFER_MIN_MS: f64 = 120_000.0;
const NO_LOWER_COOLDOWN_MS: f64 = 300_000.0;
const REARM_AFTER_UNADOPTED_MS: f64 = 60_000.0;
const MIN_ESTIMATE_KBPS: i64 = 100;

/// floor(delivered × 7 / 10) in exact integer arithmetic.
pub fn step_down_estimate(delivered_kbps: f64) -> i64 {
    (delivered_kbps.trunc() as i64 * 7).div_euclid(10)
}

/// The highest menu entry below what plays.
pub fn lower_rung(plan: &AdoptedPlan) -> Option<&Rung> {
    let named = plan
        .active_quality
        .as_ref()
        .and_then(|a| plan.available_qualities.iter().find(|q| &q.label == a))
        .and_then(|q| q.bitrate_kbps);
    let ceiling = match named {
        Some(n) if n > 0.0 => n.min(plan.delivered_kbps),
        _ => plan.delivered_kbps,
    };
    let mut best: Option<&Rung> = None;
    for q in &plan.available_qualities {
        let k = q.bitrate_kbps.unwrap_or(0.0);
        if k > 0.0 && k < ceiling && best.is_none_or(|b| k > b.bitrate_kbps.unwrap_or(0.0)) {
            best = Some(q);
        }
    }
    best
}

#[derive(Debug, Clone, Copy)]
struct Stall {
    end: f64,
    dur: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Wait {
    Exempt,
    Renderer,
    /// `from`: when the stall counts from (None while an outage suspends it).
    Stall {
        from: Option<f64>,
        long: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PillKind {
    Prompt,
    Undo,
}

#[derive(Debug, Clone, Copy)]
struct Pill {
    kind: PillKind,
    remaining: f64,
    shown_at: Option<f64>,
    running_since: Option<f64>,
    first_shown_at: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PendingKind {
    Lowered,
    Accepted,
    Restore,
}

#[derive(Debug, Clone, Copy)]
struct Pending {
    kind: PendingKind,
    from_delivered: f64,
    sent_at: f64,
}

pub struct Controller {
    mode: Mode,
    /// Before any plan of the attempt has played, a trigger needs evidence that media arrived more slowly than the
    /// plan's bitrate. Defaults to yes, as the vectors assume.
    pub start_evidence: Box<dyn Fn() -> bool>,
    /// The throughput the current plan received so far (kbps).
    pub throughput: Box<dyn Fn() -> Option<f64>>,
    out: Vec<Output>,

    answered: bool,
    cant_lower_shown: bool,
    reoffer_until: Option<f64>,
    kept_estimate: Option<i64>,
    attempt_played: bool,
    attempt_grace_end: Option<f64>,
    plan: Option<AdoptedPlan>,
    plan_played: bool,
    grace_end: Option<f64>,
    history: Vec<Stall>,
    wait: Option<Wait>,
    seek_pending: bool,
    paused: bool,
    outage: bool,
    cooldown_until: Option<f64>,
    rearm_at: Option<f64>,
    pending: Option<Pending>,
    pick_pending: bool,
    quality_change: bool,
    pill: Option<Pill>,
    obscured: bool,
    actions: HashMap<String, &'static str>,
}

impl Controller {
    pub fn new(mode: Mode) -> Self {
        Self {
            mode,
            start_evidence: Box::new(|| true),
            throughput: Box::new(|| None),
            out: Vec::new(),
            answered: false,
            cant_lower_shown: false,
            reoffer_until: None,
            kept_estimate: None,
            attempt_played: false,
            attempt_grace_end: None,
            plan: None,
            plan_played: false,
            grace_end: None,
            history: Vec::new(),
            wait: None,
            seek_pending: false,
            paused: false,
            outage: false,
            cooldown_until: None,
            rearm_at: None,
            pending: None,
            pick_pending: false,
            quality_change: false,
            pill: None,
            obscured: false,
            actions: HashMap::new(),
        }
    }

    pub fn set_mode(&mut self, mode: Mode) {
        self.mode = mode;
    }

    /// Decisions made since the last call.
    pub fn take_output(&mut self) -> Vec<Output> {
        std::mem::take(&mut self.out)
    }

    /// The plan_summary `buffering_action` of an adoption.
    pub fn buffering_action(&self, plan_id: &str) -> &'static str {
        self.actions.get(plan_id).copied().unwrap_or("none")
    }

    /// The pill on screen now, with its time left (ms).
    pub fn visible_pill(&self, now: f64) -> Option<(PillKind, f64)> {
        let p = self.pill?;
        p.shown_at?;
        let ran = p.running_since.map_or(0.0, |s| now - s);
        Some((p.kind, (p.remaining - ran).max(0.0)))
    }

    /// A lowering, pick or restore is waiting for its plan.
    pub fn busy(&self) -> bool {
        self.pending.is_some() || self.pick_pending
    }

    fn set_action(&mut self, a: &'static str) {
        if let Some(p) = &self.plan {
            self.actions.insert(p.plan_id.clone(), a);
        }
    }

    fn long_deadline(&self) -> Option<f64> {
        match self.wait {
            Some(Wait::Stall {
                from: Some(f),
                long: false,
            }) => Some(f + LONG_STALL_MS),
            _ => None,
        }
    }

    fn pill_deadline(&self) -> Option<f64> {
        self.pill.and_then(|p| p.running_since.map(|s| s + p.remaining))
    }

    /// The next moment a timer fires, if any.
    pub fn next_deadline(&self) -> Option<f64> {
        [
            self.long_deadline(),
            self.pill_deadline(),
            self.cooldown_until,
            self.reoffer_until,
            self.rearm_at,
        ]
        .into_iter()
        .flatten()
        .min_by(f64::total_cmp)
    }

    /// Fire every timer due at `now`, earliest first.
    pub fn advance(&mut self, now: f64) {
        for _ in 0..32 {
            let Some(due) = self.next_deadline() else { return };
            if due > now {
                return;
            }
            if self.long_deadline() == Some(due)
                && let Some(Wait::Stall { long, .. }) = &mut self.wait
            {
                *long = true;
                self.evaluate(now);
            } else if self.pill_deadline() == Some(due) {
                self.pill_expired(now);
            } else if self.cooldown_until == Some(due) {
                self.cooldown_until = None;
                self.reevaluate_long_stall(now);
            } else if self.reoffer_until == Some(due) {
                self.reoffer_until = None;
                self.reevaluate_long_stall(now);
            } else if self.rearm_at == Some(due) {
                self.rearm_at = None;
                self.restart_history(now);
            } else {
                return;
            }
        }
    }

    fn anchor_grace(&mut self, now: f64) {
        if self.grace_end.is_some() {
            return;
        }
        let end = now + STARTUP_GRACE_MS;
        self.grace_end = Some(end);
        if !self.attempt_played && self.attempt_grace_end.is_none() {
            self.attempt_grace_end = Some(end);
        }
    }

    /// Fresh stall history with the startup grace over; a stall in progress is timed from now.
    fn restart_history(&mut self, now: f64) {
        self.history.clear();
        self.grace_end = Some(f64::NEG_INFINITY);
        if matches!(self.wait, Some(Wait::Stall { .. })) {
            self.wait = Some(Wait::Stall {
                from: if self.outage { None } else { Some(now) },
                long: false,
            });
        }
    }

    fn trigger_fires(&self, now: f64) -> bool {
        let recent: Vec<&Stall> = self.history.iter().filter(|s| s.end >= now - STALL_WINDOW_MS).collect();
        let counted = recent.iter().filter(|s| s.dur >= STALL_MIN_MS).count() >= STALLS_BEFORE_TRIGGER;
        let long =
            recent.iter().any(|s| s.dur >= LONG_STALL_MS) || matches!(self.wait, Some(Wait::Stall { long: true, .. }));
        if !counted && !long {
            return false;
        }
        self.attempt_played || (self.start_evidence)()
    }

    fn suppressed(&self, now: f64) -> bool {
        self.answered
            || self.pending.is_some()
            || self.pick_pending
            || self.pill.is_some()
            || self.cooldown_until.is_some_and(|t| now < t)
            || self.rearm_at.is_some_and(|t| now < t)
            || self.reoffer_until.is_some_and(|t| now < t)
    }

    fn reevaluate_long_stall(&mut self, now: f64) {
        if matches!(self.wait, Some(Wait::Stall { long: true, .. })) {
            self.evaluate(now);
        }
    }

    fn evaluate(&mut self, now: f64) {
        let Some(plan) = &self.plan else { return };
        if self.outage || !self.trigger_fires(now) || self.suppressed(now) {
            return;
        }
        if self.mode == Mode::Never {
            self.set_action("ignored");
            return;
        }
        let has_lower = lower_rung(plan).is_some();
        if plan.quality == "auto" {
            let estimate = step_down_estimate(plan.delivered_kbps);
            if plan.delivered_kbps <= 0.0 || estimate < MIN_ESTIMATE_KBPS || !has_lower {
                self.cant_lower();
            } else if self.mode == Mode::Always {
                self.send_lowering(PendingKind::Lowered, now);
            } else {
                self.show_pill(PillKind::Prompt, now);
            }
            return;
        }
        // A quality the viewer picked is never lowered without asking.
        if has_lower {
            self.show_pill(PillKind::Prompt, now);
        } else {
            self.cant_lower();
        }
    }

    fn cant_lower(&mut self) {
        self.set_action("cant_lower");
        if !self.cant_lower_shown {
            self.cant_lower_shown = true;
            self.out.push(Output::Notice {
                key: "cant_lower".into(),
            });
        }
    }

    fn send_lowering(&mut self, kind: PendingKind, now: f64) {
        let Some(plan) = &self.plan else { return };
        let delivered = plan.delivered_kbps;
        let estimate = step_down_estimate(delivered);
        let observed = (self.throughput)()
            .filter(|k| *k >= 100.0)
            .map(|k| k.floor().min(1_000_000.0) as i64);
        self.kept_estimate = Some(estimate);
        self.pending = Some(Pending {
            kind,
            from_delivered: delivered,
            sent_at: now,
        });
        self.set_action(if kind == PendingKind::Lowered {
            "lowered"
        } else {
            "accepted"
        });
        self.out.push(Output::Replan {
            body: ReplanBody {
                operation: "quality_change".into(),
                quality_preference: "auto".into(),
                bandwidth_estimate_kbps: Some(estimate),
                bandwidth_estimate_source: Some("observed_rebuffer".into()),
                observed_throughput_kbps: observed,
                learned_limit: None,
            },
        });
    }

    fn show_pill(&mut self, kind: PillKind, now: f64) {
        self.pill = Some(Pill {
            kind,
            remaining: PROMPT_MS,
            shown_at: None,
            running_since: None,
            first_shown_at: None,
        });
        self.reveal_pill(now);
    }

    fn reveal_pill(&mut self, now: f64) {
        let paused = self.paused;
        let Some(p) = &mut self.pill else { return };
        if p.shown_at.is_some() || self.obscured {
            return;
        }
        p.shown_at = Some(now);
        p.first_shown_at.get_or_insert(now);
        p.running_since = if paused { None } else { Some(now) };
        let kind = p.kind;
        self.out.push(if kind == PillKind::Prompt {
            Output::PromptShown
        } else {
            Output::UndoShown
        });
    }

    fn freeze_pill(&mut self, now: f64) {
        if let Some(p) = &mut self.pill
            && let Some(s) = p.running_since.take()
        {
            p.remaining -= now - s;
        }
    }

    fn hide_pill(&mut self, now: f64) {
        self.freeze_pill(now);
        if let Some(p) = &mut self.pill {
            p.shown_at = None;
        }
    }

    fn pill_expired(&mut self, now: f64) {
        let Some(p) = self.pill.take() else { return };
        if p.kind == PillKind::Prompt {
            // Not an answer: history clears and a new prompt waits for the re-offer time.
            self.set_action("timed_out");
            self.reoffer_until = Some(p.first_shown_at.unwrap_or(now) + REOFFER_MIN_MS);
            self.restart_history(now);
        } else {
            self.reevaluate_long_stall(now);
        }
    }

    fn visible(&self, kind: PillKind) -> bool {
        self.pill.is_some_and(|p| p.kind == kind && p.shown_at.is_some())
    }

    pub fn handle(&mut self, e: Event, now: f64) {
        self.advance(now);
        match e {
            Event::PlanAdopted {
                plan,
                controller_initiated,
            } => self.adopt(plan, controller_initiated != Some(false), now),
            Event::Playing => {
                self.paused = false;
                self.outage = false;
                if let Some(Wait::Stall { from: Some(from), .. }) = self.wait {
                    let dur = now - from;
                    // A start wait without evidence of a slow link does not count.
                    if dur > 0.0 && (self.attempt_played || (self.start_evidence)()) {
                        self.history.push(Stall { end: now, dur });
                    }
                }
                self.wait = None;
                self.seek_pending = false;
                self.anchor_grace(now);
                self.plan_played = true;
                self.attempt_played = true;
                if let Some(p) = &mut self.pill
                    && p.shown_at.is_some()
                    && p.running_since.is_none()
                {
                    p.running_since = Some(now);
                }
                self.evaluate(now);
            }
            Event::Waiting { cause } => {
                self.anchor_grace(now);
                let cause = cause.as_deref();
                if matches!(cause, Some("seek" | "pause" | "reload")) || self.seek_pending {
                    self.wait = Some(Wait::Exempt);
                } else if cause == Some("renderer") {
                    self.wait = Some(Wait::Renderer);
                } else if matches!(self.wait, None | Some(Wait::Renderer)) {
                    let from = if self.outage {
                        None
                    } else {
                        Some(now.max(self.grace_end.unwrap_or(now)))
                    };
                    self.wait = Some(Wait::Stall { from, long: false });
                }
            }
            Event::Pause => {
                self.paused = true;
                self.freeze_pill(now);
                // A pause ends a wait uncounted.
                self.wait = None;
            }
            Event::Seek => {
                // Until the plan first runs, a seek does not end the start's wait.
                if self.plan_played {
                    self.seek_pending = true;
                    if self.wait.is_some() {
                        self.wait = Some(Wait::Exempt);
                    }
                }
            }
            Event::TransportErrorStart => {
                self.outage = true;
                if matches!(self.wait, Some(Wait::Stall { .. })) {
                    self.wait = Some(Wait::Stall {
                        from: None,
                        long: false,
                    });
                }
            }
            Event::TransportErrorEnd => {
                self.outage = false;
                if matches!(self.wait, Some(Wait::Stall { from: None, .. })) {
                    self.wait = Some(Wait::Stall {
                        from: Some(now),
                        long: false,
                    });
                }
            }
            Event::ReplanFailed => {
                if let Some(p) = self.pending.take() {
                    self.rearm_at = Some(p.sent_at + REARM_AFTER_UNADOPTED_MS);
                }
            }
            Event::SelectLower => {
                if !self.visible(PillKind::Prompt) {
                    return;
                }
                let Some(plan) = self.plan.clone() else { return };
                self.pill = None;
                if plan.quality == "auto" {
                    self.send_lowering(PendingKind::Accepted, now);
                } else if let Some(lower) = lower_rung(&plan) {
                    self.pending = Some(Pending {
                        kind: PendingKind::Accepted,
                        from_delivered: plan.delivered_kbps,
                        sent_at: now,
                    });
                    self.set_action("accepted");
                    self.out.push(Output::Replan {
                        body: ReplanBody {
                            operation: "quality_change".into(),
                            quality_preference: lower.label.clone(),
                            ..ReplanBody::default()
                        },
                    });
                }
            }
            Event::SelectKeep => {
                if self.visible(PillKind::Prompt) {
                    self.pill = None;
                    self.answered = true;
                    self.set_action("kept");
                }
            }
            Event::SelectRestore => {
                if !self.visible(PillKind::Undo) {
                    return;
                }
                self.pill = None;
                self.kept_estimate = None;
                self.answered = true;
                self.set_action("restored");
                self.pending = Some(Pending {
                    kind: PendingKind::Restore,
                    from_delivered: self.plan.as_ref().map_or(0.0, |p| p.delivered_kbps),
                    sent_at: now,
                });
                self.out.push(Output::Replan {
                    body: ReplanBody {
                        operation: "quality_change".into(),
                        quality_preference: "auto".into(),
                        learned_limit: Some("clear".into()),
                        ..ReplanBody::default()
                    },
                });
            }
            Event::Back => {
                if self.visible(PillKind::Prompt) {
                    self.pill = None;
                    self.answered = true;
                    self.set_action("kept");
                } else if self.visible(PillKind::Undo) {
                    self.pill = None;
                    self.reevaluate_long_stall(now);
                }
            }
            Event::PillObscured => {
                self.obscured = true;
                self.hide_pill(now);
            }
            Event::PillUnobscured => {
                self.obscured = false;
                self.reveal_pill(now);
            }
            Event::ClientReplan { operation } => {
                let quality = self
                    .plan
                    .as_ref()
                    .map_or_else(|| "auto".to_owned(), |p| p.quality.clone());
                let estimate = if quality == "auto" { self.kept_estimate } else { None };
                self.out.push(Output::Replan {
                    body: ReplanBody {
                        operation,
                        quality_preference: quality,
                        bandwidth_estimate_kbps: estimate,
                        ..ReplanBody::default()
                    },
                });
            }
            Event::QualityChanged => {
                self.quality_change = true;
                self.pill = None;
            }
            Event::PickSent => {
                self.pill = None;
                self.pick_pending = true;
            }
            Event::PickRefused => {
                self.pick_pending = false;
                self.reevaluate_long_stall(now);
            }
            Event::NewAttempt => {
                // A new attempt of the same title: the answer, the notice and the re-offer wait belong to the title.
                self.kept_estimate = None;
                self.attempt_played = false;
                self.attempt_grace_end = None;
                self.pending = None;
                self.pick_pending = false;
                self.quality_change = false;
                self.pill = None;
            }
        }
    }

    fn adopt(&mut self, next: AdoptedPlan, maybe_initiated: bool, now: f64) {
        let initiated = maybe_initiated && self.pending.is_some() && !self.quality_change;
        let pending = self.pending.take();
        self.pill = None;
        self.cooldown_until = None;
        self.rearm_at = None;
        if !initiated && self.quality_change {
            // The viewer changed quality: a new answer, no re-offer wait, no kept estimate.
            self.quality_change = false;
            self.pick_pending = false;
            self.answered = false;
            self.reoffer_until = None;
            self.kept_estimate = None;
        }
        let delivered = next.delivered_kbps;
        let no_lower = next
            .degradation_warnings
            .iter()
            .any(|w| w == "quality_reduction_unavailable");
        self.plan = Some(next);
        self.plan_played = false;
        self.history.clear();
        self.wait = None;
        self.seek_pending = false;
        self.outage = false;
        // A replacement adopted before the attempt has played keeps the start's grace.
        self.grace_end = if self.attempt_played {
            None
        } else {
            self.attempt_grace_end
        };
        let Some(pending) = pending.filter(|p| initiated && p.kind != PendingKind::Restore) else {
            return;
        };
        let lower = !no_lower && (delivered <= 0.0 || delivered < pending.from_delivered);
        if lower {
            if self.pick_pending {
                return;
            }
            if pending.kind == PendingKind::Lowered {
                self.show_pill(PillKind::Undo, now);
            } else {
                self.out.push(Output::Notice { key: "lowered".into() });
            }
            return;
        }
        self.set_action("cant_lower");
        self.cooldown_until = Some(now + NO_LOWER_COOLDOWN_MS);
        if !self.pick_pending {
            self.cant_lower_shown = true;
            self.out.push(Output::Notice {
                key: "cant_lower".into(),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Deserialize)]
    struct Case {
        name: String,
        #[serde(default)]
        mode: Option<Mode>,
        until: f64,
        events: Vec<serde_json::Value>,
        expect: Vec<serde_json::Value>,
        #[serde(default)]
        buffering_action: HashMap<String, String>,
    }

    #[derive(Deserialize)]
    struct Vectors {
        version: u32,
        cases: Vec<Case>,
    }

    #[test]
    fn conformance_vectors() {
        let v: Vectors = match serde_json::from_str(include_str!("fixtures/buffering-quality-v1.json")) {
            Ok(v) => v,
            Err(e) => panic!("vectors: {e}"),
        };
        assert_eq!(v.version, 1);
        assert_eq!(v.cases.len(), 66);
        for c in v.cases {
            let mut ctl = Controller::new(c.mode.unwrap_or(Mode::Always));
            let mut clock = 0.0_f64;
            let mut out: Vec<serde_json::Value> = Vec::new();
            let collect = |ctl: &mut Controller, clock: f64, out: &mut Vec<serde_json::Value>| {
                for o in ctl.take_output() {
                    let mut j = serde_json::to_value(&o).unwrap_or_default();
                    if let Some(m) = j.as_object_mut() {
                        m.insert("t".into(), serde_json::json!(clock as i64));
                    }
                    out.push(j);
                }
            };
            let run_to = |ctl: &mut Controller, clock: &mut f64, t: f64, out: &mut Vec<serde_json::Value>| {
                while let Some(due) = ctl.next_deadline().filter(|d| *d <= t) {
                    *clock = clock.max(due);
                    ctl.advance(*clock);
                    collect(ctl, *clock, out);
                }
                *clock = t;
            };
            for mut e in c.events {
                let t = e.get("t").and_then(serde_json::Value::as_f64).unwrap_or(0.0);
                if let Some(m) = e.as_object_mut() {
                    m.remove("t");
                }
                run_to(&mut ctl, &mut clock, t, &mut out);
                let event: Event = match serde_json::from_value(e.clone()) {
                    Ok(ev) => ev,
                    Err(err) => panic!("{}: event {e}: {err}", c.name),
                };
                ctl.handle(event, clock);
                collect(&mut ctl, clock, &mut out);
            }
            run_to(&mut ctl, &mut clock, c.until, &mut out);
            let expect: Vec<serde_json::Value> = c
                .expect
                .into_iter()
                .map(|mut x| {
                    if let Some(t) = x.get_mut("t")
                        && let Some(f) = t.as_f64()
                    {
                        *t = serde_json::json!(f as i64);
                    }
                    x
                })
                .collect();
            assert_eq!(out, expect, "case {}", c.name);
            for (plan, action) in c.buffering_action {
                assert_eq!(ctl.buffering_action(&plan), action, "case {} plan {plan}", c.name);
            }
        }
    }

    #[test]
    fn arithmetic() {
        assert_eq!(step_down_estimate(22_120.0), 15_484);
        assert_eq!(step_down_estimate(63_000.0), 44_100);
        assert_eq!(step_down_estimate(142.0), 99);
        let rung = |l: &str, k: f64| Rung {
            label: l.into(),
            bitrate_kbps: Some(k),
        };
        let menu = vec![
            rung("1080p-high", 10_000.0),
            rung("1080p-medium", 6_000.0),
            rung("720p-high", 4_000.0),
        ];
        let plan = |delivered: f64, active: Option<&str>| AdoptedPlan {
            plan_id: "p".into(),
            delivered_kbps: delivered,
            quality: "x".into(),
            active_quality: active.map(str::to_owned),
            available_qualities: menu.clone(),
            degradation_warnings: Vec::new(),
        };
        assert_eq!(
            lower_rung(&plan(10_000.0, None)).map(|r| r.label.as_str()),
            Some("1080p-medium")
        );
        assert_eq!(
            lower_rung(&plan(5_000.0, Some("1080p-high"))).map(|r| r.label.as_str()),
            Some("720p-high")
        );
        assert!(lower_rung(&plan(4_000.0, None)).is_none());
    }
}
