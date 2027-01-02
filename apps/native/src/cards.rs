//! Title cards from catalog items (the WebView's PosterCard rules), and filling their artwork in once it arrives.
use crate::app::{ctx, on_ui};
use crate::{Card, Section};
use granary_silo_api::catalog::{CatalogItem, CatalogItemOverlay, HomeDismissal, HomeSurface};
use slint::{Model, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::{Rc, Weak};

/// Card artwork widths in logical px (poster 160, wide 288), as drawn in cards.slint.
pub const POSTER_W: f32 = 160.0;
pub const WIDE_W: f32 = 288.0;

/// Items kept per generation; the older generation is dropped when the newer one is full.
const ITEMS_KEPT: usize = 10_000;

/// Card models by id and by address (stable while the weak reference is kept), and the last id.
#[derive(Default)]
struct Models {
    last: u64,
    by_id: HashMap<u64, Weak<VecModel<Card>>>,
    ids: HashMap<*const VecModel<Card>, u64>,
}

thread_local! {
    /// The items behind the cards on screen (card actions need more than the card shows).
    /// The newer and the older generation.
    static ITEMS: RefCell<[HashMap<String, CatalogItem>; 2]> = RefCell::default();
    static MODELS: RefCell<Models> = RefCell::default();
    /// Cards (model id and row) whose picture is asked for again soon.
    static RETRIES: RefCell<HashSet<(u64, usize)>> = RefCell::default();
}

/// The item behind a card (UI thread).
pub fn item(id: &str) -> Option<CatalogItem> {
    ITEMS.with(|m| m.borrow().iter().find_map(|g| g.get(id)).cloned())
}

/// A different server or profile: the remembered items are not theirs.
pub fn forget_items() {
    crate::app::on_ui(|_| drop(ITEMS.take()));
}

fn remember(item: &CatalogItem) {
    ITEMS.with(|m| {
        let mut m = m.borrow_mut();
        // Bounded: a long session browsing many pages must not keep every item.
        if m[0].len() >= ITEMS_KEPT {
            m[1] = std::mem::take(&mut m[0]);
        }
        m[0].insert(item.content_id.clone(), item.clone());
    });
}

/// Remember a card model so artwork arriving later can find it (UI thread). Dead models are pruned on the way.
pub fn register(model: &Rc<VecModel<Card>>) -> u64 {
    MODELS.with(|m| {
        let mut m = m.borrow_mut();
        if let Some(&id) = m.ids.get(&Rc::as_ptr(model)) {
            return id;
        }
        m.last += 1;
        let id = m.last;
        if id.is_multiple_of(64) {
            let Models { by_id, ids, .. } = &mut *m;
            ids.retain(|_, id| by_id.get(id).is_some_and(|w| w.strong_count() > 0));
            by_id.retain(|_, w| w.strong_count() > 0);
        }
        m.by_id.insert(id, Rc::downgrade(model));
        m.ids.insert(Rc::as_ptr(model), id);
        id
    })
}

fn registered(id: u64) -> Option<Rc<VecModel<Card>>> {
    MODELS.with(|m| m.borrow().by_id.get(&id).and_then(Weak::upgrade))
}

/// Update every visible copy, including duplicates across home shelves. Only retain
/// the old flags for rollback so a failed request never discards newly loaded art.
pub fn mark_watched(id: &str, on: bool) -> impl FnOnce() + Send + use<> {
    let mut undo = Vec::new();
    MODELS.with(|models| {
        for (&key, weak) in &models.borrow().by_id {
            let Some(model) = weak.upgrade() else { continue };
            for (index, mut card) in model.iter().enumerate() {
                if card.id != id {
                    continue;
                }
                undo.push((
                    key,
                    index,
                    card.played,
                    card.unwatched,
                    card.progress,
                    card.can_from_start,
                    card.can_unwatched,
                ));
                card.played = on;
                card.unwatched = 0;
                card.progress = 0.0;
                card.can_from_start = false;
                card.can_watched = !on;
                card.can_unwatched = on;
                model.set_row_data(index, card);
            }
        }
    });
    let id = id.to_owned();
    move || {
        for (key, index, played, unwatched, progress, restart, unwatch) in undo {
            if let Some(model) = registered(key)
                && let Some(mut card) = model.row_data(index)
                && card.id.as_str() == id
                && card.played == on
            {
                card.played = played;
                card.unwatched = unwatched;
                card.progress = progress;
                card.can_from_start = restart;
                card.can_watched = !played;
                card.can_unwatched = unwatch;
                model.set_row_data(index, card);
            }
        }
    }
}

/// The dismissal for a card on a home surface, when the server has what it needs to anchor it: next-up cards hold
/// for their series, progress cards for their progress stamp (`internal/apiv2/home.go@6791aac` L72-75).
pub fn dismissal(item: &CatalogItem, surface: &str) -> Option<HomeDismissal> {
    let surface = match surface {
        "continue_watching" => HomeSurface::ContinueWatching,
        "next_up" => HomeSurface::NextUp,
        _ => return None,
    };
    if item.item_source.as_deref() == Some("next_up") || surface == HomeSurface::NextUp {
        return item.series_id.clone().map(|series_id| HomeDismissal {
            surface: HomeSurface::NextUp,
            item_id: item.content_id.clone(),
            series_id: Some(series_id),
            progress_updated_at: None,
        });
    }
    item.progress_updated_at.clone().map(|stamp| HomeDismissal {
        surface: HomeSurface::ContinueWatching,
        item_id: item.content_id.clone(),
        series_id: None,
        progress_updated_at: Some(stamp),
    })
}

/// "1h 50m" / "45m".
pub fn runtime_label(minutes: i64) -> Option<String> {
    if minutes <= 0 {
        return None;
    }
    let (h, m) = (minutes / 60, minutes % 60);
    Some(match (h, m) {
        (0, m) => format!("{m}m"),
        (h, 0) => format!("{h}h"),
        (h, m) => format!("{h}h {m}m"),
    })
}

pub fn codec_name(codec: &str) -> String {
    let known = match codec.to_lowercase().as_str() {
        "truehd" => "TrueHD",
        "eac3" => "DD+",
        "ac3" => "DD",
        "dts" => "DTS",
        "dts-hd ma" => "DTS-HD MA",
        "dtshd" => "DTS-HD",
        "aac" => "AAC",
        "flac" => "FLAC",
        "opus" => "Opus",
        "mp3" => "MP3",
        "vorbis" => "Vorbis",
        "pcm_s16le" | "pcm_s24le" => "PCM",
        "subrip" | "srt" => "SRT",
        "ass" => "ASS",
        "ssa" => "SSA",
        "hdmv_pgs_subtitle" | "pgssub" | "pgs" => "PGS",
        "dvd_subtitle" | "dvdsub" => "VobSub",
        "mov_text" => "TX3G",
        "webvtt" => "VTT",
        _ => return codec.to_uppercase(),
    };
    known.to_owned()
}

/// Technical tags (resolution, HDR, audio, edition) from an item's overlay summary.
pub fn quality_tags(o: Option<&CatalogItemOverlay>) -> Vec<String> {
    let Some(o) = o else { return Vec::new() };
    let codec = o.audio.as_deref().map(|a| {
        if a.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            codec_name(a)
        } else {
            a.to_owned()
        }
    });
    let audio = [codec, o.audio_channels.clone()]
        .into_iter()
        .flatten()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    [
        o.resolution.clone(),
        o.hdr.clone(),
        (!audio.is_empty()).then_some(audio),
        o.edition.clone(),
    ]
    .into_iter()
    .flatten()
    .filter(|s| !s.is_empty())
    .collect()
}

