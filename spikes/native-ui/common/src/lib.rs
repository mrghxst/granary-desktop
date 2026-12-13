//! Shared code for the native UI test apps. Both apps (Slint and egui) use exactly this Win32 and mpv glue, so any
//! difference in the results comes from the UI toolkit alone.
//!
//! - Custom title bar with native behaviour: drag, double-click to maximise, Aero Snap, Snap Layouts on the maximise
//!   button, system menu, resize edges, Windows 11 shadow and rounded corners.
//! - Video: a child window at the top of the main window; libmpv renders into it (`wid`) with Granary's real options.
//! - Player controls: a separate see-through window owned by the main window and kept over its client area.
#![allow(clippy::missing_safety_doc)]

use granary_player::mpv::Mpv;
use granary_player::{PlayerBackend, options};
use std::io::Write;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, ReleaseCapture, TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, PCWSTR, w};

// ---------------------------------------------------------------- timing and log

static T0: OnceLock<Instant> = OnceLock::new();
static READY: AtomicBool = AtomicBool::new(false);

pub fn start_clock() {
    let _ = T0.set(Instant::now());
}

/// Appends a line to `spike.log` next to the executable, with a UTC timestamp (measure.ps1 reads it).
pub fn log(line: &str) {
    let path = std::env::current_exe().map(|p| p.with_file_name("spike.log"));
    let Ok(path) = path else { return };
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{ts} {line}");
    }
}

/// Call after the first frame with content was presented. Logs once.
pub fn ready(app: &str) {
    if !READY.swap(true, SeqCst) {
        let ms = T0.get().map_or(0, |t| t.elapsed().as_millis());
        log(&format!("ready app={app} since_main_ms={ms}"));
    }
}

// ---------------------------------------------------------------- test modes

/// `SPIKE_MODE=play` starts the HDR film right after start-up; `SPIKE_MODE=scroll` runs the scroll test.
/// In play mode: stop the film and close 12 s after it started (restores Windows HDR).
pub fn play_mode_done(started: Instant) -> bool {
    mode() == "play" && started.elapsed() > std::time::Duration::from_secs(12)
}

pub fn mode() -> String {
    std::env::var("SPIKE_MODE").unwrap_or_default()
}

static FRAMES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
pub fn frame() {
    FRAMES.fetch_add(1, SeqCst);
}

/// Scroll test: maximised window, the home screen scrolls up and down for 6 s. Returns the scroll offset (0..1) to
/// show now, or `None` when the test is over (it logs frames per second and CPU use, then closes the app).
pub struct ScrollBench {
    start: Option<(Instant, u64, u64)>,
}
impl Default for ScrollBench {
    fn default() -> Self {
        Self::new()
    }
}
impl ScrollBench {
    pub const fn new() -> Self {
        Self { start: None }
    }
    pub fn tick(&mut self) -> Option<f32> {
        if main_hwnd().is_invalid() {
            return Some(0.0); // window not attached yet
        }
        let (t0, f0, c0) = *self.start.get_or_insert_with(|| {
            if !is_maximized() {
                toggle_maximize();
            }
            (Instant::now(), FRAMES.load(SeqCst), cpu_ms())
        });
        let t = t0.elapsed().as_secs_f32();
        if t < 1.0 {
            return Some(0.0); // let the maximise settle
        }
        if t < 7.0 {
            return Some((1.0 - ((t - 1.0) * 1.2).cos()) / 2.0);
        }
        if self.start.is_some() && t < 100.0 {
            let frames = FRAMES.load(SeqCst) - f0;
            let cpu = cpu_ms() - c0;
            let mut rc = RECT::default();
            // SAFETY: read-only query.
            unsafe {
                let _ = GetClientRect(main_hwnd(), &mut rc);
            }
            log(&format!(
                "scroll fps={:.0} cpu_pct_of_one_core={:.0} size={}x{} refresh={}Hz",
                frames as f32 / 7.0,
                cpu as f32 / 70.0,
                rc.right,
                rc.bottom,
                refresh_hz()
            ));
            self.start = Some((t0 - std::time::Duration::from_secs(1000), 0, 0));
            close();
        }
        None
    }
}

fn cpu_ms() -> u64 {
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    let (mut a, mut b, mut k, mut u) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    // SAFETY: valid out-pointers for our own process.
    unsafe {
        let _ = GetProcessTimes(GetCurrentProcess(), &mut a, &mut b, &mut k, &mut u);
    }
    let t = |f: FILETIME| (u64::from(f.dwHighDateTime) << 32) | u64::from(f.dwLowDateTime);
    (t(k) + t(u)) / 10_000
}

