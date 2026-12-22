//! Notifications: the profile's inbox, newest first. Opening an entry marks it read and goes to its episode, series
//! or the Requests page; "Mark all read" takes the list's `read_cutoff`. Marks show at once and are undone on failure.
use crate::app::{ctx, error_detail, spawn, spawn_page};
use crate::dates::{Ago, ago, now_seconds};
use crate::nav::Route;
use crate::{AppWindow, Inbox, Notice, Strings};
use granary_silo_api::catalog::NotificationItem;
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Default)]
struct List {
    items: Vec<NotificationItem>,
    cutoff: String,
    model: Option<Rc<VecModel<Notice>>>,
}

thread_local! {
    static LIST: RefCell<List> = RefCell::new(List::default());
}

fn flag(n: &NotificationItem, key: &str) -> String {
    n.reason_flags
        .get(key)
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_owned()
}

fn non_empty(s: Option<&String>) -> Option<String> {
    s.filter(|x| !x.is_empty()).cloned()
}

/// The headline and the line under it; a type this app does not know gets a general one.
fn words(i: &Inbox, n: &NotificationItem) -> (String, String) {
    let w = |k: &str| i.invoke_word(k.into()).to_string();
    match n.kind.as_str() {
        "episode.available" => {
            let code = match (n.season_number, n.episode_number) {
                (Some(s), Some(e)) => i.invoke_episode(s as i32, e as i32).to_string(),
                _ => String::new(),
            };
            let line: Vec<String> = [code, n.episode_title.clone().unwrap_or_default()]
                .into_iter()
                .filter(|x| !x.is_empty())
                .collect();
            let text = if line.is_empty() {
                w("newEpisode")
            } else {
                line.join(" · ")
            };
            (
                non_empty(n.series_title.as_ref()).unwrap_or_else(|| w("newEpisode")),
                text,
            )
        }
        "request.fulfilled" => (
            non_empty(n.series_title.as_ref())
                .or_else(|| Some(flag(n, "title")).filter(|t| !t.is_empty()))
                .unwrap_or_else(|| w("request")),
            w("fulfilled"),
        ),
        "request.approved" | "request.declined" => {
            let title = Some(flag(n, "title"))
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| w("request"));
            let reason = flag(n, "reason");
            let text = if n.kind == "request.approved" {
                w("approved")
            } else if reason.is_empty() {
                w("declined")
            } else {
                i.invoke_declined_because(reason.into()).to_string()
            };
            (title, text)
        }
        _ => (w("generic"), n.kind.clone()),
    }
}

fn when(w: &AppWindow, t: &str) -> SharedString {
    let i = w.global::<Inbox>();
    match ago(t, now_seconds()) {
        Some(Ago::Now) => i.invoke_word("now".into()),
        Some(Ago::Minutes(n)) => i.invoke_minutes_ago(n),
        Some(Ago::Hours(n)) => i.invoke_hours_ago(n),
        Some(Ago::Days(n)) => i.invoke_days_ago(n),
        Some(Ago::Date(y, m, d)) => w.global::<Strings>().invoke_date(y, m, d),
        None => SharedString::default(),
    }
}

/// Where an entry leads: the episode or series in the library, else Requests for a request's answer.
fn target(n: &NotificationItem) -> Option<Route> {
    if let Some(id) = non_empty(n.episode_id.as_ref()).or_else(|| non_empty(n.series_id.as_ref())) {
        return Some(Route::Item { id });
    }
    n.kind.starts_with("request.").then_some(Route::Requests)
}

/// Another profile: the last one's messages are not theirs.
pub fn forget(w: &AppWindow) {
    let i = w.global::<Inbox>();
    i.set_items(ModelRc::default());
    i.set_any_unread(false);
    LIST.with(|l| *l.borrow_mut() = List::default());
}

pub fn load(w: &AppWindow) {
    let i = w.global::<Inbox>();
    i.set_loading(true);
    i.set_error("".into());
    let server = ctx().server();
    spawn_page(crate::catalog::notifications_list(ctx().state(), server), |w, r| {
        let i = w.global::<Inbox>();
        i.set_loading(false);
        let list = match r {
            Ok(l) => l,
            Err(e) => {
                if !crate::app::reauth(&e) {
                    i.set_error(
                        w.global::<crate::Errors>()
                            .invoke_message(e.code.clone().into(), error_detail(&e).into()),
                    );
                }
                return;
            }
        };
        let (rows, refs): (Vec<Notice>, Vec<Option<String>>) = list
            .items
            .iter()
            .map(|n| {
                let (title, text) = words(&i, n);
                (
                    Notice {
                        id: n.id.as_str().into(),
                        title: title.into(),
                        text: text.into(),
                        when: when(w, &n.created_at),
                        unread: n.read_at.is_none(),
                        ..Notice::default()
                    },
                    n.poster_url.clone(),
                )
            })
            .unzip();
        let model = Rc::new(VecModel::from(rows));
        i.set_items(ModelRc::from(model.clone()));
        i.set_any_unread(list.items.iter().any(|n| n.read_at.is_none()));
        posters(&model, refs, ctx().page_gen());
        LIST.with(|l| {
            *l.borrow_mut() = List {
                items: list.items,
                cutoff: list.read_cutoff,
                model: Some(model),
            }
        });
        crate::commands::app_ready();
    });
}

