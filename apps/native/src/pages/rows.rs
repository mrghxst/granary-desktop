//! Pages of titled rows: Collections (own, shared, the server's by library) and For You (recommendation rows and the
//! profile's taste). Rows reuse the home page's cards; a collection is a card that opens its grid.
use crate::app::{ctx, error_detail, spawn_page};
use crate::nav::Route;
use crate::{AppWindow, Card, Rows, Section, TagLine};
use granary_silo_api::catalog::{CollectionsOverview, RecommendationRow};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::rc::Rc;

thread_local! {
    /// The view whose rows are on the page: read again, it keeps them until the answer.
    static SHOWN: RefCell<String> = RefCell::default();
}

fn begin(w: &AppWindow, kind: &str, view: &str) {
    let r = w.global::<Rows>();
    let view = format!("{} {kind} {view}", crate::app::session_id());
    if SHOWN.replace(view.clone()) == view && r.get_sections().row_count() > 0 {
        r.set_error("".into());
        return;
    }
    r.set_kind(kind.into());
    r.set_subtitle("".into());
    r.set_error("".into());
    r.set_tags(ModelRc::default());
    r.set_sections(ModelRc::default());
    r.set_loading(true);
}

fn failed(w: &AppWindow, e: &crate::silo::CommandError) {
    let r = w.global::<Rows>();
    r.set_loading(false);
    if !crate::app::reauth(e) && r.get_sections().row_count() == 0 {
        r.set_error(
            w.global::<crate::Errors>()
                .invoke_message(e.code.clone().into(), error_detail(e).into()),
        );
    }
}

/// A collection as a poster card. `play_id` carries the library of a server collection (empty for a personal one):
/// collections cannot be played, so the field is free.
fn collection_card(id: &str, title: &str, count: i64, library: &str, w: &AppWindow) -> Card {
    Card {
        id: id.into(),
        play_id: library.into(),
        kind: if library.is_empty() {
            "user_collection"
        } else {
            "library_collection"
        }
        .into(),
        title: title.into(),
        subtitle: w
            .global::<Rows>()
            .invoke_titles(count.clamp(0, i64::from(i32::MAX)) as i32),
        ..Card::default()
    }
}

fn row(id: &str, title: &str, link: bool, cards: Vec<Card>, refs: Vec<Option<String>>) -> Section {
    let m = Rc::new(VecModel::from(cards));
    crate::cards::fill(&m, refs);
    crate::cards::section(id, title, false, link, &m)
}

fn collection_rows(w: &AppWindow, o: CollectionsOverview) -> Vec<Section> {
    let r = w.global::<Rows>();
    let mut rows = Vec::new();
    for (title, list) in [(r.get_word_mine(), &o.mine), (r.get_word_shared(), &o.shared)] {
        if list.is_empty() {
            continue;
        }
        let (cards, refs) = list
            .iter()
            .map(|c| {
                let art = (!c.poster_url.is_empty()).then(|| c.poster_url.clone());
                (collection_card(&c.id, &c.name, c.item_count, "", w), art)
            })
            .unzip();
        rows.push(row("", &title, false, cards, refs));
    }
    for lib in o.server.iter().filter(|l| !l.collections.is_empty()) {
        let (cards, refs) = lib
            .collections
            .iter()
            .map(|c| {
                (
                    collection_card(&c.id, &c.title, c.item_count, &lib.library_id, w),
                    c.poster_url.clone(),
                )
            })
            .unzip();
        rows.push(row("", &lib.library_name, false, cards, refs));
    }
    rows
}

pub fn load_collections(w: &AppWindow) {
    begin(w, "collections", "");
    let server = ctx().server();
    spawn_page(
        crate::catalog::collections_overview(ctx().state(), server),
        |w, r| match r {
            Ok(o) => {
                let rows = collection_rows(w, o);
                let p = w.global::<Rows>();
                p.set_loading(false);
                p.set_sections(ModelRc::new(VecModel::from(rows)));
                crate::commands::app_ready();
            }
            Err(e) => failed(w, &e),
        },
    );
}

/// Rows built from the profile's own history; the others are the same for everyone.
const PERSONAL: [&str; 2] = ["cluster", "similar_users_liked"];

/// A row's section id: `kind` and `key` for its full page ("" when the server has none).
fn section_id(r: &RecommendationRow) -> String {
    match (&r.kind, &r.key) {
        (Some(k), Some(key)) => format!("{k}|{key}"),
        (Some(k), None) => k.clone(),
        _ => String::new(),
    }
}

