//! Applying the display policy for one playback (ADR-0006): switch HDR and/or the refresh rate of the monitor the
//! player is on, record the original state in the restore marker *before* each change, and restore it afterwards.
//! The marker file is deleted only after a verified restore; otherwise startup repair finishes the job.
use crate::marker::{self, MarkerEntry, RestoreMarker, RestoreReport};
use crate::policy::{self, Content, HdrDecision, HdrMode, MonitorPrefs, RefreshPlan, RefreshStrategy};
use crate::{DisplayController, DisplayError, DisplayInfo, Rational};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// Timing knobs (tests use zero).
#[derive(Debug, Clone, Copy)]
pub struct Timing {
    /// How long to wait for HDR to read back on (DisplayConfig + DXGI colour space). The switch read back in
    /// well under a second on this machine (evidence/phase-7: 3.2 s for HDR + refresh including the 1.5 s settle);
    /// 5 s leaves margin while bounding how long a refused switch blocks playback (phase-7 review M6).
    pub hdr_timeout: Duration,
    /// DXGI luminance reads wrong for this long after an HDR toggle (~1.5 s, Phase 2 spike). Waited for only while the
    /// monitor's real values are not known yet.
    pub settle: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            hdr_timeout: Duration::from_secs(5),
            settle: Duration::from_millis(1500),
        }
    }
}

/// Settings that drive the decisions.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Policy {
    pub hdr: HdrMode,
    pub refresh: RefreshStrategy,
    pub prefs: MonitorPrefs,
}

/// What a monitor reported in HDR once it had settled, kept so that later starts need not wait for it.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
struct Light {
    peak: f32,
    sdr_white: f64,
}

/// [`Light`] by monitor, next to the restore marker.
const LIGHT_FILE: &str = "display-light.json";

/// What was decided and applied for one display.
#[derive(Debug, Clone)]
pub struct Applied {
    /// The display after the changes (fresh query).
    pub display: DisplayInfo,
    pub hdr: HdrDecision,
    /// HDR output is active (PQ swapchain).
    pub hdr_output: bool,
    pub plan: RefreshPlan,
    /// Granary switched HDR on for this playback.
    pub hdr_switched: bool,
    /// Granary switched the refresh rate for this playback.
    pub refresh_switched: bool,
    /// Per-monitor mpv options (tone-mapping target, SDR white, video sync, display fps).
    pub options: Vec<(String, String)>,
    /// Human-readable notes for the log (failed switches, fallbacks).
    pub notes: Vec<String>,
}

pub struct DisplaySession {
    marker_path: PathBuf,
    marker: RestoreMarker,
    /// Entries of an earlier run that startup repair could not finish (e.g. the monitor was unplugged). They stay in
    /// the marker file next to this session's own entries, so their original state is never lost (phase-7 review M3).
    leftover: Vec<MarkerEntry>,
    /// Monitors (monitor path, or GDI name) where Windows did not switch HDR on, with the power source at the time
    /// (`true` = battery). A later title in the same power state does not wait for the refusal again (review M6).
    refused: Vec<(String, bool, HdrMode)>,
    on_battery: fn() -> bool,
    timing: Timing,
    light: BTreeMap<String, Light>,
    /// When Windows had last switched HDR on for this session.
    switched_at: Option<Instant>,
}

fn same_display(a: &MarkerEntry, b: &MarkerEntry) -> bool {
    a.id == b.id || (!a.monitor_path.is_empty() && a.monitor_path == b.monitor_path)
}

impl DisplaySession {
    /// A session for this process. A marker already on disk at this point is a leftover of an earlier run whose
    /// startup repair did not finish; its entries are adopted so the next save keeps them.
    pub fn new(marker_path: PathBuf, timing: Timing) -> Self {
        let leftover = match RestoreMarker::load(&marker_path) {
            Ok(Some(m)) => {
                if !m.entries.is_empty() {
                    tracing::warn!(
                        entries = m.entries.len(),
                        "display restore marker from an earlier run kept"
                    );
                }
                m.entries
            }
            Ok(None) => Vec::new(),
            Err(e) => {
                // Unreadable: keep a copy instead of overwriting it with the next save.
                let backup = marker_path.with_extension("unreadable.json");
                tracing::error!(error = %e, backup = %backup.display(), "display restore marker unreadable; kept aside");
                let _ = std::fs::rename(&marker_path, &backup);
                Vec::new()
            }
        };
        let light = std::fs::read(marker_path.with_file_name(LIGHT_FILE))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        Self {
            marker_path,
            marker: RestoreMarker::for_current_process(),
            leftover,
            refused: Vec::new(),
            on_battery: crate::power::on_battery,
            timing,
            light,
            switched_at: None,
        }
    }

