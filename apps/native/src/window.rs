//! The main window's native behaviour (ADR-0017): custom title bar with Windows' own hit testing (drag, double-click,
//! Aero Snap, Snap Layouts on the maximise button, resize edges, system menu), the Windows 11 frame, borderless
//! fullscreen, and the player-controls window that floats over the video.
//!
//! Checked in the native-UI test (docs/research/native-ui.md): this is the same glue, now with the app's real UI.
#![allow(clippy::missing_safety_doc)]

use crate::shim::{Error, LogicalSize, PhysicalPosition, PhysicalSize, Size};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering::SeqCst};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT, TrackMouseEvent};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::BOOL;

/// Logical (96 dpi) height of the title bar and width of each caption button; the UI draws them at these sizes.
pub const TITLE_H: f32 = 40.0;
pub const BTN_W: f32 = 46.0;

static MAIN: AtomicIsize = AtomicIsize::new(0);
static OVERLAY: AtomicIsize = AtomicIsize::new(0);
static MAX_HOVER: AtomicBool = AtomicBool::new(false);
static FULLSCREEN: AtomicBool = AtomicBool::new(false);
/// The video child covers the client area (playback): the title bar is the controls window's, not ours.
static VIDEO_UP: AtomicBool = AtomicBool::new(false);
/// Style and placement before fullscreen.
static SAVED: Mutex<Option<(isize, WINDOWPLACEMENT)>> = Mutex::new(None);
/// Title-bar spans (logical x from, x to) where the UI has controls; everything else in the bar drags the window.
static ZONES: Mutex<Vec<(f32, f32)>> = Mutex::new(Vec::new());
/// Smallest window (logical px); `None` while the mini player is up.
static MIN_SIZE: Mutex<Option<(f64, f64)>> = Mutex::new(Some((960.0, 600.0)));

type Callback = Box<dyn Fn() + Send + Sync>;
static DISPLAY_OUTPUT: std::sync::OnceLock<std::sync::Weak<crate::playback::output::Output>> =
    std::sync::OnceLock::new();
pub fn watch_display(output: &std::sync::Arc<crate::playback::output::Output>) {
    let _ = DISPLAY_OUTPUT.set(std::sync::Arc::downgrade(output));
}
static ON_CHANGE: Mutex<Option<Callback>> = Mutex::new(None);
type HoverFn = Box<dyn Fn(bool) + Send + Sync>;
static ON_MAX_HOVER: Mutex<Option<HoverFn>> = Mutex::new(None);

pub fn hwnd(v: isize) -> HWND {
    HWND(v as *mut _)
}
pub fn main_hwnd() -> HWND {
    hwnd(MAIN.load(SeqCst))
}
pub fn overlay_hwnd() -> HWND {
    hwnd(OVERLAY.load(SeqCst))
}

/// Called after any size, move, maximise or fullscreen change (the UI re-reads [`is_maximized`] for its icon).
pub fn on_change(f: impl Fn() + Send + Sync + 'static) {
    *ON_CHANGE.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(f));
}

/// Pointer entered/left the maximise button (Windows owns that spot so Snap Layouts work; the UI cannot see it).
pub fn on_max_hover(f: impl Fn(bool) + Send + Sync + 'static) {
    *ON_MAX_HOVER.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(f));
}

fn changed() {
    if let Some(f) = ON_CHANGE.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        f();
    }
}

fn set_max_hover(v: bool) {
    if MAX_HOVER.swap(v, SeqCst) != v
        && let Some(f) = ON_MAX_HOVER.lock().unwrap_or_else(|e| e.into_inner()).as_ref()
    {
        f(v);
    }
}

/// Title-bar spans the UI uses for its own controls (search, back, profile). Logical px from the left edge.
pub fn set_title_zones(zones: Vec<(f32, f32)>) {
    *ZONES.lock().unwrap_or_else(|e| e.into_inner()) = zones;
}