fn duration(item: &CatalogItem) -> f64 {
    item.duration_seconds
        .unwrap_or_else(|| item.runtime.map_or(0.0, |r| r as f64 * 60.0))
}

/// An audiobook card's detail line: the time left while partway through (first), else the length; else the year.
fn book_status(item: &CatalogItem) -> (String, String) {
    let d = duration(item);
    let played = item.user_state.as_ref().is_some_and(|u| u.played);
    let pos = if played {
        0.0
    } else {
        item.position_seconds.unwrap_or(0.0)
    };
    if pos > 0.0 && d > 0.0 {
        let minutes = ((d - pos) / 60.0).round().max(1.0) as i64;
        return (runtime_label(minutes).unwrap_or_default(), String::new());
    }
    let plain = runtime_label(item.runtime.unwrap_or((d / 60.0).round() as i64))
        .or_else(|| item.year.map(|y| y.to_string()))
        .unwrap_or_default();
    (String::new(), plain)
}

fn subtitle(item: &CatalogItem) -> String {
    if item.kind == "episode"
        && let (Some(s), Some(e)) = (item.season_number, item.episode_number)
    {
        return format!("{} · S{s}:E{e}", item.series_title.as_deref().unwrap_or(""));
    }
    item.year.map(|y| y.to_string()).unwrap_or_default()
}