    /// How long the luminance still reads wrong after the last HDR switch.
    fn unsettled(&self) -> Option<Duration> {
        self.timing
            .settle
            .checked_sub(self.switched_at?.elapsed())
            .filter(|d| !d.is_zero())
    }

    /// Put the settled values into `d`: the remembered ones while the monitor still reads wrong, else its own, which
    /// are remembered.
    fn settle_light(&mut self, d: &mut DisplayInfo) {
        // Without a path only `DISPLAY1` is left, and that may be another monitor next time.
        if d.monitor_path.is_empty() {
            return;
        }
        let key = Self::display_key(d);
        if self.unsettled().is_some() {
            if let Some(l) = self.light.get(&key) {
                (d.max_luminance, d.sdr_white_nits) = (l.peak, l.sdr_white);
            }
            return;
        }
        let now = Light {
            peak: d.max_luminance,
            sdr_white: d.sdr_white_nits,
        };
        if now.peak < 80.0 || self.light.insert(key, now) == Some(now) {
            return;
        }
        let path = self.marker_path.with_file_name(LIGHT_FILE);
        if let Err(e) = serde_json::to_vec(&self.light)
            .map_err(std::io::Error::from)
            .and_then(|b| std::fs::write(path, b))
        {
            tracing::warn!(error = %e, "display brightness not remembered; the next start reads it again");
        }
    }

    /// When a start used remembered brightness values: how long until [`Self::check_light`] can read the real ones.
    pub fn light_due(&self) -> Option<Duration> {
        self.unsettled()
    }

    /// The tone-mapping options from what the monitor reports now that it has settled.
    pub fn check_light(
        &mut self,
        ctrl: &dyn DisplayController,
        gdi_name: &str,
        prefs: &MonitorPrefs,
    ) -> Option<Vec<(String, String)>> {
        let mut d = ctrl
            .displays()
            .ok()?
            .into_iter()
            .find(|d| d.gdi_name.eq_ignore_ascii_case(gdi_name) && d.hdr_enabled)?;
        if self.unsettled().is_some() {
            return None;
        }
        self.settle_light(&mut d);
        Some(policy::tone_options(&d, prefs, true))
    }

    /// Replace the power-source probe (tests).
    pub fn with_power_probe(mut self, on_battery: fn() -> bool) -> Self {
        self.on_battery = on_battery;
        self
    }

    /// Displays this session changed and has not restored yet.
    pub fn changed(&self) -> &[MarkerEntry] {
        &self.marker.entries
    }

    /// Write this session's entries plus the leftovers of an earlier run, or remove the file when both are empty.
    fn persist(&self) -> Result<(), DisplayError> {
        let mut m = self.marker.clone();
        for l in &self.leftover {
            if !m.entries.iter().any(|e| same_display(e, l)) {
                m.entries.push(l.clone());
            }
        }
        m.save_or_remove(&self.marker_path)
    }

    fn record(&mut self, d: &DisplayInfo, hdr: bool, refresh: bool) -> Result<(), DisplayError> {
        let mut entry = MarkerEntry {
            id: d.id.clone(),
            gdi_name: d.gdi_name.clone(),
            monitor_path: d.monitor_path.clone(),
            original_hdr: d.hdr_enabled,
            hdr_changed: hdr,
            original_refresh: d.refresh,
            refresh_changed: refresh,
        };
        // A leftover for the same monitor holds the state before any Granary change: it wins.
        if let Some(i) = self.leftover.iter().position(|l| same_display(l, &entry)) {
            let l = self.leftover.remove(i);
            entry.original_hdr = l.original_hdr;
            entry.original_refresh = l.original_refresh;
            entry.hdr_changed |= l.hdr_changed;
            entry.refresh_changed |= l.refresh_changed;
        }
        self.marker.record(entry);
        // Written (and synced) before the change itself, so a crash in between is repaired at the next start.
        self.persist()
    }