pub fn set_video_up(up: bool) {
    VIDEO_UP.store(up, SeqCst);
}

pub fn video_up() -> bool {
    VIDEO_UP.load(SeqCst)
}

/// The main window's monitor scale (1.0 = 96 dpi).
pub fn dpi_scale() -> f32 {
    scale(main_hwnd())
}

/// Does one of this process's windows have the keyboard?
pub fn in_front() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    let mut process = 0;
    // SAFETY: read-only queries; the process ID goes into our own variable.
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut process)) };
    process == std::process::id()
}

fn scale(h: HWND) -> f32 {
    // SAFETY: read-only query.
    let dpi = unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(h) };
    if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 }
}

/// Take over the main window (UI thread): native title-bar hit testing and the Windows 11 frame.
pub fn attach_main(main: isize) {
    MAIN.store(main, SeqCst);
    let h = hwnd(main);
    // SAFETY: our own top-level window, on its UI thread.
    unsafe {
        let dark: BOOL = true.into();
        let _ = DwmSetWindowAttribute(
            h,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark as *const _ as _,
            std::mem::size_of::<BOOL>() as u32,
        );
        let round = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            h,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &round as *const _ as _,
            std::mem::size_of_val(&round) as u32,
        );
        // A one-pixel frame extension gives a borderless window the normal DWM shadow.
        let _ = DwmExtendFrameIntoClientArea(
            h,
            &MARGINS {
                cxLeftWidth: 0,
                cxRightWidth: 0,
                cyTopHeight: 1,
                cyBottomHeight: 0,
            },
        );
        // Caption + system menu styles: Alt+Space, the taskbar menu and the minimise/maximise animations need them.
        let style = GetWindowLongPtrW(h, GWL_STYLE);
        SetWindowLongPtrW(
            h,
            GWL_STYLE,
            style
                | (WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX | WS_THICKFRAME | WS_CLIPCHILDREN).0
                    as isize,
        );
        let _ = SetWindowSubclass(h, Some(main_proc), 7, 0);
        let _ = SetWindowPos(
            h,
            None,
            0,
            0,
            0,
            0,
            SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
    nudge();
}

/// True when Windows "Animation effects" (client-area animations) are turned off.
pub fn reduced_motion() -> bool {
    let mut enabled: BOOL = true.into();
    // SAFETY: read-only SPI query for a BOOL out-param.
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&mut enabled as *mut BOOL).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok()
    };
    ok && !enabled.as_bool()
}

// Avoid querying system preferences on every move or resize.
static PREFERENCES_CHANGED: AtomicBool = AtomicBool::new(true);

pub fn preferences_changed() -> bool {
    PREFERENCES_CHANGED.swap(false, SeqCst)
}

pub fn high_contrast() -> bool {
    use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
    let mut state = HIGHCONTRASTW {
        cbSize: std::mem::size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    // SAFETY: the initialized struct and its size match SPI_GETHIGHCONTRAST.
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            state.cbSize,
            Some((&mut state as *mut HIGHCONTRASTW).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok()
    };
    ok && state.dwFlags.contains(HCF_HIGHCONTRASTON)
}

/// Windows Accessibility > Text size, separate from monitor DPI. Bound enlargement
/// in compact controls until the full range fits at the minimum window size.
pub fn text_scale() -> f32 {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
    use windows::core::w;
    let mut value = 100u32;
    let mut size = 4u32;
    // SAFETY: DWORD-only read into a four-byte output buffer.
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Accessibility"),
            w!("TextScaleFactor"),
            RRF_RT_REG_DWORD,
            None,
            Some((&mut value as *mut u32).cast()),
            Some(&mut size),
        )
    };
    if result.is_ok() {
        (value as f32 / 100.).clamp(1., 1.15)
    } else {
        1.
    }
}