/// The card for an item and the artwork reference to load for it. `surface` is the home surface it sits on.
pub fn card(item: &CatalogItem, wide: bool, surface: &str) -> (Card, Option<String>) {
    remember(item);
    let book = !wide && item.kind == "audiobook";
    let art = if wide {
        item.backdrop_url
            .clone()
            .or_else(|| item.series_poster_url.clone())
            .or_else(|| item.poster_url.clone())
    } else {
        item.poster_url.clone().or_else(|| item.series_poster_url.clone())
    };
    let d = duration(item);
    let played = item.user_state.as_ref().is_some_and(|u| u.played);
    let pos = item.position_seconds.unwrap_or(0.0);
    let progress = if pos > 0.0 && d > 0.0 {
        (pos / d).min(1.0) as f32
    } else {
        0.0
    };
    let partly = item.user_state.as_ref().and_then(|u| u.watched_count).unwrap_or(0) > 0;
    // Only for a series that was started, as in Silo's web app: every new show would carry a number otherwise.
    let unwatched = if partly && !played && !wide {
        item.user_state.as_ref().and_then(|u| u.unplayed_count).unwrap_or(0)
    } else {
        0
    };
    let dismissable = dismissal(item, surface).is_some();
    let tags = if wide || book {
        Vec::new()
    } else {
        quality_tags(item.overlay_summary.as_ref())
            .into_iter()
            .take(3)
            .collect()
    };
    // Books open in the reader from their page.
    let can_play = !matches!(item.kind.as_str(), "ebook" | "manga");
    let (left, sub) = if book {
        book_status(item)
    } else {
        (String::new(), subtitle(item))
    };
    let c = Card {
        id: item.content_id.clone().into(),
        play_id: item
            .play_content_id
            .clone()
            .unwrap_or_else(|| item.content_id.clone())
            .into(),
        kind: item.kind.clone().into(),
        title: item.title.clone().into(),
        subtitle: sub.into(),
        time_left: left.into(),
        author: if book && !item.authors.is_empty() {
            item.authors.join(", ")
        } else {
            String::new()
        }
        .into(),
        image: Default::default(),
        has_image: false,
        wide,
        square: item.kind == "audiobook" && (book || item.backdrop_url.is_none()),
        progress,
        played,
        unwatched: unwatched.clamp(0, 9999) as i32,
        tags: ModelRc::new(VecModel::from(
            tags.into_iter().map(SharedString::from).collect::<Vec<_>>(),
        )),
        surface: surface.into(),
        can_play,
        can_from_start: can_play && pos > 0.0,
        can_watched: !played,
        can_unwatched: played || pos > 0.0 || partly,
        can_dismiss: dismissable,
    };
    (c, art)
}

/// Load the artwork of `cards` (aligned with `refs`) into `model` as it arrives. UI thread.
pub fn fill(model: &Rc<VecModel<Card>>, refs: Vec<Option<String>>) {
    fill_range(model, 0, refs);
}

pub fn fill_range(model: &Rc<VecModel<Card>>, start: usize, refs: Vec<Option<String>>) {
    let id = register(model);
    let server = ctx().server();
    let scale = ctx().scale();
    for (i, r) in refs.into_iter().enumerate() {
        let Some(reference) = r else { continue };
        let i = start + i;
        let Some(mut c) = model.row_data(i) else { continue };
        // Allow for fitted grid columns and resampling without increasing wide or book textures.
        let w = if c.wide {
            WIDE_W
        } else if c.square {
            POSTER_W
        } else {
            POSTER_W * 1.25
        };
        let h = if c.wide {
            w * 9.0 / 16.0
        } else if c.square {
            w
        } else {
            w * 1.5
        };
        let (pw, ph) = ((w * scale).round() as u32, (h * scale).round() as u32);
        if let Some(px) = crate::art::cached(&server, &reference, pw, ph) {
            c.image = slint::Image::from_rgba8(px);
            c.has_image = true;
            model.set_row_data(i, c);
            continue;
        }
        let card_id = c.id.clone().to_string();
        let server = server.clone();
        let app = ctx().app.clone();
        crate::shim::async_runtime::spawn(async move {
            let mut backoff_ms = 1000u64;
            let px = loop {
                match crate::art::load_status(&app, &server, &reference, pw, ph).await {
                    crate::art::LoadResult::Ready(px) => break Some(px),
                    crate::art::LoadResult::Missing => break None,
                    crate::art::LoadResult::Retryable => {
                        if backoff_ms > 3000 {
                            let card_id = card_id.clone();
                            on_ui(move |_| {
                                let Some(m) = registered(id) else { return };
                                crate::pages::home::retry_art(&m, i, reference.clone());
                                retry_later(id, i, card_id, reference);
                            });
                            break None;
                        }
                        tokio::time::sleep(std::time::Duration::from_millis(backoff_ms)).await;
                        backoff_ms *= 3;
                    }
                }
            };
            let Some(px) = px else {
                return;
            };
            on_ui(move |_| {
                let Some(m) = registered(id) else { return };
                if let Some(mut c) = m.row_data(i)
                    && c.id == card_id.as_str()
                {
                    c.image = slint::Image::from_rgba8(px);
                    c.has_image = true;
                    m.set_row_data(i, c);
                }
            });
        });
    }
}

