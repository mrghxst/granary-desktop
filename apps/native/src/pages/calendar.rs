//! The airing calendar (`getCalendar`): a Monday-first week of the viewer's days. Picking a day shows only that
//! day (the WebView build scrolled to it); picking it again shows the whole week.
use crate::app::{ctx, error_detail, spawn_page};
use crate::dates;
use crate::{Agenda, AppWindow, Card, Strings, WeekDay};
use granary_silo_api::catalog::{CalendarDay, CalendarEvent};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Default)]
struct Week {
    /// Day number (since 1970-01-01) of the Monday shown; 0 until the page first opens.
    monday: i64,
    days: Vec<CalendarDay>,
    /// Profile, week and filter `days` are for: read again, they stay on the page until the answer.
    of: String,
}

thread_local! {
    // shortcut: the week and filter last only while the app runs; persist them in Settings if asked for.
    static WEEK: RefCell<Week> = RefCell::new(Week::default());
}

fn today() -> i64 {
    let (y, m, d) = dates::today();
    dates::days_from_civil(y, m, d)
}

/// "S2 · E1" for an episode, "Season 2" for a season, "Film" for a movie, after a premiere/finale badge, then the
/// airing time.
fn line(a: &Agenda, e: &CalendarEvent) -> String {
    let mut parts: Vec<String> = e
        .badges
        .iter()
        .take(1)
        .map(|b| a.invoke_word(b.into()).to_string())
        .collect();
    if e.kind == "movie" {
        parts.push(a.invoke_word("movie".into()).into());
    } else if let Some(s) = e.season_number {
        parts.push(match e.episode_number {
            Some(n) => a.invoke_episode(s as i32, n as i32).into(),
            None => a.invoke_season(s as i32).into(),
        });
    } else if let Some(t) = e.episode_title.as_deref().filter(|t| !t.is_empty()) {
        parts.push(t.to_owned());
    }
    if let Some(t) = time(e) {
        parts.push(t);
    }
    parts.join(" · ")
}

/// The airing time on the viewer's clock when the server knows the instant, else the network's wall-clock time.
fn time(e: &CalendarEvent) -> Option<String> {
    if let Some(t) = e.air_at.as_deref().and_then(dates::unix_seconds) {
        let s = (t + dates::local_offset(t)).rem_euclid(86_400);
        return Some(format!("{:02}:{:02}", s / 3600, s / 60 % 60));
    }
    e.air_time.clone().filter(|t| !t.is_empty())
}

fn card(a: &Agenda, e: &CalendarEvent) -> Card {
    // An episode opens its series: an episode that has not aired has no page of its own.
    let id = if e.kind == "movie" {
        e.content_id.clone()
    } else {
        e.series_id.clone().unwrap_or_else(|| e.content_id.clone())
    };
    Card {
        id: id.into(),
        kind: if e.kind == "movie" { "movie" } else { "series" }.into(),
        title: e.title.as_str().into(),
        subtitle: line(a, e).into(),
        played: e.watched,
        ..Card::default()
    }
}

fn day_name(w: &AppWindow, day: i64) -> SharedString {
    let (_, m, d) = dates::civil_from_days(day);
    let a = w.global::<Agenda>();
    let name = a.invoke_day_name(
        a.invoke_weekday((day - dates::monday(day)) as i32, false),
        d,
        w.global::<Strings>().invoke_month(m),
    );
    if day == today() { a.invoke_today(name) } else { name }
}

fn range(w: &AppWindow, monday: i64) -> String {
    let s = w.global::<Strings>();
    let ((y1, m1, d1), (y2, m2, d2)) = (dates::civil_from_days(monday), dates::civil_from_days(monday + 6));
    if m1 == m2 {
        // Without a month the first day keeps its own form ("21." in German).
        let first = s.invoke_day(d1, SharedString::default());
        format!("{} – {}", first.trim_end(), s.invoke_date(y2, m2, d2))
    } else if y1 == y2 {
        format!(
            "{} – {}",
            s.invoke_day(d1, s.invoke_month(m1)),
            s.invoke_date(y2, m2, d2)
        )
    } else {
        format!("{} – {}", s.invoke_date(y1, m1, d1), s.invoke_date(y2, m2, d2))
    }
}