fn posters(model: &Rc<VecModel<Notice>>, refs: Vec<Option<String>>, generation: u64) {
    let scale = ctx().scale();
    let (pw, ph) = ((40.0 * scale) as u32, (60.0 * scale) as u32);
    for (row, r) in refs.into_iter().enumerate() {
        let Some(reference) = r.filter(|r| !r.is_empty()) else {
            continue;
        };
        let (server, app) = (ctx().server(), ctx().app.clone());
        let id = model.row_data(row).map(|n| n.id);
        crate::shim::async_runtime::spawn(async move {
            let Some(px) = crate::art::load(&app, &server, &reference, pw, ph).await else {
                return;
            };
            crate::app::on_ui(move |_| {
                if ctx().page_gen() != generation {
                    return;
                }
                LIST.with(|l| {
                    let l = l.borrow();
                    let Some(m) = &l.model else { return };
                    if let Some(mut n) = m.row_data(row)
                        && Some(&n.id) == id.as_ref()
                    {
                        n.image = slint::Image::from_rgba8(px);
                        n.has_image = true;
                        m.set_row_data(row, n);
                    }
                });
            });
        });
    }
}

/// Show entries `ids` as read (or unread again), and whether any stay unread.
fn mark(w: &AppWindow, ids: &[String], read: bool) {
    LIST.with(|l| {
        let l = l.borrow();
        let Some(m) = &l.model else { return };
        for row in 0..m.row_count() {
            if let Some(mut n) = m.row_data(row)
                && ids.iter().any(|id| n.id == id.as_str())
            {
                n.unread = !read;
                m.set_row_data(row, n);
            }
        }
        w.global::<Inbox>().set_any_unread(m.iter().any(|n| n.unread));
    });
}

pub fn wire(w: &AppWindow) {
    let i = w.global::<Inbox>();
    i.on_retry(crate::app::reload);
    let weak = w.as_weak();
    i.on_open(move |id| {
        let Some(w) = weak.upgrade() else { return };
        let Some((unread, to)) = LIST.with(|l| {
            let l = l.borrow();
            let n = l.items.iter().find(|n| n.id == id.as_str())?;
            let shown = l
                .model
                .as_ref()
                .and_then(|m| m.iter().find(|x| x.id == id))
                .is_some_and(|x| x.unread);
            Some((shown, target(n)))
        }) else {
            return;
        };
        if unread {
            let ids = vec![id.to_string()];
            mark(&w, &ids, true);
            let (server, page) = (ctx().server(), ctx().page_gen());
            spawn(
                crate::catalog::notification_read(ctx().state(), server, id.to_string()),
                move |w, r| match r {
                    Ok(()) => crate::pages::shell::refresh_unread(),
                    // A page loaded since then already shows the server's state.
                    Err(_) if ctx().page_gen() == page => mark(w, &ids, false),
                    Err(_) => crate::pages::shell::refresh_unread(),
                },
            );
        }
        if let Some(route) = to {
            crate::app::navigate(route);
        }
    });
    let weak = w.as_weak();
    i.on_read_all(move || {
        let Some(w) = weak.upgrade() else { return };
        let (cutoff, ids) = LIST.with(|l| {
            let l = l.borrow();
            let ids: Vec<String> = l
                .model
                .as_ref()
                .map(|m| m.iter().filter(|n| n.unread).map(|n| n.id.to_string()).collect())
                .unwrap_or_default();
            (l.cutoff.clone(), ids)
        });
        if cutoff.is_empty() {
            return;
        }
        mark(&w, &ids, true);
        let (server, page) = (ctx().server(), ctx().page_gen());
        spawn(
            crate::catalog::notifications_read_all(ctx().state(), server, cutoff),
            move |w, r| match r {
                Ok(()) => crate::pages::shell::refresh_unread(),
                Err(e) => {
                    if ctx().page_gen() == page {
                        mark(w, &ids, false);
                    }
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
    fn entries_lead_to_their_episode_series_or_requests() {
        let n = |kind: &str, episode: Option<&str>, series: Option<&str>| NotificationItem {
            kind: kind.into(),
            episode_id: episode.map(str::to_owned),
            series_id: series.map(str::to_owned),
            ..NotificationItem::default()
        };
        assert_eq!(
            target(&n("episode.available", Some("e1"), Some("s1"))),
            Some(Route::Item { id: "e1".into() })
        );
        assert_eq!(
            target(&n("request.fulfilled", None, Some("s1"))),
            Some(Route::Item { id: "s1".into() })
        );
        assert_eq!(target(&n("request.declined", None, None)), Some(Route::Requests));
        assert_eq!(target(&n("something.else", None, None)), None);
    }
}
