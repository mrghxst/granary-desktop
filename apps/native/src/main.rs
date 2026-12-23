//! Granary desktop app with a native Slint UI (ADR-0017). Startup order matters:
//! 1. logging (redacted, rotated) and the panic hook that restores the display;
//! 2. single instance: a second launch brings the running window forward and exits;
//! 3. libmpv probe (delay-loaded DLL, ADR-0005);
//! 4. display repair from a leftover restore marker, *then* the window (ADR-0006);
//! 5. host state (servers, settings, player) and the UI.
#![windows_subsystem = "windows"]

pub mod about;
pub mod app;
pub mod art;
pub mod artcache;
pub mod audiobook;
pub mod books;
pub mod buffering;
pub mod cards;
pub mod catalog;
pub mod commands;
pub mod dates;
pub mod events;
pub mod logging;
pub mod memory;
pub mod nav;
pub mod pad;
pub mod pages;
pub mod party;
pub mod paths;
pub mod pdf;
pub mod play;
pub mod playback;
pub mod player;
pub mod quality;
pub mod quality_view;
pub mod reader;
mod reader_entities;
pub mod redact;
pub mod seek_preview;
pub mod seekr;
pub mod settings;
pub mod shim;
pub mod silo;
pub mod single;
pub mod spatial;
pub mod subtitle_tools;
pub mod theme_music;
pub mod themes;
pub mod together;
pub mod trailer;
pub mod tv;
pub mod update;
pub mod window;
pub mod winstate;

/// The compiled Slint UI. Generated code: the workspace lints are for hand-written code.
#[allow(clippy::all, clippy::pedantic, clippy::unwrap_used, clippy::expect_used, unused)]
mod ui {
    slint::include_modules!();
}
pub use ui::*;

/// Process start, for the cold-start measurement logged by [`commands::app_ready`] (docs/perf.md).
pub static STARTED: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
static UI_THREAD: std::sync::OnceLock<std::thread::ThreadId> = std::sync::OnceLock::new();

/// Is this the UI (Slint event loop) thread?
pub fn ui_thread() -> bool {
    UI_THREAD.get() == Some(&std::thread::current().id())
}

/// Debug build with `GRANARY_MOCK_SERVER=1`: the in-process mock server and an in-memory credential store (UI work
/// and end-to-end tests without a Silo server; user `alice` / `pw`, Kids PIN `1234`).
pub(crate) fn mock_mode() -> bool {
    cfg!(debug_assertions) && std::env::var("GRANARY_MOCK_SERVER").is_ok_and(|v| v == "1")
}

/// Panic path (ADR-0006 restore guarantee): put back whatever this process changed, from the restore marker, before
/// the process dies. Only with `panic = "abort"` (release builds), where every panic ends the process.
#[cfg(windows)]
fn restore_displays_now() {
    if mock_mode() || (cfg!(debug_assertions) && std::env::var_os("GRANARY_DEV_SECOND_INSTANCE").is_some()) {
        return;
    }
    use granary_display::marker::{self, RestoreMarker};
    use granary_display::win::WindowsDisplayController;
    let path = paths::local_dir().join(marker::FILE_NAME);
    if let Ok(Some(mut m)) = RestoreMarker::load(&path) {
        let report = marker::restore(&WindowsDisplayController, &m, std::time::Duration::from_secs(3));
        if report.all_ok() {
            tracing::warn!("display state restored after a panic");
        } else {
            tracing::error!(
                ?report,
                "display state not fully restored after a panic; failed displays kept"
            );
        }
        m.keep_failed(&report);
        let _ = m.save_or_remove(&path);
    }
}

/// Restore any display state a previous (crashed) run left changed; a marker owned by a still-running process is
/// left alone. Never blocks startup on failure.
#[cfg(windows)]
fn repair_displays() {
    use granary_display::marker;
    use granary_display::win::WindowsDisplayController;
    let path = paths::local_dir().join(marker::FILE_NAME);
    match marker::repair_at_startup(&WindowsDisplayController, &path, std::time::Duration::from_secs(5)) {
        Ok(None) => {}
        Ok(Some(report)) if report.all_ok() => tracing::warn!("restored display state left over by a previous run"),
        Ok(Some(report)) => tracing::error!(?report, "display state could not be fully restored; marker kept"),
        Err(e) => tracing::error!(error = %e, "display restore marker unreadable; kept for inspection"),
    }
}

/// The last word when no window can be shown any more; the log has the details.
fn fatal_message(error: &str) {
    use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
    let text = windows::core::HSTRING::from(format!(
        "Granary has to close.\n\n{error}\n\nUpdating the graphics driver often helps. The log is in {}.",
        paths::log_dir().display()
    ));
    // SAFETY: plain modal message box with two valid, NUL-terminated strings.
    unsafe {
        MessageBoxW(None, &text, windows::core::w!("Granary"), MB_OK | MB_ICONERROR);
    }
}

fn main() {
    let _ = STARTED.set(std::time::Instant::now());
    let _ = UI_THREAD.set(std::thread::current().id());
    logging::init(&paths::log_dir());
    std::panic::set_hook(Box::new(|p| {
        tracing::error!(panic = %p, "panic");
        if cfg!(panic = "abort") {
            #[cfg(windows)]
            restore_displays_now();
        }
        logging::flush();
    }));

    // A mock-mode dev build may run beside the installed app; so may a debug build that opts out explicitly.
    let second = cfg!(debug_assertions) && std::env::var_os("GRANARY_DEV_SECOND_INSTANCE").is_some();
    let instance = if mock_mode() || second {
        None
    } else {
        match single::acquire() {
            Some(guard) => Some(guard),
            None => {
                tracing::info!("Granary is already running; brought it forward");
                logging::flush();
                return;
            }
        }
    };

    let libmpv = commands::LibmpvStatus::from_probe(granary_player::probe::probe_libmpv().map_err(|e| e.to_string()));
    match &libmpv.error {
        None => tracing::info!(api = ?libmpv.api_version, "libmpv loaded"),
        Some(e) => tracing::error!(error = %e, "libmpv unavailable; playback disabled"),
    }

    let version = env!("CARGO_PKG_VERSION").to_owned();
    tracing::info!(%version, "Granary starting");
    // A mock-mode dev build may run beside the installed app, whose marker is not ours to repair.
    #[cfg(windows)]
    if !mock_mode() && !second {
        repair_displays();
    }

    let code = match app::run(version, libmpv) {
        Ok(()) => 0,
        Err(e) => {
            tracing::error!(error = %e, "Granary stopped with an error");
            // Without a working OpenGL driver (a new PC, a virtual machine) draw with the processor instead.
            let software = std::env::var_os("GRANARY_RENDERER").is_some();
            drop(instance);
            let again = !app::started()
                && !software
                && std::env::current_exe()
                    .and_then(|exe| {
                        std::process::Command::new(exe)
                            .env("GRANARY_RENDERER", "software")
                            .spawn()
                    })
                    .is_ok();
            if !again {
                fatal_message(&e.to_string());
            }
            1
        }
    };
    tracing::info!("Granary exiting");
    logging::flush();
    std::process::exit(code);
}

#[cfg(test)]
mod snapshots;
