//! Poster grid pages: a row's full list ("explore all"), a library's grid with sort, filters, A–Z and shuffle,
//! favorites / watchlist / history, and search results. Pages of 60 load as the grid nears its end.
use crate::app::{ctx, error_detail, spawn_page};
use crate::catalog::{CatalogQueryArgs, FilterRule};
use crate::nav::Route;
use crate::{AppWindow, Browse, Card, Choice, FilterControl, GridLine, Strings};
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
    revision: u64,
    anchor: Option<(String, usize)>,
    query: CatalogQueryArgs,
    cursor: Option<String>,
    done: bool,
    busy: bool,
    refresh_pending: bool,
    more_pending: bool,
    items: Vec<CatalogItem>,
    columns: usize,
    lines: Option<Rc<VecModel<GridLine>>>,
    /// Per line: its cards, and whether their artwork was asked for (`art`).
    rows: Vec<(Rc<VecModel<Card>>, bool)>,
    /// The first and last line on screen.
    view: (usize, usize),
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
    /// The picked type tab per search, list or person, for the same reason.
    static KEPT_KIND: RefCell<HashMap<String, String>> = RefCell::new(HashMap::new());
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
        on: false,
        choices: choices(list, current.unwrap_or("")),
    }
}

fn toggle(w: &AppWindow, id: &str, on: bool) -> FilterControl {
    FilterControl {
        id: id.into(),
        label: label(w, id),
        value_label: SharedString::new(),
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
    let toggles = vec![
        toggle(w, "fourK", f.four_k),
        toggle(w, "hdr", f.hdr),
        toggle(w, "dolbyVision", f.dolby_vision),
    ];
    let primary: Vec<FilterControl> = vec![
        select(
            w,
            "watch",
            &watch,
            (!f.watch.is_empty()).then_some(f.watch.as_str()),
            watch_label,
        ),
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
    ]
    .into_iter()
    .filter(|c| c.choices.row_count() > 1)
    .collect();
    let more: Vec<FilterControl> = vec![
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
    ]
    .into_iter()
    .filter(|c| c.choices.row_count() > 1)
    .collect();
    b.set_filter_toggles(ModelRc::new(VecModel::from(toggles)));
    b.set_filter_primary(ModelRc::new(VecModel::from(primary)));
    b.set_filter_more(ModelRc::new(VecModel::from(more)));
    b.set_active_filters(f.active() as i32);
}

/// Lines this close to the screen have their artwork loaded; lines further away than `ART_KEPT` give it back, so a
/// long scroll through a large library does not keep every poster in memory.
const ART_AHEAD: usize = 6;
const ART_KEPT: usize = 16;
/// Titles asked for at once when the loaded range is read again (the most the server allows).
const REFRESH_PAGE: i64 = 200;
// shortcut: a grid scrolled past this many titles gets live changes when it is opened again, not while it is on screen;
// read only the changed titles once the server's events name them.
const REFRESH_MAX: usize = 2000;

fn near(view: (usize, usize), line: usize, margin: usize) -> bool {
    line + margin >= view.0 && line <= view.1 + margin
}

/// Load the artwork of the lines near the screen, drop it from those far away (UI thread).
fn art(g: &mut Grid) {
    let Some(lines) = g.lines.clone() else { return };
    let cols = g.columns.max(1);
    for (i, (cards, asked)) in g.rows.iter_mut().enumerate() {
        if *asked && !near(g.view, i, ART_KEPT) {
            let bare = cards.iter().map(|c| Card {
                image: slint::Image::default(),
                has_image: false,
                ..c
            });
            // A new model: pictures still on their way to the old one have nowhere to go.
            *cards = Rc::new(VecModel::from_iter(bare));
            crate::cards::register(cards);
            lines.set_row_data(
                i,
                GridLine {
                    cards: ModelRc::from(cards.clone()),
                },
            );
            *asked = false;
        } else if !*asked && near(g.view, i, ART_AHEAD) {
            let refs = g.items[i * cols..].iter().zip(cards.iter());
            let refs = refs.map(|(item, card)| {
                if card.has_image {
                    None
                } else {
                    crate::cards::card(item, false, "").1
                }
            });
            crate::cards::fill(cards, refs.collect());
            *asked = true;
        }
    }
}

/// Lay the loaded items out in lines of `columns` (UI thread).
fn layout(w: &AppWindow, g: &mut Grid, from: usize, refresh_metadata: bool) {
    let cols = g.columns.max(1);
    let lines = g.lines.get_or_insert_with(|| Rc::new(VecModel::default())).clone();
    let first_line = from / cols;
    // A column change only re-groups existing cards. Keep their decoded GPU images.
    let previous: Vec<Card> = g
        .rows
        .iter()
        .skip(first_line)
        .flat_map(|(cards, _)| cards.iter())
        .collect();
    let mut previous = previous.into_iter();
    // Replace a full reflow atomically instead of notifying the list on each removal.
    let lines = if first_line == 0 {
        let fresh = Rc::new(VecModel::default());
        g.lines = Some(fresh.clone());
        fresh
    } else {
        lines
    };
    // Lines from the one holding `from` onwards are (re)built; earlier ones keep their cards and artwork.
    while lines.row_count() > first_line {
        lines.remove(lines.row_count() - 1);
    }
    g.rows.truncate(first_line);
    for chunk in g.items[first_line * cols..].chunks(cols) {
        let keep = near(g.view, g.rows.len(), ART_KEPT);
        let cards = chunk.iter().map(|item| {
            let old = previous.next().filter(|c| c.id.as_str() == item.content_id);
            let (image, has_image) = match &old {
                Some(c) if keep => (c.image.clone(), c.has_image),
                _ => Default::default(),
            };
            let card = match old {
                Some(c) if !refresh_metadata => c,
                _ => crate::cards::card(item, false, "").0,
            };
            Card {
                image,
                has_image,
                ..card
            }
        });
        let cards = Rc::new(VecModel::from_iter(cards));
        crate::cards::register(&cards);
        lines.push(GridLine {
            cards: ModelRc::from(cards.clone()),
        });
        g.rows.push((cards, false));
    }
    w.global::<Browse>().set_lines(ModelRc::from(lines));
    art(g);
}

/// Never page past the previously loaded range to find a moved or removed title.
pub fn anchor(id: &str) -> Option<(String, usize)> {
    GRID.with(|g| {
        let g = g.borrow();
        g.items
            .iter()
            .any(|item| item.content_id == id)
            .then(|| (id.to_owned(), g.items.len()))
    })
}

pub fn restore(anchor: Option<(String, usize)>) {
    GRID.with(|g| g.borrow_mut().anchor = anchor);
}

fn fetch(w: &AppWindow) {
    let (query, first) = GRID.with(|g| {
        let mut g = g.borrow_mut();
        if g.busy && !g.done {
            g.more_pending = true;
        }
        if g.busy || g.done {
            return (None, false);
        }
        g.busy = true;
        g.more_pending = false;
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
    let revision = GRID.with(|g| g.borrow().revision);
    spawn_page(
        crate::catalog::catalog_browse(ctx().state(), server, query),
        move |w, r| {
            if GRID.with(|g| g.borrow().revision != revision) {
                return;
            }
            let b = w.global::<Browse>();
            b.set_loading(false);
            b.set_loading_more(false);
            GRID.with(|g| {
                let mut g = g.borrow_mut();
                g.busy = false;
                match r {
                    Ok(page) => {
                        crate::app::set_offline(false);
                        let from = g.items.len();
                        let asked = g.cursor.take();
                        g.cursor = page.page.and_then(|p| p.next_cursor);
                        g.done = g.cursor.is_none() || g.cursor == asked || page.items.is_empty();
                        if g.items.is_empty() && g.library.is_some() {
                            b.set_subtitle(
                                w.global::<Strings>()
                                    .invoke_items(page.total.clamp(0, i64::from(i32::MAX)) as i32),
                            );
                        }
                        g.items.extend(page.items);
                        layout(w, &mut g, from, false);
                        if let Some((id, limit)) = g.anchor.take() {
                            if let Some(index) = g.items[from..].iter().position(|item| item.content_id == id) {
                                b.set_restore_index((from + index) as i32);
                            } else if !g.done && g.items.len() < limit {
                                g.anchor = Some((id, limit));
                            }
                        }
                    }
                    Err(e) => {
                        g.done = true;
                        if matches!(e.code.as_str(), "network" | "offline" | "timeout" | "unreachable") {
                            crate::app::set_offline(true);
                        }
                        if !crate::app::reauth(&e) {
                            b.set_error(
                                w.global::<crate::Errors>()
                                    .invoke_message(e.code.clone().into(), error_detail(&e).into()),
                            );
                        }
                    }
                }
            });
            if GRID.with(|g| g.borrow().anchor.is_some() && !g.borrow().done) {
                fetch(w);
            } else {
                crate::commands::app_ready();
                refresh_if_pending(w);
            }
        },
    );
}

/// Keep the virtual list mounted and replace the loaded range in one pass.
pub fn refresh() {
    let Some((mut query, revision, count)) = GRID.with(|g| {
        let mut g = g.borrow_mut();
        if g.items.len() > REFRESH_MAX {
            return None;
        }
        if g.busy {
            g.refresh_pending = true;
            return None;
        }
        g.busy = true;
        Some((g.query.clone(), g.revision, g.items.len()))
    }) else {
        return;
    };
    let server = ctx().server();
    query.cursor = None;
    query.limit = Some(REFRESH_PAGE);
    let page_gen = ctx().page_gen();
    spawn_page(
        async move {
            let mut items = Vec::with_capacity(count);
            loop {
                let page = crate::catalog::catalog_browse(ctx().state(), server.clone(), query.clone()).await?;
                let cursor = page.page.and_then(|p| p.next_cursor);
                let end = page.items.is_empty() || cursor.is_none() || cursor == query.cursor;
                items.extend(page.items);
                // The page was left: its result is dropped, so ask the server for no more.
                if end || items.len() >= count || ctx().page_gen() != page_gen {
                    return Ok::<_, crate::silo::CommandError>((items, cursor, end, page.total));
                }
                query.cursor = cursor;
            }
        },
        move |w, r| {
            if GRID.with(|g| g.borrow().revision != revision) {
                return;
            }
            GRID.with(|g| g.borrow_mut().busy = false);
            match r {
                Ok((items, cursor, end, total)) => GRID.with(|g| {
                    let mut g = g.borrow_mut();
                    g.cursor = cursor;
                    g.done = end;
                    g.items = items;
                    if g.library.is_some() {
                        w.global::<Browse>().set_subtitle(
                            w.global::<Strings>()
                                .invoke_items(total.clamp(0, i64::from(i32::MAX)) as i32),
                        );
                    }
                    w.global::<Browse>().set_error("".into());
                    layout(w, &mut g, 0, true);
                }),
                Err(e) => crate::app::toast_error(&e),
            }
            refresh_if_pending(w);
        },
    );
}

fn refresh_if_pending(w: &AppWindow) {
    if GRID.with(|g| {
        let mut g = g.borrow_mut();
        std::mem::take(&mut g.more_pending) && !g.done
    }) {
        fetch(w);
        return;
    }
    if GRID.with(|g| std::mem::take(&mut g.borrow_mut().refresh_pending)) {
        refresh();
    }
}

/// Start over with `query` (a new page, or a sort or filter change).
fn restart(w: &AppWindow, query: CatalogQueryArgs) {
    GRID.with(|g| {
        let mut g = g.borrow_mut();
        g.refresh_pending = false;
        g.more_pending = false;
        g.revision = g.revision.wrapping_add(1);
        g.query = query;
        g.cursor = None;
        g.done = false;
        g.busy = false;
        g.anchor = None;
        g.items.clear();
        g.lines = None;
        g.rows.clear();
        g.view = (0, 0);
    });
    let b = w.global::<Browse>();
    b.set_restore_index(-1);
    b.set_lines(ModelRc::default());
    b.set_loading_more(false);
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

/// Forget per-library sort/filter/letter state when switching servers or profiles.
pub fn forget_kept() {
    KEPT.with(|k| k.borrow_mut().clear());
    KEPT_KIND.with(|k| k.borrow_mut().clear());
}

fn kept_kind(route: &Route) -> String {
    KEPT_KIND
        .with(|k| k.borrow().get(&format!("{route:?}")).cloned())
        .unwrap_or_else(|| "all".into())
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
    b.set_loading_more(false);
    b.set_empty_text("".into());
    b.set_has_sort(false);
    b.set_has_filters(false);
    b.set_has_letters(false);
    b.set_has_shuffle(false);
    b.set_filters_open(false);
    b.set_active_filters(0);
    b.set_has_hero(false);
    b.set_has_hero_image(false);
    b.set_hero_image(slint::Image::default());
    b.set_hero_initials("".into());
    b.set_facts(ModelRc::default());
    b.set_hero_line("".into());
    b.set_about("".into());
    b.set_about_open(false);
    b.set_grid_title("".into());
    b.set_tabs(ModelRc::default());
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
            b.set_subtitle(label(w, &format!("about:{source}")));
            let kind = kept_kind(route);
            b.set_tabs(person_tabs(w, &kind));
            b.set_empty_text(label(w, &format!("empty:{source}")));
            restart(w, list_query(source, &kind));
        }
        Route::Search { q } => {
            reset_header(w, q);
            b.set_title(q.as_str().into());
            let kind = kept_kind(route);
            b.set_tabs(search_tabs(w, &kind));
            b.set_empty_text(w.global::<Strings>().invoke_no_results(q.as_str().into()));
            restart(w, search_query(q, &kind));
        }
        Route::Library { id, .. } => {
            let name = super::library::library(id).map(|l| l.name).unwrap_or_default();
            reset_header(w, &name);
            b.set_has_sort(true);
            b.set_has_filters(true);
            b.set_has_letters(true);
            b.set_has_shuffle(!super::library::library(id).is_some_and(|l| {
                matches!(
                    l.kind.as_str(),
                    "audiobooks" | "audiobook" | "ebooks" | "books" | "manga"
                )
            }));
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
        Route::Person { id } => person(w, id, &kept_kind(route)),
        Route::Collection { id, library, title } => collection(w, id, library, title),
        Route::BoxSet { id, library } => box_set(w, id, library),
        Route::RecommendationSection { kind, key, title } => recommendation(w, kind, key, title),
        _ => {}
    }
}

const KINDS: [&str; 3] = ["all", "movie", "series"];
const SEARCH_KINDS: [(&str, &str); 7] = [
    ("all", "video_with_episodes"),
    ("movie", "movie"),
    ("series", "series"),
    ("episode", "episode"),
    ("audiobook", "audiobook"),
    ("ebook", "ebook"),
    ("manga", "manga"),
];

/// A person's tabs with `kind` picked.
fn person_tabs(w: &AppWindow, kind: &str) -> ModelRc<Choice> {
    let list = KINDS
        .iter()
        .map(|k| (k.to_string(), label(w, &format!("kind:{k}"))))
        .collect();
    choices(list, kind)
}

/// Search type filter tabs (matches the WebView build's Search.tsx).
fn search_tabs(w: &AppWindow, kind: &str) -> ModelRc<Choice> {
    let list = SEARCH_KINDS
        .iter()
        .map(|(k, _)| ((*k).to_owned(), label(w, &format!("kind:{k}"))))
        .collect();
    choices(list, kind)
}

fn search_query(q: &str, kind: &str) -> CatalogQueryArgs {
    let item_type = SEARCH_KINDS
        .iter()
        .find(|(k, _)| *k == kind)
        .map_or("video_with_episodes", |(_, t)| *t);
    CatalogQueryArgs {
        q: Some(q.to_owned()),
        kind: Some(item_type.to_owned()),
        ..CatalogQueryArgs::default()
    }
}

/// Favorites, watchlist or history, in the list's own order, of one kind or all.
fn list_query(source: &str, kind: &str) -> CatalogQueryArgs {
    CatalogQueryArgs {
        source: Some(source.to_owned()),
        kind: (kind != "all").then(|| kind.to_owned()),
        ..CatalogQueryArgs::default()
    }
}

fn person_query(id: &str, kind: &str) -> CatalogQueryArgs {
    CatalogQueryArgs {
        source: Some("person".into()),
        person_id: Some(id.to_owned()),
        sort: Some("-release_date".into()),
        kind: (kind != "all").then(|| kind.to_owned()),
        ..CatalogQueryArgs::default()
    }
}

/// A person: photo, life facts and biography over their titles on this server.
fn person(w: &AppWindow, id: &str, kind: &str) {
    reset_header(w, "");
    let b = w.global::<Browse>();
    b.set_has_hero(true);
    b.set_grid_title(label(w, "filmography"));
    b.set_tabs(person_tabs(w, kind));
    b.set_empty_text(label(w, "emptyPerson"));
    restart(w, person_query(id, kind));
    let server = ctx().server();
    spawn_page(
        crate::catalog::person_get(ctx().state(), server, id.to_owned()),
        |w, r| {
            let p = match r {
                Ok(p) => p,
                Err(e) => return shown_error(w, &e),
            };
            let b = w.global::<Browse>();
            let s = w.global::<Strings>();
            b.set_title(p.name.as_str().into());
            b.set_hero_initials(initials(&p.name).into());
            let long = |d: &str| match crate::dates::civil(d) {
                Some((y, m, day)) => s.invoke_date(y, m, day),
                None => d.into(),
            };
            let mut facts: Vec<SharedString> = Vec::new();
            if let Some(d) = &p.birth_date {
                facts.push(s.invoke_born(long(d)));
            }
            if let Some(d) = &p.death_date {
                facts.push(s.invoke_died(long(d)));
            }
            if let Some(n) = p
                .birth_date
                .as_deref()
                .and_then(|b| crate::dates::age(b, p.death_date.as_deref(), crate::dates::today()))
            {
                facts.push(s.invoke_age(n));
            }
            if let Some(place) = p.birthplace.as_deref().filter(|x| !x.is_empty()) {
                facts.push(place.into());
            }
            b.set_facts(ModelRc::new(VecModel::from(facts)));
            b.set_about(p.bio.clone().unwrap_or_default().trim().into());
            hero_picture(p.photo_url, ctx().page_gen());
        },
    );
}

/// A personal collection (no library) or a library's: its name and titles in the collection's own order.
fn collection(w: &AppWindow, id: &str, library: &str, title: &str) {
    reset_header(w, title);
    let b = w.global::<Browse>();
    b.set_empty_text(label(w, "emptyCollection"));
    let personal = library.is_empty();
    restart(
        w,
        CatalogQueryArgs {
            source: Some(
                if personal {
                    "user_collection"
                } else {
                    "library_collection"
                }
                .into(),
            ),
            collection_id: Some(id.to_owned()),
            library_id: (!personal).then(|| library.to_owned()),
            ..CatalogQueryArgs::default()
        },
    );
    if personal {
        let server = ctx().server();
        spawn_page(
            crate::catalog::collection_get(ctx().state(), server, id.to_owned()),
            |w, r| {
                if let Ok(c) = r {
                    let b = w.global::<Browse>();
                    b.set_title(c.name.as_str().into());
                    b.set_subtitle(c.description.as_str().into());
                }
            },
        );
    }
}

/// A box set: poster, years, counts and overview over its films (all of them, in the server's order).
fn box_set(w: &AppWindow, id: &str, library: &str) {
    reset_header(w, "");
    whole(w);
    refresh_box(id, library);
}
pub fn refresh_box(id: &str, library: &str) {
    let server = ctx().server();
    spawn_page(
        crate::catalog::box_set_get(ctx().state(), server, library.to_owned(), id.to_owned()),
        |w, r| {
            let b = w.global::<Browse>();
            b.set_loading(false);
            let set = match r {
                Ok(s) => s,
                Err(e) => return shown_error(w, &e),
            };
            let s = w.global::<Strings>();
            b.set_has_hero(true);
            b.set_title(set.title.as_str().into());
            let years = match (set.first_year, set.last_year) {
                (Some(a), Some(z)) if a != z => format!("{a} – {z}"),
                (Some(a), _) => a.to_string(),
                _ => String::new(),
            };
            let count = set.movie_count.clamp(0, i64::from(i32::MAX)) as i32;
            let played = set.played_count.clamp(0, i64::from(i32::MAX)) as i32;
            let line: Vec<String> = [
                years,
                s.invoke_movies(count).to_string(),
                s.invoke_watched_of(played, count).to_string(),
            ]
            .into_iter()
            .filter(|x| !x.is_empty())
            .collect();
            b.set_hero_line(line.join(" · ").into());
            b.set_about(set.overview.clone().unwrap_or_default().trim().into());
            hero_picture(set.poster_url.clone(), ctx().page_gen());
            show_items(w, set.items);
        },
    );
}

/// A grid whose titles all arrive in one answer: nothing to page through.
fn whole(w: &AppWindow) {
    let b = w.global::<Browse>();
    b.set_loading(true);
    b.set_restore_index(-1);
    b.set_lines(ModelRc::default());
    GRID.with(|g| {
        let mut g = g.borrow_mut();
        g.query = CatalogQueryArgs::default();
        g.anchor = None;
        g.items.clear();
        g.lines = None;
        g.rows.clear();
        g.view = (0, 0);
        g.cursor = None;
        g.done = true;
        g.busy = false;
    });
}

fn show_items(w: &AppWindow, items: Vec<CatalogItem>) {
    w.global::<Browse>().set_error("".into());
    GRID.with(|g| {
        let mut g = g.borrow_mut();
        g.items = items;
        layout(w, &mut g, 0, true);
    });
    crate::commands::app_ready();
}

/// One For You row in full.
fn recommendation(w: &AppWindow, kind: &str, key: &str, title: &str) {
    reset_header(w, title);
    whole(w);
    refresh_recommendation(kind, key);
}
pub fn refresh_recommendation(kind: &str, key: &str) {
    let server = ctx().server();
    let key = (!key.is_empty()).then(|| key.to_owned());
    spawn_page(
        crate::catalog::recommendations_section(ctx().state(), server, kind.to_owned(), key),
        |w, r| {
            let b = w.global::<Browse>();
            b.set_loading(false);
            match r {
                Ok(row) => {
                    if !row.title.is_empty() {
                        b.set_title(row.title.as_str().into());
                    }
                    let n = row.items.len().min(i32::MAX as usize) as i32;
                    if n > 0 {
                        b.set_subtitle(w.global::<crate::Rows>().invoke_titles(n));
                    }
                    show_items(w, row.items);
                }
                Err(e) => shown_error(w, &e),
            }
        },
    );
}

fn shown_error(w: &AppWindow, e: &crate::silo::CommandError) {
    if !crate::app::reauth(e) {
        w.global::<Browse>().set_error(
            w.global::<crate::Errors>()
                .invoke_message(e.code.clone().into(), error_detail(e).into()),
        );
    }
}

/// The header's portrait picture, if the page is still the one that asked.
fn hero_picture(reference: Option<String>, generation: u64) {
    let Some(reference) = reference.filter(|r| !r.is_empty()) else {
        return;
    };
    let scale = ctx().scale();
    let (pw, ph) = ((150.0 * scale) as u32, (225.0 * scale) as u32);
    let server = ctx().server();
    let app = ctx().app.clone();
    crate::shim::async_runtime::spawn(async move {
        let Some(px) = crate::art::load(&app, &server, &reference, pw, ph).await else {
            return;
        };
        crate::app::on_ui(move |w| {
            if ctx().page_gen() == generation {
                let b = w.global::<Browse>();
                b.set_hero_image(slint::Image::from_rgba8(px));
                b.set_has_hero_image(true);
            }
        });
    });
}

/// Up to two initials of a name ("Ada Brook" → "AB").
pub(super) fn initials(name: &str) -> String {
    name.split_whitespace()
        .filter_map(|w| w.chars().next())
        .take(2)
        .collect()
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
                layout(&w, &mut g, 0, false);
            }
        });
    });
    b.on_visible(|first, last| {
        GRID.with(|g| {
            let mut g = g.borrow_mut();
            let view = (first.max(0) as usize, last.max(first).max(0) as usize);
            if g.view != view {
                g.view = view;
                art(&mut g);
            }
        });
    });
    let weak = w.as_weak();
    b.on_more(move || {
        if let Some(w) = weak.upgrade() {
            fetch(&w);
        }
    });
    let weak = w.as_weak();
    b.on_retry(move || {
        if let Some(w) = weak.upgrade() {
            if GRID.with(|g| {
                let mut g = g.borrow_mut();
                if g.items.is_empty() || g.cursor.is_none() {
                    false
                } else {
                    g.done = false;
                    true
                }
            }) {
                w.global::<Browse>().set_error("".into());
                fetch(&w);
            } else {
                crate::app::reload();
            }
        }
    });
    let weak = w.as_weak();
    b.on_sort(move |s| {
        if let Some(w) = weak.upgrade()
            && SORTS.contains(&s.as_str())
        {
            change(&w, |g| g.sort = s.to_string());
        }
    });
    b.on_shuffle(|| {
        if let Some(library) = GRID.with(|g| g.borrow().library.clone()) {
            crate::player::shuffle_library(library);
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
    b.on_tab(move |kind| {
        let Some(w) = weak.upgrade() else { return };
        if let Some(route) = crate::app::current() {
            KEPT_KIND.with(|k| k.borrow_mut().insert(format!("{route:?}"), kind.to_string()));
        }
        let (person, source, q_text) = GRID.with(|g| {
            let q = &g.borrow().query;
            (q.person_id.clone(), q.source.clone().unwrap_or_default(), q.q.clone())
        });
        if let Some(q_text) = q_text
            && SEARCH_KINDS.iter().any(|(k, _)| *k == kind.as_str())
        {
            w.global::<Browse>().set_tabs(search_tabs(&w, &kind));
            restart(&w, search_query(&q_text, &kind));
            return;
        }
        if !KINDS.contains(&kind.as_str()) {
            return;
        }
        let query = match person {
            Some(id) => person_query(&id, &kind),
            None if ["favorites", "watchlist", "history"].contains(&source.as_str()) => list_query(&source, &kind),
            None => return,
        };
        w.global::<Browse>().set_tabs(person_tabs(&w, &kind));
        restart(&w, query);
    });
    let weak = w.as_weak();
    b.on_clear_filters(move || {
        if let Some(w) = weak.upgrade() {
            change(&w, |g| g.filters = Filters::default());
        }
    });
}

#[cfg(test)]
#[allow(clippy::unwrap_used)] // test code
mod tests {
    use super::*;

    #[test]
    fn artwork_far_off_screen_is_given_back() {
        let picture = Card {
            id: "1".into(),
            has_image: true,
            ..Card::default()
        };
        let row = || Rc::new(VecModel::from(vec![picture.clone()]));
        let mut g = Grid {
            rows: (0..100).map(|_| (row(), true)).collect(),
            view: (40, 44),
            columns: 1,
            ..Grid::default()
        };
        g.lines = Some(Rc::new(VecModel::from_iter(g.rows.iter().map(|(c, _)| GridLine {
            cards: ModelRc::from(c.clone()),
        }))));
        art(&mut g);
        let lines = g.lines.unwrap();
        let shown: Vec<usize> = (0..100)
            .filter(|i| lines.row_data(*i).unwrap().cards.row_data(0).unwrap().has_image)
            .collect();
        assert_eq!(shown, (40 - ART_KEPT..=44 + ART_KEPT).collect::<Vec<_>>());
        assert!(
            g.rows
                .iter()
                .enumerate()
                .all(|(i, (_, asked))| *asked == shown.contains(&i))
        );
    }

    #[test]
    fn initials_take_two_words() {
        assert_eq!(initials("Ada  Brook Lee"), "AB");
    }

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
