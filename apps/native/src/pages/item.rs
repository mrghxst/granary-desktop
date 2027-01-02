//! A title's page (the WebView build's `routes/Item.tsx`): hero, play with track choices, the user's flags, a
//! series' episodes, cast, box set and similar titles.
use crate::app::{ctx, on_ui, spawn_page, toast_error};
use crate::cards;
use crate::nav::Route;
use crate::play::{self, track_label};
use crate::{AppWindow, BookChapter, Choice, EpisodeRow, Fact, Item, ItemText, Person};
use granary_silo_api::api::UserFlag;
use granary_silo_api::catalog::{CatalogItemDetail, Episode, FileVersion, WatchDetail};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::rc::Rc;

/// What the page shows, for the track menus and optimistic flags.
#[derive(Default)]
struct Page {
    generation: u64,
    detail: Option<CatalogItemDetail>,
    watch: Option<WatchDetail>,
    choice: Option<play::Choice>,
    quality: Option<String>,
    default_quality: String,
    series: Option<String>,
    season: Option<i64>,
    cast: Option<Rc<VecModel<Person>>>,
    episodes: Option<Rc<VecModel<EpisodeRow>>>,
    /// The box set's id and library, for its own page.
    box_set: Option<(String, String)>,
    /// Rows still loading. Their answers are dropped when the page is left, so the next visit starts them again.
    waiting: u8,
}

thread_local! {
    static PAGE: RefCell<Page> = RefCell::new(Page::default());
}

/// Only borrow the displayed artwork for the title (or one of its episodes or extras).
pub fn launch_title(id: &str, trailer: bool) -> Option<crate::player::LaunchTitle> {
    PAGE.with(|pg| {
        let pg = pg.borrow();
        let d = pg.detail.as_ref()?;
        let matches = if trailer {
            d.videos.iter().any(|v| v.site_key == id)
        } else {
            d.content_id == id
                || d.play_content_id.as_deref() == Some(id)
                || d.extras.iter().any(|x| x.content_id == id)
                || pg
                    .episodes
                    .as_ref()
                    .is_some_and(|rows| rows.iter().any(|row| row.id == id))
        };
        (matches && pg.generation == ctx().page_gen()).then(|| crate::player::LaunchTitle {
            title: d.title.clone(),
            poster: d.poster_url.clone(),
            backdrop: d.backdrop_url.clone(),
            logo: d.logo_url.clone(),
        })
    })
}

const PLAYABLE: &[&str] = &["movie", "episode", "audiobook"];
const WRITER_JOBS: &[&str] = &[
    "Screenplay",
    "Writer",
    "Story",
    "Novel",
    "Teleplay",
    "Author",
    "Characters",
];

pub fn load(w: &AppWindow, id: &str) {
    let p = w.global::<Item>();
    let same = PAGE.with(|pg| pg.borrow().detail.as_ref().is_some_and(|d| d.content_id == id));
    let first = !same || PAGE.with(|pg| pg.borrow().waiting) > 0;
    if !same {
        clear(w);
        if let Some(card) = cards::item(id) {
            let cached =
                |url: Option<String>| crate::art::preview(&ctx().server(), &url?).map(slint::Image::from_rgba8);
            if card.kind != "episode"
                && let Some(img) = cached(card.poster_url.or(card.series_poster_url))
            {
                p.set_poster(img);
                p.set_has_poster(true);
            }
            if let Some(img) = cached(card.backdrop_url) {
                p.set_backdrop(img);
                p.set_blurred(false);
            }
        }
    }
    p.set_loading(true);
    p.set_error(SharedString::default());
    let generation = ctx().page_gen();
    PAGE.with(|pg| pg.borrow_mut().generation = generation);
    let server = ctx().server();
    let id = id.to_owned();
    spawn_page(
        crate::catalog::catalog_item(ctx().state(), server.clone(), id.clone()),
        move |w, r| {
            let p = w.global::<Item>();
            p.set_loading(false);
            match r {
                Ok(d) => show(w, d, first),
                Err(e) if crate::app::reauth(&e) => {}
                Err(e) => p.set_error(
                    w.global::<crate::Errors>()
                        .invoke_message(e.code.clone().into(), crate::app::error_detail(&e).into()),
                ),
            }
        },
    );
}

/// Also when the profile or server changes: the same title can come with other rights and tracks.
pub(super) fn clear(w: &AppWindow) {
    let p = w.global::<Item>();
    p.set_title(SharedString::default());
    p.set_has_logo(false);
    p.set_has_poster(false);
    p.set_backdrop(slint::Image::default());
    p.set_seasons(ModelRc::default());
    p.set_episodes(ModelRc::default());
    p.set_chapters(ModelRc::default());
    p.set_markers_open(false);
    p.set_cast(ModelRc::default());
    p.set_has_box_set(false);
    p.set_has_similar(false);
    p.set_has_trailers(false);
    p.set_track_choices(false);
    p.set_can_play(false);
    p.set_credits(ModelRc::default());
    p.set_tags(ModelRc::default());
    PAGE.with(|pg| {
        let generation = pg.borrow().generation;
        *pg.borrow_mut() = Page {
            generation,
            ..Page::default()
        };
    });
}