/// Apply saved outer placement after `WM_NCCALCSIZE` is installed so the window keeps its exact size across runs.
pub fn apply_placement(x: i32, y: i32, width: u32, height: u32, maximized: bool) {
    let h = main_hwnd();
    if h.is_invalid() {
        return;
    }
    // SAFETY: our own top-level window on its UI thread.
    unsafe {
        // Twice: moving to a monitor with another scale makes winit rescale the size once.
        for _ in 0..2 {
            let _ = SetWindowPos(
                h,
                None,
                x,
                y,
                width as i32,
                height as i32,
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
        }
        if maximized {
            let _ = ShowWindow(h, SW_MAXIMIZE);
        }
    }
}

pub fn is_maximized() -> bool {
    // SAFETY: read-only query.
    unsafe { IsZoomed(main_hwnd()).as_bool() }
}
pub fn is_fullscreen() -> bool {
    FULLSCREEN.load(SeqCst)
}
/// The placement the window goes back to when it leaves fullscreen; `None` outside fullscreen.
pub fn before_fullscreen() -> Option<WINDOWPLACEMENT> {
    SAVED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .map(|(_, wp)| *wp)
}
pub fn minimize() {
    // SAFETY: our own window.
    unsafe {
        let _ = ShowWindow(main_hwnd(), SW_MINIMIZE);
    }
}
pub fn toggle_maximize() {
    let cmd = if is_maximized() { SW_RESTORE } else { SW_MAXIMIZE };
    // SAFETY: our own window.
    unsafe {
        let _ = ShowWindow(main_hwnd(), cmd);
    }
}
pub fn close() {
    // SAFETY: our own window.
    unsafe {
        let _ = PostMessageW(Some(main_hwnd()), WM_CLOSE, WPARAM(0), LPARAM(0));
    }
}

/// Borderless fullscreen on the window's monitor (UI thread). The style and placement come back on leave.
pub fn set_fullscreen(on: bool) {
    let h = main_hwnd();
    if h.is_invalid() || FULLSCREEN.load(SeqCst) == on {
        return;
    }
    // SAFETY: style and placement of our own top-level window on its UI thread.
    unsafe {
        // Windows 11 draws a one-pixel outline even on borderless windows.
        // DWMWA_COLOR_NONE in fullscreen, DWMWA_COLOR_DEFAULT on return.
        let border: u32 = if on { 0xffff_fffe } else { 0xffff_ffff };
        let corners = if on { DWMWCP_DONOTROUND } else { DWMWCP_ROUND };
        for target in [h, overlay_hwnd()] {
            if !target.is_invalid() {
                let _ = DwmSetWindowAttribute(target, DWMWA_BORDER_COLOR, &border as *const _ as _, 4);
                let _ = DwmSetWindowAttribute(target, DWMWA_WINDOW_CORNER_PREFERENCE, &corners as *const _ as _, 4);
            }
        }
        let _ = DwmExtendFrameIntoClientArea(
            h,
            &MARGINS {
                cyTopHeight: i32::from(!on),
                ..Default::default()
            },
        );
        if on {
            let mut wp = WINDOWPLACEMENT {
                length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
                ..Default::default()
            };
            let _ = GetWindowPlacement(h, &mut wp);
            let style = GetWindowLongPtrW(h, GWL_STYLE);
            *SAVED.lock().unwrap_or_else(|e| e.into_inner()) = Some((style, wp));
            let mut mi = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            let _ = GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut mi);
            FULLSCREEN.store(true, SeqCst);
            SetWindowLongPtrW(h, GWL_STYLE, style & !((WS_CAPTION | WS_THICKFRAME).0 as isize));
            let r = mi.rcMonitor;
            let _ = SetWindowPos(
                h,
                Some(HWND_TOP),
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_FRAMECHANGED | SWP_NOOWNERZORDER,
            );
        } else {
            FULLSCREEN.store(false, SeqCst);
            if let Some((style, wp)) = SAVED.lock().unwrap_or_else(|e| e.into_inner()).take() {
                SetWindowLongPtrW(h, GWL_STYLE, style);
                let _ = SetWindowPlacement(h, &wp);
                let _ = SetWindowPos(
                    h,
                    None,
                    0,
                    0,
                    0,
                    0,
                    SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOOWNERZORDER,
                );
            }
        }
    }
    fit_overlay();
    changed();
}

