//! egui test app: the same screens as the Slint test, on eframe 0.38 (winit + wgpu or glow).
#![windows_subsystem = "windows"]

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Rect, Sense, Vec2, pos2, vec2,
};
use granary_player::PlayerBackend;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use spike_common as c;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const BG: Color32 = Color32::from_rgb(0x0b, 0x0b, 0x0f);
const PANEL: Color32 = Color32::from_rgb(0x14, 0x14, 0x1a);
const TEXT: Color32 = Color32::from_rgb(0xec, 0xec, 0xf1);
const MUTED: Color32 = Color32::from_rgb(0x9a, 0x9a, 0xa6);
const ACCENT: Color32 = Color32::from_rgb(0xf5, 0xb3, 0x01);
static MAX_HOVER: AtomicBool = AtomicBool::new(false);
static VIDEO_MOVED: AtomicBool = AtomicBool::new(false);

fn main() -> eframe::Result {
    c::start_clock();
    let renderer = match std::env::var("SPIKE_RENDERER").as_deref() {
        Ok("glow") => eframe::Renderer::Glow,
        _ => eframe::Renderer::Wgpu,
    };
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Granary (egui test)")
            .with_decorations(false)
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([800.0, 500.0]),
        renderer,
        ..Default::default()
    };
    eframe::run_native("Granary (egui test)", opts, Box::new(|cc| Ok(Box::new(App::new(cc)))))
}

struct Player {
    last_activity: Instant,
    shown: bool,
    hidden_at: Option<Instant>,
    attached: bool,
    started: Instant,
    info: String,
}

struct App {
    textures: Arc<Mutex<Vec<egui::TextureHandle>>>,
    frames: u32,
    search: String,
    player: Option<Player>,
    bench: c::ScrollBench,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let mut fonts = FontDefinitions::default();
        for (name, file) in [
            ("segoe", "segoeui.ttf"),
            ("segoe-bold", "segoeuib.ttf"),
            ("icons", "SegoeIcons.ttf"),
        ] {
            if let Ok(bytes) = std::fs::read(format!("C:/Windows/Fonts/{file}")) {
                fonts
                    .font_data
                    .insert(name.into(), Arc::new(FontData::from_owned(bytes)));
            }
        }
        if let Some(f) = fonts.families.get_mut(&FontFamily::Proportional) {
            f.insert(0, "segoe".into());
            f.push("icons".into());
        }
        fonts.families.insert(
            FontFamily::Name("bold".into()),
            vec!["segoe-bold".into(), "segoe".into()],
        );
        cc.egui_ctx.set_fonts(fonts);
        cc.egui_ctx.set_visuals(egui::Visuals::dark());

        let textures: Arc<Mutex<Vec<egui::TextureHandle>>> = Arc::default();
        let (t, ctx) = (textures.clone(), cc.egui_ctx.clone());
        std::thread::spawn(move || {
            let posters = c::load_posters();
            let handles: Vec<_> = posters
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    let img = egui::ColorImage::from_rgba_unmultiplied([p.width as usize, p.height as usize], &p.rgba);
                    ctx.load_texture(format!("poster{i}"), img, egui::TextureOptions::LINEAR)
                })
                .collect();
            c::log(&format!("posters loaded count={}", handles.len()));
            *t.lock().unwrap_or_else(|e| e.into_inner()) = handles;
            ctx.request_repaint();
        });
        let ctx = cc.egui_ctx.clone();
        c::on_max_hover(move |v| {
            MAX_HOVER.store(v, SeqCst);
            ctx.request_repaint();
        });
        let ctx = cc.egui_ctx.clone();
        c::on_video_activity(move || {
            VIDEO_MOVED.store(true, SeqCst);
            ctx.request_repaint();
        });
        Self {
            textures,
            frames: 0,
            search: String::new(),
            player: None,
            bench: c::ScrollBench::new(),
        }
    }
}

fn win_button(ui: &mut egui::Ui, rect: Rect, glyph: &str, danger: bool, host_hover: bool) -> bool {
    let r = ui.interact(rect, ui.id().with(glyph), Sense::click());
    let hover = r.hovered() || host_hover;
    let t = ui.ctx().animate_bool_with_time(r.id, hover, 0.1);
    let base = if danger {
        Color32::from_rgb(0xc4, 0x2b, 0x1c)
    } else {
        Color32::from_white_alpha(26)
    };
    ui.painter().rect_filled(rect, 0.0, base.gamma_multiply(t));
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        glyph,
        FontId::proportional(10.0),
        TEXT,
    );
    r.clicked()
}