fn refresh_hz() -> u32 {
    let mut dm = DEVMODEW {
        dmSize: std::mem::size_of::<DEVMODEW>() as u16,
        ..Default::default()
    };
    // SAFETY: valid struct for the current display mode.
    unsafe {
        let _ = EnumDisplaySettingsW(PCWSTR::null(), ENUM_CURRENT_SETTINGS, &mut dm);
    }
    dm.dmDisplayFrequency
}

// ---------------------------------------------------------------- paths and posters

pub fn root() -> std::path::PathBuf {
    std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/.."))
}

pub fn hdr_file() -> std::path::PathBuf {
    std::env::var_os("SPIKE_VIDEO")
        .map(Into::into)
        .unwrap_or_else(|| root().join("../../test-media/hdr10_hevc_main10_2160p.mkv"))
}

pub struct Poster {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Decodes the generated posters (gen-posters.ps1). Runs on a worker thread, like a real app loading artwork.
pub fn load_posters() -> Vec<Poster> {
    let mut files: Vec<_> = std::fs::read_dir(root().join("posters"))
        .map(|d| d.filter_map(|e| e.ok().map(|e| e.path())).collect())
        .unwrap_or_default();
    files.sort();
    files
        .iter()
        .filter_map(|p| image::open(p).ok())
        .map(|i| {
            let i = i.to_rgba8();
            Poster {
                width: i.width(),
                height: i.height(),
                rgba: i.into_raw(),
            }
        })
        .collect()
}

pub const ROWS: usize = 6;
pub const PER_ROW: usize = 30;
pub const ROW_TITLES: [&str; ROWS] = [
    "Continue watching",
    "Recently added movies",
    "Recently added shows",
    "Because you watched Title 4",
    "Top rated",
    "Unwatched",
];

// ---------------------------------------------------------------- window handles

static MAIN: AtomicIsize = AtomicIsize::new(0);
static VIDEO: AtomicIsize = AtomicIsize::new(0);
static OVERLAY: AtomicIsize = AtomicIsize::new(0);
static MAX_HOVER: AtomicBool = AtomicBool::new(false);
static OVERLAY_SHOWN: AtomicBool = AtomicBool::new(false);
static LAST_MOVE: AtomicIsize = AtomicIsize::new(-1);

type Cb = Box<dyn Fn(bool) + Send + Sync>;
static ON_MAX_HOVER: OnceLock<Cb> = OnceLock::new();
static ON_VIDEO_ACTIVITY: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();

fn hw(v: isize) -> HWND {
    HWND(v as *mut _)
}
pub fn main_hwnd() -> HWND {
    hw(MAIN.load(SeqCst))
}

/// Logical (96 dpi) geometry of the custom title bar, the same in both apps.
pub const TITLE_H: f32 = 40.0;
pub const BTN_W: f32 = 46.0;
pub const SEARCH_W: f32 = 360.0;

fn scale(h: HWND) -> f32 {
    // SAFETY: read-only query.
    (unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(h) }) as f32 / 96.0
}

/// Called with `true`/`false` when the pointer enters/leaves the maximise button (Windows owns that spot so the
/// Snap Layouts flyout works, so the UI cannot see the hover itself).
pub fn on_max_hover(f: impl Fn(bool) + Send + Sync + 'static) {
    let _ = ON_MAX_HOVER.set(Box::new(f));
}

/// Called when the mouse moves over the video while the controls are hidden.
pub fn on_video_activity(f: impl Fn() + Send + Sync + 'static) {
    let _ = ON_VIDEO_ACTIVITY.set(Box::new(f));
}

fn set_max_hover(v: bool) {
    if MAX_HOVER.swap(v, SeqCst) != v
        && let Some(f) = ON_MAX_HOVER.get()
    {
        f(v);
    }
}