unsafe extern "system" fn main_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _id: usize, _d: usize) -> LRESULT {
    match msg {
        WM_NCCALCSIZE if wp.0 != 0 => {
            // The whole window is client area; maximised, keep it inside the work area (the frame hangs off-screen).
            if is_maximized() && !is_fullscreen() {
                // SAFETY: lParam is NCCALCSIZE_PARAMS for wParam = TRUE.
                unsafe {
                    let p = &mut *(lp.0 as *mut NCCALCSIZE_PARAMS);
                    // The frame of this window's monitor, not of the one the app started on.
                    let dpi = windows::Win32::UI::HiDpi::GetDpiForWindow(h);
                    let metric = |m| windows::Win32::UI::HiDpi::GetSystemMetricsForDpi(m, dpi);
                    let f = metric(SM_CXSIZEFRAME) + metric(SM_CXPADDEDBORDER);
                    let fy = metric(SM_CYSIZEFRAME) + metric(SM_CXPADDEDBORDER);
                    p.rgrc[0].left += f;
                    p.rgrc[0].right -= f;
                    p.rgrc[0].top += fy;
                    p.rgrc[0].bottom -= fy;
                }
            }
            return LRESULT(0);
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_NCHITTEST => return LRESULT(hit_test(h, lp) as isize),
        WM_NCMOUSEMOVE => {
            set_max_hover(wp.0 == HTMAXBUTTON as usize);
            let mut t = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE | TME_NONCLIENT,
                hwndTrack: h,
                dwHoverTime: 0,
            };
            // SAFETY: valid struct for our own window.
            unsafe {
                let _ = TrackMouseEvent(&mut t);
            }
        }
        WM_NCMOUSELEAVE | WM_MOUSEMOVE => set_max_hover(false),
        WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK if wp.0 == HTMAXBUTTON as usize => return LRESULT(0),
        WM_NCLBUTTONUP if wp.0 == HTMAXBUTTON as usize => {
            set_max_hover(false);
            toggle_maximize();
            return LRESULT(0);
        }
        WM_GETMINMAXINFO => {
            // The mini player keeps a size its controls fit in.
            let (w, hgt) = MIN_SIZE
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .unwrap_or((320.0, 180.0));
            let s = scale(h);
            let mut mi = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            // SAFETY: lParam is MINMAXINFO for this message; the rest are plain calls on our own window. winit answers
            // first: it writes the window's own minimum, which is wrong for the mini player and for a small screen.
            unsafe {
                let r = DefSubclassProc(h, msg, wp, lp);
                let mm = &mut *(lp.0 as *mut MINMAXINFO);
                mm.ptMinTrackSize.x = (w as f32 * s) as i32;
                mm.ptMinTrackSize.y = (hgt as f32 * s) as i32;
                if GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool() {
                    let area = mi.rcWork;
                    mm.ptMinTrackSize.x = mm.ptMinTrackSize.x.min(area.right - area.left);
                    mm.ptMinTrackSize.y = mm.ptMinTrackSize.y.min(area.bottom - area.top);
                }
                return r;
            }
        }
        // DefWindowProc dispatches WM_SIZE / WM_MOVE from WM_WINDOWPOSCHANGED.
        // Resizing two hidden playback windows is expensive even with no video loaded.
        WM_SIZE | WM_MOVE | WM_DISPLAYCHANGE | WM_DPICHANGED => {
            if VIDEO_UP.load(SeqCst) {
                if msg == WM_SIZE {
                    crate::playback::video::fit_video();
                }
                fit_overlay();
            }
            changed();
            // Draw the new size now and wait until it is on screen. The usual WM_PAINT comes only once the mouse
            // pauses, so while an edge is dragged the content lagged behind it, and jumped about at the left and top
            // edges, where Windows moves the window first.
            if msg == WM_SIZE && wp.0 != SIZE_MINIMIZED as usize {
                let top = if VIDEO_UP.load(SeqCst) { overlay_hwnd() } else { h };
                // SAFETY: the next handler (winit) takes the size first; then plain calls on our own windows.
                unsafe {
                    let r = DefSubclassProc(h, msg, wp, lp);
                    let _ = RedrawWindow(Some(top), None, None, RDW_INTERNALPAINT | RDW_UPDATENOW);
                    let _ = DwmFlush();
                    return r;
                }
            }
        }
        // Alt+Tab and the taskbar bring back this window; the player's keys belong to the controls over it. A click
        // (WA_CLICKACTIVE) or a minimised window is left alone.
        WM_ACTIVATE if wp.0 == WA_ACTIVE as usize && VIDEO_UP.load(SeqCst) => {
            // SAFETY: plain calls on our own two windows.
            unsafe {
                let r = DefSubclassProc(h, msg, wp, lp);
                if IsWindowVisible(overlay_hwnd()).as_bool() {
                    let _ = SetForegroundWindow(overlay_hwnd());
                }
                return r;
            }
        }
        WM_ENDSESSION if wp.0 != 0 => {
            if let Some(output) = DISPLAY_OUTPUT.get().and_then(std::sync::Weak::upgrade) {
                output.close();
            }
        }
        WM_POWERBROADCAST => {
            // PBT_APMSUSPEND, PBT_APMRESUMESUSPEND and PBT_APMRESUMEAUTOMATIC.
            if matches!(wp.0, 4 | 7 | 18)
                && let Some(output) = DISPLAY_OUTPUT.get().and_then(std::sync::Weak::upgrade)
            {
                output.suspend(wp.0 == 4);
                if wp.0 != 4 {
                    changed();
                }
            }
        }
        WM_SETTINGCHANGE | WM_THEMECHANGED => {
            PREFERENCES_CHANGED.store(true, SeqCst);
            changed();
        }
        _ => {}
    }
    // SAFETY: next handler in the chain (winit).
    unsafe { DefSubclassProc(h, msg, wp, lp) }
}

