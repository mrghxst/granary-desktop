//! Requests: the provider's Discover rows, a search, and the account's own requests (`createRequest`,
//! `cancelRequest`). A series request covers every aired season the library does not have in full, as in the
//! WebView build; the web app's title detail, season choice, follow and browse-by-genre pages are left out.
use crate::app::{ctx, error_detail, spawn_page, spawn_session};
use crate::nav::Route;
use crate::{AppWindow, Ask, Offer, OfferRow, Requests, Strings};
use granary_silo_api::catalog::{RequestMediaResult, TitleRequest, TitleRequestCreate};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::rc::Rc;

/// Request states the requester can still withdraw.
const OPEN: [&str; 3] = ["pending", "approved", "processing"];

#[derive(Default)]
struct Page {
    /// Every offer on screen by its key ("d<row>:<i>" or "s:<i>"), and the model row that shows it.
    offers: Vec<(String, RequestMediaResult, Rc<VecModel<Offer>>, usize)>,
    mine: Option<Rc<VecModel<Ask>>>,
    /// Bumped by each search, so a slow answer to an older one is dropped.
    search: u64,
}

thread_local! {
    static PAGE: RefCell<Page> = RefCell::new(Page::default());
}

/// The provider's posters are TMDB paths; the host fetches them like any other artwork.
fn poster(path: Option<&str>) -> Option<String> {
    path.filter(|p| !p.is_empty())
        .map(|p| format!("https://image.tmdb.org/t/p/w342{p}"))
}

fn kind_word(w: &AppWindow, media_type: &str) -> SharedString {
    w.global::<Requests>()
        .invoke_word(if media_type == "movie" { "movie" } else { "series" }.into())
}

fn offer(w: &AppWindow, key: String, r: &RequestMediaResult) -> Offer {
    let in_library = r.availability == "available" && r.library_content_id.as_deref().is_some_and(|x| !x.is_empty());
    let state = r.request.state.clone().unwrap_or_default();
    let meta: Vec<String> = [
        r.year.map(|y| y.to_string()).unwrap_or_default(),
        kind_word(w, &r.media_type).into(),
    ]
    .into_iter()
    .filter(|x| !x.is_empty())
    .collect();
    Offer {
        key: if in_library {
            r.library_content_id.clone().unwrap_or_default()
        } else {
            key
        }
        .into(),
        title: r.title.as_str().into(),
        meta: meta.join(" · ").into(),
        action: if in_library {
            "library"
        } else if !state.is_empty() {
            "state"
        } else if r.request.requestable {
            "request"
        } else {
            "none"
        }
        .into(),
        state: state.into(),
        ..Offer::default()
    }
}

/// A model of offers with their posters loading; each offer is remembered under its key for Request.
fn offers(w: &AppWindow, prefix: &str, list: &[RequestMediaResult]) -> Rc<VecModel<Offer>> {
    let rows: Vec<Offer> = list
        .iter()
        .enumerate()
        .map(|(i, r)| offer(w, format!("{prefix}:{i}"), r))
        .collect();
    let model = Rc::new(VecModel::from(rows));
    PAGE.with(|p| {
        let mut p = p.borrow_mut();
        for (i, r) in list.iter().enumerate() {
            p.offers.push((format!("{prefix}:{i}"), r.clone(), model.clone(), i));
        }
    });
    let refs = list
        .iter()
        .enumerate()
        .map(|(i, r)| (format!("{prefix}:{i}"), poster(r.poster_path.as_deref())))
        .collect();
    pictures(refs, |key, img| {
        set_offer(key, |o| {
            o.image = img;
            o.has_image = true;
        })
    });
    model
}