/// The week strip and the rows, from what is loaded and the picked day.
fn show(w: &AppWindow) {
    let a = w.global::<Agenda>();
    let picked = a.get_picked().to_string();
    WEEK.with(|wk| {
        let wk = wk.borrow();
        let strip: Vec<WeekDay> = (0..7)
            .map(|i| {
                let day = wk.monday + i;
                let date = dates::iso(day);
                let (_, m, d) = dates::civil_from_days(day);
                WeekDay {
                    count: wk
                        .days
                        .iter()
                        .find(|x| x.date == date)
                        .map_or(0, |x| x.items.len() as i32),
                    weekday: a.invoke_weekday(i as i32, true),
                    day: d,
                    today: day == today(),
                    name: a.invoke_day_name(
                        a.invoke_weekday(i as i32, false),
                        d,
                        w.global::<Strings>().invoke_month(m),
                    ),
                    date: date.into(),
                }
            })
            .collect();
        a.set_days(ModelRc::new(VecModel::from(strip)));
        a.set_range(range(w, wk.monday).into());
        let shown: Vec<&CalendarDay> = wk
            .days
            .iter()
            .filter(|d| !d.items.is_empty() && (picked.is_empty() || d.date == picked))
            .collect();
        let nothing = !picked.is_empty() && shown.is_empty() && !wk.days.is_empty();
        a.set_nothing_on(if nothing {
            dates::civil(&picked)
                .map(|(y, m, d)| day_name(w, dates::days_from_civil(y, m, d)))
                .unwrap_or_default()
        } else {
            SharedString::default()
        });
        let rows: Vec<_> = shown
            .iter()
            .filter_map(|d| {
                let (y, m, dd) = dates::civil(&d.date)?;
                let cards: Vec<Card> = d.items.iter().map(|e| card(&a, e)).collect();
                let refs = d.items.iter().map(|e| e.poster_url.clone()).collect();
                let model = Rc::new(VecModel::from(cards));
                crate::cards::fill(&model, refs);
                Some(crate::cards::section(
                    &d.date,
                    &day_name(w, dates::days_from_civil(y, m, dd)),
                    false,
                    false,
                    &model,
                ))
            })
            .collect();
        a.set_rows(ModelRc::new(VecModel::from(rows)));
    });
}

pub fn load(w: &AppWindow) {
    let a = w.global::<Agenda>();
    a.set_error("".into());
    a.set_loading(true);
    let filter = a.get_filter().to_string();
    let (monday, changed) = WEEK.with(|wk| {
        let mut wk = wk.borrow_mut();
        if wk.monday == 0 {
            wk.monday = dates::monday(today());
        }
        let of = format!("{} {} {filter}", crate::app::session_id(), wk.monday);
        let changed = wk.of != of || wk.days.is_empty();
        if changed {
            wk.days.clear();
            wk.of = of;
        }
        (wk.monday, changed)
    });
    if !a.get_picked().is_empty() && !(0..7).any(|i| dates::iso(monday + i) == a.get_picked().as_str()) {
        a.set_picked("".into());
    }
    if changed {
        show(w);
    }
    let server = ctx().server();
    spawn_page(
        crate::catalog::calendar_week(
            ctx().state(),
            server,
            dates::iso(monday),
            dates::iso(monday + 6),
            Some(filter),
            dates::zone(),
            None,
        ),
        move |w, res| {
            let a = w.global::<Agenda>();
            a.set_loading(false);
            match res {
                Ok(days) => WEEK.with(|wk| wk.borrow_mut().days = days),
                Err(e) => {
                    if !crate::app::reauth(&e) && changed {
                        a.set_error(
                            w.global::<crate::Errors>()
                                .invoke_message(e.code.clone().into(), error_detail(&e).into()),
                        );
                    }
                }
            }
            show(w);
            crate::commands::app_ready();
        },
    );
}

pub fn wire(w: &AppWindow) {
    let a = w.global::<Agenda>();
    a.on_retry(crate::app::reload);
    a.on_filter_changed(|_| crate::app::reload());
    a.on_week(|step| {
        WEEK.with(|wk| {
            let mut wk = wk.borrow_mut();
            wk.monday = if step == 0 {
                dates::monday(today())
            } else {
                wk.monday + 7 * i64::from(step)
            };
        });
        crate::app::reload();
    });
    let weak = w.as_weak();
    a.on_pick(move |day| {
        let Some(w) = weak.upgrade() else { return };
        let a = w.global::<Agenda>();
        a.set_picked(if a.get_picked() == day {
            SharedString::default()
        } else {
            day
        });
        show(&w);
    });
}