fn hit_test(h: HWND, lp: LPARAM) -> u32 {
    let s = scale(h);
    let mut pt = POINT {
        x: (lp.0 & 0xffff) as i16 as i32,
        y: ((lp.0 >> 16) & 0xffff) as i16 as i32,
    };
    let mut rc = RECT::default();
    // SAFETY: read-only queries on our own window.
    unsafe {
        let _ = ScreenToClient(h, &mut pt);
        let _ = GetClientRect(h, &mut rc);
    }
    let w = rc.right as f32;
    let (x, y) = (pt.x as f32, pt.y as f32);
    if is_fullscreen() {
        return HTCLIENT;
    }
    let edge = 8.0 * s;
    if !is_maximized() {
        let (l, r, t, b) = (x < edge, x >= w - edge, y < 4.0 * s, y >= rc.bottom as f32 - edge);
        let hit = match (l, r, t, b) {
            (true, _, true, _) => Some(HTTOPLEFT),
            (_, true, true, _) => Some(HTTOPRIGHT),
            (true, _, _, true) => Some(HTBOTTOMLEFT),
            (_, true, _, true) => Some(HTBOTTOMRIGHT),
            (true, ..) => Some(HTLEFT),
            (_, true, ..) => Some(HTRIGHT),
            (_, _, true, _) => Some(HTTOP),
            (.., true) => Some(HTBOTTOM),
            _ => None,
        };
        if let Some(hit) = hit {
            return hit;
        }
    }
    if VIDEO_UP.load(SeqCst) || y >= TITLE_H * s {
        return HTCLIENT;
    }
    let from_right = w - x;
    if from_right < BTN_W * s {
        return HTCLIENT; // close: drawn and handled by the UI
    }
    if from_right < 2.0 * BTN_W * s {
        return HTMAXBUTTON; // Windows shows Snap Layouts on hover
    }
    if from_right < 3.0 * BTN_W * s {
        return HTCLIENT; // minimise
    }
    let lx = x / s;
    if ZONES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .any(|(a, b)| lx >= *a && lx < *b)
    {
        return HTCLIENT;
    }
    HTCAPTION
}