fn window_buttons(ui: &mut egui::Ui, bar: Rect, maximized: bool) {
    let w = c::BTN_W;
    let close = Rect::from_min_size(pos2(bar.right() - w, bar.top()), vec2(w, bar.height()));
    let max = close.translate(vec2(-w, 0.0));
    let min = max.translate(vec2(-w, 0.0));
    if win_button(ui, min, "\u{E921}", false, false) {
        c::minimize();
    }
    if win_button(
        ui,
        max,
        if maximized { "\u{E923}" } else { "\u{E922}" },
        false,
        MAX_HOVER.load(SeqCst),
    ) {
        c::toggle_maximize();
    }
    if win_button(ui, close, "\u{E8BB}", true, false) {
        c::close();
    }
}

impl eframe::App for App {
    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        // One clear colour for every window: transparent, so the controls window can be see-through.
        // The main window's panels paint their own backgrounds.
        [0.0, 0.0, 0.0, 0.0]
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.frames += 1;
        c::frame();
        if self.frames == 1 {
            if let Ok(h) = frame.window_handle()
                && let RawWindowHandle::Win32(h) = h.as_raw()
            {
                c::attach_main(h.hwnd.get());
            }
            ctx.request_repaint();
        } else if self.frames == 2 {
            c::ready("egui"); // the first frame has been presented
        }
        if self.player.is_some() {
            self.player_ui(&ctx);
            return;
        }
        let maximized = c::is_maximized();
        let textures = self.textures.lock().unwrap_or_else(|e| e.into_inner()).clone();