fn show(w: &AppWindow, d: CatalogItemDetail, first: bool) {
    crate::theme_music::title(d.themes.as_ref());
    if first {
        super::markers::offer(w, &d.content_id, &d.kind);
    }
    let p = w.global::<Item>();
    let t = w.global::<ItemText>();
    let episode = d.kind == "episode";
    p.set_title(d.title.clone().into());
    p.set_series_title(d.series_title.clone().unwrap_or_default().into());
    let where_line: Vec<String> = [
        d.season_number.map(|n| t.invoke_season(n as i32).to_string()),
        d.episode_number.map(|n| t.invoke_episode(n as i32).to_string()),
    ]
    .into_iter()
    .flatten()
    .collect();
    p.set_where_line(
        if episode {
            where_line.join(" · ")
        } else {
            String::new()
        }
        .into(),
    );
    let mut facts: Vec<String> = Vec::new();
    facts.extend(d.year.map(|y| y.to_string()));
    facts.extend(d.runtime.and_then(cards::runtime_label));
    let audio_book = d.audiobook.as_ref();
    if d.runtime.is_none() {
        facts.extend(
            audio_book
                .and_then(|b| b.total_duration_seconds)
                .and_then(|s| cards::runtime_label(s / 60)),
        );
    }
    if d.kind == "series"
        && let Some(n) = d.season_count.filter(|n| *n > 0)
    {
        facts.push(t.invoke_seasons(n as i32).to_string());
    }
    facts.extend(d.genres.iter().take(3).cloned());
    p.set_facts(facts.join(" · ").into());
    p.set_content_rating(d.content_rating.clone().unwrap_or_default().into());
    let rating = d.ratings.iter().find(|r| r.source == "tmdb").or(d.ratings.first());
    p.set_rating(rating.map(|r| r.display.clone()).unwrap_or_default().into());
    let tags: Vec<SharedString> = cards::quality_tags(d.overlay_summary.as_ref())
        .into_iter()
        .map(Into::into)
        .collect();
    p.set_tags(ModelRc::new(VecModel::from(tags)));
    p.set_overview(
        d.overview
            .clone()
            .filter(|o| !o.is_empty())
            .or_else(|| d.tagline.clone())
            .unwrap_or_default()
            .into(),
    );
    let names = |jobs: &[&str]| {
        let mut out: Vec<String> = Vec::new();
        for c in d.crew.iter().filter(|c| jobs.contains(&c.job.as_str())) {
            if !out.contains(&c.name) {
                out.push(c.name.clone());
            }
        }
        out.join(", ")
    };
    let people = |list: &[granary_silo_api::catalog::AudiobookPerson]| {
        list.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", ")
    };
    let credits: Vec<Fact> = [
        (t.invoke_word("directed".into()), names(&["Director"])),
        (t.invoke_word("created".into()), names(&["Creator"])),
        (t.invoke_word("written".into()), names(WRITER_JOBS)),
        (
            t.invoke_word("author".into()),
            audio_book.map(|b| people(&b.authors)).unwrap_or_default(),
        ),
        (
            t.invoke_word("narrated".into()),
            audio_book.map(|b| people(&b.narrators)).unwrap_or_default(),
        ),
    ]
    .into_iter()
    .filter(|(_, v)| !v.is_empty())
    .map(|(label, value)| Fact {
        label,
        value: value.into(),
    })
    .collect();
    p.set_credits(ModelRc::new(VecModel::from(credits)));
    flags(w, &d, first);
    book(w, &d, first);

    let playable = PLAYABLE.contains(&d.kind.as_str());
    if first || !playable {
        p.set_track_choices(false);
    }
    p.set_can_play(playable || d.play_content_id.is_some());
    p.set_continue(!playable && d.user_data.as_ref().is_some_and(|u| u.in_progress_count > 0));
    if first || !playable {
        p.set_progress(0.0);
    }

    let series = match d.kind.as_str() {
        "series" => Some(d.content_id.clone()),
        "season" => d.series_id.clone(),
        _ => None,
    };
    let season = if d.kind == "season" {
        d.season_number
    } else {
        d.play_season_number
    };
    let generation = ctx().page_gen();
    PAGE.with(|pg| {
        let mut pg = pg.borrow_mut();
        pg.detail = Some(d.clone());
        pg.series = series.clone();
    });

    // A previous page generation may have discarded the in-flight images.
    if first || !p.get_has_poster() || p.get_backdrop().size().width == 0 || (d.logo_url.is_some() && !p.get_has_logo())
    {
        artwork(&d, generation);
    }
    if first {
        PAGE.with(|pg| pg.borrow_mut().waiting = 0);
        cast(w, &d);
        if playable {
            load_watch(&d.content_id);
        }
        if let Some(series) = series {
            // The season picked here stays when the page loads again while a row is still on its way.
            load_seasons(series, PAGE.with(|pg| pg.borrow().season).or(season));
        }
        trailers(w, &d);
        if d.kind == "movie" {
            box_set(&d.content_id);
        }
        if d.kind == "movie" || d.kind == "series" {
            similar(w, &d.content_id);
        }
        if let Some(b) = &d.audiobook {
            book_rails(w, &d.content_id, b);
        }
    } else if let Some(series) = series {
        // Server events and watched changes refresh the season the user is viewing.
        if let Some(selected) = PAGE.with(|pg| pg.borrow().season) {
            load_episodes(w, series, selected);
        } else {
            load_seasons(series, season);
        }
    } else if playable {
        load_watch(&d.content_id);
    }
}

/// The manga chapter Read opens: the first one not finished.
fn next_chapter(d: &CatalogItemDetail) -> Option<&granary_silo_api::catalog::MangaChapter> {
    let chapters = &d.manga.as_ref()?.chapters;
    chapters
        .iter()
        .find(|c| !c.read && c.progress.unwrap_or(0.0) < 0.999)
        .or(chapters.first())
}

/// An ebook's Read button and facts, or a manga series' chapters.
fn book(w: &AppWindow, d: &CatalogItemDetail, first: bool) {
    let p = w.global::<Item>();
    let (ebook, manga) = (d.kind == "ebook", d.kind == "manga");
    p.set_book(ebook || manga);
    p.set_square_poster(d.kind == "audiobook");
    p.set_audiobook(d.kind == "audiobook");
    p.set_genres(ModelRc::new(VecModel::from(
        d.genres
            .iter()
            .map(|g| SharedString::from(g.as_str()))
            .collect::<Vec<_>>(),
    )));
    if let Some(b) = &d.audiobook {
        let names = |l: &[granary_silo_api::catalog::AudiobookPerson]| {
            l.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", ")
        };
        p.set_book_narrators(names(&b.narrators).into());
        let series = b.series.as_ref().and_then(|s| {
            let name = s.name.clone()?;
            let index = s
                .entries
                .iter()
                .find(|e| e.content_id == d.content_id)
                .and_then(|e| e.series_index);
            Some(match index {
                Some(n) => w
                    .global::<ItemText>()
                    .invoke_series_book(name.into(), n as i32)
                    .to_string(),
                None => name,
            })
        });
        p.set_book_series(series.unwrap_or_default().into());
    } else {
        p.set_book_narrators(SharedString::default());
        p.set_book_series(SharedString::default());
    }
    if first || d.kind != "audiobook" {
        p.set_book_facts(ModelRc::default());
        p.set_resume_at(SharedString::default());
    }
    p.set_manga(manga);
    if first {
        p.set_read_progress(0.0);
        p.set_read_finished(false);
    }
    p.set_read_next(SharedString::default());
    let authors = match (&d.ebook, &d.audiobook) {
        (Some(e), _) => e.authors.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", "),
        (None, Some(b)) => b.authors.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", "),
        _ => String::new(),
    };
    p.set_book_authors(authors.into());
    let format = super::reader::reader_file(&d.versions)
        .map(|v| v.container.trim().trim_start_matches('.').to_uppercase())
        .unwrap_or_default();
    let publisher = d.ebook.as_ref().and_then(|e| e.publisher.clone()).unwrap_or_default();
    let meta: Vec<String> = [format, publisher].into_iter().filter(|x| !x.is_empty()).collect();
    p.set_book_meta(meta.join(" · ").into());
    // Keep watch-state chapters mounted until the replacement arrives.
    if !first && d.kind == "audiobook" {
        return;
    }
    let chapters = d.manga.as_ref().map(|m| m.chapters.as_slice()).unwrap_or_default();
    let mut volume = None;
    let rows: Vec<BookChapter> = chapters
        .iter()
        .map(|c| {
            let v = c.volume.as_deref().map(str::trim).unwrap_or_default();
            let first = volume != Some(v);
            volume = Some(v);
            // "v01" reads as volume 1; anything else as it is.
            let digits = v.strip_prefix(['v', 'V']).unwrap_or(v);
            let shown = if !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()) {
                digits.trim_start_matches('0').to_owned()
            } else {
                v.to_owned()
            };
            BookChapter {
                id: c.content_id.clone().into(),
                title: c.title.clone().into(),
                volume: if first { shown.into() } else { SharedString::default() },
                progress: if c.read { 1.0 } else { c.progress.unwrap_or(0.0) as f32 },
                ..BookChapter::default()
            }
        })
        .collect();
    p.set_chapters(ModelRc::new(VecModel::from(rows)));
    let started = chapters.iter().any(|c| c.read || c.progress.unwrap_or(0.0) > 0.0);
    if manga
        && started
        && let Some(c) = next_chapter(d)
    {
        p.set_read_next(c.title.clone().into());
    }
    if ebook {
        let (server, id) = (ctx().server(), d.content_id.clone());
        spawn_page(
            async move { crate::books::ebook_progress(ctx().state(), server, id).await },
            |w, r| {
                if let Ok(saved) = r {
                    let p = w.global::<Item>();
                    let progress = saved.map_or(0.0, |s| s.progress);
                    p.set_read_progress(progress.clamp(0.0, 1.0) as f32);
                    p.set_read_finished(progress >= 1.0);
                }
            },
        );
    }
}