/// Keep the controls window exactly over the main window's client area.
/// The client area grew to the whole window, but the UI toolkit is not told reliably: a real 1 px resize and back
/// makes Windows send WM_SIZE both times. A maximised window too (it keeps its maximised state).
pub fn nudge() {
    let h = main_hwnd();
    let mut r = RECT::default();
    // SAFETY: our own top-level window, on its UI thread.
    unsafe {
        if GetWindowRect(h, &mut r).is_ok() {
            let (w, ht) = (r.right - r.left, r.bottom - r.top);
            let flags = SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE;
            let _ = SetWindowPos(h, None, 0, 0, w + 1, ht, flags);
            let _ = SetWindowPos(h, None, 0, 0, w, ht, flags);
        }
    }
}

/// The main window's client size in physical pixels.
pub fn client_size() -> (i32, i32) {
    let mut rc = RECT::default();
    // SAFETY: read-only query on our own window.
    unsafe {
        let _ = GetClientRect(main_hwnd(), &mut rc);
    }
    (rc.right, rc.bottom)
}

pub fn fit_overlay() {
    let (main, o) = (main_hwnd(), overlay_hwnd());
    if main.is_invalid() || o.is_invalid() {
        return;
    }
    let mut rc = RECT::default();
    let mut pt = POINT::default();
    // SAFETY: our own windows.
    unsafe {
        let _ = GetClientRect(main, &mut rc);
        let _ = ClientToScreen(main, &mut pt);
        let _ = SetWindowPos(o, None, pt.x, pt.y, rc.right, rc.bottom, SWP_NOACTIVATE | SWP_NOZORDER);
    }
}

/// Make `overlay` (the see-through controls window) an owned tool window over the main window: no taskbar button,
/// minimises with the main window, always directly above it. Hidden until playback shows it.
pub fn attach_overlay(overlay: isize) {
    OVERLAY.store(overlay, SeqCst);
    let o = hwnd(overlay);
    // SAFETY: our own windows on the UI thread.
    unsafe {
        let _ = ShowWindow(o, SW_HIDE);
        let ex = GetWindowLongPtrW(o, GWL_EXSTYLE);
        SetWindowLongPtrW(
            o,
            GWL_EXSTYLE,
            (ex | WS_EX_TOOLWINDOW.0 as isize) & !(WS_EX_APPWINDOW.0 as isize),
        );
        SetWindowLongPtrW(o, GWLP_HWNDPARENT, MAIN.load(SeqCst));
        let _ = SetWindowSubclass(o, Some(overlay_proc), 8, 0);
    }
    fit_overlay();
}

/// Mark the controls window as layered before its first frame. A graphics driver cannot see that a window is meant to be
/// see-through, and may present OpenGL in a way where Windows ignores its transparency: the controls then cover the
/// video in black (seen on AMD). The layered style keeps drivers off that path.
pub fn keep_see_through(overlay: isize) {
    let o = hwnd(overlay);
    // SAFETY: our own window on the UI thread.
    unsafe {
        let _ = SetWindowSubclass(o, Some(overlay_proc), 8, 0);
        let ex = GetWindowLongPtrW(o, GWL_EXSTYLE);
        SetWindowLongPtrW(o, GWL_EXSTYLE, ex | WS_EX_LAYERED.0 as isize);
        // 255: only the alpha of each pixel counts.
        if let Err(e) = SetLayeredWindowAttributes(o, COLORREF(0), 255, LWA_ALPHA) {
            tracing::warn!(error = %e, "player controls window could not be made layered");
        }
    }
}

