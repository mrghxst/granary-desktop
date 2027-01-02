//! Home: the featured banner and the server's rows; a row title opens its full list ("explore all").
//! Keeps an in-memory stale-while-revalidate cache per server so returning Home draws immediately with no spinner
//! flicker while fresh rows load silently in the background.
use crate::app::{ctx, spawn_page};
use crate::cards;
use crate::nav::Route;
use crate::{AppWindow, HomePage, Section};
use granary_silo_api::catalog::Section as ApiSection;
use slint::{ComponentHandle, ModelRc, VecModel};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Mutex;

struct Shelf {
    cards: Rc<VecModel<crate::Card>>,
    pending: Vec<Option<String>>,
}
thread_local! {
    static SHELVES: RefCell<Vec<Shelf>> = const { RefCell::new(Vec::new()) };
}

// The HomePage global already owns the rendered models. Keep only the last response for comparison, and the scale its
// pictures were made for.
static CACHE: Mutex<Option<(String, f32, Vec<ApiSection>)>> = Mutex::new(None);

pub fn forget_cache() {
    *CACHE.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

fn remember(server: String, sections: Vec<ApiSection>) {
    *CACHE.lock().unwrap_or_else(|e| e.into_inner()) = Some((server, ctx().scale(), sections));
}

/// Restore failed requests only to the original shelf, for retry when it comes back into view.
pub(crate) fn retry_art(model: &Rc<VecModel<crate::Card>>, index: usize, reference: String) {
    SHELVES.with(|shelves| {
        if let Some(shelf) = shelves.borrow_mut().iter_mut().find(|s| Rc::ptr_eq(&s.cards, model))
            && let Some(slot) = shelf.pending.get_mut(index)
        {
            *slot = Some(reference);
        }
    });
}

fn request_art(row: usize, start: usize, count: usize) {
    SHELVES.with(|shelves| {
        let mut shelves = shelves.borrow_mut();
        let Some(shelf) = shelves.get_mut(row) else { return };
        let end = start.saturating_add(count).min(shelf.pending.len());
        if start >= end || !shelf.pending[start..end].iter().any(Option::is_some) {
            return;
        }
        let refs = shelf.pending[start..end].iter_mut().map(Option::take).collect();
        let cards = shelf.cards.clone();
        drop(shelves);
        crate::cards::fill_range(&cards, start, refs);
    });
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

/// Whether two answers show the same: the server signs every picture address anew, so those alone always differ.
fn same_sections(old: &[ApiSection], new: &[ApiSection]) -> bool {
    let plain = |sections: &[ApiSection]| {
        let mut sections = sections.to_vec();
        for i in sections.iter_mut().flat_map(|s| s.items.iter_mut()) {
            for url in [
                &mut i.poster_url,
                &mut i.backdrop_url,
                &mut i.logo_url,
                &mut i.series_poster_url,
            ]
            .into_iter()
            .flatten()
            {
                *url = crate::artcache::cache_key("", url);
            }
        }
        sections
    };
    old == new || plain(old) == plain(new)
}

/// The rows of the page with the cards each holds: the title in the banner is not shown again below it.
fn shelves(sections: &[ApiSection]) -> impl Iterator<Item = (&ApiSection, Vec<(crate::Card, Option<String>)>)> {
    let shown = || sections.iter().filter(|s| !s.items.is_empty());
    let featured = shown().find(|s| s.featured).and_then(|s| s.items.first());
    shown().filter_map(move |s| {
        let cards: Vec<_> = s
            .items
            .iter()
            .filter(|i| !s.featured || Some(&i.content_id) != featured.map(|f| &f.content_id))
            .map(|item| cards::card(item, is_wide(&s.section_type), surface(&s.section_type)))
            .collect();
        (!cards.is_empty()).then_some((s, cards))
    })
}

/// The same rows with addresses signed anew: pictures not asked for yet use those, the old ones expire.
fn renew_art(sections: &[ApiSection]) {
    SHELVES.with(|s| {
        for (shelf, (_, cards)) in s.borrow_mut().iter_mut().zip(shelves(sections)) {
            for (slot, (_, art)) in shelf.pending.iter_mut().zip(cards) {
                if slot.is_some() {
                    *slot = art;
                }
            }
        }
    });
}

/// Counts describe pagination, not whether a section can open as a grid.
pub fn can_explore(s: &ApiSection) -> bool {
    !s.id.trim().is_empty()
}

/// Load the banner's picture and title logo.
fn hero_pictures(server: &str, item: &granary_silo_api::catalog::CatalogItem) {
    let px = |n: f32| (n * ctx().scale()) as u32;
    for (url, w, h, logo) in [
        (&item.backdrop_url, px(1600.0), px(900.0), false),
        (&item.logo_url, px(416.0), px(104.0), true),
    ] {
        let Some(url) = url.clone() else { continue };
        let app = ctx().app.clone();
        let (srv, owner) = (server.to_owned(), server.to_owned());
        let hero_id = item.content_id.clone();
        crate::app::spawn(
            async move { crate::art::foreground(&app, &srv, &url, w, h).await },
            move |w, px| {
                let p = w.global::<HomePage>();
                if ctx().server() != owner || p.get_hero().id.as_str() != hero_id {
                    return;
                }
                if logo {
                    p.set_hero_logo_loading(false);
                }
                let Some(px) = px else { return };
                let image = slint::Image::from_rgba8(px);
                if logo {
                    p.set_hero_logo(image);
                } else {
                    p.set_hero_backdrop(image);
                }
            },
        );
    }
}

fn apply_sections(w: &AppWindow, server: &str, all: &[ApiSection]) {
    let p = w.global::<HomePage>();
    let sections: Vec<_> = all.iter().filter(|s| !s.items.is_empty()).collect();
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
            if p.get_hero().id != card.id || f.backdrop_url.is_none() {
                p.set_hero_backdrop(slint::Image::default());
            }
            if p.get_hero().id != card.id || f.logo_url.is_none() {
                p.set_hero_logo(slint::Image::default());
            }
            p.set_hero_logo_loading(f.logo_url.is_some() && p.get_hero_logo().size().width == 0);
            let series = f.series_title.as_deref().filter(|_| f.kind == "episode");
            p.set_hero_series(series.unwrap_or_default().into());
            p.set_hero_season(f.season_number.unwrap_or(0) as i32);
            p.set_hero_episode(f.episode_number.unwrap_or(0) as i32);
            p.set_hero(card);
            p.set_hero_overview(f.overview.clone().unwrap_or_default().into());
            p.set_has_hero(true);
            hero_pictures(server, f);
        }
        None => p.set_has_hero(false),
    }
    let mut kept = Vec::new();
    let rows: Vec<Section> = shelves(all)
        .map(|(s, cards)| {
            let (models, pending): (Vec<_>, Vec<_>) = cards.into_iter().unzip();
            let m = Rc::new(VecModel::from(models));
            cards::register(&m);
            kept.push(Shelf {
                cards: m.clone(),
                pending,
            });
            cards::section(&s.id, &s.title, is_wide(&s.section_type), can_explore(s), &m)
        })
        .collect();
    SHELVES.with(|s| s.replace(kept));
    p.set_sections(ModelRc::new(VecModel::from(rows)));
}

