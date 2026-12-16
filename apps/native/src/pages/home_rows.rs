//! The home rows editor (which rows show, in which order), after the WebView build's `HomeRowsEditor.tsx` and
//! `lib/homeRows.ts`. Renaming rows and building new ones stay in the web app; whatever it saved is kept.
use crate::app::{ctx, spawn_page};
use crate::{AppWindow, EditRow, HomePage};
use granary_silo_api::catalog::{HomeRowOverride, HomeRowOverrideWrite, HomeRowSetting, HomeRows};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

#[derive(Default)]
struct Edit {
    page: Option<HomeRows>,
    order: Vec<String>,
    hidden: HashSet<String>,
}

thread_local! {
    static EDIT: RefCell<Edit> = RefCell::new(Edit::default());
}

pub fn wire(w: &AppWindow) {
    let p = w.global::<HomePage>();
    p.on_edit_move(|i, by| {
        EDIT.with(|e| {
            let mut e = e.borrow_mut();
            let (from, to) = (i as usize, (i + by) as usize);
            if i >= 0 && i + by >= 0 && to < e.order.len() && from < e.order.len() {
                let id = e.order.remove(from);
                e.order.insert(to, id);
            }
        });
        show();
    });
    p.on_edit_toggle(|i| {
        EDIT.with(|e| {
            let mut e = e.borrow_mut();
            if let Some(id) = e.order.get(i as usize).cloned()
                && !e.hidden.remove(&id)
            {
                e.hidden.insert(id);
            }
        });
        show();
    });
    p.on_edit_cancel(close);
    p.on_edit_save(|| {
        let overrides = EDIT.with(|e| {
            let e = e.borrow();
            e.page
                .as_ref()
                .map(|p| build_overrides(&p.rows, &p.overrides, &e.order, &e.hidden, new_id))
        });
        if let Some(o) = overrides {
            write(crate::catalog::home_rows_save(ctx().state(), ctx().server(), o));
        }
    });
    p.on_edit_reset(|| {
        // The server profile is the source of truth. DELETE would erase the user's
        // web layout, including their custom shelves and positions.
        close();
        super::home::forget_cache();
        crate::app::on_ui(|w| {
            w.global::<crate::PageScroll>().set_y(0.0);
            super::home::reload_defaults(w);
        });
    });
}

pub fn open() {
    EDIT.with(|e| *e.borrow_mut() = Edit::default());
    crate::app::on_ui(|w| {
        let p = w.global::<HomePage>();
        p.set_editing(true);
        p.set_edit_loading(true);
        p.set_edit_busy(false);
        p.set_edit_error("".into());
        p.set_edit_list(ModelRc::default());
    });
    spawn_page(crate::catalog::home_rows(ctx().state(), ctx().server()), |w, r| {
        let p = w.global::<HomePage>();
        p.set_edit_loading(false);
        match r {
            Ok(mut page) => {
                page.rows.sort_by_key(|r| r.position);
                EDIT.with(|e| {
                    let mut e = e.borrow_mut();
                    e.order = page.rows.iter().map(|r| r.id.clone()).collect();
                    e.hidden = page.rows.iter().filter(|r| r.hidden).map(|r| r.id.clone()).collect();
                    e.page = Some(page);
                });
                show();
            }
            Err(e) => p.set_edit_error(error_text(w, &e)),
        }
    });
}

fn close() {
    EDIT.with(|e| *e.borrow_mut() = Edit::default());
    crate::app::on_ui(|w| w.global::<HomePage>().set_editing(false));
}

/// Save, then show the home page as it now is.
fn write(fut: impl std::future::Future<Output = crate::silo::CmdResult<()>> + Send + 'static) {
    crate::app::on_ui(|w| {
        let p = w.global::<HomePage>();
        p.set_edit_busy(true);
        p.set_edit_error("".into());
    });
    spawn_page(fut, move |w, r| {
        let p = w.global::<HomePage>();
        p.set_edit_busy(false);
        match r {
            Ok(()) => {
                close();
                super::home::forget_cache();
                // The page can get shorter (hidden rows); the scroll view does not clamp by itself.
                w.global::<crate::PageScroll>().set_y(0.0);
                crate::app::reload();
            }
            Err(e) => p.set_edit_error(error_text(w, &e)),
        }
    });
}

fn error_text(w: &AppWindow, e: &crate::silo::CommandError) -> slint::SharedString {
    w.global::<crate::Errors>()
        .invoke_message(e.code.clone().into(), crate::app::error_detail(e).into())
}

fn show() {
    let rows: Vec<EditRow> = EDIT.with(|e| {
        let e = e.borrow();
        let Some(page) = &e.page else { return Vec::new() };
        let by_id: HashMap<&str, &HomeRowSetting> = page.rows.iter().map(|r| (r.id.as_str(), r)).collect();
        e.order
            .iter()
            .filter_map(|id| by_id.get(id.as_str()))
            .map(|r| EditRow {
                id: r.id.clone().into(),
                title: [&r.title, &r.default_title, &r.section_type]
                    .into_iter()
                    .find(|t| !t.is_empty())
                    .cloned()
                    .unwrap_or_default()
                    .into(),
                featured: r.featured,
                hidden: e.hidden.contains(&r.id),
            })
            .collect()
    });
    crate::app::on_ui(move |w| w.global::<HomePage>().set_edit_list(ModelRc::new(VecModel::from(rows))));
}

fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// The write shape of a stored override: every member that is set, nothing that is empty.
fn to_write(o: &HomeRowOverride) -> HomeRowOverrideWrite {
    HomeRowOverrideWrite {
        id: o.id.clone(),
        section_id: o.section_id.clone(),
        position: o.position,
        hidden: o.hidden,
        removed: o.removed,
        section_type: o.section_type.clone(),
        title: o.title.clone(),
        featured: o.featured,
        item_limit: o.item_limit,
        config: o.config.clone(),
        is_user_added: o.is_user_added,
        user_section_type: o.user_section_type.clone(),
        user_title: o.user_title.clone(),
        user_config: o.user_config.clone(),
    }
}

/// The complete override set for the edit (`buildHomeOverrides`, after the web app's `profileOverrides.ts`): the set
/// replaces everything the profile saved, so every saved override is carried forward; administrator rows the profile
/// left alone get none, so the administrator's later changes still reach them. Positions are stored once the
/// profile has ordered the page (now or in an earlier save).
fn build_overrides(
    rows: &[HomeRowSetting],
    saved: &[HomeRowOverride],
    order: &[String],
    hidden: &HashSet<String>,
    new_id: impl Fn() -> String,
) -> Vec<HomeRowOverrideWrite> {
    let by_id: HashMap<&str, &HomeRowSetting> = rows.iter().map(|r| (r.id.as_str(), r)).collect();
    let order: Vec<&String> = order.iter().filter(|id| by_id.contains_key(id.as_str())).collect();
    let mut for_section = HashMap::new();
    let mut own_rows = HashMap::new();
    for (i, o) in saved.iter().enumerate() {
        if o.section_id.is_empty() {
            own_rows.insert(o.id.as_str(), i);
        } else {
            for_section.insert(o.section_id.as_str(), i);
        }
    }
    let moved = !order.iter().map(|s| s.as_str()).eq(rows.iter().map(|r| r.id.as_str()));
    let ordered = moved
        || saved
            .iter()
            .any(|o| !o.section_id.is_empty() && !o.removed && o.position.is_some());

    let mut used = HashSet::new();
    let mut out = Vec::new();
    for (index, id) in order.iter().enumerate() {
        let Some(row) = by_id.get(id.as_str()) else { continue };
        let is_hidden = hidden.contains(id.as_str());
        let prior = if row.is_custom {
            own_rows.get(id.as_str())
        } else {
            for_section.get(id.as_str())
        };
        if let Some(&i) = prior {
            used.insert(i);
        }
        let mut w = match (prior, row.is_custom) {
            (Some(&i), _) => to_write(&saved[i]),
            (None, true) => HomeRowOverrideWrite {
                id: (*id).clone(),
                is_user_added: true,
                user_section_type: row.section_type.clone(),
                user_title: row.title.clone(),
                user_config: row.config.clone(),
                ..Default::default()
            },
            (None, false) if !is_hidden && !ordered => continue,
            (None, false) => HomeRowOverrideWrite {
                section_id: (*id).clone(),
                ..Default::default()
            },
        };
        if w.id.is_empty() {
            w.id = new_id();
        }
        w.hidden = is_hidden;
        if ordered {
            w.position = Some(index as i64);
        }
        out.push(w);
    }
    // Rows removed from the page, and overrides for rows the server no longer has, stay as they were saved.
    for (i, o) in saved.iter().enumerate() {
        if !used.contains(&i) {
            let mut w = to_write(o);
            if w.id.is_empty() {
                w.id = new_id();
            }
            out.push(w);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: &str, custom: bool) -> HomeRowSetting {
        HomeRowSetting {
            id: id.into(),
            title: id.into(),
            section_type: "latest".into(),
            is_custom: custom,
            ..Default::default()
        }
    }

    #[test]
    fn overrides_keep_saved_and_skip_untouched_rows() {
        let rows = [row("a", false), row("b", false), row("mine", true)];
        let ids = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        // Untouched: nothing for administrator rows; the profile's own row keeps its saved override.
        let saved = vec![HomeRowOverride {
            id: "mine".into(),
            is_user_added: true,
            user_title: "Mine".into(),
            ..Default::default()
        }];
        let out = build_overrides(&rows, &saved, &ids(&["a", "b", "mine"]), &HashSet::new(), || {
            "new".into()
        });
        assert_eq!(out.len(), 1);
        assert_eq!(
            (out[0].id.as_str(), out[0].user_title.as_str(), out[0].position),
            ("mine", "Mine", None)
        );

        // Hiding one row writes only that row, unordered.
        let hidden: HashSet<String> = ["b".to_string()].into();
        let out = build_overrides(&rows, &[], &ids(&["a", "b", "mine"]), &hidden, || "new".into());
        let b = out
            .iter()
            .find(|w| w.section_id == "b")
            .map(|w| (w.id.as_str(), w.hidden, w.position));
        assert_eq!(b, Some(("new", true, None)));
        assert!(out.iter().all(|w| w.section_id != "a"));

        // Moving stores every row's position; a saved override for a vanished row is carried forward.
        let gone = HomeRowOverride {
            id: "old".into(),
            section_id: "gone".into(),
            title: "Renamed".into(),
            ..Default::default()
        };
        let out = build_overrides(&rows, &[gone], &ids(&["b", "a", "mine"]), &HashSet::new(), || {
            "new".into()
        });
        let pos: Vec<_> = out.iter().map(|w| (w.section_id.as_str(), w.position)).collect();
        assert_eq!(pos, [("b", Some(0)), ("a", Some(1)), ("", Some(2)), ("gone", None)]);
        assert_eq!(out[3].title, "Renamed");
    }
}