/// Ask again for a picture that failed for a while, if its card is still there without one (UI thread). One retry a
/// card, also when Home asked for it a second time meanwhile.
// shortcut: a picture the server always fails on is asked for twice a minute while its row exists, count tries if that
// shows up in a server's log.
fn retry_later(model: u64, index: usize, card_id: String, reference: String) {
    if !RETRIES.with(|r| r.borrow_mut().insert((model, index))) {
        return;
    }
    slint::Timer::single_shot(std::time::Duration::from_secs(30), move || {
        RETRIES.with(|r| r.borrow_mut().remove(&(model, index)));
        if let Some(m) = registered(model)
            && m.row_data(index)
                .is_some_and(|c| c.id == card_id.as_str() && !c.has_image)
        {
            fill_range(&m, index, vec![Some(reference)]);
        }
    });
}

/// Cards for `items` in a new model, artwork loading.
pub fn new_model(items: &[CatalogItem], wide: bool, surface: &str) -> Rc<VecModel<Card>> {
    let (cards, refs): (Vec<Card>, Vec<Option<String>>) = items.iter().map(|i| card(i, wide, surface)).unzip();
    let m = Rc::new(VecModel::from(cards));
    fill(&m, refs);
    m
}

pub fn section(id: &str, title: &str, wide: bool, link: bool, cards: &Rc<VecModel<Card>>) -> Section {
    Section {
        id: id.into(),
        title: title.into(),
        wide,
        link,
        cards: ModelRc::from(cards.clone()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn watched_change_and_rollback_reach_duplicate_posters() {
        let card = Card {
            id: "a".into(),
            progress: 0.25,
            unwatched: 3,
            can_watched: true,
            can_unwatched: true,
            can_from_start: true,
            ..Default::default()
        };
        let model = Rc::new(VecModel::from(vec![card.clone(), Card::default(), card]));
        assert_eq!(register(&model), register(&model));
        let rollback = mark_watched("a", true);
        assert_eq!(model.iter().map(|c| c.played).collect::<Vec<_>>(), [true, false, true]);
        assert!(model.iter().all(|c| c.unwatched == 0));
        rollback();
        assert!(model.iter().filter(|c| c.id == "a").all(|c| !c.played
            && c.can_watched
            && c.can_unwatched
            && c.can_from_start
            && c.unwatched == 3
            && c.progress == 0.25));
    }

    #[test]
    fn only_started_series_count_what_is_left() {
        let left = |watched, unplayed, played, wide| {
            let item = CatalogItem {
                user_state: Some(granary_silo_api::catalog::CatalogItemUserState {
                    played,
                    watched_count: watched,
                    unplayed_count: unplayed,
                    ..Default::default()
                }),
                ..Default::default()
            };
            super::card(&item, wide, "").0.unwatched
        };
        assert_eq!(left(Some(2), Some(8), false, false), 8);
        assert_eq!(left(Some(0), Some(8), false, false), 0);
        assert_eq!(left(Some(10), None, true, false), 0);
        assert_eq!(left(Some(2), Some(8), false, true), 0);
        assert_eq!(left(None, None, false, false), 0);
    }

    #[test]
    fn runtimes_read_like_the_web_app() {
        assert_eq!(runtime_label(110).as_deref(), Some("1h 50m"));
        assert_eq!(runtime_label(45).as_deref(), Some("45m"));
        assert_eq!(runtime_label(120).as_deref(), Some("2h"));
        assert_eq!(runtime_label(0), None);
    }

    #[test]
    fn quality_tags_name_codecs() {
        let o = CatalogItemOverlay {
            resolution: Some("4K".into()),
            hdr: Some("DV".into()),
            audio: Some("truehd".into()),
            audio_channels: Some("7.1".into()),
            ..Default::default()
        };
        assert_eq!(quality_tags(Some(&o)), ["4K", "DV", "TrueHD 7.1"]);
        assert!(quality_tags(None).is_empty());
    }
}
