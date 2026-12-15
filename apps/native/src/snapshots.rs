//! Opt-in native layout review. Run this test alone with --ignored to write PNGs under target.
#![allow(clippy::unwrap_used)] // A failed render should fail the snapshot test.
use super::*;
use slint::ComponentHandle;
use slint::platform::{
    Platform, WindowAdapter,
    software_renderer::{MinimalSoftwareWindow, RepaintBufferType},
};
use std::rc::Rc;

struct Preview(Rc<MinimalSoftwareWindow>);
impl Platform for Preview {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.0.clone())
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
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Preview(window.clone()))).unwrap();
    let ui = AppWindow::new().unwrap();
    ui.global::<ChoiceSearch>().on_filtered(pages::filter_choices);
    let nav = ui.global::<Nav>();
    nav.set_signed_in(true);
    nav.set_profile_name("Alex".into());
    nav.set_server_name("Silo".into());
    nav.set_can_back(true);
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
        window.set_size(slint::PhysicalSize::new(width, height));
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
            nav.set_page(page.into());
            ui.global::<Rows>().set_kind(page.into());
            let prefs = ui.global::<Prefs>();
            let about = page == "about";
            prefs.set_title(if about { "About" } else { "Settings" }.into());
            prefs.set_groups(slint::ModelRc::new(slint::VecModel::from(vec![SettingGroup {
                title: if about { "Granary" } else { "General" }.into(),
                rows: slint::ModelRc::new(slint::VecModel::from(vec![Setting {
                    label: if about { "Version" } else { "Include beta versions" }.into(),
                    value: env!("CARGO_PKG_VERSION").into(),
                    kind: if about { "fact" } else { "toggle" }.into(),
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
                        cards: slint::ModelRc::new(slint::VecModel::from(cards.clone())),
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
    ui.hide().unwrap();
}