        // Title bar
        egui::Panel::top("title")
            .exact_size(c::TITLE_H)
            .frame(egui::Frame::NONE.fill(BG))
            .show(ui, |ui| {
                let bar = ui.max_rect();
                let p = ui.painter();
                let logo = Rect::from_min_size(pos2(bar.left() + 14.0, bar.center().y - 9.0), vec2(18.0, 18.0));
                p.rect_filled(logo, 5.0, ACCENT);
                p.text(
                    pos2(logo.right() + 10.0, bar.center().y),
                    egui::Align2::LEFT_CENTER,
                    "Granary",
                    FontId::new(13.0, FontFamily::Name("bold".into())),
                    TEXT,
                );
                let search = Rect::from_center_size(bar.center(), vec2(c::SEARCH_W, 28.0));
                let edit = egui::TextEdit::singleline(&mut self.search)
                    .hint_text("Search movies, shows, people")
                    .frame(
                        egui::Frame::NONE
                            .fill(Color32::from_rgb(0x1c, 0x1c, 0x22))
                            .corner_radius(14)
                            .inner_margin(egui::Margin::symmetric(14, 6)),
                    )
                    .font(FontId::proportional(13.0));
                ui.put(search, edit);
                window_buttons(ui, bar, maximized);
            });
        // Sidebar
        egui::Panel::left("nav")
            .exact_size(220.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(egui::Frame::NONE.fill(BG).inner_margin(12))
            .show(ui, |ui| {
                for (i, label) in [
                    "Home",
                    "Movies",
                    "Shows",
                    "Collections",
                    "Calendar",
                    "Watch party",
                    "Settings",
                ]
                .iter()
                .enumerate()
                {
                    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::click());
                    let t = ctx.animate_bool_with_time(r.id, r.hovered(), 0.12);
                    let fill = if i == 0 {
                        Color32::from_white_alpha(20)
                    } else {
                        Color32::from_white_alpha(11).gamma_multiply(t)
                    };
                    ui.painter().rect_filled(rect, 8.0, fill);
                    ui.painter().text(
                        pos2(rect.left() + 12.0, rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        *label,
                        FontId::proportional(14.0),
                        if i == 0 { TEXT } else { MUTED },
                    );
                    ui.add_space(2.0);
                }
            });
        if c::mode() == "play" && self.frames < 30 {
            ctx.request_repaint_after(Duration::from_millis(25));
        }
        let mut play = c::mode() == "play" && self.frames == 30;
        let scroll = if c::mode() == "scroll" && self.frames > 2 {
            ctx.request_repaint();
            self.bench.tick()
        } else {
            None
        };
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(PANEL).corner_radius(CornerRadius {
                nw: 12,
                ..Default::default()
            }))
            .show(ui, |ui| {
                let mut area = egui::ScrollArea::vertical();
                if let Some(f) = scroll {
                    area = area.vertical_scroll_offset(f * 1400.0);
                }
                area.show(ui, |ui| {
                    ui.add_space(24.0);
                    egui::Frame::NONE
                        .inner_margin(egui::Margin {
                            left: 24,
                            right: 24,
                            top: 0,
                            bottom: 24,
                        })
                        .show(ui, |ui| {
                            // Hero
                            let (hero, _) = ui.allocate_exact_size(vec2(ui.available_width(), 260.0), Sense::hover());
                            let mesh = gradient(
                                hero,
                                Color32::from_rgb(0x3a, 0x1d, 0x5c),
                                Color32::from_rgb(0x0f, 0x3a, 0x5c),
                            );
                            ui.painter().add(mesh);
                            let p = ui.painter();
                            p.text(
                                pos2(hero.left() + 32.0, hero.bottom() - 120.0),
                                egui::Align2::LEFT_BOTTOM,
                                "Featured film",
                                FontId::new(34.0, FontFamily::Name("bold".into())),
                                TEXT,
                            );
                            p.text(
                                pos2(hero.left() + 32.0, hero.bottom() - 92.0),
                                egui::Align2::LEFT_BOTTOM,
                                "2026 · 2 h 14 min · 4K HDR10",
                                FontId::proportional(14.0),
                                MUTED,
                            );
                            let btn =
                                Rect::from_min_size(pos2(hero.left() + 32.0, hero.bottom() - 74.0), vec2(140.0, 42.0));
                            let r = ui
                                .interact(btn, ui.id().with("play"), Sense::click())
                                .on_hover_cursor(egui::CursorIcon::PointingHand);
                            ui.painter().rect_filled(
                                btn,
                                21.0,
                                if r.hovered() {
                                    Color32::from_rgb(0xff, 0xd3, 0x4d)
                                } else {
                                    ACCENT
                                },
                            );
                            ui.painter().text(
                                btn.center(),
                                egui::Align2::CENTER_CENTER,
                                "▶  Play HDR",
                                FontId::new(15.0, FontFamily::Name("bold".into())),
                                Color32::from_rgb(0x11, 0x11, 0x11),
                            );
                            play |= r.clicked();
                            ui.add_space(28.0);
                            for (ri, title) in c::ROW_TITLES.iter().enumerate() {
                                ui.label(
                                    egui::RichText::new(*title)
                                        .font(FontId::new(18.0, FontFamily::Name("bold".into())))
                                        .color(TEXT),
                                );
                                ui.add_space(10.0);
                                egui::ScrollArea::horizontal()
                                    .id_salt(ri)
                                    .max_height(245.0)
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 14.0;
                                            ui.add_space(6.0);
                                            for i in 0..c::PER_ROW {
                                                play |= poster(
                                                    ui,
                                                    textures.get((ri * 7 + i) % textures.len().max(1)),
                                                    ri * 1000 + i,
                                                );
                                            }
                                            ui.add_space(6.0);
                                        });
                                    });
                                ui.add_space(28.0);
                            }
                        });
                });
            });
        if play {
            match c::play(&c::hdr_file()) {
                Ok(_) => {
                    let now = Instant::now();
                    self.player = Some(Player {
                        last_activity: now,
                        shown: true,
                        hidden_at: None,
                        attached: false,
                        started: now,
                        info: String::new(),
                    });
                    c::log("play started");
                }
                Err(e) => c::log(&format!("play failed: {e}")),
            }
        }
    }
}

fn gradient(r: Rect, a: Color32, b: Color32) -> egui::Shape {
    let mut m = egui::Mesh::default();
    m.colored_vertex(r.left_top(), a);
    m.colored_vertex(r.right_top(), BG);
    m.colored_vertex(r.right_bottom(), BG);
    m.colored_vertex(r.left_bottom(), b);
    m.add_triangle(0, 1, 2);
    m.add_triangle(0, 2, 3);
    egui::Shape::mesh(m)
}

