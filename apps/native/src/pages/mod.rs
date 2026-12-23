//! Page controllers: each loads its page's data into the page's Slint global and handles its callbacks.
pub mod browse;
pub mod calendar;
pub mod connect;
pub mod home;
pub mod home_rows;
pub mod item;
pub mod library;
pub mod markers;
pub mod notifications;
pub mod reader;
pub mod requests;
pub mod rows;
pub mod settings;
pub mod shell;

use crate::app::ctx;
use crate::nav::Route;
use crate::{AppWindow, CardActions, Nav};
use slint::ComponentHandle;

/// Load the data of the page on screen.
pub fn load(w: &AppWindow, route: &Route) {
    if !matches!(route, Route::Reader { .. }) {
        reader::left();
    }
    w.global::<Nav>().set_library_tab(match route {
        Route::Library { tab, .. } if tab.is_empty() => "library".into(),
        Route::Library { tab, .. } => tab.as_str().into(),
        _ => "".into(),
    });
    match route {
        Route::Servers => {
            // A remembered server is not an active profile. Keep local pages independent.
            ctx().set_server("");
            shell::leave();
            connect::load_servers(w);
        }
        Route::AddServer => connect::load_add(w),
        Route::Login { server, revoked } => {
            shell::leave();
            connect::load_login(w, server, *revoked);
        }
        Route::Profiles { server, auto } => {
            crate::party::leave_active();
            connect::load_profiles(w, server, *auto);
        }
        Route::Home => home::load(w),
        Route::Item { id } => item::load(w, id),
        Route::Library { id, tab } if tab == "recommended" || tab == "collections" => rows::load_library(w, id, tab),
        Route::Explore { .. }
        | Route::List { .. }
        | Route::Search { .. }
        | Route::Library { .. }
        | Route::Person { .. }
        | Route::Collection { .. }
        | Route::BoxSet { .. }
        | Route::RecommendationSection { .. } => browse::load(w, route),
        Route::Collections => rows::load_collections(w),
        Route::Notifications => notifications::load(w),
        Route::Requests => requests::load(w),
        Route::Calendar => calendar::load(w),
        Route::WatchParty => crate::party::load(w),
        Route::Reader { id } => reader::load(w, id),
        Route::Settings => settings::load(w, false),
        Route::About => settings::load(w, true),
        Route::Recommendations => rows::load_recommendations(w),
    }
    title_zones(w);
}

/// Title-bar spans that are the UI's own controls (Back, search), so Windows does not treat them as the caption.
pub fn title_zones(w: &AppWindow) {
    let nav = w.global::<Nav>();
    let side = w.get_sidebar_width();
    let width = w.window().size().to_logical(w.window().scale_factor()).width;
    let mut zones = Vec::new();
    if nav.get_can_back() {
        // Back sits right of the sidebar, but never over the wordmark (shell.slint TitleBar).
        let x = side.max(100.0) + 12.0;
        zones.push((x - 4.0, x + 58.0));
    }
    if nav.get_signed_in() {
        let sw = 360f32.min(width - side - 3.0 * 46.0 - 120.0).max(0.0);
        let left = ((width - sw) / 2.0).max(side.max(100.0) + 78.0);
        zones.push((left, left + sw));
    }
    crate::window::set_title_zones(zones);
}

pub fn start(w: &AppWindow) {
    connect::start(w);
}

thread_local! {
    static SEARCH: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Another page was opened: a search still waiting for typing to pause must not pull the user back.
pub fn cancel_search() {
    SEARCH.with(|c| c.set(c.get() + 1));
}

fn search(q: String) {
    match crate::app::current() {
        Some(Route::Search { .. }) if !q.trim().is_empty() => {
            crate::app::amend(Route::Search { q });
            crate::app::reload();
        }
        Some(Route::Search { .. }) => crate::app::back(),
        _ if !q.trim().is_empty() => crate::app::navigate(Route::Search { q }),
        _ => {}
    }
}

/// Filter translated labels while preserving the server's values and order.
pub fn filter_choices(
    choices: slint::ModelRc<crate::Choice>,
    query: slint::SharedString,
) -> slint::ModelRc<crate::Choice> {
    use slint::Model;
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return choices;
    }
    let rows: Vec<_> = choices
        .iter()
        .filter(|c| c.label.to_lowercase().contains(&query))
        .collect();
    slint::ModelRc::new(slint::VecModel::from(rows))
}

