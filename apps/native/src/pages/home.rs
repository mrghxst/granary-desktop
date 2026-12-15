//! Home: the featured banner and the server's rows; a row title opens its full list ("explore all").
//! Keeps an in-memory stale-while-revalidate cache per server so returning Home draws immediately with no spinner
//! flicker while fresh rows load silently in the background.
use crate::app::{ctx, spawn_page};
use crate::cards;
use crate::nav::Route;
use crate::{AppWindow, HomePage, Section};
use granary_silo_api::catalog::Section as ApiSection;
use slint::{ComponentHandle, ModelRc, VecModel};
use std::collections::HashMap;
use std::sync::Mutex;

static CACHE: Mutex<Option<HashMap<String, Vec<ApiSection>>>> = Mutex::new(None);

/// Forget cached home rows (server/profile change or card dismissal).
pub fn forget_cache() {
    if let Ok(mut c) = CACHE.lock()
        && let Some(m) = c.as_mut()
    {
        m.clear();
    }
}

fn cached(server: &str) -> Option<Vec<ApiSection>> {
    CACHE
        .lock()
        .ok()
        .and_then(|c| c.as_ref().and_then(|m| m.get(server).cloned()))
}

fn store(server: &str, sections: &[ApiSection]) {
    if let Ok(mut c) = CACHE.lock() {
        c.get_or_insert_with(HashMap::new)
            .insert(server.to_owned(), sections.to_vec());
    }
}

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

/// Counts describe pagination, not whether a section can open as a grid.
pub fn can_explore(s: &ApiSection) -> bool {
    !s.id.trim().is_empty()
}

fn apply_sections(w: &AppWindow, server: &str, sections: Vec<ApiSection>) {
    let p = w.global::<HomePage>();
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
        let srv = server.to_owned();
        crate::shim::async_runtime::spawn(crate::catalog::artwork_keep(app, srv, keep));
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
                let srv = server.to_owned();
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
            Some(cards::section(&s.id, &s.title, wide, can_explore(s), &m))
        })
        .collect();
    p.set_sections(ModelRc::new(VecModel::from(rows)));
}

pub fn load(w: &AppWindow) {
    let p = w.global::<HomePage>();
    p.set_error("".into());
    let server = ctx().server();
    let had_cache = if let Some(prev) = cached(&server) {
        p.set_loading(false);
        apply_sections(w, &server, prev);
        true
    } else {
        p.set_loading(true);
        false
    };
    spawn_page(
        crate::catalog::home_sections(ctx().state(), server.clone()),
        move |w, r| {
            let p = w.global::<HomePage>();
            p.set_loading(false);
            let sections = match r {
                Ok(s) => {
                    crate::app::set_offline(false);
                    s
                }
                Err(e) => {
                    if matches!(e.code.as_str(), "network" | "offline" | "timeout") {
                        crate::app::set_offline(true);
                    }
                    if !had_cache && !crate::app::reauth(&e) {
                        p.set_error(
                            w.global::<crate::Errors>()
                                .invoke_message(e.code.clone().into(), crate::app::error_detail(&e).into()),
                        );
                    }
                    return;
                }
            };
            let unchanged = had_cache && cached(&server).as_ref() == Some(&sections);
            store(&server, &sections);
            if !unchanged {
                apply_sections(w, &server, sections);
            }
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

#[cfg(test)]
mod explore_tests {
    use super::*;

    #[test]
    fn section_links_do_not_require_another_page() {
        let mut section = ApiSection::default();
        assert!(!can_explore(&section));
        section.id = "hidden-gems".into();
        assert!(can_explore(&section));
        section.has_more = Some(false);
        assert!(can_explore(&section));
    }
}