fn poster(ui: &mut egui::Ui, tex: Option<&egui::TextureHandle>, key: usize) -> bool {
    let (slot, r) = ui.allocate_exact_size(vec2(150.0, 225.0 + 10.0), Sense::click());
    let r = r.on_hover_cursor(egui::CursorIcon::PointingHand);
    let t = ui
        .ctx()
        .animate_bool_with_time(egui::Id::new(("poster", key)), r.hovered(), 0.16);
    let card = Rect::from_min_size(slot.min + vec2(0.0, 8.0), vec2(150.0, 225.0));
    let card = Rect::from_center_size(card.center(), card.size() * (1.0 + 0.06 * t));
    if t > 0.0 {
        ui.painter().add(
            egui::epaint::Shadow {
                offset: [0, 4],
                blur: 18,
                spread: 0,
                color: Color32::from_black_alpha((160.0 * t) as u8),
            }
            .as_shape(card, 8.0),
        );
    }
    match tex {
        Some(tex) => {
            ui.painter().add(egui::Shape::image(
                tex.id(),
                card,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            ));
        }
        None => {
            ui.painter().rect_filled(card, 8.0, Color32::from_rgb(0x1e, 0x1e, 0x26));
        }
    }
    if t > 0.0 {
        ui.painter()
            .rect_stroke(card, 8.0, egui::Stroke::new(2.0 * t, ACCENT), egui::StrokeKind::Inside);
    }
    r.clicked()
}