    fn display_key(d: &DisplayInfo) -> String {
        if d.monitor_path.is_empty() {
            d.gdi_name.clone()
        } else {
            d.monitor_path.clone()
        }
    }

    /// Decide and apply for the display named `gdi_name` (the monitor holding the player window).
    pub fn prepare(
        &mut self,
        ctrl: &dyn DisplayController,
        gdi_name: &str,
        content: &Content,
        policy: &Policy,
    ) -> Result<Applied, DisplayError> {
        let d = ctrl
            .displays()?
            .into_iter()
            .find(|d| d.gdi_name.eq_ignore_ascii_case(gdi_name))
            .ok_or_else(|| DisplayError::Api(format!("no active display named {gdi_name}")))?;
        let mut notes = Vec::new();
        let mut hdr = policy::hdr_decision(&d, policy.hdr, content.range);
        let mut hdr_switched = false;
        let power = (self.on_battery)();
        // With the mode: choosing Always gets its own, longer attempt.
        let attempt = (Self::display_key(&d), power, policy.hdr);
        if hdr == HdrDecision::Enable && self.refused.contains(&attempt) {
            notes.push(format!(
                "HDR switch skipped: Windows did not switch HDR on for this monitor earlier ({}); playing tone-mapped SDR",
                if power { "on battery" } else { "on mains power" }
            ));
            hdr = HdrDecision::StaySdr(policy::SdrReason::Unsupported);
        }
        if hdr == HdrDecision::Enable {
            let before = (self.marker.clone(), self.leftover.clone());
            self.record(&d, true, false)?;
            // On battery Windows can accept the HDR request without applying it. set_hdr already
            // waits up to 1.5 s before trying the legacy API. Budget both waits together for Auto,
            // retaining the full deadline on AC and when the viewer explicitly requested Always.
            let started = std::time::Instant::now();
            let on = ctrl.set_hdr(&d.id, true).and_then(|()| {
                let mut timeout = self.timing.hdr_timeout;
                if power && policy.hdr == HdrMode::ContentOnly {
                    timeout = timeout.min(Duration::from_millis(2200).saturating_sub(started.elapsed()));
                }
                marker::wait_for_hdr(ctrl, &d.id, true, timeout)
            });
            match on {
                Ok(true) => hdr_switched = true,
                Ok(false) | Err(_) => {
                    let why = match on {
                        Err(e) => e.to_string(),
                        _ => "HDR did not read back on in time".into(),
                    };
                    notes.push(format!(
                        "HDR switch failed ({why}){}; playing tone-mapped SDR",
                        if power { " on battery" } else { "" }
                    ));
                    self.refused.push(attempt);
                    // Undo a half-applied toggle now; the marker still covers a crash.
                    let _ = ctrl.set_hdr(&d.id, false);
                    if ctrl.display(&d.id).is_ok_and(|now| now.hdr_enabled == d.hdr_enabled) {
                        (self.marker, self.leftover) = before;
                        self.persist()?;
                    }
                    hdr = HdrDecision::StaySdr(policy::SdrReason::Unsupported);
                }
            }
            if hdr_switched {
                self.switched_at = Some(Instant::now());
                if policy.prefs.peak_nits.is_none() && !self.light.contains_key(&Self::display_key(&d)) {
                    std::thread::sleep(self.timing.settle);
                }
            }
        }
        // Enabling HDR can change the refresh or the mode list on a bandwidth-limited link (HDMI 2.0 at 4K): plan the
        // refresh against the display as it is now (phase-7 review L3). The marker keeps the state before any change.
        let d = if hdr_switched {
            ctrl.display(&d.id).unwrap_or(d)
        } else {
            d
        };
        let modes = match ctrl.modes(&d) {
            Ok(m) => m,
            Err(e) => {
                notes.push(format!("display modes unavailable: {e}"));
                Vec::new()
            }
        };
        let strategy = policy.prefs.refresh.unwrap_or(policy.refresh);
        let mut plan = policy::refresh_plan(d.refresh, &modes, content, strategy, policy.prefs.vrr);
        let mut refresh_switched = false;
        if let Some(to) = plan.switch_to {
            let before = (self.marker.clone(), self.leftover.clone());
            self.record(&d, false, true)?;
            match ctrl.set_refresh(&d.id, &d.gdi_name, to) {
                Ok(()) => refresh_switched = true,
                Err(e) => {
                    if ctrl.display(&d.id).is_ok_and(|now| now.refresh == d.refresh) {
                        (self.marker, self.leftover) = before;
                        self.persist()?;
                    }
                    notes.push(format!("refresh switch to {:.3} Hz failed: {e}", to.hz()));
                    plan = RefreshPlan {
                        switch_to: None,
                        video_sync: if content.passthrough {
                            "audio"
                        } else {
                            "display-resample"
                        },
                        max_factor: policy::max_factor(d.refresh.hz(), content.fps.unwrap_or(0.0)),
                        reason: policy::RefreshReason::NoExactMode,
                    };
                }
            }
        }
        let mut after = ctrl.display(&d.id).unwrap_or(d);
        // Windows hands out frames at the rate of one screen only: beside a 280 Hz one a 75 Hz screen took 275 a second,
        // and with display-synced video mpv then showed nearly every picture at the wrong time, 94 ms off the sound.
        let hz = after.refresh.hz();
        if ctrl
            .displays()
            .is_ok_and(|all| all.iter().any(|o| (o.refresh.hz() - hz).abs() > hz * 0.01))
        {
            plan.video_sync = "audio";
        }
        let hdr_output = hdr.hdr_output() && after.hdr_enabled;
        if hdr_output {
            self.settle_light(&mut after);
        }
        let mut options = policy::mpv_options(&after, &policy.prefs, hdr_output, &plan);
        // With `wid` embedding mpv may not notice a mode change; tell it the refresh in use (R4 §8.4).
        options.push(("display-fps-override".into(), format_hz(after.refresh)));
        Ok(Applied {
            display: after,
            hdr,
            hdr_output,
            plan,
            hdr_switched,
            refresh_switched,
            options,
            notes,
        })
    }

