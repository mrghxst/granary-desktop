//! nuaro on a television (ADR-0018): TV mode (full screen, everything larger) and control without a mouse. A
//! controller's buttons become the key presses a remote or keyboard would send, so all three share one behaviour.
use crate::pad::Button;
use crate::spatial::{self, Dir, Spot};
use crate::{AppWindow, Nav, Osk, PlayerWindow};
use slint::ComponentHandle;
use slint::platform::{Key, WindowEvent};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Duration;

static ON: AtomicBool = AtomicBool::new(false);
/// The last input came from a controller; moving the mouse ends it.
static PAD: AtomicBool = AtomicBool::new(false);
/// The last input was a finger on the screen.
static TOUCH: AtomicBool = AtomicBool::new(false);
/// The interface was enlarged at least once: from then on its scale is ours to keep right.
static SCALED: AtomicBool = AtomicBool::new(false);

/// The height every TV shows, in logical pixels: 1.5 times larger than a desktop at 1080p, 3 times at 4K.
const TV_HEIGHT: f32 = 720.0;

pub fn on() -> bool {
    ON.load(Relaxed)
}

/// Is nuaro controlled from the sofa: a controller, or TV mode with a remote?
pub fn remote() -> bool {
    on() || PAD.load(Relaxed)
}

/// `--tv` starts in TV mode whatever the setting says (a Steam or autostart entry).
pub fn wanted(setting: bool) -> bool {
    setting || std::env::args().any(|a| a == "--tv")
}

pub fn set(w: &AppWindow, on: bool) {
    if ON.swap(on, Relaxed) == on {
        return;
    }
    w.global::<Nav>().set_tv(on);
    crate::app::apply_accessibility(w);
    crate::player::sync_theme(w);
    remote_changed(w);
    if let Err(e) = crate::playback::commands::player_fullscreen(crate::app::ctx().app.clone(), Some(on)) {
        crate::app::toast_error(&e);
    }
    land(w, None);
}

fn remote_changed(w: &AppWindow) {
    let remote = remote();
    let osk = w.global::<Osk>();
    osk.set_wanted(remote);
    if !remote {
        osk.set_open(false);
    }
    crate::player::with_global(|p| p.set_remote(remote));
}

/// The interface scale for a window `height` physical pixels high on a monitor scaled by `dpi`.
fn scale(tv: bool, dpi: f32, height: u32) -> f32 {
    if tv { dpi.max(height as f32 / TV_HEIGHT) } else { dpi }
}

/// Give `w` its scale. Windows sets it again whenever the window changes monitors, so this runs after every change.
pub fn fit(w: &slint::Window) {
    let tv = on() && crate::window::is_fullscreen();
    if !tv && !SCALED.load(Relaxed) {
        return;
    }
    let size = w.size();
    let want = scale(tv, crate::window::dpi_scale(), size.height);
    if size.height == 0 || (w.scale_factor() - want).abs() < 0.01 {
        return;
    }
    SCALED.store(true, Relaxed);
    w.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: want });
    w.dispatch_event(WindowEvent::Resized {
        size: size.to_logical(want),
    });
    w.request_redraw();
}

/// A finger cannot point: what waits for the mouse shows all the time.
fn touch(on: bool) {
    if TOUCH.swap(on, Relaxed) != on
        && let Some(main) = crate::app::ctx().win.upgrade()
    {
        main.global::<crate::CardActions>().set_touch(on);
    }
}

/// Window events both windows share: the scale, the mouse taking over again, and a remote's Back key.
pub fn window_event(w: &slint::Window, event: &slint::winit_030::winit::event::WindowEvent, back: fn()) -> bool {
    use slint::winit_030::WinitWindowAccessor;
    use slint::winit_030::winit::event::{ElementState, WindowEvent as Event};
    use slint::winit_030::winit::keyboard::{Key as WinKey, NamedKey};
    thread_local! {
        static MOUSE: std::cell::Cell<Option<(f64, f64)>> = const { std::cell::Cell::new(None) };
    }
    match event {
        Event::CursorMoved { position, .. } => {
            // Windows also reports a move when only the content under a resting mouse changes.
            let old = MOUSE.with(|m| m.replace(Some((position.x, position.y))));
            let moved = old.is_some_and(|(x, y)| (x - position.x).abs() + (y - position.y).abs() > 2.0);
            if moved {
                touch(false);
            }
            if moved && PAD.swap(false, Relaxed) {
                w.with_winit_window(|w| w.set_cursor_visible(true));
                if let Some(main) = crate::app::ctx().win.upgrade() {
                    remote_changed(&main);
                }
            }
        }
        Event::Touch(_) => touch(true),
        Event::KeyboardInput { event, .. } if event.logical_key == WinKey::Named(NamedKey::BrowserBack) => {
            if event.state == ElementState::Pressed {
                back();
            }
            return true;
        }
        _ => {}
    }
    false
}

