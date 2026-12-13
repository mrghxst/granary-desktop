//! The main window's position, size and maximised state, kept between runs (`window-state.json` in the config
//! folder). Fullscreen and the mini player are never restored: quitting during fullscreen playback reopens a normal
//! window.
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Placement {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub maximized: bool,
}

fn path() -> PathBuf {
    crate::paths::config_dir().join("window-state.json")
}

/// The saved placement, if it is still on a connected monitor and has a sane size.
pub fn load() -> Option<Placement> {
    let p: Placement = serde_json::from_slice(&std::fs::read(path()).ok()?).ok()?;
    (p.width >= 400 && p.height >= 300 && on_screen(&p)).then_some(p)
}

pub fn save(p: &Placement) {
    if let Ok(json) = serde_json::to_vec_pretty(p) {
        let _ = std::fs::create_dir_all(crate::paths::config_dir());
        if let Err(e) = std::fs::write(path(), json) {
            tracing::warn!(error = %e, "window state not saved");
        }
    }
}

/// The normal (restored) placement of the main window, even while it is maximised.
pub fn current() -> Option<Placement> {
    use windows::Win32::UI::WindowsAndMessaging::{GetWindowPlacement, IsZoomed, WINDOWPLACEMENT};
    let h = crate::window::main_hwnd();
    if h.is_invalid() || crate::window::is_fullscreen() {
        return None;
    }
    let mut wp = WINDOWPLACEMENT {
        length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
        ..Default::default()
    };
    // SAFETY: read-only queries on our own window.
    unsafe { GetWindowPlacement(h, &mut wp) }.ok()?;
    let r = wp.rcNormalPosition;
    Some(Placement {
        x: r.left,
        y: r.top,
        width: (r.right - r.left).max(0) as u32,
        height: (r.bottom - r.top).max(0) as u32,
        // SAFETY: read-only query.
        maximized: unsafe { IsZoomed(h) }.as_bool(),
    })
}

fn on_screen(p: &Placement) -> bool {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONULL, MonitorFromRect};
    // The title bar strip must be on some monitor, so the window can be grabbed.
    let r = RECT {
        left: p.x + 40,
        top: p.y,
        right: p.x + p.width as i32 - 40,
        bottom: p.y + 40,
    };
    // SAFETY: read-only query.
    !unsafe { MonitorFromRect(&r, MONITOR_DEFAULTTONULL) }.is_invalid()
}