/// Over the opaque parts of the controls (the menus) the overlay gets clicks without the pointer moves before them,
/// and winit places a click at the last move: give it the click's own position first.
unsafe extern "system" fn overlay_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _id: usize, _d: usize) -> LRESULT {
    if matches!(
        msg,
        WM_LBUTTONDOWN | WM_LBUTTONUP | WM_LBUTTONDBLCLK | WM_RBUTTONDOWN | WM_RBUTTONUP
    ) {
        // SAFETY: the next handler (winit) with a move to the position Windows gives for this click.
        unsafe { DefSubclassProc(h, WM_MOUSEMOVE, wp, lp) };
    }
    // SAFETY: next handler in the chain (winit); lParam is STYLESTRUCT for WM_STYLECHANGING.
    unsafe {
        let r = DefSubclassProc(h, msg, wp, lp);
        // winit writes all styles anew when it shows the window: a layered one stays layered.
        if msg == WM_STYLECHANGING && wp.0 as i32 == GWL_EXSTYLE.0 {
            let style = &mut *(lp.0 as *mut STYLESTRUCT);
            style.styleNew |= style.styleOld & WS_EX_LAYERED.0;
        }
        r
    }
}

/// The main window, as the host modules address it (`get_webview_window("main")` in the Tauri app).
#[derive(Clone, Copy)]
pub struct Window(isize);

/// A monitor's work area (`tauri::Monitor::work_area`).
pub struct Monitor {
    pub position: PhysicalPosition<i32>,
    pub size: PhysicalSize<u32>,
}

impl Monitor {
    pub fn work_area(&self) -> &Self {
        self
    }
}

impl Window {
    pub fn main() -> Option<Self> {
        let v = MAIN.load(SeqCst);
        (v != 0).then_some(Self(v))
    }

    pub fn hwnd(&self) -> Result<HWND, Error> {
        Ok(hwnd(self.0))
    }

    pub fn is_fullscreen(&self) -> Result<bool, Error> {
        Ok(is_fullscreen())
    }

    /// Runs on the UI thread; returns once it has been applied.
    pub fn set_fullscreen(&self, on: bool) -> Result<(), Error> {
        on_ui(move || set_fullscreen(on))
    }

    pub fn is_maximized(&self) -> Result<bool, Error> {
        Ok(is_maximized())
    }

    pub fn maximize(&self) -> Result<(), Error> {
        let h = self.0;
        // SAFETY: plain show-state change of our own window, on its thread.
        on_ui(move || unsafe {
            let _ = ShowWindow(hwnd(h), SW_MAXIMIZE);
        })
    }

    pub fn unmaximize(&self) -> Result<(), Error> {
        let h = self.0;
        // SAFETY: as above.
        on_ui(move || unsafe {
            let _ = ShowWindow(hwnd(h), SW_RESTORE);
        })
    }

    /// The monitor the window is on (the mini player docks to its work area).
    pub fn current_monitor(&self) -> Result<Option<Monitor>, Error> {
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        // SAFETY: read-only queries with a correctly sized MONITORINFO.
        let ok = unsafe {
            let m = MonitorFromWindow(hwnd(self.0), MONITOR_DEFAULTTONEAREST);
            GetMonitorInfoW(m, &mut info).as_bool()
        };
        let r = info.rcWork;
        Ok(ok.then(|| Monitor {
            position: PhysicalPosition::new(r.left, r.top),
            size: PhysicalSize::new((r.right - r.left).max(0) as u32, (r.bottom - r.top).max(0) as u32),
        }))
    }

