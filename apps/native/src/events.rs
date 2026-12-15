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

static PENDING: Mutex<Option<Instant>> = Mutex::new(None);

/// Reload the page once `delay` after the first event of a burst; later events of the burst ride along. A burst
/// longer than `max` reloads again afterwards.
pub fn refresh_soon(delay: Duration, max: Duration) {
    {
        let mut p = PENDING.lock().unwrap_or_else(|e| e.into_inner());
        if p.is_some_and(|t| t.elapsed() < max) {
            return;
        }
        *p = Some(Instant::now());
    }
    crate::shim::async_runtime::spawn(async move {
        tokio::time::sleep(delay).await;
        *PENDING.lock().unwrap_or_else(|e| e.into_inner()) = None;
        crate::pages::shell::refresh_unread();
        crate::app::reload();
    });
}