/// Wire every page's callbacks once at startup.
pub fn wire(w: &AppWindow) {
    w.global::<crate::ChoiceSearch>().on_filtered(filter_choices);
    browse::wire(w);
    connect::wire(w);
    home::wire(w);
    home_rows::wire(w);
    item::wire(w);
    markers::wire(w);
    rows::wire(w);
    notifications::wire(w);
    requests::wire(w);
    crate::party::wire(w);
    reader::wire(w);
    calendar::wire(w);
    settings::wire(w);
    crate::tv::wire(w);

    let weak = w.as_weak();
    w.on_key(move |e| {
        if e.modifiers.alt
            && e.text.starts_with(char::from(slint::platform::Key::LeftArrow))
            && let Some(w) = weak.upgrade()
            && w.global::<Nav>().get_can_back()
        {
            crate::app::back();
            return true;
        }
        if e.text == "/"
            && !e.modifiers.control
            && !e.modifiers.alt
            && !e.modifiers.meta
            && let Some(w) = weak.upgrade()
            && w.global::<Nav>().get_signed_in()
        {
            w.invoke_focus_search();
            return true;
        }
        if !e.modifiers.control
            && !e.modifiers.alt
            && !e.modifiers.shift
            && !e.modifiers.meta
            && let Some(w) = weak.upgrade()
        {
            return crate::tv::main_key(&w, &e.text);
        }
        false
    });

    let nav = w.global::<Nav>();
    let shell = w.as_weak();
    nav.on_sidebar_changed(move || {
        if let Some(w) = shell.upgrade() {
            title_zones(&w);
        }
    });
    nav.on_back(crate::app::back);
    nav.on_retry_offline(|| {
        crate::app::set_offline(false);
        crate::app::reload();
    });
    nav.on_go(|id| {
        let route = match id.as_str() {
            "home" => Route::Home,
            "recommendations" => Route::Recommendations,
            "requests" => Route::Requests,
            "calendar" => Route::Calendar,
            "notifications" => Route::Notifications,
            "favorites" | "watchlist" | "history" => Route::List { source: id.to_string() },
            "watch-party" => Route::WatchParty,
            "collections" => Route::Collections,
            "settings" => Route::Settings,
            "about" => Route::About,
            "servers" => Route::Servers,
            "profiles" => Route::Profiles {
                server: ctx().server(),
                auto: false,
            },
            _ => return,
        };
        if matches!(route, Route::Home | Route::Servers | Route::Profiles { .. }) {
            crate::app::navigate_reset(route);
        } else {
            crate::app::navigate(route);
        }
    });
    nav.on_open_library_tab(|tab| {
        if let Some(Route::Library { id, .. }) = crate::app::current() {
            let tab = if tab == "library" {
                String::new()
            } else {
                tab.to_string()
            };
            library::remember_tab(&id, &tab);
            crate::app::navigate_replace(Route::Library { id, tab });
        }
    });
    nav.on_open_library(|id| {
        let tab = library::tab_for(&id);
        crate::app::navigate(Route::Library {
            id: id.to_string(),
            tab,
        });
    });
    nav.on_search(|q| {
        // Search once typing pauses (250 ms), as the WebView build did.
        let n = SEARCH.with(|c| {
            c.set(c.get() + 1);
            c.get()
        });
        slint::Timer::single_shot(std::time::Duration::from_millis(250), move || {
            if SEARCH.with(|c| c.get()) == n {
                search(q.to_string());
            }
        });
    });
    nav.on_install_update(|| {
        let app = ctx().app.clone();
        crate::app::spawn(crate::update::update_install(app, ctx().state()), |_, r| {
            if let Err(e) = r {
                crate::app::toast_error(&e);
            }
        });
    });
    nav.on_minimize(crate::window::minimize);
    nav.on_toggle_maximize(crate::window::toggle_maximize);
    nav.on_close(crate::window::close);

    let a = w.global::<CardActions>();
    a.on_open(|c| {
        let route = match c.kind.as_str() {
            // "Trailers and more" on a title page: YouTube trailers play natively (falling back to browser).
            "trailer" => {
                crate::player::play_trailer(c.id.to_string(), c.title.to_string());
                return;
            }
            "extra" => {
                crate::player::play(c.id.to_string(), false);
                return;
            }
            "person" => Route::Person { id: c.id.to_string() },
            // A collection card carries its library in `play_id` (pages/rows.rs).
            "user_collection" | "library_collection" => Route::Collection {
                id: c.id.to_string(),
                library: c.play_id.to_string(),
                title: c.title.to_string(),
            },
            _ => Route::Item { id: c.id.to_string() },
        };
        crate::app::navigate(route);
    });
    a.on_play(crate::player::play_card);
    let weak = w.as_weak();
    a.on_set_watched(move |c, on| {
        if let Some(w) = weak.upgrade() {
            item::mark_watched(&w, c.id.to_string(), on);
        }
    });
    a.on_dismiss(|c| {
        let Some(item) = crate::cards::item(&c.id) else { return };
        let Some(d) = crate::cards::dismissal(&item, &c.surface) else {
            return;
        };
        let server = ctx().server();
        let route = crate::app::current();
        crate::app::spawn(
            crate::catalog::home_dismiss(ctx().state(), server, d),
            move |_, r| match r {
                Ok(()) => {
                    home::forget_cache();
                    // Another page opened meanwhile (a book, settings) must not start over.
                    if crate::app::current() == route {
                        crate::app::reload();
                    }
                }
                Err(e) => crate::app::toast_error(&e),
            },
        );
    });
}

#[cfg(test)]
mod choice_tests {
    use super::*;
    use slint::Model;

    #[test]
    fn filtering_preserves_values_and_selection() {
        let options = slint::ModelRc::new(slint::VecModel::from(vec![
            crate::Choice {
                label: "Français".into(),
                value: "x9".into(),
                selected: true,
            },
            crate::Choice {
                label: "English".into(),
                ..Default::default()
            },
        ]));
        assert_eq!(filter_choices(options.clone(), "  ".into()).row_count(), 2);
        let matches = filter_choices(options, " ÇA ".into());
        assert_eq!(matches.row_count(), 1);
        let Some(choice) = matches.row_data(0) else {
            panic!("missing matching choice")
        };
        assert!(choice.selected);
        assert_eq!(choice.value.as_str(), "x9");
    }
}