    pub fn scale_factor(&self) -> Result<f64, Error> {
        Ok(f64::from(scale(hwnd(self.0))))
    }

    pub fn outer_position(&self) -> Result<PhysicalPosition<i32>, Error> {
        let r = self.rect()?;
        Ok(PhysicalPosition::new(r.left, r.top))
    }

    pub fn outer_size(&self) -> Result<PhysicalSize<u32>, Error> {
        let r = self.rect()?;
        Ok(PhysicalSize::new(
            (r.right - r.left).max(0) as u32,
            (r.bottom - r.top).max(0) as u32,
        ))
    }

    fn rect(&self) -> Result<RECT, Error> {
        let mut r = RECT::default();
        // SAFETY: read-only query.
        unsafe { GetWindowRect(hwnd(self.0), &mut r) }.map_err(|e| Error(e.to_string()))?;
        Ok(r)
    }

    pub fn set_size(&self, s: PhysicalSize<u32>) -> Result<(), Error> {
        let h = self.0;
        on_ui(move || {
            // SAFETY: our own window.
            unsafe {
                let _ = ShowWindow(hwnd(h), SW_RESTORE);
                let _ = SetWindowPos(
                    hwnd(h),
                    None,
                    0,
                    0,
                    s.width as i32,
                    s.height as i32,
                    SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
        })
    }

    pub fn set_position(&self, p: PhysicalPosition<i32>) -> Result<(), Error> {
        let h = self.0;
        on_ui(move || {
            // SAFETY: our own window.
            unsafe {
                let _ = SetWindowPos(
                    hwnd(h),
                    None,
                    p.x,
                    p.y,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
        })
    }

    pub fn set_min_size<S: Into<Size>>(&self, s: Option<S>) -> Result<(), Error> {
        let v = s.map(Into::into).map(|s| match s {
            Size::Logical(LogicalSize { width, height }) => (width, height),
            Size::Physical(p) => {
                let k = f64::from(scale(hwnd(self.0)));
                (f64::from(p.width) / k, f64::from(p.height) / k)
            }
        });
        *MIN_SIZE.lock().unwrap_or_else(|e| e.into_inner()) = v;
        Ok(())
    }

    pub fn set_always_on_top(&self, on: bool) -> Result<(), Error> {
        let h = self.0;
        on_ui(move || {
            // SAFETY: our own window.
            unsafe {
                let _ = SetWindowPos(
                    hwnd(h),
                    Some(if on { HWND_TOPMOST } else { HWND_NOTOPMOST }),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
        })
    }
}

/// Run `f` on the UI thread and wait for it (the host modules call window methods from worker threads). On the UI
/// thread itself it runs inline, so it can never wait on itself.
fn on_ui(f: impl FnOnce() + Send + 'static) -> Result<(), Error> {
    if crate::ui_thread() {
        f();
        return Ok(());
    }
    let (tx, rx) = std::sync::mpsc::channel();
    slint::invoke_from_event_loop(move || {
        f();
        let _ = tx.send(());
    })
    .map_err(|e| Error(e.to_string()))?;
    rx.recv_timeout(std::time::Duration::from_secs(5))
        .map_err(|_| Error("UI thread did not answer".into()))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use windows::core::w;

    #[test]
    fn the_controls_window_stays_layered_when_its_styles_are_rewritten() {
        // SAFETY: a hidden window of a system class, made, used and destroyed on this thread.
        unsafe {
            let h = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                None,
                WS_POPUP,
                0,
                0,
                10,
                10,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            keep_see_through(h.0 as isize);
            SetWindowLongPtrW(h, GWL_EXSTYLE, WS_EX_TOOLWINDOW.0 as isize);
            let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
            let _ = DestroyWindow(h);
            assert_eq!(ex, (WS_EX_TOOLWINDOW | WS_EX_LAYERED).0);
        }
    }
}