pub(crate) fn order_by_settings(sections: &mut [ApiSection], rows: &[granary_silo_api::catalog::HomeRowSetting]) {
    let positions: std::collections::HashMap<_, _> = rows.iter().map(|row| (row.id.as_str(), row.position)).collect();
    // Silo can inject shelves absent from the editor (e.g. Next Up). Leave their
    // slots intact, even if the feed contains only a partial set of configured rows.
    let mut slots = Vec::new();
    let mut configured = Vec::new();
    for (index, section) in sections.iter_mut().enumerate() {
        if let Some(&position) = positions.get(section.id.as_str()) {
            slots.push(index);
            configured.push((position, std::mem::take(section)));
        }
    }
    configured.sort_by_key(|(position, _)| *position);
    for (index, (_, section)) in slots.into_iter().zip(configured) {
        sections[index] = section;
    }
}

pub fn load(w: &AppWindow) {
    let p = w.global::<HomePage>();
    p.set_error("".into());
    let server = ctx().server();
    let had_cache = CACHE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .is_some_and(|(id, ..)| id == &server);
    p.set_loading(!had_cache);
    if !had_cache {
        p.set_sections(ModelRc::default());
        p.set_has_hero(false);
        p.set_hero_backdrop(slint::Image::default());
        p.set_hero_logo(slint::Image::default());
        SHELVES.with(|s| s.borrow_mut().clear());
    }
    spawn_page(
        crate::catalog::home_sections(ctx().state(), server.clone()),
        move |w, r| {
            let p = w.global::<HomePage>();
            p.set_loading(false);
            let sections = match r {
                Ok(s) => {
                    crate::app::set_offline(false);
                    // The sidebar's list can have failed at sign-in, or changed on the server since.
                    super::shell::refresh_libraries();
                    s
                }
                Err(e) => {
                    if matches!(e.code.as_str(), "network" | "offline" | "timeout" | "unreachable") {
                        crate::app::set_offline(true);
                    }
                    if crate::app::reauth(&e) {
                        return;
                    }
                    if !had_cache {
                        p.set_error(
                            w.global::<crate::Errors>()
                                .invoke_message(e.code.clone().into(), crate::app::error_detail(&e).into()),
                        );
                    }
                    crate::commands::app_ready();
                    return;
                }
            };
            let unchanged = had_cache
                && CACHE
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .as_ref()
                    .is_some_and(|(id, scale, old)| {
                        id == &server && *scale == ctx().scale() && same_sections(old, &sections)
                    });
            if unchanged {
                renew_art(&sections);
                let featured = sections.iter().find(|s| s.featured && !s.items.is_empty());
                // A banner picture that failed before gets another try.
                if let Some(s) = featured
                    && (p.get_hero_backdrop().size().width == 0
                        || (s.items[0].logo_url.is_some() && p.get_hero_logo().size().width == 0))
                {
                    hero_pictures(&server, &s.items[0]);
                }
            } else {
                apply_sections(w, &server, &sections);
                remember(server, sections);
            }
            crate::commands::app_ready();
        },
    );
}