fn flags(w: &AppWindow, d: &CatalogItemDetail, first: bool) {
    let p = w.global::<Item>();
    let s = d.user_state.clone().unwrap_or_default();
    p.set_watched(s.played || d.user_data.as_ref().is_some_and(|u| u.played));
    p.set_favorite(s.is_favorite);
    p.set_watchlist(s.in_watchlist);
    p.set_not_interested(s.not_interested);
    p.set_stars(d.user_rating.unwrap_or(0) as i32);
    if first {
        p.set_party(false);
    }
    if d.kind == "movie" || d.kind == "episode" {
        let id = d.content_id.clone();
        crate::party::offered(move |w, r| {
            let same = PAGE.with(|p| p.borrow().detail.as_ref().is_some_and(|d| d.content_id == id));
            if same {
                w.global::<Item>().set_party(r.unwrap_or(false));
            }
        });
    }
}

fn artwork(d: &CatalogItemDetail, generation: u64) {
    let scale = ctx().scale();
    let px = |v: f32| (v * scale) as u32;
    let backdrop = d.backdrop_url.clone();
    // No backdrop: the poster (an episode's still) fills the frame, blurred when it is a portrait poster.
    let blurred = backdrop.is_none() && d.kind != "episode";
    let background = backdrop.or_else(|| d.poster_url.clone());
    let poster = if d.kind == "episode" {
        None
    } else {
        d.poster_url.clone()
    };
    let jobs: [(Option<String>, u32, u32, u8); 3] = [
        (background, px(1600.0), px(900.0), 0),
        (poster, px(280.0), px(420.0), 1),
        (d.logo_url.clone(), px(416.0), px(104.0), 2),
    ];
    for (reference, w, h, slot) in jobs {
        let Some(reference) = reference else { continue };
        let server = ctx().server();
        let app = ctx().app.clone();
        crate::shim::async_runtime::spawn(async move {
            // Pictures of a title already left must not hold up the next one's.
            let pixels = tokio::select! {
                pixels = crate::art::foreground(&app, &server, &reference, w, h) => pixels,
                () = crate::app::page_left(generation) => None,
            };
            let Some(pixels) = pixels else { return };
            on_ui(move |w| {
                if ctx().page_gen() != generation {
                    return;
                }
                let p = w.global::<Item>();
                let image = slint::Image::from_rgba8(pixels);
                match slot {
                    0 => {
                        p.set_blurred(blurred);
                        p.set_backdrop(image);
                    }
                    1 => {
                        p.set_poster(image);
                        p.set_has_poster(true);
                    }
                    _ => {
                        p.set_logo(image);
                        p.set_has_logo(true);
                    }
                }
            });
        });
    }
}

fn cast(w: &AppWindow, d: &CatalogItemDetail) {
    let mut people: Vec<(Person, Option<String>)> = Vec::new();
    // Direction, writers, then the cast in billing order; `group` marks the first card of each group.
    let mut add = |group: &str, id: &Option<String>, name: &str, role: &str, photo: &Option<String>| {
        if group != "cast" && people.iter().any(|(p, _)| p.group_of == group && p.name == name) {
            return;
        }
        let first = !people.iter().any(|(p, _)| p.group_of == group);
        people.push((
            Person {
                id: id.clone().unwrap_or_default().into(),
                name: name.into(),
                role: role.into(),
                initials: super::browse::initials(name).into(),
                group: if first { group.into() } else { "".into() },
                group_of: group.into(),
                ..Person::default()
            },
            photo.clone(),
        ));
    };
    for c in d.crew.iter().filter(|c| c.job == "Director" || c.job == "Creator") {
        add("direction", &c.person_id, &c.name, &c.job, &c.photo_url);
    }
    for c in d.crew.iter().filter(|c| WRITER_JOBS.contains(&c.job.as_str())) {
        add("writers", &c.person_id, &c.name, &c.job, &c.photo_url);
    }
    let mut cast: Vec<_> = d.cast.iter().collect();
    cast.sort_by_key(|c| c.order);
    for c in cast.into_iter().take(30) {
        add("cast", &c.person_id, &c.name, &c.character, &c.photo_url);
    }
    let (rows, refs): (Vec<Person>, Vec<Option<String>>) = people.into_iter().unzip();
    let model = Rc::new(VecModel::from(rows));
    w.global::<Item>().set_cast(ModelRc::from(model.clone()));
    PAGE.with(|pg| pg.borrow_mut().cast = Some(model));
    let (pw, ph) = ((112.0 * ctx().scale()) as u32, (168.0 * ctx().scale()) as u32);
    for (i, r) in refs.into_iter().enumerate() {
        let Some(reference) = r else { continue };
        let id = d.content_id.clone();
        fill(reference, pw, ph, move |pg, image| {
            // The title, not the page generation: a reload of the same title keeps this cast.
            if pg.detail.as_ref().is_none_or(|d| d.content_id != id) {
                return;
            }
            if let Some(m) = &pg.cast
                && let Some(mut row) = m.row_data(i)
            {
                row.image = image;
                row.has_image = true;
                m.set_row_data(i, row);
            }
        });
    }
}

/// Load one picture and hand it to `apply` with the page state on the UI thread.
fn fill(reference: String, w: u32, h: u32, apply: impl FnOnce(&Page, slint::Image) + Send + 'static) {
    let server = ctx().server();
    let app = ctx().app.clone();
    crate::shim::async_runtime::spawn(async move {
        let Some(pixels) = crate::art::load(&app, &server, &reference, w, h).await else {
            return;
        };
        on_ui(move |_| PAGE.with(|pg| apply(&pg.borrow(), slint::Image::from_rgba8(pixels))));
    });
}

