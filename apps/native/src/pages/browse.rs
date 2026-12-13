//! Poster grid pages: a row's full list ("explore all"), a library's grid with sort, filters, A–Z and shuffle,
//! favorites / watchlist / history, and search results. Pages of 60 load as the grid nears its end.
use crate::app::{ctx, error_detail, spawn_page};
use crate::catalog::{CatalogQueryArgs, FilterRule};
use crate::nav::Route;
use crate::{AppWindow, Browse, Choice, FilterControl, GridLine, Strings};
use granary_silo_api::catalog::{CatalogFilters, CatalogItem};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

const PAGE: i64 = 60;
const SORTS: [&str; 7] = [
    "title",
    "-added_at",
    "-release_date",
    "-year",
    "-rating",
    "runtime",
    "random",
];
const DECADES: [i64; 8] = [2020, 2010, 2000, 1990, 1980, 1970, 1960, 1950];
const RATINGS: [i64; 4] = [6, 7, 8, 9];
const ADDED: [i64; 3] = [7, 30, 90];

/// A library grid's filters (the WebView build's `Filters`, same rule shapes).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Filters {
    genre: Option<String>,
    decade: Option<i64>,
    content_rating: Option<String>,
    studio: Option<String>,
    network: Option<String>,
    language: Option<String>,
    country: Option<String>,
    /// "", "unwatched", "in_progress" or "watched".
    watch: String,
    four_k: bool,
    hdr: bool,
    dolby_vision: bool,
    min_rating: Option<i64>,
    added_days: Option<i64>,
}

impl Filters {
    fn rules(&self) -> Vec<FilterRule> {
        let mut rules = Vec::new();
        let mut is = |field: &str, value: serde_json::Value| {
            rules.push(FilterRule {
                field: field.into(),
                op: "is".into(),
                value,
            })
        };
        for (field, v) in [
            ("content_rating", &self.content_rating),
            ("studio", &self.studio),
            ("network", &self.network),
            ("original_language", &self.language),
            ("country", &self.country),
        ] {
            if let Some(v) = v {
                is(field, v.clone().into());
            }
        }
        match self.watch.as_str() {
            "watched" => is("watched", true.into()),
            "in_progress" => is("in_progress", true.into()),
            "unwatched" => {
                is("watched", false.into());
                is("in_progress", false.into());
            }
            _ => {}
        }
        if self.four_k {
            is("resolution", "2160p".into());
        }
        if self.hdr {
            is("hdr", true.into());
        }
        if self.dolby_vision {
            is("dolby_vision", true.into());
        }
        if let Some(n) = self.min_rating {
            rules.push(FilterRule {
                field: "rating_imdb".into(),
                op: "gte".into(),
                value: n.into(),
            });
        }
        if let Some(d) = self.added_days {
            rules.push(FilterRule {
                field: "added_at".into(),
                op: "in_last".into(),
                value: format!("{d}d").into(),
            });
        }
        rules
    }

    fn active(&self) -> usize {
        let opts = [
            self.genre.is_some(),
            self.decade.is_some(),
            self.content_rating.is_some(),
            self.studio.is_some(),
            self.network.is_some(),
            self.language.is_some(),
            self.country.is_some(),
            !self.watch.is_empty(),
            self.four_k,
            self.hdr,
            self.dolby_vision,
            self.min_rating.is_some(),
            self.added_days.is_some(),
        ];
        opts.iter().filter(|x| **x).count()
    }

    /// Apply one control's change; `value` "" clears it.
    fn set(&mut self, id: &str, value: &str) {
        let text = (!value.is_empty()).then(|| value.to_owned());
        let num = value.parse::<i64>().ok();
        let on = !value.is_empty();
        match id {
            "genre" => self.genre = text,
            "decade" => self.decade = num,
            "contentRating" => self.content_rating = text,
            "studio" => self.studio = text,
            "network" => self.network = text,
            "language" => self.language = text,
            "country" => self.country = text,
            "watch" => self.watch = value.to_owned(),
            "fourK" => self.four_k = on,
            "hdr" => self.hdr = on,
            "dolbyVision" => self.dolby_vision = on,
            "minRating" => self.min_rating = num,
            "addedDays" => self.added_days = num,
            _ => {}
        }
    }
}

#[derive(Default)]
struct Grid {
    query: CatalogQueryArgs,
    cursor: Option<String>,
    done: bool,
    busy: bool,
    items: Vec<CatalogItem>,
    columns: usize,
    lines: Option<Rc<VecModel<GridLine>>>,
    /// Library grid only.
    library: Option<String>,
    sort: String,
    letter: Option<String>,
    filters: Filters,
    facets: CatalogFilters,
}

/// A library's sort, letter and filters, kept while the app runs.
type Kept = (String, Option<String>, Filters);

