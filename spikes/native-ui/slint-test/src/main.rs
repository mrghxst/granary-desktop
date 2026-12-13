//! Slint test app: the same screens as the egui test, on Slint 1.19 (winit backend, Skia renderer).
#![windows_subsystem = "windows"]

use granary_player::PlayerBackend;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::{ComponentHandle, Model, ModelRc, SharedPixelBuffer, Timer, TimerMode, VecModel};
use spike_common as c;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::time::{Duration, Instant};

slint::include_modules!();

fn hwnd(w: &slint::Window) -> Option<isize> {
    match w.window_handle().window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
        _ => None,
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    c::start_clock();
    slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name(std::env::var("SPIKE_RENDERER").unwrap_or_else(|_| "skia".into()))
        .with_winit_window_attributes_hook(|a| {
            use slint::winit_030::winit::platform::windows::WindowAttributesExtWindows;
            if a.title.contains("controls") {
                a.with_transparent(true).with_skip_taskbar(true)
            } else {
                a
            }
        })
        .select()?;

    let app = App::new()?;
    // Empty rows first; artwork arrives from a worker thread like in a real app.
    let rows: Rc<VecModel<PosterRow>> = Rc::new(VecModel::default());
    for t in c::ROW_TITLES {
        let posters: Vec<Poster> = (0..c::PER_ROW)
            .map(|i| Poster {
                img: slint::Image::default(),
                title: format!("Title {}", i + 1).into(),
            })
            .collect();
        rows.push(PosterRow {
            title: t.into(),
            posters: ModelRc::new(VecModel::from(posters)),
        });
    }
    app.set_rows(ModelRc::from(rows.clone()));

    // First frame: winit asks for a redraw, Slint renders during that event; log right after it.
    {
        use slint::winit_030::{EventResult, WinitWindowAccessor, winit::event::WindowEvent};
        let weak = app.as_weak();
        app.window().on_winit_window_event(move |_, e| {
            if matches!(e, WindowEvent::RedrawRequested) {
                c::frame();
                let weak = weak.clone();
                slint::Timer::single_shot(Duration::ZERO, move || {
                    c::ready("slint");
                    if let Some(app) = weak.upgrade()
                        && c::main_hwnd().is_invalid()
                        && let Some(h) = hwnd(app.window())
                    {
                        c::attach_main(h);
                    }
                });
            }
            EventResult::Propagate
        });
    }

    let weak = app.as_weak();
    std::thread::spawn(move || {
        let posters = c::load_posters();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(app) = weak.upgrade() else { return };
            let imgs: Vec<slint::Image> = posters
                .iter()
                .map(|p| {
                    let buf = SharedPixelBuffer::clone_from_slice(&p.rgba, p.width, p.height);
                    slint::Image::from_rgba8(buf)
                })
                .collect();
            let rows = app.get_rows();
            for r in 0..rows.row_count() {
                let Some(row) = rows.row_data(r) else { continue };
                for i in 0..row.posters.row_count() {
                    if let Some(mut p) = row.posters.row_data(i) {
                        p.img = imgs[(r * 7 + i) % imgs.len().max(1)].clone();
                        row.posters.set_row_data(i, p);
                    }
                }
            }
            c::log(&format!("posters loaded count={}", imgs.len()));
        });
    });

    let weak = app.as_weak();
    c::on_max_hover(move |v| {
        let weak = weak.clone();
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(a) = weak.upgrade() {
                a.set_max_hover(v);
            }
        });
    });
    // Closing the main window ends the app, even while the (hidden) controls window still exists.
    app.window().on_close_requested(|| {
        let _ = slint::quit_event_loop();
        slint::CloseRequestResponse::HideWindow
    });
    app.on_minimize(c::minimize);
    app.on_maximize(c::toggle_maximize);
    app.on_close_window(c::close);

    // Keep the maximise glyph in step (Win+Up, double-click, Snap).
    let weak = app.as_weak();
    let sync = Timer::default();
    sync.start(TimerMode::Repeated, Duration::from_millis(150), move || {
        if let Some(a) = weak.upgrade() {
            a.set_is_max(c::is_maximized());
        }
    });

    let controls = Controls::new()?;
    let last_activity: Rc<Cell<Instant>> = Rc::new(Cell::new(Instant::now()));
    let player_timer: Rc<RefCell<Option<Timer>>> = Rc::default();
    // The video window reports mouse moves from its window procedure; the player timer picks them up.
    c::on_video_activity(|| VIDEO_MOVED.store(true, SeqCst));

    {
        let weak = app.as_weak();
        let cw = controls.as_weak();
        let pt = player_timer.clone();
        let last = last_activity.clone();
        app.on_play(move || {
            let (Some(app), Some(ctl)) = (weak.upgrade(), cw.upgrade()) else {
                return;
            };
            match c::play(&c::hdr_file()) {
                Ok(_) => {
                    app.set_playing(true);
                    ctl.set_shown(true);
                    let _ = ctl.show();
                    if let Some(h) = hwnd(ctl.window()) {
                        c::attach_overlay(h);
                    }
                    last.set(Instant::now());
                    *pt.borrow_mut() = Some(player_timer_start(&ctl, last.clone()));
                    c::log("play started");
                }
                Err(e) => c::log(&format!("play failed: {e}")),
            }
        });
    }
    {
        let weak = app.as_weak();
        let cw = controls.as_weak();
        let pt = player_timer.clone();
        controls.on_back(move || {
            pt.borrow_mut().take();
            c::detach_overlay();
            if let Some(ctl) = cw.upgrade() {
                let _ = ctl.hide();
            }
            c::stop();
            if let Some(a) = weak.upgrade() {
                a.set_playing(false);
            }
        });
    }
    controls.on_toggle(|| {
        if let Some(m) = c::player() {
            let _ = m.command(&["cycle", "pause"]);
        }
    });
    controls.on_seek(|f| {
        if let Some(m) = c::player() {
            let _ = m.command(&["seek", &format!("{}", f * 100.0), "absolute-percent"]);
        }
    });
    controls.on_drag(c::drag_main);
    controls.on_minimize(c::minimize);
    controls.on_maximize(c::toggle_maximize);
    controls.on_close_window(c::close);
    {
        let last = last_activity.clone();
        controls.on_activity(move || last.set(Instant::now()));
    }

    // Test modes (SPIKE_MODE): start the film, or run the scroll test.
    let mode_timer = Timer::default();
    match c::mode().as_str() {
        "play" => {
            let weak = app.as_weak();
            mode_timer.start(TimerMode::SingleShot, Duration::from_millis(800), move || {
                if let Some(a) = weak.upgrade() {
                    a.invoke_play();
                }
            });
        }
        "scroll" => {
            let weak = app.as_weak();
            let mut bench = c::ScrollBench::new();
            mode_timer.start(TimerMode::Repeated, Duration::from_millis(4), move || {
                if let (Some(a), Some(f)) = (weak.upgrade(), bench.tick()) {
                    a.set_scroll_y(-(f * 1400.0));
                }
            });
        }
        "scroll-anim" => {
            // Same 6 s test, but the movement is a Slint animation (down 3 s, up 3 s).
            let weak = app.as_weak();
            let mut bench = c::ScrollBench::new();
            let mut phase = 0;
            mode_timer.start(TimerMode::Repeated, Duration::from_millis(50), move || {
                let Some(a) = weak.upgrade() else { return };
                let Some(f) = bench.tick() else { return };
                a.set_bench_anim(true);
                if phase == 0 && f > 0.0 {
                    phase = 1;
                    a.set_bench_y(-1400.0);
                } else if phase == 1 && f > 0.99 {
                    phase = 2;
                    a.set_bench_y(0.0);
                }
            });
        }
        _ => {}
    }

    app.run()?;
    c::stop();
    Ok(())
}