fn load_watch(id: &str) {
    let server = ctx().server();
    let silo = ctx().state();
    let id = id.to_owned();
    spawn_page(
        async move {
            let (watch, quality) = tokio::join!(
                crate::catalog::watch_state(silo, server.clone(), id),
                crate::quality::quality_settings(silo, server),
            );
            (watch, quality.ok())
        },
        |w, (watch, quality)| match watch {
            Ok(watch) => {
                PAGE.with(|pg| {
                    let mut pg = pg.borrow_mut();
                    // A reload keeps the tracks picked here.
                    let kept = pg
                        .choice
                        .clone()
                        .filter(|c| watch.versions.iter().any(|v| v.file_id == c.file_id));
                    pg.choice = kept.or_else(|| play::default_choice(&watch));
                    pg.default_quality = quality.map(|q| q.preferred_quality).unwrap_or_else(|| "auto".into());
                    pg.watch = Some(watch);
                });
                tracks(w);
            }
            Err(e) if crate::app::reauth(&e) => {}
            Err(e) => toast_error(&e),
        },
    );
}

/// "2160p", "1080p", ... up to the file's own resolution.
fn resolution_choices(resolution: &str) -> Vec<&'static str> {
    let r = resolution.to_lowercase();
    let leading: String = r.trim_start().chars().take_while(char::is_ascii_digit).collect();
    let height = if r.contains("4k") || r.contains("2160") || r.contains("uhd") {
        2160
    } else {
        leading.parse::<i64>().ok().filter(|h| *h > 0).unwrap_or(2160)
    };
    ["2160p", "1080p", "720p", "480p"]
        .into_iter()
        .filter(|q| q.trim_end_matches('p').parse::<i64>().unwrap_or(0) <= height.max(480))
        .collect()
}

fn audio_extras(t: &granary_silo_api::catalog::AudioTrack) -> [String; 2] {
    let layout = t.layout.clone().unwrap_or_default().to_lowercase();
    let channels = if layout.contains("7.1") || t.channels == Some(8) {
        "7.1"
    } else if layout.contains("5.1") || t.channels == Some(6) {
        "5.1"
    } else if layout == "stereo" || t.channels == Some(2) {
        "Stereo"
    } else if layout == "mono" || t.channels == Some(1) {
        "Mono"
    } else {
        ""
    };
    [
        cards::codec_name(t.codec.as_deref().unwrap_or_default()),
        channels.to_owned(),
    ]
}

/// Fill the play button and the version, audio, quality and subtitle menus from the watch state and the picks.
fn tracks(w: &AppWindow) {
    let p = w.global::<Item>();
    let t = w.global::<ItemText>();
    PAGE.with(|pg| {
        let pg = pg.borrow();
        let (Some(watch), Some(choice)) = (&pg.watch, &pg.choice) else {
            p.set_track_choices(false);
            return;
        };
        if watch.kind == "audiobook" {
            book_timeline(&p, &t, watch);
            return;
        }
        let Some(v) = watch.versions.iter().find(|v| v.file_id == choice.file_id) else {
            return;
        };
        p.set_track_choices(true);
        let resume = play::resume_position(watch);
        let duration = if v.duration_seconds > 0 {
            v.duration_seconds as f64
        } else {
            watch.user_data.as_ref().and_then(|u| u.duration_seconds).unwrap_or(0.0)
        };
        let progress = if resume > 0.0 && duration > 0.0 {
            (resume / duration).min(1.0)
        } else {
            0.0
        };
        p.set_progress(progress as f32);
        // The last half minute still is "1m left".
        let left = (((duration - resume) / 60.0).round() as i64).max(i64::from(duration > resume));
        p.set_resume_left(
            cards::runtime_label(left)
                .map(|l| t.invoke_left(l.into()))
                .unwrap_or_else(|| play::format_time(resume).into()),
        );

        let version_name = |x: &FileVersion| {
            let mut parts: Vec<String> = Vec::new();
            parts.extend(x.edition_raw.clone().or_else(|| x.edition_key.clone()));
            parts.push(x.resolution.clone());
            if x.hdr {
                parts.push("HDR".into());
            }
            parts.join(" · ")
        };
        let versions: Vec<Choice> = watch
            .versions
            .iter()
            .map(|x| Choice {
                value: x.file_id.clone().into(),
                label: version_name(x).into(),
                selected: x.file_id == v.file_id,
            })
            .collect();
        p.set_version_text(version_name(v).into());
        p.set_versions(ModelRc::new(VecModel::from(versions)));

        let audio: Vec<Choice> = v
            .audio_tracks
            .iter()
            .enumerate()
            .map(|(i, a)| {
                let [codec, channels] = audio_extras(a);
                Choice {
                    value: i.to_string().into(),
                    label: track_label(a.language.as_deref(), a.title.as_deref(), &[&codec, &channels]).into(),
                    selected: choice.audio_index == Some(i as u32),
                }
            })
            .collect();
        let audio_text = choice
            .audio_index
            .and_then(|i| v.audio_tracks.get(i as usize))
            .map(|a| {
                let [codec, channels] = audio_extras(a);
                track_label(a.language.as_deref(), None, &[&codec, &channels])
            })
            .unwrap_or_else(|| "—".into());
        p.set_audio_text(audio_text.into());
        p.set_audio(ModelRc::new(VecModel::from(audio)));

        let (forced, sdh) = (
            t.invoke_word("forced".into()).to_string(),
            t.invoke_word("sdh".into()).to_string(),
        );
        let off = t.invoke_word("off".into());
        let mut subs = vec![Choice {
            value: "off".into(),
            label: off.clone(),
            selected: choice.subtitle_index.is_none(),
        }];
        let mut sub_text = off;
        for s in v.subtitle_tracks.iter().filter(|s| s.index.is_some()) {
            let label = track_label(
                s.language.as_deref(),
                s.title.as_deref(),
                &[
                    if s.forced { &forced } else { "" },
                    if s.hearing_impaired { &sdh } else { "" },
                ],
            );
            let selected = s.index == choice.subtitle_index;
            if selected {
                sub_text = track_label(s.language.as_deref(), None, &[if s.forced { &forced } else { "" }]).into();
            }
            subs.push(Choice {
                value: s.index.unwrap_or_default().to_string().into(),
                label: label.into(),
                selected,
            });
        }
        p.set_subtitle_text(sub_text);
        p.set_subtitles(ModelRc::new(VecModel::from(subs)));

        let auto = t.invoke_word("auto".into());
        let name = |q: &str| -> SharedString {
            match q {
                "auto" | "original" | "" => auto.clone(),
                "2160p" => "4K".into(),
                q => q.into(),
            }
        };
        let current = pg.quality.clone().unwrap_or_else(|| pg.default_quality.clone());
        let qualities: Vec<Choice> = std::iter::once("auto")
            .chain(resolution_choices(&v.resolution))
            .map(|q| Choice {
                value: q.into(),
                label: name(q),
                selected: name(q) == name(&current),
            })
            .collect();
        p.set_quality_text(name(&current));
        p.set_qualities(ModelRc::new(VecModel::from(qualities)));
    });
}