/// Take over the main window: native title-bar hit testing, Windows 11 frame (shadow, rounded corners, dark border).
pub fn attach_main(main: isize) {
    MAIN.store(main, SeqCst);
    let h = hw(main);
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
        // Caption + system menu styles: Alt+Space, the taskbar menu and minimise/maximise animations need them.
        let style = GetWindowLongPtrW(h, GWL_STYLE);
        SetWindowLongPtrW(
            h,
            GWL_STYLE,
            style | (WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX | WS_THICKFRAME).0 as isize,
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
}

pub fn is_maximized() -> bool {
    // SAFETY: read-only query.
    unsafe { IsZoomed(main_hwnd()).as_bool() }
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
/// Start a native move of the main window (from the player controls window, which has its own title area).
pub fn drag_main() {
    // SAFETY: standard "drag by client area" sequence on the UI thread.
    unsafe {
        let _ = ReleaseCapture();
        let _ = SendMessageW(main_hwnd(), WM_SYSCOMMAND, Some(WPARAM(0xF012)), Some(LPARAM(0)));
    }
}

unsafe extern "system" fn main_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _id: usize, _d: usize) -> LRESULT {
    match msg {
        WM_NCCALCSIZE if wp.0 != 0 => {
            // Whole window is client area; when maximised keep it inside the work area (the frame hangs off-screen).
            if is_maximized() {
                // SAFETY: lParam is NCCALCSIZE_PARAMS for wParam = TRUE.
                unsafe {
                    let p = &mut *(lp.0 as *mut NCCALCSIZE_PARAMS);
                    let f = GetSystemMetrics(SM_CXSIZEFRAME) + GetSystemMetrics(SM_CXPADDEDBORDER);
                    let fy = GetSystemMetrics(SM_CYSIZEFRAME) + GetSystemMetrics(SM_CXPADDEDBORDER);
                    p.rgrc[0].left += f;
                    p.rgrc[0].right -= f;
                    p.rgrc[0].top += fy;
                    p.rgrc[0].bottom -= fy;
                }
            }
            return LRESULT(0);
        }
        WM_NCHITTEST => {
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
            let edge = 6.0 * s;
            if !is_maximized() && !OVERLAY_SHOWN.load(SeqCst) {
                let (l, r, t, b) = (x < edge, x >= w - edge, y < edge, y >= rc.bottom as f32 - edge);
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
                    return LRESULT(hit as isize);
                }
            }
            if VIDEO.load(SeqCst) == 0 && y < TITLE_H * s {
                let from_right = w - x;
                if from_right < BTN_W * s {
                    return LRESULT(HTCLIENT as isize); // close: drawn and handled by the UI
                }
                if from_right < 2.0 * BTN_W * s {
                    return LRESULT(HTMAXBUTTON as isize); // Windows shows Snap Layouts on hover
                }
                if from_right < 3.0 * BTN_W * s {
                    return LRESULT(HTCLIENT as isize);
                }
                if (x - w / 2.0).abs() < SEARCH_W * s / 2.0 {
                    return LRESULT(HTCLIENT as isize); // search box
                }
                return LRESULT(HTCAPTION as isize);
            }
            return LRESULT(HTCLIENT as isize);
        }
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
        WM_SIZE | WM_WINDOWPOSCHANGED | WM_MOVE => {
            fit_children();
        }
        _ => {}
    }
    // SAFETY: next handler in the chain (winit).
    unsafe { DefSubclassProc(h, msg, wp, lp) }
}

/// Keep the video child and the controls window exactly over the main window's client area.
fn fit_children() {
    let main = main_hwnd();
    let mut rc = RECT::default();
    // SAFETY: read-only query on our own window.
    unsafe {
        let _ = GetClientRect(main, &mut rc);
    }
    let v = hw(VIDEO.load(SeqCst));
    if !v.is_invalid() {
        // SAFETY: our own child window.
        unsafe {
            let _ = SetWindowPos(v, Some(HWND_TOP), 0, 0, rc.right, rc.bottom, SWP_NOACTIVATE);
        }
    }
    let o = hw(OVERLAY.load(SeqCst));
    if !o.is_invalid() {
        let mut pt = POINT::default();
        // SAFETY: our own windows.
        unsafe {
            let _ = ClientToScreen(main, &mut pt);
            let _ = SetWindowPos(o, None, pt.x, pt.y, rc.right, rc.bottom, SWP_NOACTIVATE | SWP_NOZORDER);
        }
    }
}

// ---------------------------------------------------------------- player controls window

/// Make `overlay` (a see-through top-level window created by the UI toolkit) an owned tool window over the main
/// window: no taskbar button, minimises with the main window, always directly above it.
pub fn attach_overlay(overlay: isize) {
    log(&format!("controls window attached hwnd={overlay:#x}"));
    OVERLAY.store(overlay, SeqCst);
    let o = hw(overlay);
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
    }
    fit_children();
    set_overlay_shown(true);
}

pub fn set_overlay_shown(shown: bool) {
    let o = hw(OVERLAY.load(SeqCst));
    if o.is_invalid() || OVERLAY_SHOWN.swap(shown, SeqCst) == shown {
        return;
    }
    log(&format!("controls shown={shown}"));
    // SAFETY: our own window.
    unsafe {
        let _ = ShowWindow(o, if shown { SW_SHOWNA } else { SW_HIDE });
        if shown {
            let _ = SetForegroundWindow(o);
        } else {
            let _ = SetForegroundWindow(main_hwnd());
        }
    }
}

pub fn detach_overlay() {
    set_overlay_shown(false);
    OVERLAY.store(0, SeqCst);
}

// ---------------------------------------------------------------- Windows HDR (like Granary: on for the film, off after)

static HDR_SWITCHED: Mutex<Option<granary_display::DisplayId>> = Mutex::new(None);

