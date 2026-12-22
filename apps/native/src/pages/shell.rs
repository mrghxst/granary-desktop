//! The signed-in frame: sidebar libraries, the unread badge and the server's live-update socket.
use crate::app::{ctx, on_ui, spawn_session};
use crate::{Nav, NavEntry};
use slint::ComponentHandle;
use slint::{Model, ModelRc, VecModel};

fn icon(kind: &str) -> slint::Image {
    let svg: &[u8] = match kind {
        "movie" | "movies" => include_bytes!("../../ui/icons/clapperboard.svg"),
        "show" | "shows" | "series" | "tv" => include_bytes!("../../ui/icons/tv.svg"),
        "audiobooks" | "audiobook" => include_bytes!("../../ui/icons/headphones.svg"),
        "ebooks" | "books" | "manga" => include_bytes!("../../ui/icons/book-open.svg"),
        _ => include_bytes!("../../ui/icons/folder.svg"),
    };
    slint::Image::load_from_svg_data(svg).unwrap_or_default()
}

/// Entering a server after a profile was chosen: libraries, unread count, live updates.
pub fn enter(server: &str) {
    ctx().set_server(server);
    crate::app::session_changed();
    crate::cards::forget_items();
    crate::party::profile_changed();
    super::home::forget_cache();
    super::home_rows::close();
    super::library::forget_tabs();
    super::browse::forget_kept();
    super::markers::forget_allowed();
    crate::app::set_offline(false);
    let id = server.to_owned();
    on_ui(|w| {
        let nav = w.global::<Nav>();
        nav.set_libraries(ModelRc::default());
        nav.set_unread(0);
        super::item::clear(w);
        super::notifications::forget(w);
        super::requests::forget(w);
    });
    refresh_libraries();
    refresh_unread();
    let app = ctx().app.clone();
    crate::shim::async_runtime::spawn(async move {
        if let Err(e) = crate::playback::events::events_connect(app, ctx().state(), ctx().state(), id).await {
            tracing::warn!(code = %e.code, "events socket not connected");
        }
    });
    profile_name();
}

fn profile_name() {
    let server = ctx().server();
    spawn_session(
        async move {
            let state = ctx().state::<crate::silo::SiloState>();
            let p = state.selected_profile(&server).await;
            let name = match p {
                Some(p) => {
                    let list = state.profiles(&server).await.unwrap_or_default();
                    list.into_iter().find(|x| x.id == p.id).map(|x| x.name)
                }
                None => None,
            };
            name.unwrap_or_default()
        },
        |w, name| w.global::<Nav>().set_profile_name(name.into()),
    );
}

pub fn refresh_libraries() {
    let server = ctx().server();
    let app = ctx().app.clone();
    spawn_session(
        crate::silo::libraries_list(app, ctx().state(), server),
        |w, r| match r {
            Ok(libs) => {
                apply_libraries(w, &libs);
            }
            Err(e) => {
                crate::app::reauth(&e);
            }
        },
    );
}

pub fn refresh_unread() {
    let server = ctx().server();
    if server.is_empty() {
        return;
    }
    spawn_session(crate::catalog::notifications_unread(ctx().state(), server), |w, r| {
        if let Ok(n) = r {
            w.global::<Nav>().set_unread(n.clamp(0, i64::from(i32::MAX)) as i32);
        }
    });
}

/// Leaving the server (server list, sign-out): no more live updates for it.
pub fn leave() {
    crate::party::leave_active();
    crate::app::session_changed();
    super::home::forget_cache();
    super::home_rows::close();
    super::library::forget_tabs();
    super::browse::forget_kept();
    super::markers::forget_allowed();
    crate::app::set_offline(false);
    crate::shim::async_runtime::spawn(async {
        let _ = crate::playback::events::events_disconnect(ctx().state()).await;
    });
}

pub(super) fn apply_libraries(w: &crate::AppWindow, libs: &[crate::silo::LibraryView]) {
    let rows: Vec<NavEntry> = libs
        .iter()
        .map(|l| NavEntry {
            id: l.id.clone().into(),
            label: l.name.clone().into(),
            icon: icon(&l.kind),
            badge: 0,
        })
        .collect();
    super::library::remember_libraries(libs);
    // Asked again with every Home load: an unchanged list stays, and with it the keyboard focus on an entry.
    let nav = w.global::<Nav>();
    let key = |e: &NavEntry| (e.id.clone(), e.label.clone());
    if !nav.get_libraries().iter().map(|e| key(&e)).eq(rows.iter().map(key)) {
        nav.set_libraries(ModelRc::new(VecModel::from(rows)));
    }
}