fn load_seasons(series: String, initial: Option<i64>) {
    let server = ctx().server();
    let silo = ctx().state();
    let id = series.clone();
    spawn_page(crate::catalog::series_seasons(silo, server, id), move |w, r| {
        let seasons = match r {
            Ok(s) => s,
            Err(e) => return toast_error(&e),
        };
        let pick = initial
            .filter(|n| seasons.iter().any(|s| s.season_number == *n))
            .or_else(|| {
                seasons
                    .iter()
                    .find(|s| s.is_specials != Some(true))
                    .map(|s| s.season_number)
            })
            .or_else(|| seasons.first().map(|s| s.season_number));
        let choices: Vec<Choice> = seasons
            .iter()
            .map(|s| Choice {
                value: s.season_number.to_string().into(),
                label: s.title.clone().into(),
                selected: Some(s.season_number) == pick,
            })
            .collect();
        w.global::<Item>().set_seasons(ModelRc::new(VecModel::from(choices)));
        if let Some(n) = pick {
            load_episodes(w, series, n);
        }
    });
}

fn load_episodes(w: &AppWindow, series: String, season: i64) {
    let p = w.global::<Item>();
    p.set_episodes_loading(true);
    p.set_episodes_error("".into());
    PAGE.with(|pg| pg.borrow_mut().season = Some(season));
    let server = ctx().server();
    spawn_page(
        crate::catalog::season_episodes(ctx().state(), server, series, season),
        move |w, r| {
            let p = w.global::<Item>();
            if PAGE.with(|pg| pg.borrow().season) != Some(season) {
                return;
            }
            p.set_episodes_loading(false);
            match r {
                Ok(e) => episodes(w, &e),
                // A failed refresh keeps the list that is shown.
                Err(e) if p.get_episodes().row_count() > 0 => toast_error(&e),
                Err(e) => p.set_episodes_error(
                    w.global::<crate::Errors>()
                        .invoke_message(e.code.clone().into(), crate::app::error_detail(&e).into()),
                ),
            }
        },
    );
}

fn episode_card(row: EpisodeRow) -> crate::Card {
    crate::Card {
        id: row.id.clone(),
        play_id: row.id,
        title: row.title,
        kind: "episode".into(),
        wide: true,
        image: row.image,
        has_image: row.has_image,
        progress: row.progress,
        played: row.played,
        can_play: true,
        can_from_start: row.progress > 0.0,
        can_watched: !row.played,
        can_unwatched: row.played || row.progress > 0.0,
        ..Default::default()
    }
}

fn episodes(w: &AppWindow, list: &[Episode]) {
    let generation = ctx().page_gen();
    let strings = w.global::<crate::Strings>();
    let (rows, refs): (Vec<EpisodeRow>, Vec<Option<String>>) = list
        .iter()
        .map(|e| {
            let position = e.user_data.as_ref().and_then(|u| u.position_seconds).unwrap_or(0.0);
            let progress = if position > 0.0 && e.runtime > 0 {
                (position / (e.runtime as f64 * 60.0)).min(1.0)
            } else {
                0.0
            };
            let meta: Vec<String> = cards::runtime_label(e.runtime)
                .into_iter()
                .chain(e.air_date.as_deref().map(|d| match crate::dates::civil(d) {
                    Some((y, m, day)) => strings.invoke_date(y, m, day).to_string(),
                    None => d.to_owned(),
                }))
                .collect();
            (
                EpisodeRow {
                    id: e.content_id.clone().into(),
                    title: format!("{}. {}", e.episode_number, e.title).into(),
                    meta: meta.join(" · ").into(),
                    overview: e.overview.clone().unwrap_or_default().into(),
                    progress: progress as f32,
                    played: e.user_data.as_ref().is_some_and(|u| u.played),
                    ..EpisodeRow::default()
                },
                e.still_url.clone(),
            )
        })
        .unzip();
    // Preserve the row controls, scroll position and any stills already loaded.
    let existing = PAGE.with(|pg| pg.borrow().episodes.clone());
    let model = if let Some(model) = existing
        && model.row_count() == rows.len()
        && model.iter().zip(&rows).all(|(old, new)| old.id == new.id)
    {
        for (i, mut row) in rows.into_iter().enumerate() {
            if let Some(old) = model.row_data(i) {
                row.image = old.image;
                row.has_image = old.has_image;
                model.set_row_data(i, row);
            }
        }
        model
    } else {
        let model = Rc::new(VecModel::from(rows));
        w.global::<Item>().set_episodes(ModelRc::from(model.clone()));
        PAGE.with(|pg| pg.borrow_mut().episodes = Some(model.clone()));
        model
    };
    show_stop(w, &model);
    let scale = ctx().scale();
    let (pw, ph) = ((176.0 * scale) as u32, (99.0 * scale) as u32);
    for (i, r) in refs.into_iter().enumerate() {
        let Some(reference) = r else { continue };
        if model.row_data(i).is_some_and(|row| row.has_image) {
            continue;
        }
        let episode_id = list[i].content_id.clone();
        fill(reference, pw, ph, move |pg, image| {
            if pg.generation != generation {
                return;
            }
            if let Some(m) = &pg.episodes
                && let Some(mut row) = m.row_data(i)
                && row.id.as_str() == episode_id
            {
                row.image = image;
                row.has_image = true;
                m.set_row_data(i, row);
            }
        });
    }
}

