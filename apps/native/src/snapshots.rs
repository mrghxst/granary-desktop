//! Opt-in native layout review. Run this test alone with --ignored to write PNGs under target.
#![allow(clippy::unwrap_used)] // A failed render should fail the snapshot test.
use super::*;
use slint::ComponentHandle;
use slint::platform::{
    Platform, WindowAdapter,
    software_renderer::{MinimalSoftwareWindow, RepaintBufferType},
};
use std::rc::Rc;

struct Preview;
impl Platform for Preview {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer))
    }
}

#[test]
#[ignore = "renders native pages in a separate process with a software platform"]
fn native_page_snapshots() {
    // Debug builds of the generated Slint tree need more than the default test thread stack.
    std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(render)
        .unwrap()
        .join()
        .unwrap();
}

#[test]
#[ignore = "requires an isolated Slint software platform"]
fn episode_context_menu() {
    std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(|| {
            use slint::platform::{PointerEventButton, WindowEvent};
            slint::platform::set_platform(Box::new(Preview)).unwrap();
            let ui = AppWindow::new().unwrap();
            pages::item::wire(&ui);
            ui.global::<Nav>().set_signed_in(true);
            ui.global::<Nav>().set_page("item".into());
            ui.global::<Theme>().set_reduce_motion(true);
            let item = ui.global::<Item>();
            item.set_title("Series".into());
            item.set_seasons(slint::ModelRc::new(slint::VecModel::from(vec![Choice {
                label: "Season 1".into(),
                selected: true,
                ..Default::default()
            }])));
            let menu = ui.global::<CardActions>();
            ui.show().unwrap();
            ui.window().set_size(slint::PhysicalSize::new(1440, 900));
            for (x, played) in [(120., false), (480., true)] {
                item.set_episodes(slint::ModelRc::new(slint::VecModel::from(vec![EpisodeRow {
                    id: "pilot".into(),
                    title: "1. Pilot".into(),
                    played,
                    ..Default::default()
                }])));
                slint::platform::update_timers_and_animations();
                let _ = ui.window().take_snapshot().unwrap();
                let position = slint::LogicalPosition::new(ui.get_sidebar_width() + x, 670.);
                let button = PointerEventButton::Right;
                ui.window().dispatch_event(WindowEvent::PointerMoved { position });
                ui.window()
                    .dispatch_event(WindowEvent::PointerPressed { position, button });
                ui.window()
                    .dispatch_event(WindowEvent::PointerReleased { position, button });
                let pixels = ui.window().take_snapshot().unwrap();
                let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/episode-menu.png");
                image::save_buffer(
                    path,
                    pixels.as_bytes(),
                    pixels.width(),
                    pixels.height(),
                    image::ColorType::Rgba8,
                )
                .unwrap();
                assert!(menu.get_menu_open(), "right click at {x}");
                let card = menu.get_target();
                assert_eq!(card.id, "pilot");
                assert_eq!(card.can_watched, !played);
                assert_eq!(card.can_unwatched, played);
                menu.set_menu_open(false);
            }

            // Long rows wrap onto the next line and push what follows down.
            let strings = |n: usize| {
                slint::ModelRc::new(slint::VecModel::from_iter(
                    (1..=n).map(|i| slint::SharedString::from(format!("Science fiction {i}"))),
                ))
            };
            item.set_seasons(slint::ModelRc::new(slint::VecModel::from_iter((1..=18).map(|i| {
                Choice {
                    label: format!("Season {i}").into(),
                    selected: i == 2,
                    ..Default::default()
                }
            }))));
            ui.global::<Rows>()
                .set_tags(slint::ModelRc::new(slint::VecModel::from(vec![TagLine {
                    label: "Genres".into(),
                    values: strings(14),
                }])));
            ui.global::<Rows>().set_kind("recommendations".into());
            let party = ui.global::<Party>();
            party.set_in_room(true);
            party.set_members(slint::ModelRc::new(slint::VecModel::from_iter((1..=12).map(|i| {
                PartyMember {
                    name: format!("Member {i}").into(),
                    host: i == 1,
                    connected: true,
                }
            }))));
            let grid = ui.global::<Browse>();
            grid.set_title("A collection".into());
            grid.set_facts(strings(12));
            grid.set_has_hero(true);
            ui.window().set_size(slint::PhysicalSize::new(960, 1000));
            let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/screens");
            std::fs::create_dir_all(&dir).unwrap();
            for page in ["item", "recommendations", "watch-party", "library-grid"] {
                ui.global::<Nav>().set_page(page.into());
                slint::platform::update_timers_and_animations();
                let _ = ui.window().take_snapshot().unwrap();
                let pixels = ui.window().take_snapshot().unwrap();
                let path = dir.join(format!("wrap-{page}.png"));
                image::save_buffer(
                    path,
                    pixels.as_bytes(),
                    pixels.width(),
                    pixels.height(),
                    image::ColorType::Rgba8,
                )
                .unwrap();
            }
            ui.hide().unwrap();
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn shortcuts_work_without_a_focused_control() {
    std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(|| {
            use slint::platform::{Key, WindowEvent};
            slint::platform::set_platform(Box::new(Preview)).unwrap();
            let heard = Rc::new(std::cell::Cell::new(0));
            let press = |w: &slint::Window, text: slint::SharedString| {
                w.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
                w.dispatch_event(WindowEvent::KeyReleased { text });
                slint::platform::update_timers_and_animations();
                let _ = w.take_snapshot().unwrap();
            };
            let ui = AppWindow::new().unwrap();
            let n = heard.clone();
            ui.on_key(move |e| {
                n.set(n.get() + i32::from(e.text == "/"));
                false
            });
            ui.global::<Nav>().set_signed_in(true);
            ui.global::<Nav>().set_page("item".into());
            ui.global::<Item>().set_can_play(true);
            ui.show().unwrap();
            ui.window().set_size(slint::PhysicalSize::new(1440, 900));
            ui.window().dispatch_event(WindowEvent::WindowActiveChanged(true));
            let _ = ui.window().take_snapshot().unwrap();
            press(ui.window(), "/".into());
            assert_eq!(heard.get(), 1, "right after the start");
            for _ in 0..25 {
                press(ui.window(), Key::Tab.into());
            }
            ui.global::<Nav>().set_page("about".into());
            slint::platform::update_timers_and_animations();
            let _ = ui.window().take_snapshot().unwrap();
            press(ui.window(), "/".into());
            assert_eq!(heard.get(), 2, "after the focused control's page closed");
            ui.hide().unwrap();

            heard.set(0);
            let video = PlayerWindow::new().unwrap();
            let player = video.global::<Player>();
            let n = heard.clone();
            player.on_key(move |text, _, _| {
                n.set(n.get() + i32::from(text == "m"));
                false
            });
            video.show().unwrap();
            video.window().set_size(slint::PhysicalSize::new(1440, 900));
            video.window().dispatch_event(WindowEvent::WindowActiveChanged(true));
            press(video.window(), "m".into());
            assert_eq!(heard.get(), 1, "player: right after the start");
            player.set_menu("speed".into());
            let _ = video.window().take_snapshot().unwrap();
            for _ in 0..25 {
                press(video.window(), Key::Tab.into());
            }
            player.set_menu("".into());
            player.set_bars(false);
            slint::platform::update_timers_and_animations();
            let _ = video.window().take_snapshot().unwrap();
            press(video.window(), "m".into());
            assert_eq!(heard.get(), 2, "player: after the focused menu closed");

            // Down, down, up, Enter picks the menu's first line.
            player.set_bars(true);
            let steps = Rc::new(std::cell::RefCell::new(Vec::new()));
            let s = steps.clone();
            player.on_step_focus(move |forward| s.borrow_mut().push(forward));
            let picked = Rc::new(std::cell::RefCell::new(Vec::new()));
            let s = picked.clone();
            player.on_set_prop(move |name, value| s.borrow_mut().push((name.to_string(), value.to_string())));
            player.set_menu("speed".into());
            slint::platform::update_timers_and_animations();
            let _ = video.window().take_snapshot().unwrap();
            for key in [Key::DownArrow, Key::DownArrow, Key::UpArrow] {
                press(video.window(), key.into());
                let forward = steps.borrow_mut().pop().unwrap();
                crate::player::step_focus(&video, forward);
                slint::platform::update_timers_and_animations();
                let _ = video.window().take_snapshot().unwrap();
            }
            press(video.window(), Key::Return.into());
            assert_eq!(*picked.borrow(), [("speed".to_owned(), "0.5".to_owned())]);

            // The audiobook player's menus have room for more than their first line.
            player.set_book(true);
            let line = |menu: &str| {
                player.set_menu(menu.into());
                slint::platform::update_timers_and_animations();
                let p = video.window().take_snapshot().unwrap();
                let at = (600 * p.width() as usize + 1200) * 4;
                p.as_bytes()[at..at + 4].to_vec()
            };
            let closed = line("");
            assert_ne!(line("speed"), closed, "the speed menu is cut off");
            assert_ne!(line("sleep"), closed, "the sleep timer menu is cut off");
            player.set_book(false);

            // The list of shortcuts keeps every key but the ones that close it.
            player.set_menu("".into());
            player.set_help_open(true);
            slint::platform::update_timers_and_animations();
            let _ = video.window().take_snapshot().unwrap();
            press(video.window(), "m".into());
            assert_eq!(heard.get(), 2, "player: behind the list of shortcuts");
            video.hide().unwrap();
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn arrow_keys_reach_everything_on_a_tv() {
    std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(|| {
            use slint::platform::{Key, WindowEvent};
            slint::platform::set_platform(Box::new(Preview)).unwrap();
            let ui = AppWindow::new().unwrap();
            let weak = ui.as_weak();
            ui.on_key(move |e| tv::main_key(&weak.unwrap(), &e.text));
            let weak = ui.as_weak();
            let osk = ui.global::<Osk>();
            osk.on_leave(move |text| tv::main_key(&weak.unwrap(), &text));
            let typed = Rc::new(std::cell::RefCell::new(String::new()));
            let sent = typed.clone();
            osk.on_send(move |text| sent.borrow_mut().push_str(&text));
            osk.set_wanted(true);
            let nav = ui.global::<Nav>();
            nav.set_signed_in(true);
            nav.set_tv(true);
            nav.set_page("library-grid".into());
            ui.global::<Theme>().set_reduce_motion(true);
            ui.global::<Theme>().set_text_scale(1.15);
            let grid = ui.global::<Browse>();
            grid.set_title("Movies".into());
            grid.set_has_sort(true);
            grid.set_sort_label("Title".into());
            grid.set_has_letters(true);
            grid.set_lines(slint::ModelRc::new(slint::VecModel::from_iter((0..6).map(|row| {
                GridLine {
                    cards: slint::ModelRc::new(slint::VecModel::from_iter((0..5).map(|col| Card {
                        id: format!("{row}{col}").into(),
                        title: format!("Film {row}{col}").into(),
                        ..Default::default()
                    }))),
                }
            }))));
            let opened = Rc::new(std::cell::RefCell::new(String::new()));
            let last = opened.clone();
            ui.global::<CardActions>()
                .on_open(move |c| *last.borrow_mut() = c.id.to_string());
            ui.show().unwrap();
            // A 1080p TV: the layout is 1280 by 720.
            let window = ui.window();
            window.set_size(slint::PhysicalSize::new(1920, 1080));
            window.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: 1.5 });
            window.dispatch_event(WindowEvent::Resized {
                size: slint::LogicalSize::new(1280., 720.),
            });
            window.dispatch_event(WindowEvent::WindowActiveChanged(true));
            let draw = |name: &str| {
                slint::platform::update_timers_and_animations();
                let _ = window.take_snapshot().unwrap();
                let pixels = window.take_snapshot().unwrap();
                let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/screens");
                std::fs::create_dir_all(&dir).unwrap();
                image::save_buffer(
                    dir.join(format!("tv-{name}.png")),
                    pixels.as_bytes(),
                    pixels.width(),
                    pixels.height(),
                    image::ColorType::Rgba8,
                )
                .unwrap();
            };
            let press = |keys: &[Key]| {
                for k in keys {
                    let text = slint::SharedString::from(*k);
                    window.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
                    window.dispatch_event(WindowEvent::KeyReleased { text });
                    slint::platform::update_timers_and_animations();
                    let _ = window.take_snapshot().unwrap();
                }
            };
            use Key::{DownArrow, Escape, LeftArrow, Return, RightArrow, UpArrow};
            draw("start");
            let side = ui.get_sidebar_width();
            assert!(spatial::first(window, side, true), "the first poster");
            press(&[RightArrow, DownArrow, Return]);
            assert_eq!(*opened.borrow(), "11");
            draw("grid");
            press(&[LeftArrow, Return]);
            assert_eq!(*opened.borrow(), "10");
            // Past the first column is the sidebar, and back.
            opened.borrow_mut().clear();
            let went = Rc::new(std::cell::RefCell::new(String::new()));
            let page = went.clone();
            nav.on_go(move |p| *page.borrow_mut() = p.to_string());
            press(&[LeftArrow, Return]);
            assert_ne!(*went.borrow(), "", "the sidebar beside the grid");
            draw("sidebar");
            press(&[RightArrow, Return]);
            assert_ne!(*opened.borrow(), "", "back to the posters");
            // A menu closed with Back gives the focus back to its button.
            let option = |v: &str| Choice {
                value: v.into(),
                label: v.into(),
                ..Default::default()
            };
            ui.global::<ChoiceSearch>().on_filtered(pages::filter_choices);
            grid.set_sorts(slint::ModelRc::new(slint::VecModel::from(vec![
                option("title"),
                option("year"),
            ])));
            let sorted = Rc::new(std::cell::Cell::new(0));
            let count = sorted.clone();
            grid.on_sort(move |_| count.set(count.get() + 1));
            for _ in 0..2 {
                press(&[UpArrow]);
            }
            press(&[Return, DownArrow, Escape]);
            assert_eq!(sorted.get(), 0);
            assert!(spatial::on_control(window), "back on the menu's button");
            press(&[Return, DownArrow, Return]);
            assert_eq!(sorted.get(), 1, "a line picked from the menu");
            // A long menu starts in its search box.
            grid.set_sorts(slint::ModelRc::new(slint::VecModel::from_iter(
                (0..12).map(|i| option(&format!("by {i}"))),
            )));
            press(&[Return]);
            assert!(spatial::typing(window));
            press(&[DownArrow, Return]);
            assert_eq!(sorted.get(), 2);
            assert!(spatial::on_control(window) && !spatial::typing(window));
            // Up through the filters to the search, whose keyboard types.
            for _ in 0..12 {
                press(&[UpArrow]);
            }
            assert!(spatial::typing(window), "the search is above everything");
            assert!(!osk.get_open());
            press(&[Return]);
            assert!(osk.get_open());
            press(&[
                RightArrow, Return, DownArrow, DownArrow, DownArrow, DownArrow, RightArrow, Return,
            ]);
            draw("keyboard");
            assert_eq!(*typed.borrow(), "w", "then the key for signs");
            assert!(osk.get_symbols());
            press(&[Escape]);
            assert!(!osk.get_open());
            // Left and Right leave the field too.
            press(&[DownArrow]);
            assert!(!spatial::typing(window));
            ui.hide().unwrap();

            // The player: Up from the video lands on the buttons, arrows move along them, Back returns to the video.
            let video = PlayerWindow::new().unwrap();
            let player = video.global::<Player>();
            player.set_remote(true);
            player.set_has_next(true);
            video.show().unwrap();
            let window = video.window();
            window.set_size(slint::PhysicalSize::new(1280, 720));
            window.dispatch_event(WindowEvent::WindowActiveChanged(true));
            let _ = window.take_snapshot().unwrap();
            assert!(!spatial::on_control(window), "the video itself");
            let edge = spatial::Spot {
                x: 0.,
                y: 720.,
                w: 56.,
                h: 0.,
                in_side: false,
            };
            assert!(spatial::step(window, spatial::Dir::Up, 0., Some(edge)));
            assert!(spatial::on_control(window));
            let n = Rc::new(std::cell::Cell::new(0));
            let m = n.clone();
            player.on_next(move || m.set(m.get() + 1));
            assert!(spatial::step(window, spatial::Dir::Right, 0., None));
            window.dispatch_event(WindowEvent::KeyPressed {
                text: Key::Return.into(),
            });
            assert_eq!(n.get(), 1, "next episode is right of play");
            for _ in 0..8 {
                spatial::step(window, spatial::Dir::Right, 0., None);
            }
            assert!(spatial::step(window, spatial::Dir::Up, 0., None), "the seek bar");
            video.invoke_focus_video();
            assert!(!spatial::on_control(window));
            video.hide().unwrap();
        })
        .unwrap()
        .join()
        .unwrap();
}

fn render() {
    slint::platform::set_platform(Box::new(Preview)).unwrap();
    let ui = AppWindow::new().unwrap();
    ui.global::<ChoiceSearch>().on_filtered(pages::filter_choices);
    let nav = ui.global::<Nav>();
    nav.set_signed_in(true);
    nav.set_profile_name("Alex".into());
    nav.set_can_back(true);
    let requested = Rc::new(std::cell::Cell::new(0));
    let observed = requested.clone();
    ui.global::<HomePage>().on_art_range(move |_, first, count| {
        if first == 0 {
            observed.set(count);
        }
    });
    let grid = ui.global::<Browse>();
    grid.set_has_shuffle(true);
    grid.set_has_letters(true);
    grid.set_has_sort(true);
    grid.set_sort_label("Title".into());
    grid.set_has_filters(true);
    grid.set_title("Movies".into());
    grid.set_subtitle("36 titles".into());
    let item = ui.global::<Item>();
    item.set_title("A day in the mountains".into());
    item.set_can_play(true);
    item.set_track_choices(true);
    item.set_subtitle_text("English".into());
    item.set_quality_text("Original".into());
    item.set_facts("2026 · 1h 48m".into());
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/screens");
    std::fs::create_dir_all(&dir).unwrap();
    ui.show().unwrap();
    for (width, height) in [(800, 500), (960, 600), (1440, 900)] {
        ui.global::<Theme>()
            .set_text_scale(if width == 800 { 1.15 } else { 1. });
        ui.window().set_size(slint::PhysicalSize::new(width, height));
        for page in [
            "library-grid",
            "home",
            "item",
            "settings",
            "about",
            "requests",
            "notifications",
            "calendar",
            "collections",
            "library-rows",
            "recommendations",
            "watch-party",
            "reader",
            "servers",
            "add-server",
            "login",
            "profiles",
            "search",
        ] {
            nav.set_signed_in(!matches!(page, "servers" | "add-server" | "profiles" | "login"));
            requested.set(0);
            nav.set_update_phase(if page == "settings" { "downloading" } else { "" }.into());
            nav.set_update_progress(0.64);
            nav.set_page(page.into());
            let shelf = page == "library-rows";
            ui.global::<Rows>()
                .set_kind(if shelf { "library" } else { page }.into());
            ui.global::<Rows>().set_title("Movies".into());
            let collections = Section {
                cards: slint::ModelRc::new(slint::VecModel::from_iter((1..=16).map(|i| Card {
                    title: format!("Collection {i}").into(),
                    subtitle: "12 titles".into(),
                    ..Default::default()
                }))),
                ..Default::default()
            };
            ui.global::<Rows>()
                .set_sections(slint::ModelRc::new(slint::VecModel::from_iter(
                    shelf.then_some(collections),
                )));
            let prefs = ui.global::<Prefs>();
            let about = page == "about";
            prefs.set_about(about);
            prefs.set_title(if about { "About" } else { "Settings" }.into());
            prefs.set_groups(slint::ModelRc::new(slint::VecModel::from(vec![SettingGroup {
                title: if about { "nuaro" } else { "General" }.into(),
                rows: slint::ModelRc::new(slint::VecModel::from(vec![Setting {
                    label: if about { "Version" } else { "Update channel" }.into(),
                    value: env!("CARGO_PKG_VERSION").into(),
                    kind: if about { "fact" } else { "choice" }.into(),
                    shown: "Beta".into(),
                    hint: if about { "" } else { "Stable offers regular releases. Beta also includes pre-releases. Switching channels never downgrades nuaro." }.into(),
                    enabled: true,
                    ..Default::default()
                }])),
                ..Default::default()
            }])));
            if page == "search" {
                grid.set_has_letters(false);
                grid.set_has_shuffle(false);
                grid.set_has_sort(false);
                grid.set_has_filters(false);
                grid.set_title("Film".into());
            } else if page == "library-grid" {
                grid.set_title("Movies".into());
                grid.set_has_letters(true);
                grid.set_has_shuffle(true);
                grid.set_has_sort(true);
                grid.set_has_filters(true);
            }
            nav.set_library_tab(
                match page {
                    "library-grid" => "library",
                    "library-rows" => "collections",
                    _ => "",
                }
                .into(),
            );
            slint::platform::update_timers_and_animations();
            let _ = ui.window().take_snapshot().unwrap();
            if page == "library-grid" {
                let cards: Vec<_> = (0..grid.get_columns().max(1))
                    .map(|i| Card {
                        title: format!("Film {}", i + 1).into(),
                        subtitle: "2026".into(),
                        ..Default::default()
                    })
                    .collect();
                ui.global::<HomePage>()
                    .set_sections(slint::ModelRc::new(slint::VecModel::from(vec![Section {
                        id: "gems".into(),
                        title: "Hidden Gems".into(),
                        link: true,
                        cards: slint::ModelRc::new(slint::VecModel::from(
                            cards.iter().cycle().take(16).cloned().collect::<Vec<_>>(),
                        )),
                        ..Default::default()
                    }])));
                grid.set_lines(slint::ModelRc::new(slint::VecModel::from(vec![
                    GridLine {
                        cards: slint::ModelRc::new(slint::VecModel::from(cards))
                    };
                    3
                ])));
            }
            let pixels = ui.window().take_snapshot().unwrap();
            if page == "home" {
                assert!(
                    (1..16).contains(&requested.get()),
                    "visible shelf requested {} cards",
                    requested.get()
                );
                println!("{width}px Home requested {} of 16 cards", requested.get());
            }
            assert_eq!((pixels.width(), pixels.height()), (width, height));
            image::save_buffer(
                dir.join(format!("{page}-{width}.png")),
                pixels.as_bytes(),
                width,
                height,
                image::ColorType::Rgba8,
            )
            .unwrap();
        }
    }
    // Restore a virtual row, cross three page seams, and activate the same title
    // after the grid reflows. The fixture grows in the same 60-item pages as Silo.
    nav.set_page("library-grid".into());
    nav.set_library_tab("library".into());
    grid.set_has_letters(true);
    let _ = ui.window().take_snapshot().unwrap();
    let opened = Rc::new(std::cell::RefCell::new(String::new()));
    let seen = opened.clone();
    ui.global::<CardActions>()
        .on_open(move |card| *seen.borrow_mut() = card.id.to_string());
    let key = |code: slint::platform::Key| {
        use slint::platform::WindowEvent;
        let text: slint::SharedString = code.into();
        ui.window()
            .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        ui.window().dispatch_event(WindowEvent::KeyReleased { text });
    };
    let populate = |count: usize| {
        let cards: Vec<_> = (0..count)
            .map(|i| Card {
                id: i.to_string().into(),
                title: format!("Film {i}").into(),
                can_play: true,
                ..Default::default()
            })
            .collect();
        grid.set_lines(slint::ModelRc::new(slint::VecModel::from(
            cards
                .chunks(grid.get_columns().max(1) as usize)
                .map(|chunk| GridLine {
                    cards: slint::ModelRc::new(slint::VecModel::from(chunk.to_vec())),
                })
                .collect::<Vec<_>>(),
        )));
        let _ = ui.window().take_snapshot().unwrap();
    };
    populate(60);
    let menu = ui.global::<CardActions>();
    let right_click = |x, y| {
        use slint::platform::{PointerEventButton, WindowEvent};
        let position = slint::LogicalPosition::new(x, y);
        let button = PointerEventButton::Right;
        ui.window().dispatch_event(WindowEvent::PointerMoved { position });
        ui.window()
            .dispatch_event(WindowEvent::PointerPressed { position, button });
        ui.window()
            .dispatch_event(WindowEvent::PointerReleased { position, button });
    };
    right_click(340., 300.);
    assert!(menu.get_menu_open());
    assert_eq!(menu.get_target().id.as_str(), "0");
    // The winit event filter closes before dispatch of the next right press.
    menu.set_menu_open(false);
    right_click(545., 345.);
    assert!(menu.get_menu_open());
    assert_ne!(menu.get_target().id.as_str(), "0");
    let mut target = menu.get_target();
    target.can_play = true;
    target.can_from_start = true;
    target.can_watched = true;
    target.can_dismiss = true;
    menu.set_target(target);
    slint::platform::update_timers_and_animations();
    let pixels = ui.window().take_snapshot().unwrap();
    image::save_buffer(
        dir.join("poster-menu.png"),
        pixels.as_bytes(),
        pixels.width(),
        pixels.height(),
        image::ColorType::Rgba8,
    )
    .unwrap();
    ui.global::<Theme>().set_text_scale(1.15);
    let pixels = ui.window().take_snapshot().unwrap();
    image::save_buffer(
        dir.join("poster-menu-large.png"),
        pixels.as_bytes(),
        pixels.width(),
        pixels.height(),
        image::ColorType::Rgba8,
    )
    .unwrap();
    ui.global::<Theme>().set_text_scale(1.);
    key(slint::platform::Key::Escape);
    assert!(!menu.get_menu_open());

    grid.set_restore_index(3);
    slint::platform::update_timers_and_animations();
    key(slint::platform::Key::Menu);
    slint::platform::update_timers_and_animations();
    assert!(menu.get_menu_open());
    assert_eq!(menu.get_target().id.as_str(), "3");
    key(slint::platform::Key::Escape);
    slint::platform::update_timers_and_animations();
    key(slint::platform::Key::RightArrow);
    key(slint::platform::Key::Menu);
    slint::platform::update_timers_and_animations();
    assert_eq!(menu.get_target().id.as_str(), "4");
    key(slint::platform::Key::UpArrow);
    key(slint::platform::Key::Return);
    assert_eq!(opened.borrow().as_str(), "4");
    assert!(!menu.get_menu_open());
    slint::platform::update_timers_and_animations();

    grid.set_restore_index(59);
    slint::platform::update_timers_and_animations();
    let _ = ui.window().take_snapshot().unwrap();
    for end in [120, 180, 240] {
        populate(end);
        for _ in 0..60 {
            key(slint::platform::Key::DownArrow);
        }
        key(slint::platform::Key::Return);
        assert_eq!(*opened.borrow(), (end - 1).to_string());
    }
    ui.window().set_size(slint::PhysicalSize::new(960, 600));
    let _ = ui.window().take_snapshot().unwrap();
    populate(1000);
    key(slint::platform::Key::Return);
    assert_eq!(*opened.borrow(), "239");
    grid.set_restore_index(998);
    slint::platform::update_timers_and_animations();
    let _ = ui.window().take_snapshot().unwrap();
    key(slint::platform::Key::RightArrow);
    key(slint::platform::Key::Return);
    assert_eq!(*opened.borrow(), "999");
    // Back can receive the list before the page is created.
    nav.set_page("item".into());
    let _ = ui.window().take_snapshot().unwrap();
    nav.set_page("library-grid".into());
    grid.set_restore_index(500);
    let _ = ui.window().take_snapshot().unwrap();
    slint::platform::update_timers_and_animations();
    let _ = ui.window().take_snapshot().unwrap();
    assert_eq!(grid.get_restore_index(), -1);
    right_click(545., 345.);
    let shown: i32 = menu.get_target().id.parse().unwrap();
    assert!((470..=530).contains(&shown), "Back shows title {shown}, not 500");
    menu.set_menu_open(false);
    grid.set_restore_index(998);
    slint::platform::update_timers_and_animations();
    // Exercise physical DPI independently of nuaro's text preference. Cross the
    // pagination boundary and verify keyboard recovery after dismissing a menu.
    slint::select_bundled_translation("de").unwrap();
    let s = ui.global::<Strings>();
    assert_eq!(s.invoke_date(2026, 12, 2), "2. Dezember 2026");
    assert_eq!(s.invoke_day(2, "".into()).trim_end(), "2.");
    let day = ui
        .global::<Agenda>()
        .invoke_day_name("Montag".into(), 21, "Dezember".into());
    assert_eq!(day, "Montag, 21. Dezember");
    ui.global::<Theme>().set_text_scale(1.15);
    for percent in [125, 150, 175, 200] {
        let scale_factor = percent as f32 / 100.;
        ui.window()
            .dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged { scale_factor });
        ui.window()
            .set_size(slint::PhysicalSize::new(960 * percent / 100, 600 * percent / 100));
        slint::platform::update_timers_and_animations();
        populate(60);
        grid.set_restore_index(59);
        slint::platform::update_timers_and_animations();
        populate(120);
        let below = 59 + grid.get_columns();
        key(slint::platform::Key::DownArrow);
        key(slint::platform::Key::Menu);
        slint::platform::update_timers_and_animations();
        assert_eq!(menu.get_target().id, below.to_string());
        let pixels = ui.window().take_snapshot().unwrap();
        assert_eq!(pixels.width(), 960 * percent / 100);
        image::save_buffer(
            dir.join(format!("menu-de-{percent}.png")),
            pixels.as_bytes(),
            pixels.width(),
            pixels.height(),
            image::ColorType::Rgba8,
        )
        .unwrap();
        key(slint::platform::Key::Escape);
        slint::platform::update_timers_and_animations();
        key(slint::platform::Key::LeftArrow);
        key(slint::platform::Key::Return);
        assert_eq!(*opened.borrow(), (below - 1).to_string());
    }
    ui.window()
        .dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged { scale_factor: 1. });
    slint::select_bundled_translation("en").unwrap();
    nav.set_signed_in(false);
    ui.window().set_size(slint::PhysicalSize::new(960, 600));
    ui.global::<Theme>().set_high_contrast(true);
    ui.global::<Theme>().set_text_scale(1.15);
    ui.global::<Connect>().set_loading(false);
    ui.global::<Connect>()
        .set_profiles(slint::ModelRc::new(slint::VecModel::from(
            (1..=6)
                .map(|i| ProfileRow {
                    name: format!("Profile {i}").into(),
                    id: i.to_string().into(),
                    initial: i.to_string().into(),
                    ..Default::default()
                })
                .collect::<Vec<_>>(),
        )));
    ui.global::<Connect>().set_error_code("tls_untrusted".into());
    for page in ["servers", "profiles", "settings", "about"] {
        nav.set_page(page.into());
        let prefs = ui.global::<Prefs>();
        prefs.set_title(if page == "about" { "About" } else { "Settings" }.into());
        prefs.set_about(page == "about");
        slint::platform::update_timers_and_animations();
        let pixels = ui.window().take_snapshot().unwrap();
        assert_eq!(ui.get_sidebar_width(), 0.);
        image::save_buffer(
            dir.join(format!("offline-{page}.png")),
            pixels.as_bytes(),
            pixels.width(),
            pixels.height(),
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
    nav.set_signed_in(true);
    nav.set_page("reader".into());
    let reader = ui.global::<Reader>();
    reader.set_format("epub".into());
    let anchor = Rc::new(std::cell::Cell::new(-1.0));
    let observed = anchor.clone();
    reader.on_scrolled(move |at| observed.set(at));
    let visible = Rc::new(std::cell::RefCell::new(std::collections::HashSet::new()));
    let seen = visible.clone();
    reader.on_picture(move |i, near, _| {
        if near {
            seen.borrow_mut().insert(i);
        } else {
            seen.borrow_mut().remove(&i);
        }
    });
    reader.set_picture_token(1);
    reader.set_blocks(slint::ModelRc::new(slint::VecModel::from(vec![
        ReadBlock {
            kind: "img".into(),
            ratio: 0.9,
            ..Default::default()
        };
        20
    ])));
    for _ in 0..3 {
        ui.window().take_snapshot().unwrap();
        slint::platform::update_timers_and_animations();
    }
    assert!(
        visible.borrow().contains(&0) && visible.borrow().len() < 6,
        "nearby illustrations {:?}",
        visible.borrow()
    );
    assert_eq!(anchor.get(), -1.0, "opening a book must not save a jump");
    // A damaged chapter keeps the reader and its steps on screen.
    reader.set_theme("sepia".into());
    let blocks = reader.get_blocks();
    reader.set_blocks(Default::default());
    reader.set_page_error(reader.invoke_damaged());
    slint::platform::update_timers_and_animations();
    let pixels = ui.window().take_snapshot().unwrap();
    image::save_buffer(
        dir.join("reader-damaged.png"),
        pixels.as_bytes(),
        pixels.width(),
        pixels.height(),
        image::ColorType::Rgba8,
    )
    .unwrap();
    let stepped = Rc::new(std::cell::Cell::new(0));
    let by = stepped.clone();
    reader.on_step(move |n| by.set(n));
    ui.window().dispatch_event(slint::platform::WindowEvent::KeyPressed {
        text: slint::platform::Key::RightArrow.into(),
    });
    assert_eq!(stepped.get(), 1, "the next chapter is unreachable");
    reader.set_page_error("".into());
    reader.set_blocks(blocks);
    reader.set_anchor_block(12);
    reader.set_scroll_token(1);
    for _ in 0..3 {
        ui.window().take_snapshot().unwrap();
        slint::platform::update_timers_and_animations();
    }
    assert!(
        anchor.get() > 0.5 && visible.borrow().contains(&12) && !visible.borrow().contains(&0),
        "anchor {}, visible {:?}",
        anchor.get(),
        visible.borrow()
    );
    // Another text size keeps the reader's place.
    reader.set_page_turn(-1);
    ui.window().take_snapshot().unwrap();
    slint::platform::update_timers_and_animations();
    let (place, size) = (anchor.get(), reader.get_font_size());
    reader.set_font_size(size / 2);
    for _ in 0..3 {
        ui.window().take_snapshot().unwrap();
        slint::platform::update_timers_and_animations();
    }
    assert!(
        place > 0.1 && (anchor.get() - place).abs() < 0.02,
        "{place} became {}",
        anchor.get()
    );
    reader.set_font_size(size);
    nav.set_page("library-grid".into());
    crate::themes::apply(&ui.global::<Theme>(), "true-black");
    grid.set_has_hero(true);
    grid.set_hero_initials("AM".into());
    grid.set_about("A long biography with credits and early work. ".repeat(60).into());
    grid.set_about_open(true);
    ui.window().set_size(slint::PhysicalSize::new(960, 600));
    slint::platform::update_timers_and_animations();
    let pixels = ui.window().take_snapshot().unwrap();
    image::save_buffer(
        dir.join("expanded-hero.png"),
        pixels.as_bytes(),
        pixels.width(),
        pixels.height(),
        image::ColorType::Rgba8,
    )
    .unwrap();
    ui.hide().unwrap();
    let video = PlayerWindow::new().unwrap();
    let player = video.global::<Player>();
    player.on_time_text(|seconds| crate::play::format_time(f64::from(seconds)).into());
    player.set_paused(true);
    // Between two of the ticks below: the dot covers the one it stands on.
    player.set_position(1787.);
    player.set_duration(7320.);
    player.set_position_text("29:47".into());
    player.set_volume(64.);
    player.set_title("A day in the mountains".into());
    player.set_chapter("The ascent".into());
    player.set_has_next(true);
    player.set_has_previous(true);
    video.show().unwrap();
    video.global::<Theme>().set_reduce_motion(true);
    // Compare the same frame with and without ticks, including both sides of the playhead.
    for scale_factor in [1.0_f32, 1.25, 1.5, 2.0] {
        video
            .window()
            .dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged { scale_factor });
        video.window().set_size(slint::PhysicalSize::new(1440, 900));
        player.set_ticks(slint::ModelRc::default());
        slint::platform::update_timers_and_animations();
        let base = video.window().take_snapshot().unwrap();
        let ticks = (1..43).map(|i| i as f32 / 43.).collect::<Vec<_>>();
        player.set_ticks(slint::ModelRc::new(slint::VecModel::from(ticks)));
        let marked = video.window().take_snapshot().unwrap();
        let mut changed = vec![false; 1440];
        for (i, (a, b)) in base.as_slice().iter().zip(marked.as_slice()).enumerate() {
            if a != b {
                changed[i % 1440] = true;
            }
        }
        let widths: Vec<_> = changed
            .split(|v| !*v)
            .filter(|s| !s.is_empty())
            .map(|s| s.len())
            .collect();
        assert_eq!(
            widths,
            vec![(1.5 * scale_factor).round() as usize; 42],
            "DPI {scale_factor}"
        );
    }
    video
        .window()
        .dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged { scale_factor: 1. });
    player.set_ticks(slint::ModelRc::new(slint::VecModel::from(vec![0.12, 0.35, 0.56, 0.82])));
    video.window().set_size(slint::PhysicalSize::new(960, 540));
    video.global::<Theme>().set_reduce_motion(true);
    player.set_launch_title("A day in the mountains".into());
    player.set_launch_subtitle("Official Trailer".into());
    let solid = |color: [u8; 4]| {
        let px = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(&color, 1, 1);
        slint::Image::from_rgba8(px)
    };
    player.set_launch_poster(solid([180, 95, 30, 255]));
    player.set_launch_art(solid([60, 120, 160, 255]));
    player.set_has_launch_art(true);
    player.set_launching(true);
    slint::platform::update_timers_and_animations();
    let pixels = video.window().take_snapshot().unwrap();
    image::save_buffer(
        dir.join("launch.png"),
        pixels.as_bytes(),
        pixels.width(),
        pixels.height(),
        image::ColorType::Rgba8,
    )
    .unwrap();
    player.set_launching(false);
    video.global::<Theme>().set_high_contrast(true);
    let contrast = video.window().take_snapshot().unwrap();
    image::save_buffer(
        dir.join("player-contrast.png"),
        contrast.as_bytes(),
        contrast.width(),
        contrast.height(),
        image::ColorType::Rgba8,
    )
    .unwrap();
    video.global::<Theme>().set_high_contrast(false);
    for width in [800, 960, 1440] {
        video
            .global::<Theme>()
            .set_text_scale(if width == 800 { 1.15 } else { 1. });
        video.window().set_size(slint::PhysicalSize::new(width, width * 9 / 16));
        let pixels = video.window().take_snapshot().unwrap();
        image::save_buffer(
            dir.join(format!("player-{width}.png")),
            pixels.as_bytes(),
            pixels.width(),
            pixels.height(),
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
    video.global::<ChoiceSearch>().on_filtered(crate::pages::filter_choices);
    player.set_subtitles(slint::ModelRc::new(slint::VecModel::from(
        (1..=120)
            .map(|i| Choice {
                label: format!("Subtitle track {i}").into(),
                value: i.to_string().into(),
                selected: i == 1,
            })
            .collect::<Vec<_>>(),
    )));
    player.set_menu("subtitles".into());
    let pixels = video.window().take_snapshot().unwrap();
    image::save_buffer(
        dir.join("subtitle-search.png"),
        pixels.as_bytes(),
        pixels.width(),
        pixels.height(),
        image::ColorType::Rgba8,
    )
    .unwrap();
    player.set_menu("".into());
    player.set_book(true);
    player.set_book_authors("A. Writer".into());
    player.set_book_narrators("N. Reader".into());
    player.set_book_total(7200.);
    player.set_book_at(1700.);
    player.set_book_current(4);
    player.set_book_chapters(slint::ModelRc::new(slint::VecModel::from(
        (0..20)
            .map(|i| BookMark {
                title: format!("Chapter {} · The ascent", i + 1).into(),
                start: i as f32 * 360.,
            })
            .collect::<Vec<_>>(),
    )));
    for width in [800, 960, 1440] {
        video
            .global::<Theme>()
            .set_text_scale(if width == 800 { 1.15 } else { 1. });
        video.window().set_size(slint::PhysicalSize::new(width, width * 9 / 16));
        for menu in ["chapters", "speed", "sleep"] {
            player.set_book_list_open(menu == "chapters");
            player.set_menu(if menu == "chapters" { "" } else { menu }.into());
            let pixels = video.window().take_snapshot().unwrap();
            image::save_buffer(
                dir.join(format!("book-{menu}-{width}.png")),
                pixels.as_bytes(),
                pixels.width(),
                pixels.height(),
                image::ColorType::Rgba8,
            )
            .unwrap();
        }
    }
    // Exercise a long book near its end. Include layout and paint, exclude PNG encoding.
    for count in [20, 500] {
        player.set_menu("".into());
        player.set_book_current(count - 3);
        player.set_book_total(count as f32 * 360.);
        player.set_book_at((count - 3) as f32 * 360.);
        player.set_book_chapters(slint::ModelRc::new(slint::VecModel::from(
            (0..count)
                .map(|i| BookMark {
                    title: format!(
                        "Chapter {} · The ascent beyond the mountains and across the ocean",
                        i + 1
                    )
                    .into(),
                    start: i as f32 * 360.,
                })
                .collect::<Vec<_>>(),
        )));
        for run in 0..5 {
            player.set_book_list_open(false);
            video.window().take_snapshot().unwrap();
            let start = std::time::Instant::now();
            player.set_book_list_open(true);
            let pixels = video.window().take_snapshot().unwrap();
            eprintln!("{count} chapters opened in {:?}", start.elapsed());
            if run == 0 {
                image::save_buffer(
                    dir.join(format!("long-book-{count}.png")),
                    pixels.as_bytes(),
                    pixels.width(),
                    pixels.height(),
                    image::ColorType::Rgba8,
                )
                .unwrap();
            }
        }
    }
    video.hide().unwrap();
}

// Website fixtures use the same native widgets as the application. No account or network required.
#[test]
#[ignore = "requires target/site-art generated by scripts/gen-mock-art.py"]
fn website_screens() {
    std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(render_site)
        .unwrap()
        .join()
        .unwrap();
}

fn render_site() {
    use slint::{Image, ModelRc, VecModel};
    slint::platform::set_platform(Box::new(Preview)).unwrap();
    let target = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target");
    let dir = target.join("site-shots");
    std::fs::create_dir_all(&dir).unwrap();
    let art = |id: &str| Image::load_from_path(&target.join(format!("site-art/{id}.png"))).unwrap();
    let white = || Image::from_rgba8(slint::SharedPixelBuffer::clone_from_slice(&[255; 16 * 9 * 4], 16, 9));
    let save = |win: &slint::Window, name: &str| {
        slint::platform::update_timers_and_animations();
        let _ = win.take_snapshot().unwrap();
        let pixels = win.take_snapshot().unwrap();
        image::save_buffer(
            dir.join(format!("{name}.png")),
            pixels.as_bytes(),
            pixels.width(),
            pixels.height(),
            image::ColorType::Rgba8,
        )
        .unwrap();
    };
    // Twice the size: the website shows them at full width.
    let size = |win: &slint::Window, width: f32, height: f32| {
        win.dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged { scale_factor: 2. });
        win.set_size(slint::LogicalSize::new(width, height));
    };
    let ui = AppWindow::new().unwrap();
    ui.show().unwrap();
    size(ui.window(), 1440., 900.);
    ui.global::<Theme>().set_reduce_motion(true);
    let n = ui.global::<Nav>();
    n.set_signed_in(true);
    n.set_profile_name("Alex".into());
    n.set_libraries(ModelRc::new(VecModel::from(
        [
            ("Movies", "clapperboard"),
            ("Series", "tv"),
            ("Audiobooks", "headphones"),
        ]
        .into_iter()
        .map(|(label, icon)| NavEntry {
            id: label.into(),
            label: label.into(),
            icon: Image::load_from_path(
                &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("ui/icons/{icon}.svg")),
            )
            .unwrap(),
            badge: 0,
        })
        .collect::<Vec<_>>(),
    )));
    let titles = [
        "Northern Lights",
        "Harbor Nights",
        "Glass Garden",
        "Paper Satellites",
        "The Tide Clock",
        "Ember Season",
        "Low Orbit",
        "Winter Static",
        "A Map of Rain",
        "Velvet Hour",
        "The Last Ferry",
        "Copper Sky",
    ];
    let cards = |ids: &[usize], wide: bool| {
        ModelRc::new(VecModel::from(
            ids.iter()
                .map(|&id| Card {
                    id: format!("m{id}").into(),
                    title: titles[id - 1].into(),
                    subtitle: (2015 + id % 11).to_string().into(),
                    kind: "movie".into(),
                    image: art(&format!("{}-m{id}", if wide { "backdrop" } else { "poster" })),
                    has_image: true,
                    wide,
                    progress: if wide { (id % 5 + 1) as f32 / 6. } else { 0. },
                    tags: ModelRc::new(VecModel::from(vec![if id % 2 == 0 {
                        "2160p".into()
                    } else {
                        "1080p".into()
                    }])),
                    ..Default::default()
                })
                .collect::<Vec<_>>(),
        ))
    };
    let shelf = |title: &str, ids: &[usize], wide| Section {
        id: title.into(),
        title: title.into(),
        wide,
        link: true,
        cards: cards(ids, wide),
    };
    let h = ui.global::<HomePage>();
    n.set_page("home".into());
    n.set_section("home".into());
    h.set_has_hero(true);
    h.set_hero(Card {
        id: "m4".into(),
        can_play: true,
        title: titles[3].into(),
        ..Default::default()
    });
    h.set_hero_overview("A radio operator picks up a signal from a satellite that fell to Earth thirty years ago. By dawn, she’ll have to decide whether to answer.".into());
    h.set_hero_backdrop(art("backdrop-m4"));
    h.set_sections(ModelRc::new(VecModel::from(vec![
        shelf("Continue Watching", &[6, 1, 12, 7, 3], true),
        shelf("Hidden Gems", &[5, 11, 4, 9, 10, 8, 2], false),
    ])));
    save(ui.window(), "home");
    for id in crate::themes::IDS {
        crate::themes::apply(&ui.global::<Theme>(), id);
        save(ui.window(), &format!("theme-{id}"));
    }
    crate::themes::apply(&ui.global::<Theme>(), crate::themes::IDS[0]);
    ui.global::<CardActions>().set_edge_artwork(true);
    save(ui.window(), "home-edge");
    h.set_hero_backdrop(white());
    save(ui.window(), "home-edge-white");
    size(ui.window(), 960., 600.);
    save(ui.window(), "home-edge-small");
    size(ui.window(), 1440., 900.);
    h.set_hero_backdrop(art("backdrop-m4"));
    ui.global::<CardActions>().set_edge_artwork(false);
    let grid = ui.global::<Browse>();
    n.set_page("library-grid".into());
    n.set_section("Movies".into());
    n.set_library_tab("library".into());
    grid.set_has_letters(true);
    grid.set_has_filters(true);
    grid.set_has_sort(true);
    grid.set_has_shuffle(true);
    grid.set_sort_label("Title".into());
    grid.set_title("Movies".into());
    grid.set_subtitle("12 titles".into());
    let _ = ui.window().take_snapshot().unwrap();
    grid.set_lines(ModelRc::new(VecModel::from(
        [9, 12, 6, 3, 2, 7, 1, 4, 11, 5, 10, 8]
            .chunks(grid.get_columns().max(1) as usize)
            .map(|chunk| GridLine {
                cards: cards(chunk, false),
            })
            .collect::<Vec<_>>(),
    )));
    save(ui.window(), "library");
    n.set_page("item".into());
    n.set_can_back(true);
    n.set_library_tab("".into());
    let i = ui.global::<Item>();
    i.set_title(titles[0].into());
    i.set_facts("2016 · 1h 48m · Drama".into());
    i.set_overview("On the last night of winter, two sisters cross a frozen lake to find the observatory their father left behind.".into());
    i.set_poster(art("poster-m1"));
    i.set_has_poster(true);
    i.set_backdrop(art("backdrop-m1"));
    i.set_can_play(true);
    i.set_audio(ModelRc::new(VecModel::from(vec![Choice {
        label: "English · 5.1".into(),
        selected: true,
        ..Default::default()
    }])));
    i.set_audio_text("English · 5.1".into());
    i.set_subtitle_text("English".into());
    i.set_quality_text("Original".into());
    i.set_track_choices(true);
    i.set_party(true);
    i.set_has_similar(true);
    i.set_similar(shelf("More like this", &[2, 4, 5, 7, 6, 8, 9], false));
    save(ui.window(), "detail");
    // The "Edge-to-edge artwork" setting, also with a white picture and in the smallest window.
    ui.global::<CardActions>().set_edge_artwork(true);
    save(ui.window(), "detail-edge");
    i.set_backdrop(white());
    save(ui.window(), "detail-edge-white");
    size(ui.window(), 960., 600.);
    save(ui.window(), "detail-edge-small");
    size(ui.window(), 1440., 900.);
    ui.global::<CardActions>().set_edge_artwork(false);
    n.set_signed_in(false);
    n.set_page("settings".into());
    pages::settings::preview_defaults(&ui);
    save(ui.window(), "settings");
    n.set_signed_in(true);
    n.set_page("reader".into());
    let reader = ui.global::<Reader>();
    reader.set_title("The Last Ferry".into());
    reader.set_format("epub".into());
    reader.set_theme("sepia".into());
    reader.set_chapter(2);
    reader.set_chapters(14);
    reader.set_fraction(0.15);
    let chapter = [
        ("h1", "The crossing"),
        (
            "p",
            "At six the ferry came in, trailing a long white thread behind her. I counted the cars as they rolled down the ramp. Two blue vans, a small red car with a canoe on its roof, a tractor. Nobody on foot.",
        ),
        ("img", ""),
        (
            "p",
            "The man in the ticket office slid his window open. He had been watching me for some time.",
        ),
        (
            "p",
            "“If you’re waiting for the post,” he said, “it went over on the first boat.”",
        ),
        (
            "p",
            "I put the envelope back in my pocket. On the far side of the water, the windows of our old house had begun to catch the sun.",
        ),
    ];
    reader.set_blocks(ModelRc::new(VecModel::from(
        chapter
            .into_iter()
            .map(|(kind, text)| ReadBlock {
                kind: kind.into(),
                text: text.into(),
                styled: slint::StyledText::from_plain_text(text),
                image: if kind == "img" {
                    art("backdrop-m11")
                } else {
                    Default::default()
                },
                ratio: 9. / 16.,
            })
            .collect::<Vec<_>>(),
    )));
    save(ui.window(), "book");
    // TV mode as every TV shows it, with a poster selected by the controller.
    n.set_tv(true);
    n.set_can_back(false);
    n.set_page("home".into());
    n.set_section("home".into());
    let weak = ui.as_weak();
    ui.on_key(move |e| tv::main_key(&weak.unwrap(), &e.text));
    {
        use slint::platform::{Key, WindowEvent};
        let window = ui.window();
        window.set_size(slint::PhysicalSize::new(2880, 1620));
        window.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: 2.25 });
        window.dispatch_event(WindowEvent::Resized {
            size: slint::LogicalSize::new(1280., 720.),
        });
        window.dispatch_event(WindowEvent::WindowActiveChanged(true));
        let _ = window.take_snapshot().unwrap();
        spatial::first(window, ui.get_sidebar_width(), true);
        for key in [Key::DownArrow, Key::RightArrow] {
            let text = slint::SharedString::from(key);
            window.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
            window.dispatch_event(WindowEvent::KeyReleased { text });
            slint::platform::update_timers_and_animations();
            let _ = window.take_snapshot().unwrap();
        }
        save(window, "tv");
    }
    ui.hide().unwrap();
    let video = PlayerWindow::new().unwrap();
    video.show().unwrap();
    size(video.window(), 1440., 810.);
    video.global::<Theme>().set_reduce_motion(true);
    video.global::<ChoiceSearch>().on_filtered(crate::pages::filter_choices);
    let p = video.global::<Player>();
    p.on_time_text(|s| crate::play::format_time(f64::from(s)).into());
    p.set_title(titles[3].into());
    p.set_paused(true);
    p.set_position(2114.);
    p.set_position_text("35:14".into());
    p.set_duration(5880.);
    p.set_volume(72.);
    p.set_method("direct_play".into());
    p.set_method_summary("2160p · 24 Mbps".into());
    p.set_res("2160p".into());
    p.set_chapter("First contact".into());
    p.set_ticks(ModelRc::new(VecModel::from(vec![0.12, 0.32, 0.57, 0.73, 0.91])));
    p.set_subtitles(ModelRc::new(VecModel::from(
        [
            "English",
            "English · SDH",
            "French",
            "German",
            "Italian",
            "Japanese",
            "Korean",
            "Norwegian",
            "Polish",
            "Portuguese",
            "Spanish",
        ]
        .into_iter()
        .map(|s| Choice {
            label: s.into(),
            value: s.into(),
            selected: s == "English",
        })
        .collect::<Vec<_>>(),
    )));
    save(video.window(), "player");
    p.set_menu("subtitles".into());
    save(video.window(), "subtitles");
    p.set_menu("".into());
    p.set_method("".into());
    p.set_title("The Quiet Orchard".into());
    p.set_book(true);
    p.set_book_cover(art("poster-b1"));
    p.set_has_book_cover(true);
    p.set_book_authors("Ada Fenwick".into());
    p.set_book_narrators("Ellis Reed".into());
    p.set_book_total(14400.);
    p.set_book_at(4170.);
    p.set_book_current(3);
    p.set_book_parts(1);
    p.set_book_part(1);
    p.set_book_chapters(ModelRc::new(VecModel::from(
        [
            "The letter",
            "A house of glass",
            "Wild honey",
            "First frost",
            "The old road",
            "The beekeeper",
            "Windfall",
            "A visitor",
            "The river",
            "Night watch",
            "Harvest",
            "The last apple",
        ]
        .into_iter()
        .enumerate()
        .map(|(j, title)| BookMark {
            title: title.into(),
            start: j as f32 * 1200.,
        })
        .collect::<Vec<_>>(),
    )));
    p.set_book_list_open(true);
    save(video.window(), "audiobook");
    video.hide().unwrap();
}