    /// Restore everything this session changed. The marker file is removed only when every display verified;
    /// otherwise it stays for startup repair. Returns `None` when nothing was changed.
    pub fn restore(&mut self, ctrl: &dyn DisplayController) -> Option<RestoreReport> {
        if self.marker.entries.is_empty() {
            return None;
        }
        let report = marker::restore(ctrl, &self.marker, self.timing.hdr_timeout);
        if report.all_ok() {
            self.marker.entries.clear();
            // Removes the file, or keeps only the leftovers of an earlier run.
            if let Err(e) = self.persist() {
                tracing::warn!(error = %e, "display restore marker could not be updated");
            }
        } else {
            tracing::warn!("display restore incomplete; marker kept for startup repair");
            self.marker.keep_failed(&report);
            let _ = self.persist();
        }
        Some(report)
    }
}

/// `display-fps-override` value with enough precision for NTSC rates (119.880120).
pub fn format_hz(r: Rational) -> String {
    format!("{:.6}", r.hz())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock::MockDisplayController;
    use crate::policy::{DynamicRange, RefreshReason};

    fn path(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("granary-session-{}-{name}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        dir.join(marker::FILE_NAME)
    }

    fn zero() -> Timing {
        Timing {
            hdr_timeout: Duration::ZERO,
            settle: Duration::ZERO,
        }
    }

    fn hdr10(fps: f64) -> Content {
        Content {
            range: DynamicRange::Hdr10,
            fps: Some(fps),
            passthrough: false,
        }
    }

    fn opt<'a>(a: &'a Applied, k: &str) -> Option<&'a str> {
        a.options.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str())
    }

    const GDI: &str = r"\\.\DISPLAY1";

    #[test]
    fn hdr_already_on_is_left_alone_and_nothing_is_recorded() -> Result<(), DisplayError> {
        let m = MockDisplayController::single(true, Rational::new(240, 1));
        let p = path("on");
        let mut s = DisplaySession::new(p.clone(), zero());
        let a = s.prepare(&m, GDI, &hdr10(24.0), &Policy::default())?;
        assert_eq!(a.hdr, HdrDecision::AlreadyOn);
        assert!(a.hdr_output && !a.hdr_switched && !a.refresh_switched);
        assert_eq!(opt(&a, "target-peak"), Some("1000"));
        assert_eq!(opt(&a, "hdr-reference-white"), Some("200"));
        assert!(s.changed().is_empty());
        assert!(!p.exists());
        assert!(s.restore(&m).is_none());
        Ok(())
    }

    #[test]
    fn hdr_is_enabled_for_hdr_content_and_restored_afterwards() -> Result<(), DisplayError> {
        let m = MockDisplayController::single(false, Rational::new(120, 1));
        let p = path("enable");
        let mut s = DisplaySession::new(p.clone(), zero());
        let a = s.prepare(&m, GDI, &hdr10(24.0), &Policy::default())?;
        assert!(a.hdr_switched && a.hdr_output);
        assert!(m.display(&m.id())?.hdr_enabled);
        // The marker was written before the change and still exists while playing.
        let saved = RestoreMarker::load(&p)?.ok_or(DisplayError::Api("no marker".into()))?;
        assert!(saved.entries[0].hdr_changed && !saved.entries[0].original_hdr);
        let report = s.restore(&m).ok_or(DisplayError::Api("no report".into()))?;
        assert!(report.all_ok());
        assert!(!m.display(&m.id())?.hdr_enabled);
        assert!(!p.exists());
        Ok(())
    }

    #[test]
    fn the_brightness_read_once_spares_later_starts_the_wait() -> Result<(), DisplayError> {
        let p = path("light");
        let _ = std::fs::remove_file(p.with_file_name(LIGHT_FILE));
        let timing = |ms| Timing {
            hdr_timeout: Duration::ZERO,
            settle: Duration::from_millis(ms),
        };
        let m = MockDisplayController::single(false, Rational::new(120, 1));
        let mut s = DisplaySession::new(p.clone(), timing(60));
        let started = Instant::now();
        let a = s.prepare(&m, GDI, &hdr10(24.0), &Policy::default())?;
        assert!(started.elapsed() >= Duration::from_millis(60), "nothing known: waited");
        assert_eq!(opt(&a, "target-peak"), Some("1000"));
        assert_eq!(s.light_due(), None);
        let _ = s.restore(&m);

        // The next run: right after the switch the monitor reads 200 nits.
        m.set_light(200.0, 80.0);
        let mut s = DisplaySession::new(p, timing(400));
        let started = Instant::now();
        let a = s.prepare(&m, GDI, &hdr10(24.0), &Policy::default())?;
        assert!(
            started.elapsed() < Duration::from_millis(300),
            "{:?}",
            started.elapsed()
        );
        assert_eq!(opt(&a, "target-peak"), Some("1000"));
        assert_eq!(opt(&a, "hdr-reference-white"), Some("200"));
        let due = s.light_due().ok_or(DisplayError::Api("no check due".into()))?;
        assert!(s.check_light(&m, GDI, &MonitorPrefs::default()).is_none(), "too early");

        // It was calibrated since: the check finds that, and the start after this one uses it.
        std::thread::sleep(due + Duration::from_millis(5));
        m.set_light(1200.0, 240.0);
        let now = s.check_light(&m, GDI, &MonitorPrefs::default()).unwrap_or_default();
        assert!(now.contains(&("target-peak".into(), "1200".into())), "{now:?}");
        assert!(now.contains(&("hdr-reference-white".into(), "240".into())), "{now:?}");
        assert_eq!(s.light.values().next().map(|l| l.peak), Some(1200.0));
        Ok(())
    }

    #[test]
    fn sdr_content_with_content_only_does_not_toggle() -> Result<(), DisplayError> {
        let m = MockDisplayController::single(false, Rational::new(120, 1));
        let mut s = DisplaySession::new(path("sdr"), zero());
        let c = Content {
            range: DynamicRange::Sdr,
            ..hdr10(24.0)
        };
        let a = s.prepare(&m, GDI, &c, &Policy::default())?;
        assert!(!a.hdr_output && !a.hdr_switched);
        assert_eq!(opt(&a, "target-peak"), Some("auto"));
        assert!(!m.display(&m.id())?.hdr_enabled);
        Ok(())
    }

    #[test]
    fn failed_hdr_switch_falls_back_to_sdr_and_keeps_playing() -> Result<(), DisplayError> {
        let m = MockDisplayController::single(false, Rational::new(120, 1));
        m.fail_set_hdr(true);
        let mut s = DisplaySession::new(path("hdrfail"), zero());
        let a = s.prepare(&m, GDI, &hdr10(24.0), &Policy::default())?;
        assert!(!a.hdr_output && !a.hdr_switched);
        assert!(s.changed().is_empty());
        assert!(a.notes.iter().any(|n| n.contains("HDR switch failed")));
        Ok(())
    }

    static BATTERY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
    fn battery() -> bool {
        BATTERY.load(std::sync::atomic::Ordering::SeqCst)
    }

    #[test]
    fn a_refused_hdr_switch_is_not_retried_in_the_same_power_state() -> Result<(), DisplayError> {
        let m = MockDisplayController::single(false, Rational::new(120, 1));
        m.fail_set_hdr(true);
        let mut s = DisplaySession::new(path("refused"), zero()).with_power_probe(battery);
        BATTERY.store(true, std::sync::atomic::Ordering::SeqCst);
        let a = s.prepare(&m, GDI, &hdr10(24.0), &Policy::default())?;
        assert!(
            a.notes
                .iter()
                .any(|n| n.contains("HDR switch failed") && n.contains("on battery"))
        );
        // Windows would now accept it, but in the same power state the switch is not attempted (no wait).
        m.fail_set_hdr(false);
        let b = s.prepare(&m, GDI, &hdr10(24.0), &Policy::default())?;
        assert!(!b.hdr_switched && !b.hdr_output);
        assert!(
            b.notes.iter().any(|n| n.contains("HDR switch skipped")),
            "{:?}",
            b.notes
        );
        assert!(!m.display(&m.id())?.hdr_enabled);
        // Always was not refused: it gets its own attempt.
        let always = Policy {
            hdr: HdrMode::Always,
            ..Policy::default()
        };
        assert!(s.prepare(&m, GDI, &hdr10(24.0), &always)?.hdr_switched);
        let _ = s.restore(&m);
        // Plugged in: tried again.
        BATTERY.store(false, std::sync::atomic::Ordering::SeqCst);
        let c = s.prepare(&m, GDI, &hdr10(24.0), &Policy::default())?;
        assert!(c.hdr_switched && c.hdr_output);
        let _ = s.restore(&m);
        BATTERY.store(true, std::sync::atomic::Ordering::SeqCst);
        Ok(())
    }

    #[test]
    fn a_leftover_marker_entry_survives_the_next_playback() -> Result<(), DisplayError> {
        let m = MockDisplayController::single(false, Rational::new(120, 1));
        let p = path("leftover");
        // Monitor B (unplugged now) was left in HDR by a crashed run; startup repair could not restore it.
        let mut b = m.entry(true, false);
        b.id.target_id += 1;
        b.gdi_name = r"\\.\DISPLAY2".into();
        b.monitor_path = r"\\?\DISPLAY#OTHER#2".into();
        RestoreMarker {
            entries: vec![b.clone()],
            ..RestoreMarker::default()
        }
        .save(&p)?;
        let mut s = DisplaySession::new(p.clone(), zero());
        let a = s.prepare(&m, GDI, &hdr10(24.0), &Policy::default())?;
        assert!(a.hdr_switched);
        let saved = RestoreMarker::load(&p)?.ok_or(DisplayError::Api("no marker".into()))?;
        assert_eq!(saved.entries.len(), 2, "{saved:?}");
        assert!(saved.entries.contains(&b));
        assert!(s.restore(&m).is_some_and(|r| r.all_ok()));
        assert!(!m.display(&m.id())?.hdr_enabled);
        // Monitor A is restored; B is still remembered for the next startup repair.
        let kept = RestoreMarker::load(&p)?.ok_or(DisplayError::Api("marker removed".into()))?;
        assert_eq!(kept.entries, vec![b]);
        Ok(())
    }

    #[test]
    fn a_leftover_for_the_same_monitor_keeps_the_earliest_original() -> Result<(), DisplayError> {
        // A crashed run switched this monitor from 60 to 120 Hz and the repair failed: the next restore must return
        // to 60 Hz (the leftover's original), not to the 120 Hz the session sees now.
        let m = MockDisplayController::single(false, Rational::new(120, 1));
        let p = path("leftover-same");
        let mut e = m.entry(false, true);
        e.original_refresh = Rational::new(60, 1);
        RestoreMarker {
            entries: vec![e],
            ..RestoreMarker::default()
        }
        .save(&p)?;
        let mut s = DisplaySession::new(p.clone(), zero());
        assert!(s.prepare(&m, GDI, &hdr10(24.0), &Policy::default())?.hdr_switched);
        let saved = RestoreMarker::load(&p)?.ok_or(DisplayError::Api("no marker".into()))?;
        assert_eq!(saved.entries.len(), 1);
        assert_eq!(saved.entries[0].original_refresh, Rational::new(60, 1));
        assert!(saved.entries[0].hdr_changed && saved.entries[0].refresh_changed);
        Ok(())
    }

    #[test]
    fn exact_multiple_refresh_switch_is_recorded_and_restored() -> Result<(), DisplayError> {
        let m = MockDisplayController::single(true, Rational::new(165, 1));
        m.set_modes(vec![Rational::new(60, 1), Rational::new(150, 1), Rational::new(165, 1)]);
        let p = path("refresh");
        let mut s = DisplaySession::new(p.clone(), zero());
        let a = s.prepare(&m, GDI, &hdr10(25.0), &Policy::default())?;
        assert_eq!(a.plan.reason, RefreshReason::ExactMultiple);
        assert!(a.refresh_switched);
        assert_eq!(m.display(&m.id())?.refresh, Rational::new(150, 1));
        assert_eq!(opt(&a, "display-fps-override"), Some("150.000000"));
        assert_eq!(opt(&a, "video-sync"), Some("display-resample"));
        let report = s.restore(&m).ok_or(DisplayError::Api("no report".into()))?;
        assert!(report.all_ok());
        assert_eq!(m.display(&m.id())?.refresh, Rational::new(165, 1));
        assert!(!p.exists());
        Ok(())
    }

    #[test]
    fn hdr_and_refresh_changes_restore_to_the_state_before_either() -> Result<(), DisplayError> {
        let m = MockDisplayController::single(false, Rational::new(60, 1));
        m.set_modes(vec![Rational::new(24_000, 1001), Rational::new(60, 1)]);
        let mut s = DisplaySession::new(path("both"), zero());
        let policy = Policy {
            refresh: RefreshStrategy::MatchContent,
            ..Policy::default()
        };
        let a = s.prepare(&m, GDI, &hdr10(24_000.0 / 1001.0), &policy)?;
        assert!(a.hdr_switched && a.refresh_switched);
        assert_eq!(opt(&a, "video-sync"), Some("audio"));
        assert_eq!(s.changed().len(), 1);
        assert!(s.restore(&m).is_some_and(|r| r.all_ok()));
        let d = m.display(&m.id())?;
        assert!(!d.hdr_enabled);
        assert_eq!(d.refresh, Rational::new(60, 1));
        Ok(())
    }

    #[test]
    fn screens_at_different_rates_time_the_film_by_its_sound() -> Result<(), DisplayError> {
        for (other, sync) in [(280, "audio"), (75, "display-resample")] {
            let m = MockDisplayController::single(true, Rational::new(75, 1));
            let first = m.display(&m.id())?;
            let mut second = first.clone();
            second.id.target_id += 1;
            second.gdi_name = r"\\.\DISPLAY9".into();
            second.refresh = Rational::new(other, 1);
            let m = MockDisplayController::with(vec![first, second]);
            let mut s = DisplaySession::new(path("rates"), zero());
            let a = s.prepare(&m, GDI, &hdr10(24_000.0 / 1001.0), &Policy::default())?;
            assert_eq!(opt(&a, "video-sync"), Some(sync), "{other} Hz beside it");
        }
        Ok(())
    }

    #[test]
    fn rejected_refresh_switch_falls_back_to_resampling() -> Result<(), DisplayError> {
        let m = MockDisplayController::single(true, Rational::new(165, 1));
        m.set_modes(vec![Rational::new(150, 1)]);
        m.fail_set_refresh(true);
        let mut s = DisplaySession::new(path("reject"), zero());
        let a = s.prepare(&m, GDI, &hdr10(25.0), &Policy::default())?;
        assert!(!a.refresh_switched);
        assert_eq!(a.plan.switch_to, None);
        assert_eq!(opt(&a, "display-fps-override"), Some("165.000000"));
        assert!(s.changed().is_empty());
        assert!(a.notes.iter().any(|n| n.contains("refresh switch")));
        Ok(())
    }

    #[test]
    fn unknown_monitor_is_an_error() {
        let m = MockDisplayController::single(true, Rational::new(60, 1));
        let mut s = DisplaySession::new(path("unknown"), zero());
        assert!(
            s.prepare(&m, r"\\.\DISPLAY9", &hdr10(24.0), &Policy::default())
                .is_err()
        );
    }
}