thread_local! {
    static GRID: RefCell<Grid> = RefCell::new(Grid::default());
    /// Sort, letter and filters per library, so Back to a library finds them again.
    static KEPT: RefCell<HashMap<String, Kept>> = RefCell::new(HashMap::new());
}

fn label(w: &AppWindow, key: &str) -> SharedString {
    w.global::<Strings>().invoke_label(key.into())
}

fn choices(list: Vec<(String, SharedString)>, selected: &str) -> ModelRc<Choice> {
    ModelRc::new(VecModel::from(
        list.into_iter()
            .map(|(value, label)| Choice {
                selected: value == selected,
                value: value.into(),
                label,
            })
            .collect::<Vec<_>>(),
    ))
}

/// A select control over plain values, with "Any" first.
fn select(
    w: &AppWindow,
    id: &str,
    values: &[String],
    current: Option<&str>,
    show: impl Fn(&str) -> String,
) -> FilterControl {
    let any = (String::new(), label(w, "any"));
    let list = std::iter::once(any)
        .chain(values.iter().map(|v| (v.clone(), show(v).into())))
        .collect();
    FilterControl {
        id: id.into(),
        label: label(w, id),
        value_label: current.map(&show).unwrap_or_default().into(),
        toggle: false,
        on: false,
        choices: choices(list, current.unwrap_or("")),
    }
}

fn toggle(w: &AppWindow, id: &str, on: bool) -> FilterControl {
    FilterControl {
        id: id.into(),
        label: label(w, id),
        value_label: SharedString::new(),
        toggle: true,
        on,
        choices: ModelRc::default(),
    }
}