/// An audiobook's progress across its parts, and its chapters (each starts the book there; `id` is book seconds).
fn book_timeline(p: &Item, t: &ItemText, watch: &WatchDetail) {
    use crate::audiobook;
    p.set_track_choices(false);
    let parts = audiobook::parts(&watch.versions);
    let total = audiobook::duration(&parts);
    let resume = play::resume_position(watch);
    let progress = if resume > 0.0 && total > 0.0 {
        (resume / total).min(1.0)
    } else {
        0.0
    };
    p.set_progress(progress as f32);
    p.set_resume_left(
        cards::runtime_label(((total - resume) / 60.0).round() as i64)
            .map(|l| t.invoke_left(l.into()))
            .unwrap_or_default(),
    );
    let chapters = audiobook::chapters(&watch.versions, &parts);
    let current = (resume > 0.0)
        .then(|| audiobook::chapter_at(&chapters, resume))
        .flatten();
    let hm = |secs: f64| cards::runtime_label((secs / 60.0).round().max(1.0) as i64).unwrap_or_default();
    p.set_resume_at(
        if resume > 0.0 {
            play::format_time(resume)
        } else {
            String::new()
        }
        .into(),
    );
    // Length, chapters, released, publisher: the facts row under the title.
    let detail = PAGE.with(|pg| pg.borrow().detail.clone());
    let facts: Vec<Fact> = [
        (t.invoke_word("length".into()), (total > 0.0).then(|| hm(total))),
        (
            t.invoke_word("chapters".into()),
            (!chapters.is_empty()).then(|| chapters.len().to_string()),
        ),
        (
            t.invoke_word("released".into()),
            detail.as_ref().and_then(|d| d.year).map(|y| y.to_string()),
        ),
        (
            t.invoke_word("publisher".into()),
            detail.as_ref().and_then(|d| d.audiobook.as_ref()?.publisher.clone()),
        ),
    ]
    .into_iter()
    .filter_map(|(label, v)| {
        v.filter(|v| !v.is_empty()).map(|value| Fact {
            label,
            value: value.into(),
        })
    })
    .collect();
    p.set_book_facts(ModelRc::new(VecModel::from(facts)));
    let rows: Vec<BookChapter> = chapters
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let end = chapters.get(i + 1).map_or(total, |n| n.start);
            BookChapter {
                id: c.start.to_string().into(),
                title: if c.title.is_empty() {
                    t.invoke_chapter(i as i32 + 1)
                } else {
                    c.title.clone().into()
                },
                volume: SharedString::default(),
                progress: match current {
                    Some(k) if i < k => 1.0,
                    Some(k) if i == k && end > c.start => ((resume - c.start) / (end - c.start)).clamp(0.0, 1.0) as f32,
                    _ => 0.0,
                },
                start: play::format_time(c.start).into(),
                length: if end > c.start {
                    hm(end - c.start)
                } else {
                    String::new()
                }
                .into(),
                left: if current == Some(i) && end > resume {
                    t.invoke_left_in_chapter(hm(end - resume).into())
                } else {
                    SharedString::default()
                },
                current: current == Some(i),
            }
        })
        .collect();
    p.set_chapters(ModelRc::new(VecModel::from(rows)));
}

/// An audiobook's series, then the author's other books and similar ones.
fn book_rails(w: &AppWindow, id: &str, b: &granary_silo_api::catalog::AudiobookDetail) {
    use granary_silo_api::catalog::{AudiobookRelatedItem, CatalogItem};
    let to_items = |list: &mut dyn Iterator<Item = &AudiobookRelatedItem>| -> Vec<CatalogItem> {
        list.map(|r| CatalogItem {
            content_id: r.content_id.clone(),
            title: r.title.clone(),
            kind: "audiobook".into(),
            year: r.year,
            duration_seconds: r.duration_seconds.map(|s| s as f64),
            poster_url: r.poster_url.clone(),
            ..CatalogItem::default()
        })
        .collect()
    };
    let p = w.global::<Item>();
    if let Some(series) = b.series.as_ref().filter(|s| s.entries.len() > 1) {
        let items = to_items(&mut series.entries.iter());
        let title = w
            .global::<ItemText>()
            .invoke_part_of(series.name.clone().unwrap_or_default().into());
        p.set_box_set(cards::section(
            "series",
            &title,
            false,
            false,
            &cards::new_model(&items, false, ""),
        ));
        p.set_has_box_set(true);
    }
    let mut picked: Vec<&AudiobookRelatedItem> = Vec::new();
    for r in b.related.also_by_author.iter().chain(&b.related.similar) {
        if r.content_id != id && !picked.iter().any(|x| x.content_id == r.content_id) {
            picked.push(r);
        }
    }
    let more = to_items(&mut picked.into_iter());
    if !more.is_empty() {
        let title = w.global::<ItemText>().invoke_word("similar".into()).to_string();
        p.set_similar(cards::section(
            "similar",
            &title,
            false,
            false,
            &cards::new_model(&more, false, ""),
        ));
        p.set_has_similar(true);
    }
}

/// Local extras use normal library playback. Remote YouTube clips use the native trailer relay.
fn trailers(w: &AppWindow, d: &CatalogItemDetail) {
    let p = w.global::<Item>();
    let card = |id: String, kind: &str, title: String, subtitle: String, play: bool| crate::Card {
        play_id: id.clone().into(),
        id: id.into(),
        kind: kind.into(),
        title: title.into(),
        subtitle: subtitle.into(),
        wide: true,
        can_play: play,
        ..crate::Card::default()
    };
    let mut cards_out = Vec::new();
    let mut refs = Vec::new();
    for x in &d.extras {
        let kind = x.kind.replace('_', " ");
        let minutes = x.duration_seconds.filter(|s| *s > 0).map(|s| (s + 59) / 60);
        let sub = match minutes.and_then(cards::runtime_label) {
            Some(m) => format!("{kind} · {m}"),
            None => kind.clone(),
        };
        cards_out.push(card(
            x.content_id.clone(),
            "extra",
            x.title.clone().unwrap_or_else(|| kind.clone()),
            sub,
            true,
        ));
        refs.push(x.still_url.clone());
    }
    for v in d
        .videos
        .iter()
        .filter(|v| v.site.eq_ignore_ascii_case("youtube") && !v.site_key.is_empty())
    {
        cards_out.push(card(
            v.site_key.clone(),
            "trailer",
            v.name.clone().unwrap_or_else(|| v.kind.clone()),
            format!("YouTube · {}", v.kind),
            false,
        ));
        refs.push(Some(format!("https://i.ytimg.com/vi/{}/hqdefault.jpg", v.site_key)));
    }
    if cards_out.is_empty() {
        p.set_has_trailers(false);
        return;
    }
    let model = Rc::new(VecModel::from(cards_out));
    cards::fill(&model, refs);
    let title = w.global::<ItemText>().invoke_word("trailers".into()).to_string();
    p.set_trailers(cards::section("trailers", &title, true, false, &model));
    p.set_has_trailers(true);
}

/// A row's answer is due (`true`) or here (`false`).
fn waiting(due: bool) {
    PAGE.with(|pg| {
        let w = &mut pg.borrow_mut().waiting;
        *w = if due { *w + 1 } else { w.saturating_sub(1) };
    });
}

fn box_set(id: &str) {
    let server = ctx().server();
    waiting(true);
    spawn_page(
        crate::catalog::item_box_set(ctx().state(), server, id.to_owned()),
        |w, r| {
            waiting(false);
            let Ok(Some(b)) = r else { return };
            if b.items.len() < 2 {
                return;
            }
            let p = w.global::<Item>();
            let title = w.global::<ItemText>().invoke_part_of(b.title.clone().into());
            let model = cards::new_model(&b.items, false, "");
            p.set_box_set(cards::section(&b.id, &title, false, true, &model));
            p.set_has_box_set(true);
            PAGE.with(|pg| pg.borrow_mut().box_set = Some((b.id.clone(), b.library_id.clone())));
        },
    );
}

fn similar(w: &AppWindow, id: &str) {
    let title = w.global::<ItemText>().invoke_word("similar".into()).to_string();
    let server = ctx().server();
    waiting(true);
    spawn_page(
        crate::catalog::catalog_similar(ctx().state(), server, id.to_owned()),
        move |w, r| {
            waiting(false);
            let Ok(items) = r else { return };
            if items.is_empty() {
                return;
            }
            let p = w.global::<Item>();
            let model = cards::new_model(&items, false, "");
            p.set_similar(cards::section("similar", &title, false, false, &model));
            p.set_has_similar(true);
        },
    );
}