impl App {
    fn player_ui(&mut self, ctx: &egui::Context) {
        let Some(p) = self.player.as_mut() else { return };
        let Some(m) = c::player() else { return };
        ctx.request_repaint_after(Duration::from_millis(100));
        let pos = m
            .get_property("time-pos")
            .and_then(|v| v.parse::<f64>().ok())
            .unwrap_or(0.0);
        let dur = m
            .get_property("duration")
            .and_then(|v| v.parse::<f64>().ok())
            .unwrap_or(0.0);
        let paused = m.get_property("pause").as_deref() == Some("yes");
        if VIDEO_MOVED.swap(false, SeqCst) {
            p.last_activity = Instant::now();
        }
        if p.info.is_empty() && p.started.elapsed() > Duration::from_secs(3) {
            p.info = c::hdr_report(&m);
            c::log(&format!("hdr {}", p.info));
        }
        let idle = p.last_activity.elapsed() > Duration::from_secs(3) && !paused;
        if !idle && !p.shown {
            p.shown = true;
            p.hidden_at = None;
            c::set_overlay_shown(true);
        } else if idle && p.shown {
            p.shown = false;
            p.hidden_at = Some(Instant::now());
        } else if let Some(t) = p.hidden_at
            && t.elapsed() > Duration::from_millis(250)
        {
            p.hidden_at = None;
            c::set_overlay_shown(false);
        }
        let mut back = false;
        let builder = egui::ViewportBuilder::default()
            .with_title("Granary controls")
            .with_decorations(false)
            .with_transparent(true)
            .with_taskbar(false);
        let shown = p.shown;
        let info = p.info.clone();
        let mut activity = false;
        ctx.show_viewport_immediate(egui::ViewportId::from_hash_of("controls"), builder, |ui, _| {
            let ctx = ui.ctx().clone();
            let a = ctx.animate_bool_with_time(egui::Id::new("controls-alpha"), shown, 0.2);
            ui.set_opacity(a);
            let full = ctx.content_rect();
            if ctx.input(|i| i.pointer.delta() != Vec2::ZERO) {
                activity = true;
            }
            let bg = ui.interact(full, egui::Id::new("bg"), Sense::click());
            if bg.clicked() {
                let _ = m.command(&["cycle", "pause"]);
            }
            let top = Rect::from_min_size(full.min, vec2(full.width(), 40.0));
            let drag = ui.interact(top, egui::Id::new("drag"), Sense::drag());
            if drag.drag_started() {
                c::drag_main();
            }
            let pa = ui.painter();
            pa.add(vgrad(
                Rect::from_min_size(full.min, vec2(full.width(), 90.0)),
                Color32::from_black_alpha(192),
                Color32::TRANSPARENT,
            ));
            let bottom = Rect::from_min_max(pos2(full.left(), full.bottom() - 130.0), full.max);
            pa.add(vgrad(bottom, Color32::TRANSPARENT, Color32::from_black_alpha(208)));
            let backr = Rect::from_center_size(pos2(full.left() + 28.0, top.center().y), vec2(36.0, 36.0));
            let br = ui.interact(backr, egui::Id::new("back"), Sense::click());
            if br.hovered() {
                ui.painter()
                    .circle_filled(backr.center(), 18.0, Color32::from_white_alpha(38));
            }
            ui.painter().text(
                backr.center(),
                egui::Align2::CENTER_CENTER,
                "\u{E72B}",
                FontId::proportional(14.0),
                Color32::WHITE,
            );
            back = br.clicked();
            ui.painter().text(
                pos2(backr.right() + 8.0, top.center().y),
                egui::Align2::LEFT_CENTER,
                "Featured film",
                FontId::proportional(14.0),
                Color32::WHITE,
            );
            window_buttons(ui, top, c::is_maximized());
            ui.painter().text(
                pos2(full.left() + 24.0, bottom.top() + 14.0),
                egui::Align2::LEFT_TOP,
                &info,
                FontId::monospace(11.0),
                Color32::from_white_alpha(176),
            );
            let bar = Rect::from_min_size(
                pos2(full.left() + 24.0, bottom.top() + 60.0),
                vec2(full.width() - 48.0, 18.0),
            );
            let sr = ui.interact(bar, egui::Id::new("seek"), Sense::click());
            let h = if sr.hovered() { 6.0 } else { 4.0 };
            let line = Rect::from_center_size(bar.center(), vec2(bar.width(), h));
            ui.painter().rect_filled(line, 3.0, Color32::from_white_alpha(64));
            let frac = if dur > 0.0 { (pos / dur) as f32 } else { 0.0 };
            ui.painter()
                .rect_filled(Rect::from_min_size(line.min, vec2(line.width() * frac, h)), 3.0, ACCENT);
            if sr.hovered() {
                ui.painter().circle_filled(
                    pos2(line.left() + line.width() * frac, line.center().y),
                    7.0,
                    Color32::WHITE,
                );
            }
            if sr.clicked()
                && let Some(pt) = sr.interact_pointer_pos()
            {
                let f = ((pt.x - bar.left()) / bar.width()).clamp(0.0, 1.0);
                let _ = m.command(&["seek", &format!("{}", f * 100.0), "absolute-percent"]);
            }
            let pr = Rect::from_center_size(pos2(full.left() + 36.0, bottom.top() + 104.0), vec2(40.0, 40.0));
            let pbr = ui.interact(pr, egui::Id::new("pp"), Sense::click());
            if pbr.hovered() {
                ui.painter()
                    .circle_filled(pr.center(), 20.0, Color32::from_white_alpha(38));
            }
            ui.painter().text(
                pr.center(),
                egui::Align2::CENTER_CENTER,
                if paused { "\u{F5B0}" } else { "\u{F8AE}" },
                FontId::proportional(18.0),
                Color32::WHITE,
            );
            if pbr.clicked() {
                let _ = m.command(&["cycle", "pause"]);
            }
            ui.painter().text(
                pos2(pr.right() + 12.0, pr.center().y),
                egui::Align2::LEFT_CENTER,
                format!("{} / {}", fmt(pos), fmt(dur)),
                FontId::proportional(13.0),
                Color32::WHITE,
            );
            if a > 0.0 && a < 1.0 {
                ctx.request_repaint();
            }
        });
        if activity {
            p.last_activity = Instant::now();
        }
        if !p.attached {
            // egui gives no handle for a child viewport; find the window by its title.
            let h = unsafe { windows_find("Granary controls") };
            if h != 0 {
                c::attach_overlay(h);
                p.attached = true;
            }
        }
        if c::play_mode_done(p.started) {
            back = true;
            c::close();
        }
        if back {
            c::detach_overlay();
            c::stop();
            self.player = None;
        }
    }
}

unsafe fn windows_find(title: &str) -> isize {
    let w: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: valid NUL-terminated title.
    unsafe { FindWindowW(std::ptr::null(), w.as_ptr()) }
}

#[link(name = "user32")]
unsafe extern "system" {
    fn FindWindowW(class: *const u16, title: *const u16) -> isize;
}

fn vgrad(r: Rect, top: Color32, bottom: Color32) -> egui::Shape {
    let mut m = egui::Mesh::default();
    m.colored_vertex(r.left_top(), top);
    m.colored_vertex(r.right_top(), top);
    m.colored_vertex(r.right_bottom(), bottom);
    m.colored_vertex(r.left_bottom(), bottom);
    m.add_triangle(0, 1, 2);
    m.add_triangle(0, 2, 3);
    egui::Shape::mesh(m)
}

fn fmt(s: f64) -> String {
    let s = s.max(0.0) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}