fn key(w: &slint::Window, key: impl Into<slint::SharedString>) {
    let text = key.into();
    w.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
    w.dispatch_event(WindowEvent::KeyReleased { text });
}

/// A controller button (UI thread).
pub fn pressed(b: Button) {
    let Some(w) = crate::app::ctx().win.upgrade() else {
        return;
    };
    let video = crate::window::video_up();
    if !PAD.swap(true, Relaxed) {
        remote_changed(&w);
        w.window().dispatch_event(WindowEvent::PointerExited);
    }
    if video {
        crate::player::with_window(|p| {
            hide_mouse(p.window());
            player_button(p, b);
        });
    } else {
        hide_mouse(w.window());
        main_button(&w, b);
    }
}

fn hide_mouse(w: &slint::Window) {
    use slint::winit_030::WinitWindowAccessor;
    w.with_winit_window(|w| w.set_cursor_visible(false));
}

fn main_button(w: &AppWindow, b: Button) {
    let win = w.window();
    let typing = w.global::<Osk>().get_open();
    match b {
        Button::Up => key(win, Key::UpArrow),
        Button::Down => key(win, Key::DownArrow),
        Button::Left => key(win, Key::LeftArrow),
        Button::Right => key(win, Key::RightArrow),
        Button::A => key(win, Key::Return),
        Button::B => key(win, Key::Escape),
        Button::X if typing => type_text(Key::Backspace.into()),
        Button::X if w.global::<Nav>().get_signed_in() => w.invoke_focus_search(),
        Button::X => {}
        Button::Y if typing => type_text(" ".into()),
        Button::Y => key(win, Key::Menu),
        Button::Lb | Button::Lt => key(win, Key::PageUp),
        Button::Rb | Button::Rt => key(win, Key::PageDown),
        Button::Menu => {
            spatial::sidebar(win, w.get_sidebar_width());
        }
        Button::View => crate::pages::settings::toggled("tvMode", !on()),
    }
}

fn player_button(w: &PlayerWindow, b: Button) {
    let win = w.window();
    let action = |a: &str| {
        w.invoke_activity();
        crate::player::action(a);
    };
    match b {
        Button::Up => key(win, Key::UpArrow),
        Button::Down => key(win, Key::DownArrow),
        Button::Left => key(win, Key::LeftArrow),
        Button::Right => key(win, Key::RightArrow),
        Button::A => key(win, Key::Return),
        Button::B => key(win, Key::Escape),
        Button::X => action("toggle-pause"),
        Button::Y => crate::player::toggle_menu("subtitles"),
        Button::Menu => crate::player::toggle_menu("more"),
        Button::Lb => action("seek-back-large"),
        Button::Rb => action("seek-forward-large"),
        Button::Lt => action("chapter-previous"),
        Button::Rt => action("chapter-next"),
        Button::View => {}
    }
}

/// Arrow and Escape keys no control on the page wanted. `true` when they did something.
pub fn main_key(w: &AppWindow, text: &str) -> bool {
    if let Some(dir) = Dir::from_key(text) {
        return step(w, dir);
    }
    if !text.starts_with(char::from(Key::Escape)) {
        return false;
    }
    let launching = w.global::<crate::Player>();
    if launching.get_launching() {
        launching.invoke_stop();
        return true;
    }
    if remote() && w.global::<Nav>().get_can_back() {
        crate::app::back();
        return true;
    }
    false
}

fn step(w: &AppWindow, dir: Dir) -> bool {
    let side = w.get_sidebar_width();
    if !spatial::step(w.window(), dir, side, None) {
        return false;
    }
    // Back at the top control: show what stands above it too (a title, the artwork).
    if dir == Dir::Up && spatial::at_top(w.window(), side) {
        w.global::<crate::PageScroll>().set_y(0.0);
    }
    true
}