/// Where the viewer stopped in a season: the furthest episode they started, or the one after it once it is watched.
/// `None` for a season not begun, and for one watched to its end.
fn stopped_at(episodes: &[(bool, f32)]) -> Option<usize> {
    let far = episodes
        .iter()
        .rposition(|(played, progress)| *played || *progress > 0.0)?;
    let here = far + usize::from(episodes[far].0);
    (here < episodes.len()).then_some(here)
}

fn show_stop(w: &AppWindow, model: &VecModel<EpisodeRow>) {
    let rows: Vec<_> = model.iter().map(|e| (e.played, e.progress)).collect();
    w.global::<Item>()
        .set_episode_here(stopped_at(&rows).map_or(-1, |i| i as i32));
}

fn mark_rows(model: &VecModel<EpisodeRow>, id: &str, all: bool, on: bool) -> Vec<(String, bool, f32)> {
    let mut previous = Vec::new();
    for (i, mut row) in model.iter().enumerate() {
        if all || row.id == id {
            previous.push((row.id.to_string(), row.played, row.progress));
            row.played = on;
            row.progress = 0.0;
            model.set_row_data(i, row);
        }
    }
    previous
}

/// One path for the detail button, poster menus and episode menus.
pub(super) fn mark_watched(w: &AppWindow, id: String, on: bool) {
    let undo_cards = cards::mark_watched(&id, on);
    let p = w.global::<Item>();
    let (detail, rows) = PAGE.with(|pg| {
        let pg = pg.borrow();
        (
            pg.detail.as_ref().is_some_and(|d| d.content_id == id),
            pg.episodes.clone(),
        )
    });
    let old = p.get_watched();
    if detail {
        p.set_watched(on);
    }
    let previous = rows
        .map(|m| {
            let previous = mark_rows(&m, &id, detail, on);
            show_stop(w, &m);
            previous
        })
        .unwrap_or_default();
    crate::app::spawn_session(
        crate::catalog::catalog_set_flag(ctx().state(), ctx().server(), id.clone(), UserFlag::Watched, on),
        move |w, result| {
            if let Err(e) = result {
                undo_cards();
                PAGE.with(|pg| {
                    let pg = pg.borrow();
                    let p = w.global::<Item>();
                    if detail && pg.detail.as_ref().is_some_and(|d| d.content_id == id) && p.get_watched() == on {
                        p.set_watched(old);
                    }
                    if let Some(m) = &pg.episodes {
                        for (i, mut row) in m.iter().enumerate() {
                            if row.played == on
                                && let Some((_, played, progress)) = previous.iter().find(|v| v.0 == row.id.as_str())
                            {
                                row.played = *played;
                                row.progress = *progress;
                                m.set_row_data(i, row);
                            }
                        }
                        show_stop(w, m);
                    }
                });
                toast_error(&e);
            }
            crate::events::refresh_soon(std::time::Duration::ZERO, std::time::Duration::from_secs(1));
        },
    );
}

/// Set a flag optimistically; a failure puts it back.
fn set_flag(w: &AppWindow, flag: UserFlag, on: bool) {
    let Some(id) = PAGE.with(|pg| pg.borrow().detail.as_ref().map(|d| d.content_id.clone())) else {
        return;
    };
    if flag == UserFlag::Watched {
        return mark_watched(w, id, on);
    }
    let apply = move |w: &AppWindow, on: bool| {
        let p = w.global::<Item>();
        match flag {
            UserFlag::Watched => {}
            UserFlag::Favorite => p.set_favorite(on),
            UserFlag::Watchlist => p.set_watchlist(on),
            UserFlag::NotInterested => p.set_not_interested(on),
        }
    };
    apply(w, on);
    let target = id.clone();
    let server = ctx().server();
    crate::app::spawn_session(
        crate::catalog::catalog_set_flag(ctx().state(), server, id, flag, on),
        move |w, r| {
            if let Err(e) = r {
                if PAGE.with(|pg| pg.borrow().detail.as_ref().is_some_and(|d| d.content_id == target)) {
                    apply(w, !on);
                }
                toast_error(&e);
            }
        },
    );
}