pub fn load_recommendations(w: &AppWindow) {
    begin(w, "recommendations", "");
    let server = ctx().server();
    spawn_page(
        crate::catalog::recommendations_discover(ctx().state(), server.clone()),
        |w, r| match r {
            Ok(list) => {
                let p = w.global::<Rows>();
                p.set_loading(false);
                let personal = list.iter().any(|r| PERSONAL.contains(&r.row_type.as_str()));
                if !list.is_empty() {
                    p.set_subtitle(if personal {
                        p.get_word_personal()
                    } else {
                        p.get_word_default()
                    });
                }
                let rows: Vec<Section> = list
                    .iter()
                    .filter(|r| !r.items.is_empty())
                    .map(|r| {
                        let m = crate::cards::new_model(&r.items, false, "");
                        let id = section_id(r);
                        crate::cards::section(&id, &r.title, false, !id.is_empty(), &m)
                    })
                    .collect();
                p.set_sections(ModelRc::new(VecModel::from(rows)));
                crate::commands::app_ready();
            }
            Err(e) => failed(w, &e),
        },
    );
    // The taste summary is an extra: the page stands without it.
    spawn_page(crate::catalog::taste_profile(ctx().state(), server), |w, r| {
        let Ok(t) = r else { return };
        let p = w.global::<Rows>();
        let line = |label: SharedString, values: &[String]| TagLine {
            label,
            values: ModelRc::new(VecModel::from(
                values
                    .iter()
                    .map(|v| SharedString::from(v.as_str()))
                    .collect::<Vec<_>>(),
            )),
        };
        let lines: Vec<TagLine> = [
            line(p.get_word_genres(), &t.top_genres),
            line(p.get_word_directors(), &t.favorite_directors),
        ]
        .into_iter()
        .filter(|l| l.values.row_count() > 0)
        .collect();
        p.set_tags(ModelRc::new(VecModel::from(lines)));
    });
}

/// A library's Recommended view (its rows) or Collections view (its collections as one row).
pub fn load_library(w: &AppWindow, id: &str, tab: &str) {
    begin(w, "library", &format!("{id} {tab}"));
    let name = super::library::library(id).map(|l| l.name).unwrap_or_default();
    w.global::<Rows>().set_title(name.into());
    let server = ctx().server();
    if tab == "collections" {
        let library = id.to_owned();
        spawn_page(
            crate::catalog::library_collections(ctx().state(), server, id.to_owned()),
            move |w, r| match r {
                Ok(list) => {
                    let p = w.global::<Rows>();
                    p.set_loading(false);
                    let (cards, refs): (Vec<Card>, Vec<Option<String>>) = list
                        .iter()
                        .map(|c| {
                            (
                                collection_card(&c.id, &c.title, c.item_count, &library, w),
                                c.poster_url.clone(),
                            )
                        })
                        .unzip();
                    let rows = if cards.is_empty() {
                        Vec::new()
                    } else {
                        vec![row("", "", false, cards, refs)]
                    };
                    p.set_sections(ModelRc::new(VecModel::from(rows)));
                    crate::commands::app_ready();
                }
                Err(e) => failed(w, &e),
            },
        );
        return;
    }
    spawn_page(
        crate::catalog::library_sections(ctx().state(), server, id.to_owned()),
        |w, r| match r {
            Ok(list) => {
                let p = w.global::<Rows>();
                p.set_loading(false);
                let rows: Vec<Section> = list
                    .iter()
                    .filter(|s| !s.items.is_empty())
                    .map(|s| {
                        let wide = !super::home::surface(&s.section_type).is_empty();
                        let m = crate::cards::new_model(&s.items, wide, super::home::surface(&s.section_type));
                        crate::cards::section(&s.id, &s.title, wide, super::home::can_explore(s), &m)
                    })
                    .collect();
                p.set_sections(ModelRc::new(VecModel::from(rows)));
                crate::commands::app_ready();
            }
            Err(e) => failed(w, &e),
        },
    );
}

pub fn wire(w: &AppWindow) {
    let r = w.global::<Rows>();
    r.on_retry(crate::app::reload);
    r.on_explore(|s| {
        // A library's own row opens as that library's section list.
        if let Some(Route::Library { id, .. }) = crate::app::current() {
            if !s.id.is_empty() {
                crate::app::navigate(Route::Explore {
                    source: "section".into(),
                    id: s.id.to_string(),
                    library: id,
                    title: s.title.to_string(),
                });
            }
            return;
        }
        let (kind, key) = match s.id.split_once('|') {
            Some((k, key)) => (k.to_owned(), key.to_owned()),
            None => (s.id.to_string(), String::new()),
        };
        if !kind.is_empty() {
            crate::app::navigate(Route::RecommendationSection {
                kind,
                key,
                title: s.title.to_string(),
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rows_page_id_holds_kind_and_key() {
        let r = |kind: Option<&str>, key: Option<&str>| RecommendationRow {
            kind: kind.map(str::to_owned),
            key: key.map(str::to_owned),
            ..RecommendationRow::default()
        };
        assert_eq!(section_id(&r(Some("genre"), Some("Drama"))), "genre|Drama");
        assert_eq!(section_id(&r(Some("popular"), None)), "popular");
        assert_eq!(section_id(&r(None, None)), "");
    }
}
