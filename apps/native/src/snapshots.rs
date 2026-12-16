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

fn render() {
    slint::platform::set_platform(Box::new(Preview)).unwrap();
    let ui = AppWindow::new().unwrap();
    ui.global::<ChoiceSearch>().on_filtered(pages::filter_choices);
    let nav = ui.global::<Nav>();
    nav.set_signed_in(true);
    nav.set_profile_name("Alex".into());
    nav.set_server_name("Silo".into());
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
    for (width, height) in [(960, 600), (1440, 900)] {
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
            ui.global::<Rows>().set_kind(page.into());
            let prefs = ui.global::<Prefs>();
            let about = page == "about";
            prefs.set_about(about);
            prefs.set_title(if about { "About" } else { "Settings" }.into());
            prefs.set_groups(slint::ModelRc::new(slint::VecModel::from(vec![SettingGroup {
                title: if about { "Granary" } else { "General" }.into(),
                rows: slint::ModelRc::new(slint::VecModel::from(vec![Setting {
                    label: if about { "Version" } else { "Update channel" }.into(),
                    value: env!("CARGO_PKG_VERSION").into(),
                    kind: if about { "fact" } else { "choice" }.into(),
                    shown: "Beta".into(),
                    hint: if about { "" } else { "Stable offers regular releases. Beta also includes pre-releases. Switching channels never downgrades Granary." }.into(),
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
            nav.set_library_tab(if page == "library-grid" { "library" } else { "" }.into());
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
    nav.set_signed_in(false);
    ui.window().set_size(slint::PhysicalSize::new(960, 600));
    ui.global::<Connect>().set_loading(false);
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
    nav.set_page("library-grid".into());
    ui.global::<Theme>().set_true_black(true);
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
    player.set_position(1665.);
    player.set_duration(7320.);
    player.set_position_text("27:45".into());
    player.set_remaining_text("−1:34:15".into());
    player.set_volume(64.);
    player.set_title("A day in the mountains".into());
    player.set_chapter("The ascent".into());
    player.set_has_next(true);
    player.set_has_previous(true);
    player.set_ticks(slint::ModelRc::new(slint::VecModel::from(vec![0.12, 0.35, 0.56, 0.82])));
    video.show().unwrap();
    video.window().set_size(slint::PhysicalSize::new(960, 540));
    video.global::<Theme>().set_reduce_motion(true);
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
    for width in [960, 1440] {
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
    for width in [960, 1440] {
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
    video.hide().unwrap();
}