pub fn wire(w: &AppWindow) {
    let p = w.global::<Item>();
    p.on_retry(crate::app::reload);
    p.on_play(|from_start| {
        let picked = PAGE.with(|pg| {
            let pg = pg.borrow();
            let d = pg.detail.as_ref()?;
            if PLAYABLE.contains(&d.kind.as_str()) {
                Some((d.content_id.clone(), pg.choice.clone(), pg.quality.clone()))
            } else {
                d.play_content_id.clone().map(|id| (id, None, None))
            }
        });
        match picked {
            Some((id, Some(choice), quality)) => crate::player::play_choice(id, from_start, choice, quality),
            Some((id, None, _)) => crate::player::play(id, from_start),
            None => {}
        }
    });
    let weak = w.as_weak();
    let pick = move |f: &dyn Fn(&WatchDetail, &mut play::Choice)| {
        PAGE.with(|pg| {
            let mut pg = pg.borrow_mut();
            let pg = &mut *pg;
            if let (Some(watch), Some(choice)) = (&pg.watch, pg.choice.as_mut()) {
                f(watch, choice);
            }
        });
        if let Some(w) = weak.upgrade() {
            tracks(&w);
        }
    };
    let pick = Rc::new(pick);
    let pk = pick.clone();
    p.on_choose_version(move |id| {
        pk(&|watch, choice| {
            if let Some(v) = watch.versions.iter().find(|v| v.file_id == id.as_str()) {
                let audio = play::default_audio(v);
                *choice = play::Choice {
                    file_id: v.file_id.clone(),
                    audio_index: audio,
                    subtitle_index: play::default_subtitle(watch, v, audio),
                };
            }
        });
    });
    let pk = pick.clone();
    p.on_choose_audio(move |i| {
        let Ok(i) = i.parse::<u32>() else { return };
        pk(&|watch, choice| {
            let Some(v) = watch.versions.iter().find(|v| v.file_id == choice.file_id) else {
                return;
            };
            // Forced subtitles follow the audio language; a subtitle picked by hand stays.
            let automatic = choice.subtitle_index == play::default_subtitle(watch, v, choice.audio_index);
            if automatic {
                choice.subtitle_index = play::default_subtitle(watch, v, Some(i));
            }
            choice.audio_index = Some(i);
        });
    });
    let pk = pick.clone();
    p.on_choose_subtitle(move |v| {
        let index = v.parse::<i64>().ok();
        pk(&|_, choice| choice.subtitle_index = index);
    });
    let weak = w.as_weak();
    p.on_choose_quality(move |q| {
        PAGE.with(|pg| {
            let mut pg = pg.borrow_mut();
            pg.quality = (q.as_str() != pg.default_quality).then(|| q.to_string());
        });
        if let Some(w) = weak.upgrade() {
            tracks(&w);
        }
    });
    let weak = w.as_weak();
    let flag_cb = move |flag: UserFlag, now: fn(&Item) -> bool| {
        let weak = weak.clone();
        move || {
            if let Some(w) = weak.upgrade() {
                let on = !now(&w.global::<Item>());
                set_flag(&w, flag, on);
            }
        }
    };
    p.on_toggle_watched(flag_cb(UserFlag::Watched, |p| p.get_watched()));
    p.on_toggle_favorite(flag_cb(UserFlag::Favorite, |p| p.get_favorite()));
    p.on_toggle_watchlist(flag_cb(UserFlag::Watchlist, |p| p.get_watchlist()));
    p.on_toggle_not_interested(flag_cb(UserFlag::NotInterested, |p| p.get_not_interested()));
    p.on_read(|| {
        let id = PAGE.with(|pg| {
            let pg = pg.borrow();
            let d = pg.detail.as_ref()?;
            if d.kind == "manga" {
                next_chapter(d).map(|c| c.content_id.clone())
            } else {
                Some(d.content_id.clone())
            }
        });
        if let Some(id) = id {
            crate::app::navigate(Route::Reader { id });
        }
    });
    // A manga chapter opens in the reader; an audiobook chapter (book seconds) starts the book there.
    p.on_read_chapter(|id| {
        let book = PAGE.with(|pg| {
            let pg = pg.borrow();
            pg.detail
                .as_ref()
                .filter(|d| d.kind == "audiobook")
                .map(|d| d.content_id.clone())
        });
        match (book, id.parse::<f64>()) {
            (Some(book), Ok(at)) => crate::player::play_at(book, at),
            _ => crate::app::navigate(Route::Reader { id: id.to_string() }),
        }
    });
    p.on_watch_together(|| {
        if let Some(id) = PAGE.with(|p| p.borrow().detail.as_ref().map(|d| d.content_id.clone())) {
            crate::party::start(id);
        }
    });
    let weak = w.as_weak();
    p.on_rate(move |stars| {
        let Some(w) = weak.upgrade() else { return };
        let Some(id) = PAGE.with(|pg| pg.borrow().detail.as_ref().map(|d| d.content_id.clone())) else {
            return;
        };
        let before = w.global::<Item>().get_stars();
        w.global::<Item>().set_stars(stars);
        let rating = (stars > 0).then_some(i64::from(stars));
        let target = id.clone();
        crate::app::spawn_session(
            crate::catalog::catalog_set_rating(ctx().state(), ctx().server(), id, rating),
            move |w, r| {
                if let Err(e) = r {
                    if PAGE.with(|pg| pg.borrow().detail.as_ref().is_some_and(|d| d.content_id == target)) {
                        w.global::<Item>().set_stars(before);
                    }
                    toast_error(&e);
                }
            },
        );
    });
    p.on_open_series(|| {
        if let Some(id) = PAGE.with(|pg| pg.borrow().detail.as_ref().and_then(|d| d.series_id.clone())) {
            crate::app::navigate(Route::Item { id });
        }
    });
    let weak = w.as_weak();
    p.on_choose_season(move |n| {
        let (Some(w), Ok(n)) = (weak.upgrade(), n.parse::<i64>()) else {
            return;
        };
        let Some(series) = PAGE.with(|pg| pg.borrow().series.clone()) else {
            return;
        };
        let p = w.global::<Item>();
        let seasons = p.get_seasons();
        for i in 0..seasons.row_count() {
            if let Some(mut c) = seasons.row_data(i) {
                c.selected = c.value == n.to_string().as_str();
                seasons.set_row_data(i, c);
            }
        }
        p.set_episodes(ModelRc::default());
        PAGE.with(|pg| pg.borrow_mut().episodes = None);
        load_episodes(&w, series, n);
    });
    p.on_retry_episodes(|| {
        if let Some(w) = ctx().win.upgrade()
            && let Some(s) = w.global::<Item>().get_seasons().iter().find(|s| s.selected)
        {
            w.global::<Item>().invoke_choose_season(s.value);
        }
    });
    p.on_episode_card(episode_card);
    p.on_play_episode(|id| crate::player::play(id.to_string(), false));
    p.on_open_episode(|id| crate::app::navigate(Route::Item { id: id.to_string() }));
    p.on_open_person(|id| {
        if !id.is_empty() {
            crate::app::navigate(Route::Person { id: id.to_string() });
        }
    });
    p.on_open_box_set(|| {
        if let Some((id, library)) = PAGE.with(|pg| pg.borrow().box_set.clone()) {
            crate::app::navigate(Route::BoxSet { id, library });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_season_line_stops_where_the_viewer_did() {
        let (seen, new) = ((true, 0.0), (false, 0.0));
        assert_eq!(stopped_at(&[new, new]), None, "not begun");
        assert_eq!(stopped_at(&[seen, (false, 0.4), new]), Some(1));
        assert_eq!(stopped_at(&[seen, seen, new]), Some(2), "the next one");
        assert_eq!(
            stopped_at(&[seen, new, seen, new]),
            Some(3),
            "a skipped episode is no second stop"
        );
        assert_eq!(stopped_at(&[new, seen]), None, "watched to its end");
        assert_eq!(stopped_at(&[]), None);
    }

    #[test]
    fn episode_actions_follow_watch_state_and_only_update_the_target() {
        let model = VecModel::from(vec![
            EpisodeRow {
                id: "a".into(),
                progress: 0.4,
                ..Default::default()
            },
            EpisodeRow {
                id: "b".into(),
                ..Default::default()
            },
        ]);
        let card = |i| episode_card(model.row_data(i).unwrap_or_default());
        let partial = card(0);
        assert_eq!(partial.play_id, "a");
        assert!(partial.can_play && partial.can_from_start && partial.can_watched && partial.can_unwatched);
        let previous = mark_rows(&model, "a", false, true);
        assert_eq!(previous, vec![("a".into(), false, 0.4)]);
        assert!(card(0).played && card(0).can_unwatched && !card(0).can_watched && !card(0).can_from_start);
        assert!(!card(1).played && !card(1).can_unwatched);
        mark_rows(&model, "series", true, true);
        assert!(card(0).played && card(1).played);
        mark_rows(&model, "series", true, false);
        assert!(model.iter().all(|e| !e.played && e.progress == 0.0));
    }

    #[test]
    fn qualities_stop_at_the_files_resolution() {
        assert_eq!(resolution_choices("1080p"), ["1080p", "720p", "480p"]);
        assert_eq!(resolution_choices("4K"), ["2160p", "1080p", "720p", "480p"]);
        assert_eq!(resolution_choices("SD"), ["2160p", "1080p", "720p", "480p"]);
        assert_eq!(resolution_choices("576p"), ["480p"]);
    }
}