/// Load posters (by the key of the row that shows each) and hand each to `apply` on the UI thread, while the page is
/// still the one that asked.
fn pictures(refs: Vec<(String, Option<String>)>, apply: fn(&str, slint::Image)) {
    let generation = ctx().page_gen();
    let scale = ctx().scale();
    let (pw, ph) = ((160.0 * scale) as u32, (240.0 * scale) as u32);
    for (key, r) in refs {
        let Some(reference) = r else { continue };
        let (server, app) = (ctx().server(), ctx().app.clone());
        crate::shim::async_runtime::spawn(async move {
            let Some(px) = crate::art::load(&app, &server, &reference, pw, ph).await else {
                return;
            };
            crate::app::on_ui(move |_| {
                if ctx().page_gen() == generation {
                    apply(&key, slint::Image::from_rgba8(px));
                }
            });
        });
    }
}

fn failed(w: &AppWindow, e: &crate::silo::CommandError) {
    let r = w.global::<Requests>();
    r.set_loading(false);
    if !crate::app::reauth(e) {
        r.set_error(
            w.global::<crate::Errors>()
                .invoke_message(e.code.clone().into(), error_detail(e).into()),
        );
    }
}

/// Another profile: what the last one searched and asked for is not theirs.
pub fn forget(w: &AppWindow) {
    let r = w.global::<Requests>();
    r.set_rows(ModelRc::default());
    r.set_results(ModelRc::default());
    r.set_mine(ModelRc::default());
    r.set_query("".into());
    r.set_searched("".into());
    PAGE.with(|p| *p.borrow_mut() = Page::default());
}

pub fn load(w: &AppWindow) {
    let r = w.global::<Requests>();
    r.set_status("".into());
    r.set_error("".into());
    r.set_loading(false);
    PAGE.with(|p| *p.borrow_mut() = Page::default());
    let server = ctx().server();
    spawn_page(crate::catalog::request_status(ctx().state(), server), |w, res| {
        let s = match res {
            Ok(s) => s,
            Err(e) => return failed(w, &e),
        };
        let why = if s.state == "not_configured" || s.state == "unsupported" {
            "not_configured"
        } else if s.state == "disabled" || !s.requests_enabled {
            "disabled"
        } else if !s.allowed {
            "not_allowed"
        } else {
            "ready"
        };
        let r = w.global::<Requests>();
        r.set_status(why.into());
        if why == "ready" {
            show_tab(w, &r.get_tab());
        }
        crate::commands::app_ready();
    });
}

/// Live updates: only the account's own requests can have changed.
pub fn refresh(w: &AppWindow) {
    let r = w.global::<Requests>();
    if r.get_status() == "ready" && r.get_tab() == "mine" {
        mine(w);
    }
}

fn show_tab(w: &AppWindow, tab: &str) {
    let r = w.global::<Requests>();
    r.set_error("".into());
    // A search still waiting for typing to pause belongs to the tab just left.
    PAGE.with(|p| p.borrow_mut().search += 1);
    match tab {
        "discover" => discover(w),
        "mine" => mine(w),
        _ => search(w, r.get_query().to_string()),
    }
}

fn discover(w: &AppWindow) {
    let r = w.global::<Requests>();
    r.set_loading(true);
    let server = ctx().server();
    spawn_page(crate::catalog::request_discover(ctx().state(), server), |w, res| {
        let r = w.global::<Requests>();
        // Another tab by now, with its own offers and spinner.
        if r.get_tab() != "discover" {
            return;
        }
        r.set_loading(false);
        let sections = match res {
            Ok(s) => s,
            Err(e) => return failed(w, &e),
        };
        PAGE.with(|p| p.borrow_mut().offers.clear());
        let rows: Vec<OfferRow> = sections
            .iter()
            .enumerate()
            .filter(|(_, s)| !s.results.is_empty())
            .map(|(i, s)| OfferRow {
                title: s.title.as_str().into(),
                offers: ModelRc::from(offers(w, &format!("d{}.{i}", ctx().page_gen()), &s.results)),
            })
            .collect();
        r.set_rows(ModelRc::new(VecModel::from(rows)));
    });
}