/// The states with a status colour or a chosen look (requests, ratings, switches, filters, errors), in every theme.
#[test]
#[ignore = "renders pages in a separate process with a software platform"]
fn status_screens() {
    std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(render_status)
        .unwrap()
        .join()
        .unwrap();
}

fn render_status() {
    use slint::{ModelRc, VecModel};
    slint::platform::set_platform(Box::new(Preview)).unwrap();
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/status");
    std::fs::create_dir_all(&dir).unwrap();
    let ui = AppWindow::new().unwrap();
    ui.show().unwrap();
    ui.window().set_size(slint::PhysicalSize::new(1180, 800));
    ui.global::<Theme>().set_reduce_motion(true);
    let n = ui.global::<Nav>();
    n.set_signed_in(true);
    n.set_profile_name("Alex".into());
    let r = ui.global::<Requests>();
    r.set_status("ready".into());
    r.set_tab("mine".into());
    r.set_error("The server did not answer.".into());
    r.set_mine(ModelRc::new(VecModel::from(
        ["pending", "processing", "available", "declined", "cancelled"]
            .map(|state| Ask {
                id: state.into(),
                title: "Glass Garden".into(),
                details: "Film · 2017".into(),
                state: state.into(),
                can_cancel: state == "pending",
                ..Default::default()
            })
            .to_vec(),
    )));
    let b = ui.global::<Browse>();
    b.set_title("Movies".into());
    b.set_has_letters(true);
    b.set_has_filters(true);
    b.set_has_shuffle(true);
    b.set_has_sort(true);
    b.set_sort_label("Title".into());
    b.set_filters_open(true);
    b.set_active_filters(1);
    b.set_letter("G".into());
    b.set_filter_toggles(ModelRc::new(VecModel::from(
        [("Unwatched", true), ("4K", false), ("HDR", false)]
            .map(|(label, on)| FilterControl {
                label: label.into(),
                on,
                ..Default::default()
            })
            .to_vec(),
    )));
    let i = ui.global::<Item>();
    i.set_title("Northern Lights".into());
    i.set_facts("2016 · 1h 48m · Drama".into());
    i.set_content_rating("12".into());
    i.set_rating("7.9".into());
    i.set_stars(4);
    i.set_favorite(true);
    i.set_can_play(true);
    let seasons = |from: i32| {
        ModelRc::new(VecModel::from(
            (from..from + 3)
                .map(|s| Choice {
                    label: format!("Season {s}").into(),
                    selected: s == 1,
                    ..Default::default()
                })
                .collect::<Vec<_>>(),
        ))
    };
    i.set_seasons(seasons(1));
    pages::settings::preview_defaults(&ui);
    for id in crate::themes::IDS {
        crate::themes::apply(&ui.global::<Theme>(), id);
        for page in ["requests", "library-grid", "item", "settings"] {
            n.set_page(page.into());
            slint::platform::update_timers_and_animations();
            let _ = ui.window().take_snapshot().unwrap();
            let pixels = ui.window().take_snapshot().unwrap();
            image::save_buffer(
                dir.join(format!("{page}-{id}.png")),
                pixels.as_bytes(),
                pixels.width(),
                pixels.height(),
                image::ColorType::Rgba8,
            )
            .unwrap();
        }
    }
}