/// A key in the player while it is controlled from the sofa; `None` leaves it to the shortcuts.
pub fn player_key(w: &PlayerWindow, name: &str) -> Option<bool> {
    if !remote() {
        return None;
    }
    let p = w.global::<crate::Player>();
    let control = spatial::on_control(w.window());
    let menu = !p.get_menu().is_empty() || p.get_context_open() || p.get_book_list_open();
    let dir = match name {
        "ArrowUp" => Dir::Up,
        "ArrowDown" => Dir::Down,
        // The video itself: Left and Right seek.
        "ArrowLeft" | "ArrowRight" if !control && !menu => return None,
        "ArrowLeft" => Dir::Left,
        "ArrowRight" => Dir::Right,
        "Enter" if !control && !menu => {
            crate::player::confirm();
            return Some(true);
        }
        "Escape" if control && !menu => {
            w.invoke_focus_video();
            return Some(true);
        }
        _ => return None,
    };
    // From the video the first press lands on the first button at the bottom.
    let height = w.window().size().to_logical(w.window().scale_factor()).height;
    let (dir, start) = if control {
        (dir, None)
    } else {
        let edge = Spot {
            x: 0.0,
            y: height,
            w: 56.0,
            h: 0.0,
            in_side: false,
        };
        (Dir::Up, Some(edge))
    };
    if !spatial::step(w.window(), dir, 0.0, start) && dir == Dir::Down && !menu {
        w.invoke_focus_video();
    }
    Some(true)
}

/// After a page opens or a controller is picked up: focus the page's first control once there is one, or the one
/// that had the focus before (`was`).
pub fn land(w: &AppWindow, was: Option<Spot>) {
    if remote() {
        try_land(w, crate::app::ctx().page_gen(), was, 0);
    }
}

fn try_land(w: &AppWindow, page: u64, was: Option<Spot>, tries: u32) {
    let weak = w.as_weak();
    slint::Timer::single_shot(Duration::from_millis(100), move || {
        let Some(w) = weak.upgrade() else { return };
        if !remote() || crate::app::ctx().page_gen() != page || spatial::on_control(w.window()) {
            return;
        }
        let side = w.get_sidebar_width();
        // Back: the page fills and scrolls to its old place first.
        if let Some(was) = was
            && tries < 20
        {
            if !spatial::refocus(w.window(), side, was) {
                try_land(&w, page, Some(was), tries + 1);
            }
            return;
        }
        // A list opens on its first poster, not on the filters above it, unless it stays empty.
        let list = matches!(
            w.global::<Nav>().get_page().as_str(),
            "profiles"
                | "library-grid"
                | "explore"
                | "list"
                | "search"
                | "person"
                | "collection"
                | "recommendation-section"
        );
        if !spatial::first(w.window(), side, list && tries < 30) && tries < 60 {
            try_land(&w, page, None, tries + 1);
        }
    });
}

/// Type into the focused field, from the on-screen keyboard.
fn type_text(text: slint::SharedString) {
    // After the key press this answers is dealt with.
    slint::Timer::single_shot(Duration::ZERO, move || {
        if let Some(w) = crate::app::ctx().win.upgrade() {
            let osk = w.global::<Osk>();
            osk.set_typing(true);
            key(w.window(), text);
            osk.set_typing(false);
        }
    });
}

pub fn wire(w: &AppWindow) {
    let osk = w.global::<Osk>();
    osk.on_send(type_text);
    let weak = w.as_weak();
    osk.on_leave(move |text| {
        weak.upgrade()
            .zip(Dir::from_key(&text))
            .is_some_and(|(w, dir)| step(&w, dir))
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tvs_show_the_same_layout_at_any_resolution() {
        assert_eq!(scale(true, 1.0, 1080), 1.5);
        assert_eq!(scale(true, 1.5, 2160), 3.0);
        assert_eq!(
            scale(true, 3.0, 2160),
            3.0,
            "a TV Windows already scales stays as it is"
        );
        assert_eq!(scale(true, 1.25, 270), 1.25, "never smaller than the desktop");
        assert_eq!(scale(false, 1.25, 2160), 1.25);
    }
}