fn search(w: &AppWindow, q: String) {
    let q = q.trim().to_owned();
    let r = w.global::<Requests>();
    let n = PAGE.with(|p| {
        let mut p = p.borrow_mut();
        p.offers.retain(|(key, ..)| !key.starts_with('s'));
        p.search += 1;
        p.search
    });
    r.set_results(ModelRc::default());
    if q.is_empty() {
        r.set_searched("".into());
        r.set_loading(false);
        return;
    }
    r.set_loading(true);
    let server = ctx().server();
    let asked = q.clone();
    spawn_page(
        crate::catalog::request_search(ctx().state(), server, q, None, None),
        move |w, res| {
            if PAGE.with(|p| p.borrow().search) != n {
                return;
            }
            let r = w.global::<Requests>();
            r.set_loading(false);
            r.set_searched(asked.as_str().into());
            match res {
                Ok(page) => r.set_results(ModelRc::from(offers(
                    w,
                    &format!("s{}-{n}", ctx().page_gen()),
                    &page.results,
                ))),
                Err(e) => failed(w, &e),
            }
        },
    );
}

fn ask(w: &AppWindow, t: &TitleRequest) -> Ask {
    let r = w.global::<Requests>();
    let date = crate::dates::local_civil(&t.created_at)
        .map(|(y, m, d)| {
            r.invoke_requested_on(w.global::<Strings>().invoke_date(y, m, d))
                .to_string()
        })
        .unwrap_or_default();
    let seasons = if t.seasons.is_empty() {
        String::new()
    } else {
        let list: Vec<String> = t.seasons.iter().map(i64::to_string).collect();
        r.invoke_seasons(list.join(", ").into()).to_string()
    };
    let details: Vec<String> = [
        t.year.map(|y| y.to_string()).unwrap_or_default(),
        kind_word(w, &t.media_type).into(),
        seasons,
        date,
    ]
    .into_iter()
    .filter(|x| !x.is_empty())
    .collect();
    let percent = match (&t.download, t.state.as_str()) {
        (Some(d), "processing") => d.percent.map(|p| format!("{p} %")).unwrap_or_default(),
        _ => String::new(),
    };
    Ask {
        id: t.id.as_str().into(),
        title: t.title.as_str().into(),
        details: details.join(" · ").into(),
        reason: t.outcome_reason.clone().unwrap_or_default().into(),
        percent: percent.into(),
        state: t.state.as_str().into(),
        can_cancel: OPEN.contains(&t.state.as_str()),
        busy: false,
        library_id: t.library_content_id.clone().unwrap_or_default().into(),
        ..Ask::default()
    }
}

fn mine(w: &AppWindow) {
    let r = w.global::<Requests>();
    r.set_loading(true);
    let server = ctx().server();
    spawn_page(crate::catalog::request_list(ctx().state(), server), |w, res| {
        let r = w.global::<Requests>();
        if r.get_tab() != "mine" {
            return;
        }
        r.set_loading(false);
        let list = match res {
            Ok(l) => l,
            Err(e) => return failed(w, &e),
        };
        let model = Rc::new(VecModel::from(list.iter().map(|t| ask(w, t)).collect::<Vec<_>>()));
        let refs = list
            .iter()
            .map(|t| (t.id.clone(), poster(t.poster_path.as_deref())))
            .collect();
        pictures(refs, |id, img| {
            set_ask(id, |a| {
                a.image = img;
                a.has_image = true;
            })
        });
        r.set_mine(ModelRc::from(model.clone()));
        PAGE.with(|p| p.borrow_mut().mine = Some(model));
    });
}

/// Change one offer on screen.
fn set_offer(key: &str, f: impl FnOnce(&mut Offer)) {
    PAGE.with(|p| {
        let p = p.borrow();
        if let Some((_, _, m, row)) = p.offers.iter().find(|(k, ..)| k == key)
            && let Some(mut o) = m.row_data(*row)
        {
            f(&mut o);
            m.set_row_data(*row, o);
        }
    });
}