pub fn wire(w: &AppWindow) {
    let p = w.global::<HomePage>();
    p.on_art_range(|row, start, count| request_art(row as usize, start as usize, count as usize));
    p.on_retry(crate::app::reload);
    p.on_explore(|s| {
        crate::app::navigate(Route::Explore {
            source: "section".into(),
            id: s.id.to_string(),
            library: String::new(),
            title: s.title.to_string(),
        });
    });
    p.on_edit_rows(super::home_rows::open);
}

#[cfg(test)]
mod explore_tests {
    use super::*;

    #[test]
    fn reset_follows_new_server_positions() {
        let mut sections = ["old", "new", "extra"].map(|id| ApiSection {
            id: id.into(),
            ..Default::default()
        });
        let rows = [("old", 2), ("new", 0)].map(|(id, position)| granary_silo_api::catalog::HomeRowSetting {
            id: id.into(),
            position,
            ..Default::default()
        });
        order_by_settings(&mut sections, &rows);
        assert_eq!(sections.map(|s| s.id), ["new", "old", "extra"]);
    }

    #[test]
    fn signatures_alone_do_not_rebuild_the_page() {
        let home = |sig: &str, watched: f64| {
            let items = ["a", "b"].map(|id| granary_silo_api::catalog::CatalogItem {
                content_id: id.into(),
                poster_url: Some(format!("/art/{id}?w=300&exp=1&sig={sig}")),
                rating_tmdb: Some(watched),
                ..Default::default()
            });
            [ApiSection {
                id: "row".into(),
                items: items.to_vec(),
                ..Default::default()
            }]
        };
        let old = home("one", 1.0);
        assert!(same_sections(&old, &home("two", 1.0)));
        assert!(!same_sections(&old, &home("two", 2.0)), "something shown changed");
        // The first picture was asked for already, the second gets the address that still works.
        SHELVES.with(|s| {
            s.replace(vec![Shelf {
                cards: Rc::default(),
                pending: vec![None, Some("/art/b?w=300&exp=1&sig=one".into())],
            }])
        });
        renew_art(&home("two", 1.0));
        SHELVES.with(|s| {
            assert_eq!(
                s.borrow()[0].pending,
                [None, Some("/art/b?w=300&exp=1&sig=two".to_owned())]
            );
        });
    }

    #[test]
    fn profile_order_preserves_silo_generated_slots() {
        let mut feed = ["next-up", "old", "latest-tv", "dynamic", "latest-movies"].map(|id| ApiSection {
            id: id.into(),
            ..Default::default()
        });
        let rows = [("old", 12), ("empty", 1), ("latest-movies", 0), ("latest-tv", 2)].map(|(id, position)| {
            granary_silo_api::catalog::HomeRowSetting {
                id: id.into(),
                position,
                ..Default::default()
            }
        });
        order_by_settings(&mut feed, &rows);
        assert_eq!(
            feed.map(|s| s.id),
            ["next-up", "latest-movies", "latest-tv", "dynamic", "old"]
        );
    }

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