static VIDEO_MOVED: AtomicBool = AtomicBool::new(false);
const HIDE_AFTER: Duration = Duration::from_secs(3);

/// Updates position/time 10 times a second and hides the controls after 3 s without mouse activity.
fn player_timer_start(ctl: &Controls, last: Rc<Cell<Instant>>) -> Timer {
    let timer = Timer::default();
    let cw = ctl.as_weak();
    let started = Instant::now();
    let mut reported = false;
    let mut hidden_at: Option<Instant> = None;
    timer.start(TimerMode::Repeated, Duration::from_millis(100), move || {
        let Some(ctl) = cw.upgrade() else { return };
        let Some(m) = c::player() else { return };
        let pos = m
            .get_property("time-pos")
            .and_then(|v| v.parse::<f64>().ok())
            .unwrap_or(0.0);
        let dur = m
            .get_property("duration")
            .and_then(|v| v.parse::<f64>().ok())
            .unwrap_or(0.0);
        let paused = m.get_property("pause").as_deref() == Some("yes");
        ctl.set_paused(paused);
        ctl.set_progress(if dur > 0.0 { (pos / dur) as f32 } else { 0.0 });
        ctl.set_time_text(format!("{} / {}", fmt(pos), fmt(dur)).into());
        ctl.set_is_max(c::is_maximized());
        if VIDEO_MOVED.swap(false, SeqCst) {
            last.set(Instant::now());
        }
        let idle = last.get().elapsed() > HIDE_AFTER && !paused;
        if !idle && !ctl.get_shown() {
            hidden_at = None;
            c::set_overlay_shown(true);
            ctl.set_shown(true);
        } else if idle && ctl.get_shown() {
            ctl.set_shown(false); // fades out
            hidden_at = Some(Instant::now());
        } else if let Some(t) = hidden_at
            && t.elapsed() > Duration::from_millis(250)
        {
            hidden_at = None;
            c::set_overlay_shown(false); // nothing left composited over the video
        }
        if !reported && started.elapsed() > Duration::from_secs(3) {
            reported = true;
            let r = c::hdr_report(&m);
            c::log(&format!("hdr {r}"));
            ctl.set_info(r.into());
        }
        if c::play_mode_done(started) {
            c::detach_overlay();
            c::stop();
            c::close();
        }
    });
    timer
}

fn fmt(s: f64) -> String {
    let s = s.max(0.0) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}
