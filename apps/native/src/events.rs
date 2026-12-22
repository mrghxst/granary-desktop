//! Host events (what the Tauri build sent to the WebView) routed to the Slint UI. Called on whichever thread emitted.
use crate::Nav;
use crate::app::{ctx, on_ui};
use crate::nav::Route;
use slint::ComponentHandle;
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub fn dispatch(event: &str, payload: serde_json::Value) {
    match event {
        crate::silo::EVENT_REVOKED => {
            let server = payload
                .get("serverId")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_owned();
            if !server.is_empty() && server == ctx().server() {
                crate::app::navigate_reset(Route::Login { server, revoked: true });
            }
        }
        crate::update::EVENT_UPDATE => update_status(&payload),
        crate::playback::events::EVENT_SERVER => server_event(&payload),
        e if e.starts_with("together://") => crate::party::on_event(payload),
        e if e.starts_with("player://") => crate::player::on_event(e, payload),
        _ => tracing::debug!(event, "host event without a listener"),
    }
}

fn update_status(p: &serde_json::Value) {
    let phase = p.get("phase").and_then(|v| v.as_str()).unwrap_or_default();
    let shown = match phase {
        "ready" => "ready",
        "downloading" => "downloading",
        "installing" => "installing",
        _ => "",
    };
    let version = p.get("version").and_then(|v| v.as_str()).unwrap_or_default().to_owned();
    let progress = match (
        p.get("received").and_then(|v| v.as_u64()),
        p.get("total").and_then(|v| v.as_u64()),
    ) {
        (Some(received), Some(total)) if total > 0 => (received as f32 / total as f32).min(1.0),
        _ => 0.0,
    };
    let (shown, phase) = (shown.to_owned(), phase.to_owned());
    on_ui(move |w| {
        let nav = w.global::<Nav>();
        nav.set_update_progress(progress);
        nav.set_update_phase(shown.into());
        nav.set_update_version(version.into());
        crate::pages::settings::update_phase(w, &phase);
    });
}

/// Live updates (events socket, protocol silo.events.v2): user state and catalog changes reload the page in place,
/// a short while after the burst settles; access_changed sends the user back to profile selection.
fn server_event(p: &serde_json::Value) {
    let server = p.get("serverId").and_then(|v| v.as_str()).unwrap_or_default();
    if server != ctx().server() {
        return;
    }
    if p.get("event").and_then(|v| v.as_str()) == Some("access_changed") {
        crate::app::navigate_reset(Route::Profiles {
            server: server.to_owned(),
            auto: false,
        });
        return;
    }
    refresh_soon(Duration::from_millis(400), Duration::from_secs(5));
}

#[derive(Default)]
struct Refresh {
    scheduled: bool,
    last: Option<Instant>,
}

impl Refresh {
    fn schedule(&mut self, now: Instant, delay: Duration, interval: Duration) -> Option<Duration> {
        if self.scheduled {
            return None;
        }
        self.scheduled = true;
        let remaining = self
            .last
            .map_or(Duration::ZERO, |last| interval.saturating_sub(now.duration_since(last)));
        Some(delay.max(remaining))
    }
}

static REFRESH: Mutex<Refresh> = Mutex::new(Refresh {
    scheduled: false,
    last: None,
});

pub fn refresh_soon(delay: Duration, interval: Duration) {
    let mut state = REFRESH.lock().unwrap_or_else(|e| e.into_inner());
    let Some(wait) = state.schedule(Instant::now(), delay, interval) else {
        return;
    };
    crate::shim::async_runtime::spawn(async move {
        tokio::time::sleep(wait).await;
        on_ui(|w| {
            {
                let mut state = REFRESH.lock().unwrap_or_else(|e| e.into_inner());
                state.last = Some(Instant::now());
                state.scheduled = false;
            }
            crate::pages::shell::refresh_unread();
            match crate::app::current() {
                Some(Route::BoxSet { id, library }) => crate::pages::browse::refresh_box(&id, &library),
                Some(Route::RecommendationSection { kind, key, .. }) => {
                    crate::pages::browse::refresh_recommendation(&kind, &key)
                }
                Some(Route::Requests) => crate::pages::requests::refresh(w),
                // Nothing on these comes from the library, and a reload would empty a form being filled in.
                Some(
                    Route::Reader { .. }
                    | Route::Servers
                    | Route::AddServer
                    | Route::Login { .. }
                    | Route::Profiles { .. }
                    | Route::WatchParty
                    | Route::Settings
                    | Route::About,
                )
                | None => {}
                Some(Route::Library { tab, .. }) if tab == "recommended" || tab == "collections" => {
                    crate::app::reload()
                }
                Some(
                    Route::Library { .. }
                    | Route::Explore { .. }
                    | Route::Search { .. }
                    | Route::List { .. }
                    | Route::Person { .. }
                    | Route::Collection { .. },
                ) => crate::pages::browse::refresh(),
                _ => crate::app::reload(),
            }
        });
    });
}

#[test]
fn bursts_schedule_one_trailing_refresh() {
    let mut state = Refresh::default();
    let now = Instant::now();
    let delay = Duration::from_millis(400);
    let interval = Duration::from_secs(5);
    assert_eq!(state.schedule(now, delay, interval), Some(delay));
    state.last = Some(now + delay);
    state.scheduled = false;
    assert_eq!(state.schedule(now + delay * 2, delay, interval), Some(interval - delay));
    for n in 3..13 {
        assert_eq!(state.schedule(now + delay * n, delay, interval), None);
    }
}