/// Turn Windows HDR on for the main window's display if it supports HDR and it is off (Granary does the same per film).
pub fn hdr_enable() {
    use granary_display::DisplayController;
    let ctl = granary_display::win::WindowsDisplayController;
    let Ok(list) = ctl.displays() else { return };
    if let Some(d) = list.into_iter().find(|d| d.hdr_supported && !d.hdr_enabled)
        && ctl.set_hdr(&d.id, true).is_ok()
    {
        log(&format!("windows hdr switched on display={}", d.gdi_name));
        *HDR_SWITCHED.lock().unwrap_or_else(|e| e.into_inner()) = Some(d.id);
        std::thread::sleep(std::time::Duration::from_millis(1500)); // the display re-syncs
    }
}

/// Undo [`hdr_enable`].
pub fn hdr_restore() {
    use granary_display::DisplayController;
    if let Some(id) = HDR_SWITCHED.lock().unwrap_or_else(|e| e.into_inner()).take() {
        let ok = granary_display::win::WindowsDisplayController
            .set_hdr(&id, false)
            .is_ok();
        log(&format!("windows hdr restored ok={ok}"));
    }
}

// ---------------------------------------------------------------- video

static PLAYER: Mutex<Option<Arc<Mpv>>> = Mutex::new(None);

unsafe extern "system" fn video_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        // mpv creates its own window inside ours (from its thread): disable it so the mouse reaches us.
        WM_PARENTNOTIFY if (wp.0 & 0xffff) as u32 == WM_CREATE => {
            // SAFETY: lParam is the new child window.
            unsafe {
                let _ = EnableWindow(hw(lp.0), false);
            }
        }
        WM_SETCURSOR if !OVERLAY_SHOWN.load(SeqCst) => {
            // SAFETY: plain cursor change.
            unsafe { SetCursor(None) };
            return LRESULT(1);
        }
        WM_MOUSEMOVE | WM_LBUTTONDOWN => {
            let same = msg == WM_MOUSEMOVE && LAST_MOVE.swap(lp.0 & 0xffff_ffff, SeqCst) == lp.0 & 0xffff_ffff;
            if !same && let Some(f) = ON_VIDEO_ACTIVITY.get() {
                f();
            }
            return LRESULT(0);
        }
        _ => {}
    }
    // SAFETY: default processing.
    unsafe { DefWindowProcW(h, msg, wp, lp) }
}

/// Create the video child window and start playing `file` with Granary's real mpv options (gpu-next, d3d11, HDR).
pub fn play(file: &std::path::Path) -> Result<Arc<Mpv>, String> {
    hdr_enable();
    let main = main_hwnd();
    // SAFETY: standard class registration and child creation on the UI thread that owns `main`.
    let v = unsafe {
        let hinst = GetModuleHandleW(None).map_err(|e| e.to_string())?;
        let cls = w!("SpikeVideo");
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(video_proc),
            hInstance: hinst.into(),
            hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
            lpszClassName: cls,
            ..Default::default()
        };
        RegisterClassExW(&wc);
        let mut rc = RECT::default();
        let _ = GetClientRect(main, &mut rc);
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            cls,
            PCWSTR::null(),
            WS_CHILD | WS_VISIBLE | WS_CLIPCHILDREN,
            0,
            0,
            rc.right,
            rc.bottom,
            Some(main),
            None,
            Some(hinst.into()),
            None,
        )
        .map_err(|e| e.to_string())?
    };
    VIDEO.store(v.0 as isize, SeqCst);
    fit_children();
    let opts = options::layered(v.0 as isize, Vec::new(), None, None);
    let mpv = Mpv::new(&opts).map_err(|e| e.to_string())?;
    mpv.load(&file.to_string_lossy(), None).map_err(|e| e.to_string())?;
    *PLAYER.lock().unwrap_or_else(|e| e.into_inner()) = Some(mpv.clone());
    Ok(mpv)
}

pub fn player() -> Option<Arc<Mpv>> {
    PLAYER.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

pub fn stop() {
    let mpv = PLAYER.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(m) = mpv {
        let _ = m.command(&["stop"]);
        drop(m);
    }
    let v = hw(VIDEO.swap(0, SeqCst));
    if !v.is_invalid() {
        // SAFETY: our own child window.
        unsafe {
            let _ = DestroyWindow(v);
        }
    }
    hdr_restore();
}

/// What mpv reports about the picture and the output: proves whether HDR (PQ, BT.2020) reaches the display.
pub fn hdr_report(m: &Mpv) -> String {
    let g = |p: &str| m.get_property(p).unwrap_or_else(|| "-".into());
    format!(
        "video gamma={} prim={} | target gamma={} prim={} peak={} | vo={} hwdec={} | dropped={} | display={}",
        g("video-params/gamma"),
        g("video-params/primaries"),
        g("video-target-params/gamma"),
        g("video-target-params/primaries"),
        g("video-target-params/max-luma"),
        g("current-vo"),
        g("hwdec-current"),
        g("frame-drop-count"),
        g("display-names"),
    )
}