/// Show the library grid's header controls from the current state.
fn show_controls(w: &AppWindow, g: &Grid) {
    let b = w.global::<Browse>();
    let sorts = SORTS.iter().map(|s| (s.to_string(), label(w, s))).collect();
    b.set_sorts(choices(sorts, &g.sort));
    b.set_sort_label(label(w, &g.sort));
    b.set_letter(g.letter.clone().unwrap_or_default().into());
    let f = &g.filters;
    let strs = |v: &[i64]| v.iter().map(|n| n.to_string()).collect::<Vec<_>>();
    let watch: Vec<String> = ["unwatched", "in_progress", "watched"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let ww = w.as_weak();
    let watch_label = move |v: &str| {
        ww.upgrade()
            .map(|w| label(&w, &format!("watch:{v}")).to_string())
            .unwrap_or_default()
    };
    let ws = w.global::<Strings>();
    let controls = vec![
        select(
            w,
            "watch",
            &watch,
            (!f.watch.is_empty()).then_some(f.watch.as_str()),
            watch_label,
        ),
        toggle(w, "fourK", f.four_k),
        toggle(w, "hdr", f.hdr),
        toggle(w, "dolbyVision", f.dolby_vision),
        select(w, "genre", &g.facets.genres, f.genre.as_deref(), str::to_owned),
        select(
            w,
            "decade",
            &strs(&DECADES),
            f.decade.map(|d| d.to_string()).as_deref(),
            |v| ws.invoke_decade(v.parse().unwrap_or(0)).to_string(),
        ),
        select(
            w,
            "minRating",
            &strs(&RATINGS),
            f.min_rating.map(|d| d.to_string()).as_deref(),
            |v| ws.invoke_min_rating(v.parse().unwrap_or(0)).to_string(),
        ),
        select(
            w,
            "addedDays",
            &strs(&ADDED),
            f.added_days.map(|d| d.to_string()).as_deref(),
            |v| ws.invoke_added_within(v.parse().unwrap_or(0)).to_string(),
        ),
        select(
            w,
            "contentRating",
            &g.facets.content_ratings,
            f.content_rating.as_deref(),
            str::to_owned,
        ),
        select(
            w,
            "language",
            &g.facets.original_languages,
            f.language.as_deref(),
            str::to_owned,
        ),
        select(w, "country", &g.facets.countries, f.country.as_deref(), str::to_owned),
        select(w, "studio", &g.facets.studios, f.studio.as_deref(), str::to_owned),
        select(w, "network", &g.facets.networks, f.network.as_deref(), str::to_owned),
    ];
    // Facets the library has none of are left out.
    let controls: Vec<FilterControl> = controls
        .into_iter()
        .filter(|c| c.toggle || c.choices.row_count() > 1)
        .collect();
    b.set_filters(ModelRc::new(VecModel::from(controls)));
    b.set_active_filters(f.active() as i32);
}

/// Lay the loaded items out in lines of `columns` (UI thread).
fn layout(w: &AppWindow, g: &mut Grid, from: usize) {
    let cols = g.columns.max(1);
    let lines = g.lines.get_or_insert_with(|| Rc::new(VecModel::default())).clone();
    let first_line = from / cols;
    // Lines from the one holding `from` onwards are (re)built; earlier ones keep their cards and artwork.
    while lines.row_count() > first_line {
        lines.remove(lines.row_count() - 1);
    }
    for chunk in g.items[first_line * cols..].chunks(cols) {
        let m = crate::cards::new_model(chunk, false, "");
        lines.push(GridLine {
            cards: ModelRc::from(m),
        });
    }
    w.global::<Browse>().set_lines(ModelRc::from(lines));
}

fn fetch(w: &AppWindow) {
    let (query, first) = GRID.with(|g| {
        let mut g = g.borrow_mut();
        if g.busy || g.done {
            return (None, false);
        }
        g.busy = true;
        let mut q = g.query.clone();
        q.cursor = g.cursor.clone();
        q.limit = Some(PAGE);
        (Some(q), g.items.is_empty())
    });
    let Some(query) = query else { return };
    let b = w.global::<Browse>();
    if first {
        b.set_loading(true);
        b.set_error("".into());
    } else {
        b.set_loading_more(true);
    }
    let server = ctx().server();
    spawn_page(crate::catalog::catalog_browse(ctx().state(), server, query), |w, r| {
        let b = w.global::<Browse>();
        b.set_loading(false);
        b.set_loading_more(false);
        GRID.with(|g| {
            let mut g = g.borrow_mut();
            g.busy = false;
            match r {
                Ok(page) => {
                    let from = g.items.len();
                    g.cursor = page.page.and_then(|p| p.next_cursor);
                    g.done = g.cursor.is_none() || page.items.is_empty();
                    if g.items.is_empty() && page.total > 0 && g.library.is_some() {
                        b.set_subtitle(
                            w.global::<Strings>()
                                .invoke_items(page.total.clamp(0, i64::from(i32::MAX)) as i32),
                        );
                    }
                    g.items.extend(page.items);
                    layout(w, &mut g, from);
                }
                Err(e) => {
                    g.done = true;
                    if !crate::app::reauth(&e) {
                        b.set_error(
                            w.global::<crate::Errors>()
                                .invoke_message(e.code.clone().into(), error_detail(&e).into()),
                        );
                    }
                }
            }
        });
        crate::commands::app_ready();
    });
}

/// Start over with `query` (a new page, or a sort or filter change).
fn restart(w: &AppWindow, query: CatalogQueryArgs) {
    GRID.with(|g| {
        let mut g = g.borrow_mut();
        g.query = query;
        g.cursor = None;
        g.done = false;
        g.busy = false;
        g.items.clear();
        g.lines = None;
    });
    let b = w.global::<Browse>();
    b.set_lines(ModelRc::default());
    fetch(w);
}

fn library_query(g: &Grid) -> CatalogQueryArgs {
    let f = &g.filters;
    CatalogQueryArgs {
        library_id: g.library.clone(),
        sort: Some(g.sort.clone()),
        name_prefix: g.letter.clone(),
        genre: f.genre.clone(),
        year_min: f.decade,
        year_max: f.decade.map(|d| d + 9),
        rules: f.rules(),
        ..CatalogQueryArgs::default()
    }
}

fn keep(g: &Grid) {
    if let Some(lib) = &g.library {
        KEPT.with(|k| {
            k.borrow_mut()
                .insert(lib.clone(), (g.sort.clone(), g.letter.clone(), g.filters.clone()))
        });
    }
}

fn reset_header(w: &AppWindow, title: &str) {
    let b = w.global::<Browse>();
    b.set_title(title.into());
    b.set_subtitle("".into());
    b.set_error("".into());
    b.set_empty_text("".into());
    b.set_has_sort(false);
    b.set_has_filters(false);
    b.set_has_letters(false);
    b.set_has_shuffle(false);
    b.set_filters_open(false);
    b.set_active_filters(0);
    GRID.with(|g| {
        let mut g = g.borrow_mut();
        g.library = None;
        g.letter = None;
    });
}

pub fn load(w: &AppWindow, route: &Route) {
    let b = w.global::<Browse>();
    match route {
        Route::Explore {
            source,
            id,
            library,
            title,
        } => {
            reset_header(w, title);
            let query = CatalogQueryArgs {
                source: Some(source.clone()),
                section_id: (source == "section").then(|| id.clone()),
                scope: (source == "section").then(|| if library.is_empty() { "home" } else { "library" }.into()),
                collection_id: (source != "section").then(|| id.clone()),
                library_id: (!library.is_empty()).then(|| library.clone()),
                ..CatalogQueryArgs::default()
            };
            restart(w, query);
        }
        Route::List { source } => {
            reset_header(w, &label(w, source));
            b.set_empty_text(label(w, "emptyList"));
            restart(
                w,
                CatalogQueryArgs {
                    source: Some(source.clone()),
                    ..CatalogQueryArgs::default()
                },
            );
        }
        Route::Search { q } => {
            reset_header(w, q);
            b.set_title(q.as_str().into());
            b.set_empty_text(w.global::<Strings>().invoke_no_results(q.as_str().into()));
            restart(
                w,
                CatalogQueryArgs {
                    q: Some(q.clone()),
                    ..CatalogQueryArgs::default()
                },
            );
        }
        Route::Library { id, .. } => {
            let name = super::library::library(id).map(|l| l.name).unwrap_or_default();
            reset_header(w, &name);
            b.set_has_sort(true);
            b.set_has_filters(true);
            b.set_has_letters(true);
            b.set_has_shuffle(true);
            b.set_empty_text(label(w, "emptyLibrary"));
            let (sort, letter, filters) = KEPT
                .with(|k| k.borrow().get(id).cloned())
                .unwrap_or_else(|| ("title".into(), None, Filters::default()));
            b.set_filters_open(filters.active() > 0);
            let query = GRID.with(|g| {
                let mut g = g.borrow_mut();
                g.library = Some(id.clone());
                g.sort = sort;
                g.letter = letter;
                g.filters = filters;
                g.facets = CatalogFilters::default();
                show_controls(w, &g);
                library_query(&g)
            });
            restart(w, query);
            let server = ctx().server();
            spawn_page(
                crate::catalog::catalog_filters(ctx().state(), server, id.clone()),
                |w, r| {
                    if let Ok(facets) = r {
                        GRID.with(|g| {
                            let mut g = g.borrow_mut();
                            g.facets = facets;
                            show_controls(w, &g);
                        });
                    }
                },
            );
        }
        _ => {}
    }
}

/// A sort, letter or filter change on a library grid: keep it, show it, reload.
fn change(w: &AppWindow, f: impl FnOnce(&mut Grid)) {
    let query = GRID.with(|g| {
        let mut g = g.borrow_mut();
        g.library.as_ref()?;
        f(&mut g);
        keep(&g);
        show_controls(w, &g);
        Some(library_query(&g))
    });
    if let Some(q) = query {
        restart(w, q);
    }
}

pub fn wire(w: &AppWindow) {
    let b = w.global::<Browse>();
    let weak = w.as_weak();
    b.on_relayout(move |cols| {
        let Some(w) = weak.upgrade() else { return };
        GRID.with(|g| {
            let mut g = g.borrow_mut();
            let cols = cols.max(1) as usize;
            if g.columns != cols {
                g.columns = cols;
                g.lines = None;
                layout(&w, &mut g, 0);
            }
        });
    });
    let weak = w.as_weak();
    b.on_more(move || {
        if let Some(w) = weak.upgrade() {
            fetch(&w);
        }
    });
    b.on_retry(crate::app::reload);
    let weak = w.as_weak();
    b.on_sort(move |s| {
        if let Some(w) = weak.upgrade()
            && SORTS.contains(&s.as_str())
        {
            change(&w, |g| g.sort = s.to_string());
        }
    });
    let weak = w.as_weak();
    b.on_shuffle(move || {
        if let Some(w) = weak.upgrade() {
            change(&w, |g| g.sort = "random".into());
        }
    });
    let weak = w.as_weak();
    b.on_jump(move |l| {
        if let Some(w) = weak.upgrade() {
            change(&w, |g| g.letter = (!l.is_empty()).then(|| l.to_string()));
        }
    });
    let weak = w.as_weak();
    b.on_filter(move |id, v| {
        if let Some(w) = weak.upgrade() {
            change(&w, |g| g.filters.set(&id, &v));
        }
    });
    let weak = w.as_weak();
    b.on_clear_filters(move || {
        if let Some(w) = weak.upgrade() {
            change(&w, |g| g.filters = Filters::default());
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_build_the_web_apps_rules() {
        let mut f = Filters::default();
        f.set("watch", "unwatched");
        f.set("fourK", "1");
        f.set("minRating", "7");
        f.set("addedDays", "30");
        f.set("studio", "A24");
        let rules: Vec<(String, String, serde_json::Value)> =
            f.rules().into_iter().map(|r| (r.field, r.op, r.value)).collect();
        assert_eq!(
            rules,
            [
                ("studio".into(), "is".into(), "A24".into()),
                ("watched".into(), "is".into(), false.into()),
                ("in_progress".into(), "is".into(), false.into()),
                ("resolution".into(), "is".into(), "2160p".into()),
                ("rating_imdb".into(), "gte".into(), 7.into()),
                ("added_at".into(), "in_last".into(), "30d".into()),
            ]
        );
        assert_eq!(f.active(), 5);
        f.set("fourK", "");
        f.set("studio", "");
        assert_eq!(f.active(), 3);
    }
}