/// Everything drawn as the icon's line with its dot (start pages, season, timelines, volume, loading, rows), in the
/// sizes, themes and languages where it could break.
#[test]
#[ignore = "requires target/site-art generated by scripts/gen-mock-art.py"]
fn line_screens() {
    std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(render_lines)
        .unwrap()
        .join()
        .unwrap();
}

fn render_lines() {
    use slint::platform::WindowEvent;
    use slint::{Image, LogicalSize, ModelRc, VecModel};
    slint::platform::set_platform(Box::new(Preview)).unwrap();
    let target = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target");
    let dir = target.join("lines");
    std::fs::create_dir_all(&dir).unwrap();
    let art = |id: &str| Image::load_from_path(&target.join(format!("site-art/{id}.png"))).unwrap();
    let save = |win: &slint::Window, name: &str| {
        slint::platform::update_timers_and_animations();
        let _ = win.take_snapshot().unwrap();
        slint::platform::update_timers_and_animations();
        let pixels = win.take_snapshot().unwrap();
        image::save_buffer(
            dir.join(format!("{name}.png")),
            pixels.as_bytes(),
            pixels.width(),
            pixels.height(),
            image::ColorType::Rgba8,
        )
        .unwrap();
    };
    let size = |win: &slint::Window, width: f32, height: f32| win.set_size(LogicalSize::new(width, height));

    let ui = AppWindow::new().unwrap();
    ui.show().unwrap();
    let win = ui.window();
    let theme = ui.global::<Theme>();
    theme.set_reduce_motion(true);
    let nav = ui.global::<Nav>();
    let c = ui.global::<Connect>();
    c.set_loading(false);
    c.set_status("nuaro 4.0.0".into());
    let start = |suffix: &str| {
        nav.set_page("servers".into());
        save(win, &format!("welcome{suffix}"));
        nav.set_page("login".into());
        c.set_login_server("media.example.com".into());
        c.set_username("".into());
        save(win, &format!("login-empty{suffix}"));
        c.set_username("alex".into());
        c.set_login_busy(true);
        save(win, &format!("login-busy{suffix}"));
        c.set_login_busy(false);
        c.set_login_server("http://media-server.living-room.example.com:8096".into());
        c.set_error_code("unauthorized".into());
        c.set_password_change(true);
        save(win, &format!("login-error{suffix}"));
        c.set_error_code("".into());
        c.set_password_change(false);
        nav.set_page("add-server".into());
        c.set_url("http://media.example.com".into());
        save(win, &format!("add{suffix}"));
        c.set_probed(true);
        c.set_probe_version("1.9.0".into());
        c.set_probe_insecure(true);
        c.set_probe_untested(true);
        c.set_probe_known(true);
        save(win, &format!("add-found{suffix}"));
        c.set_probed(false);
    };
    size(win, 1440., 900.);
    start("");
    size(win, 960., 600.);
    start("-small");
    slint::select_bundled_translation("de").unwrap();
    theme.set_text_scale(1.15);
    theme.set_high_contrast(true);
    start("-de");
    slint::select_bundled_translation("en").unwrap();
    theme.set_text_scale(1.);
    theme.set_high_contrast(false);

    nav.set_signed_in(true);
    nav.set_profile_name("Alex".into());
    nav.set_page("item".into());
    let i = ui.global::<Item>();
    i.set_title("Ember Season".into());
    i.set_facts("2021 · 3 seasons · Drama".into());
    i.set_poster(art("poster-m6"));
    i.set_has_poster(true);
    i.set_backdrop(art("backdrop-m6"));
    i.set_can_play(true);
    i.set_seasons(ModelRc::new(VecModel::from(
        [1, 2, 3]
            .map(|n| Choice {
                label: format!("Season {n}").into(),
                selected: n == 2,
                ..Default::default()
            })
            .to_vec(),
    )));
    let season = |seen: usize, at: f32| {
        i.set_episodes(ModelRc::new(VecModel::from(
            [
                ("First Snow", "m6"),
                ("The Long Road", "m1"),
                ("Signal Fire", "m12"),
                ("The Long Way Down", "m7"),
                ("Whiteout", "m3"),
            ]
            .into_iter()
            .enumerate()
            .map(|(n, (title, still))| EpisodeRow {
                id: title.into(),
                title: format!("{}. {title}", n + 1).into(),
                meta: "51 min · 4 March 2021".into(),
                overview: "The rescue team reaches the valley two days late.".into(),
                image: art(&format!("backdrop-{still}")),
                has_image: true,
                progress: if n == seen { at } else { 0. },
                played: n < seen,
            })
            .collect::<Vec<_>>(),
        )));
        i.set_episode_here(if seen < 5 { seen as i32 } else { -1 });
    };
    size(win, 1280., 1180.);
    season(3, 0.42);
    save(win, "season");
    season(5, 0.);
    save(win, "season-done");
    season(2, 0.);
    for id in ["catppuccin-latte", "oled-black"] {
        crate::themes::apply(&theme, id);
        save(win, &format!("season-{id}"));
    }

    let h = ui.global::<HomePage>();
    nav.set_page("home".into());
    nav.set_section("home".into());
    h.set_sections(ModelRc::new(VecModel::from(
        ["Continue Watching", "Hidden Gems"]
            .map(|title| Section {
                id: title.into(),
                title: title.into(),
                link: true,
                wide: title.starts_with('C'),
                cards: ModelRc::new(VecModel::from(
                    (1..=9)
                        .map(|n| Card {
                            id: n.to_string().into(),
                            title: format!("Film {n}").into(),
                            image: art(&format!(
                                "{}-m{n}",
                                if title.starts_with('C') { "backdrop" } else { "poster" }
                            )),
                            has_image: true,
                            wide: title.starts_with('C'),
                            progress: if title.starts_with('C') { 0.4 } else { 0. },
                            ..Default::default()
                        })
                        .collect::<Vec<_>>(),
                )),
            })
            .to_vec(),
    )));
    for id in ["catppuccin-latte", crate::themes::IDS[0]] {
        crate::themes::apply(&theme, id);
        save(win, &format!("rows-{id}"));
    }
    let point = |x: f32, y: f32| {
        win.dispatch_event(WindowEvent::PointerMoved {
            position: slint::LogicalPosition::new(x, y),
        });
    };
    point(700., 250.);
    save(win, "rows-pointed");
    win.dispatch_event(WindowEvent::PointerExited);
    ui.global::<CardActions>().set_touch(true);
    save(win, "rows-touch");
    ui.hide().unwrap();

    let video = PlayerWindow::new().unwrap();
    video.show().unwrap();
    let win = video.window();
    let theme = video.global::<Theme>();
    theme.set_reduce_motion(true);
    let p = video.global::<Player>();
    p.on_time_text(|s| crate::play::format_time(f64::from(s)).into());
    p.set_title("Paper Satellites".into());
    p.set_paused(true);
    p.set_position(2114.);
    p.set_position_text("35:14".into());
    p.set_duration(5880.);
    p.set_volume(72.);
    p.set_ticks(ModelRc::new(VecModel::from(vec![0.12, 0.32, 0.57, 0.73, 0.91])));
    p.set_spans(ModelRc::new(VecModel::from(vec![Span { from: 0.3, to: 0.52 }])));
    p.set_launch_title("Paper Satellites".into());
    p.set_launch_subtitle("2018 · 1h 38m".into());
    p.set_launch_logo(art("logo-m4"));
    p.set_launch_poster(art("poster-m4"));
    p.set_launch_art(art("backdrop-m4"));
    p.set_has_launch_art(true);
    p.set_launch_at(2114. / 5880.);
    // The loading line has to be where the timeline will be.
    for (name, width, height) in [("", 1440., 810.), ("-narrow", 960., 540.), ("-mini", 480., 270.)] {
        size(win, width, height);
        p.set_mini(name == "-mini");
        save(win, &format!("player{name}"));
        p.set_launching(true);
        save(win, &format!("launch{name}"));
        p.set_launching(false);
    }
    p.set_mini(false);
    size(win, 1440., 810.);
    theme.set_high_contrast(true);
    save(win, "player-contrast");
    theme.set_high_contrast(false);
    p.set_book(true);
    p.set_title("The Quiet Orchard".into());
    p.set_book_cover(art("poster-b1"));
    p.set_has_book_cover(true);
    p.set_book_authors("Ada Fenwick".into());
    p.set_book_total(14400.);
    p.set_book_at(4170.);
    p.set_book_current(3);
    p.set_book_chapters(ModelRc::new(VecModel::from(
        (0..12)
            .map(|n| BookMark {
                title: format!("Chapter {}", n + 1).into(),
                start: n as f32 * 1200.,
            })
            .collect::<Vec<_>>(),
    )));
    p.set_book_list_open(true);
    save(win, "book");
    video.hide().unwrap();
}