fn request(key: String) {
    let Some(r) = PAGE.with(|p| {
        p.borrow()
            .offers
            .iter()
            .find(|(k, ..)| *k == key)
            .map(|(_, r, ..)| r.clone())
    }) else {
        return;
    };
    set_offer(&key, |o| {
        o.action = "busy".into();
        o.error = "".into();
    });
    let body = TitleRequestCreate {
        media_type: r.media_type.clone(),
        tmdb_id: r.tmdb_id,
        title: r.title.clone(),
        year: r.year,
        overview: r.overview.clone().filter(|x| !x.is_empty()),
        poster_path: r.poster_path.clone().filter(|x| !x.is_empty()),
        backdrop_path: r.backdrop_path.clone().filter(|x| !x.is_empty()),
    };
    let server = ctx().server();
    spawn_session(
        crate::catalog::request_create(ctx().state(), server, body),
        move |w, res| match res {
            Ok(made) => set_offer(&key, |o| {
                o.action = "state".into();
                o.state = if made.state.is_empty() {
                    "pending".into()
                } else {
                    made.state.into()
                };
            }),
            Err(e) => {
                let text = w
                    .global::<crate::Errors>()
                    .invoke_message(e.code.clone().into(), error_detail(&e).into());
                set_offer(&key, |o| {
                    o.action = "request".into();
                    o.error = text;
                });
            }
        },
    );
}

fn set_ask(id: &str, f: impl FnOnce(&mut Ask)) {
    PAGE.with(|p| {
        let p = p.borrow();
        let Some(m) = &p.mine else { return };
        if let Some(row) = m.iter().position(|a| a.id == id)
            && let Some(mut a) = m.row_data(row)
        {
            f(&mut a);
            m.set_row_data(row, a);
        }
    });
}

pub fn wire(w: &AppWindow) {
    let r = w.global::<Requests>();
    r.on_retry(crate::app::reload);
    let weak = w.as_weak();
    r.on_tab_changed(move |t| {
        if let Some(w) = weak.upgrade() {
            show_tab(&w, &t);
        }
    });
    let weak = w.as_weak();
    r.on_search(move |q| {
        // The search runs once typing pauses (350 ms), as in the WebView build.
        let n = PAGE.with(|p| {
            let mut p = p.borrow_mut();
            p.search += 1;
            p.search
        });
        let weak = weak.clone();
        slint::Timer::single_shot(std::time::Duration::from_millis(350), move || {
            if PAGE.with(|p| p.borrow().search) == n
                && crate::app::current() == Some(Route::Requests)
                && let Some(w) = weak.upgrade()
            {
                search(&w, q.to_string());
            }
        });
    });
    r.on_request(|key| request(key.to_string()));
    r.on_open_library(|id| {
        if !id.is_empty() {
            crate::app::navigate(Route::Item { id: id.to_string() });
        }
    });
    r.on_cancel(|id| {
        let id = id.to_string();
        set_ask(&id, |a| a.busy = true);
        let server = ctx().server();
        spawn_session(
            crate::catalog::request_cancel(ctx().state(), server, id.clone()),
            move |w, res| match res {
                Ok(t) => {
                    let line = ask(w, &t);
                    set_ask(&id, |a| {
                        let (image, has_image) = (a.image.clone(), a.has_image);
                        *a = line;
                        a.image = image;
                        a.has_image = has_image;
                    });
                }
                Err(e) => {
                    set_ask(&id, |a| a.busy = false);
                    crate::app::toast_error(&e);
                }
            },
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_posters_are_tmdb_urls() {
        assert_eq!(
            poster(Some("/abc.jpg")).as_deref(),
            Some("https://image.tmdb.org/t/p/w342/abc.jpg")
        );
        assert_eq!(poster(Some("")), None);
        assert_eq!(poster(None), None);
    }
}
