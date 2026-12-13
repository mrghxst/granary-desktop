//! Home: the featured banner and the server's rows; a row title opens its full list ("explore all").
use crate::app::{ctx, spawn_page};
use crate::cards;
use crate::nav::Route;
use crate::{AppWindow, HomePage, Section};
use granary_silo_api::catalog::Section as ApiSection;
use slint::{ComponentHandle, ModelRc, VecModel};

/// Rows of what is being watched: wide cards, and their cards can be removed from the row.
pub fn surface(section_type: &str) -> &'static str {
    match section_type {
        "continue_watching" | "in_progress" => "continue_watching",
        "next_up" => "next_up",
        _ => "",
    }
}

fn is_wide(section_type: &str) -> bool {
    matches!(section_type, "continue_watching" | "next_up" | "in_progress")
}

/// A row with more than it shows has an "explore all" page (the web's `sectionShowsWholeList`).
pub fn has_more(s: &ApiSection) -> bool {
    s.has_more == Some(true) || s.total_count > s.items.len() as i64
}

pub fn load(w: &AppWindow) {
    let p = w.global::<HomePage>();
    p.set_loading(true);
    p.set_error("".into());
    let server = ctx().server();
    spawn_page(
        crate::catalog::home_sections(ctx().state(), server.clone()),
        move |w, r| {
            let p = w.global::<HomePage>();
            p.set_loading(false);
            let sections = match r {
                Ok(s) => s,
                Err(e) => {
                    if !crate::app::reauth(&e) {
                        p.set_error(
                            w.global::<crate::Errors>()
                                .invoke_message(e.code.clone().into(), crate::app::error_detail(&e).into()),
                        );
                    }
                    return;
                }
            };
            let sections: Vec<ApiSection> = sections.into_iter().filter(|s| !s.items.is_empty()).collect();
            // Artwork of what is being watched stays in the artwork cache longest (ADR-0010).
            let keep: Vec<String> = sections
                .iter()
                .filter(|s| !surface(&s.section_type).is_empty())
                .flat_map(|s| s.items.iter())
                .flat_map(|i| [&i.poster_url, &i.backdrop_url, &i.logo_url, &i.series_poster_url])
                .flatten()
                .cloned()
                .collect();
            if !keep.is_empty() {
                let app = ctx().app.clone();
                crate::shim::async_runtime::spawn(crate::catalog::artwork_keep(app, server.clone(), keep));
            }
            let featured = sections
                .iter()
                .find(|s| s.featured)
                .and_then(|s| s.items.first())
                .cloned();
            match &featured {
                Some(f) => {
                    let (card, _) = cards::card(f, false, "");
                    p.set_hero(card);
                    p.set_hero_overview(f.overview.clone().unwrap_or_default().into());
                    p.set_has_hero(true);
                    if let Some(b) = f.backdrop_url.clone() {
                        let scale = ctx().scale();
                        let (bw, bh) = ((1600.0 * scale) as u32, (900.0 * scale) as u32);
                        let app = ctx().app.clone();
                        let srv = server.clone();
                        spawn_page(
                            async move { crate::art::load(&app, &srv, &b, bw, bh).await },
                            |w, px| {
                                if let Some(px) = px {
                                    w.global::<HomePage>().set_hero_backdrop(slint::Image::from_rgba8(px));
                                }
                            },
                        );
                    }
                }
                None => p.set_has_hero(false),
            }
            let rows: Vec<Section> = sections
                .iter()
                .filter_map(|s| {
                    // The title in the banner is not shown again below it.
                    let items: Vec<_> = if s.featured {
                        s.items
                            .iter()
                            .filter(|i| Some(&i.content_id) != featured.as_ref().map(|f| &f.content_id))
                            .cloned()
                            .collect()
                    } else {
                        s.items.clone()
                    };
                    if items.is_empty() {
                        return None;
                    }
                    let wide = is_wide(&s.section_type);
                    let m = cards::new_model(&items, wide, surface(&s.section_type));
                    Some(cards::section(&s.id, &s.title, wide, has_more(s), &m))
                })
                .collect();
            p.set_sections(ModelRc::new(VecModel::from(rows)));
            crate::commands::app_ready();
        },
    );
}

pub fn wire(w: &AppWindow) {
    let p = w.global::<HomePage>();
    p.on_retry(crate::app::reload);
    p.on_explore(|s| {
        crate::app::navigate(Route::Explore {
            source: "section".into(),
            id: s.id.to_string(),
            library: String::new(),
            title: s.title.to_string(),
        });
    });
    p.on_near_end(|_| {});
    p.on_edit_rows(super::home_rows::open);
}
