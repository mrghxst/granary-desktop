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
    if p.width < 400 || p.height < 300 {
        return None;
    }
    work_area(&p).map(|area| fit(p, area))
}

/// Where the window opens the first time: in the middle of its monitor. Windows' own choice can reach below the screen.
pub fn first() -> Option<Placement> {
    let p = current()?;
    work_area(&p).map(|area| centred(p, area))
}

fn centred(p: Placement, area: (i32, i32, i32, i32)) -> Placement {
    let p = fit(p, area);
    let (left, top, right, bottom) = area;
    Placement {
        x: left + (right - left - p.width as i32) / 2,
        y: top + (bottom - top - p.height as i32) / 2,
        ..p
    }
}

/// A window saved on a larger monitor (or at a lower scale) is shrunk into this one, so its edges stay reachable.
fn fit(p: Placement, (left, top, right, bottom): (i32, i32, i32, i32)) -> Placement {
    let (w, h) = ((right - left).max(400) as u32, (bottom - top).max(300) as u32);
    if p.width <= w && p.height <= h {
        return p;
    }
    let (width, height) = (p.width.min(w), p.height.min(h));
    Placement {
        x: p.x.min(right - width as i32).max(left),
        y: p.y.min(bottom - height as i32).max(top),
        width,
        height,
        ..p
    }
}

pub fn save(p: &Placement) {
    if let Ok(json) = serde_json::to_vec_pretty(p)
        && let Err(e) = granary_silo_api::registry::write_atomic(&path(), &json)
    {
        tracing::warn!(error = %e, "window state not saved");
    }
}

/// The normal (restored) placement of the main window, even while it is maximised, minimised or fullscreen.
pub fn current() -> Option<Placement> {
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowPlacement, GetWindowRect, IsIconic, IsZoomed, SW_SHOWMAXIMIZED, SW_SHOWMINIMIZED, WINDOWPLACEMENT,
        WPF_RESTORETOMAXIMIZED,
    };
    let h = crate::window::main_hwnd();
    if h.is_invalid() {
        return None;
    }
    let mut wp = WINDOWPLACEMENT {
        length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
        ..Default::default()
    };
    let saved = crate::window::before_fullscreen();
    match saved {
        Some(before) => wp = before,
        // SAFETY: read-only queries on our own window.
        None => unsafe { GetWindowPlacement(h, &mut wp) }.ok()?,
    }
    let mut r = wp.rcNormalPosition;
    // The placement counts from the work area; the real rectangle, when it shows, from the screen (as `apply` does).
    // SAFETY: read-only queries on our own window.
    unsafe {
        if saved.is_none() && !IsZoomed(h).as_bool() && !IsIconic(h).as_bool() {
            GetWindowRect(h, &mut r).ok()?;
        }
    }
    Some(Placement {
        x: r.left,
        y: r.top,
        width: (r.right - r.left).max(0) as u32,
        height: (r.bottom - r.top).max(0) as u32,
        // A maximised window closed while minimised comes back maximised.
        maximized: wp.showCmd == SW_SHOWMAXIMIZED.0 as u32
            || (wp.showCmd == SW_SHOWMINIMIZED.0 as u32 && wp.flags.contains(WPF_RESTORETOMAXIMIZED)),
    })
}

/// Work area of the monitor the window is on; `None` when it is on none.
fn work_area(p: &Placement) -> Option<(i32, i32, i32, i32)> {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONULL, MONITORINFO, MonitorFromRect};
    // The title bar strip must be on some monitor, so the window can be grabbed.
    let r = RECT {
        left: p.x + 40,
        top: p.y,
        right: p.x + p.width as i32 - 40,
        bottom: p.y + 40,
    };
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: read-only queries; the struct has its size set.
    let ok = unsafe {
        let m = MonitorFromRect(&r, MONITOR_DEFAULTTONULL);
        !m.is_invalid() && GetMonitorInfoW(m, &mut info).as_bool()
    };
    let w = info.rcWork;
    ok.then_some((w.left, w.top, w.right, w.bottom))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_larger_than_its_monitor_is_shrunk_into_it() {
        let p = Placement {
            x: 200,
            y: 100,
            width: 2400,
            height: 900,
            maximized: false,
        };
        let area = (0, 0, 1920, 1040);
        let got = fit(p, area);
        assert_eq!((got.x, got.y, got.width, got.height), (0, 100, 1920, 900));
        // One that fits stays exactly where it was, even partly off the edge.
        let small = Placement {
            x: -100,
            width: 1200,
            ..p
        };
        assert_eq!(fit(small, area), small);
        // The first time it opens whole and in the middle, whatever Windows chose.
        let first = centred(
            Placement {
                y: 300,
                height: 820,
                ..small
            },
            area,
        );
        assert_eq!((first.x, first.y, first.width, first.height), (360, 110, 1200, 820));
        let got = centred(p, area);
        assert_eq!((got.x, got.y, got.width, got.height), (0, 70, 1920, 900));
    }
}
