//! The home rows editor (which rows show, in which order), after the WebView build's `HomeRowsEditor.tsx` and
//! `lib/homeRows.ts`. Renaming rows and building new ones stay in the web app; whatever it saved is kept.
use crate::app::{ctx, spawn_session};
use crate::nav::Route;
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
    p.on_edit_reset(|| load(true));
}

/// Fill only library slots. Profile-built shelves and unrelated server rows keep
/// their places. The original rows stay untouched for the Save comparison.
fn library_order(rows: &[HomeRowSetting], libs: &[crate::silo::LibraryView]) -> Vec<String> {
    let mut order: Vec<_> = rows.iter().map(|row| row.id.clone()).collect();
    let mut slots = Vec::new();
    let mut shelves = Vec::new();
    for (slot, row) in rows.iter().enumerate() {
        if row.is_custom {
            continue;
        }
        let config = row.config.as_ref().unwrap_or(&serde_json::Value::Null);
        let listening = row.id == "default-continue-listening" || config["continue_type"] == "listening";
        let id = config
            .get("generated_library_id")
            .filter(|v| !v.is_null())
            .or_else(|| config.get("filter_library_id").filter(|v| !v.is_null()))
            .or_else(|| match config.get("library_ids")?.as_array()?.as_slice() {
                [id] => Some(id),
                _ => None,
            });
        let title = if row.default_title.is_empty() {
            &row.title
        } else {
            &row.default_title
        };
        let name = [
            "Recently Added in ",
            "Recently Released in ",
            "Recently Released Episodes in ",
        ]
        .iter()
        .find_map(|prefix| title.strip_prefix(prefix));
        let rank = if listening {
            libs.iter()
                .position(|lib| matches!(lib.kind.as_str(), "audiobooks" | "audiobook"))
        } else if let Some(id) = id {
            let key = id.as_str().map(str::to_owned).unwrap_or_else(|| id.to_string());
            libs.iter().position(|lib| lib.id == key)
        } else {
            name.and_then(|name| libs.iter().position(|lib| lib.name == name))
        };
        if let Some(rank) = rank {
            slots.push(slot);
            shelves.push((rank, !listening, row.id.clone()));
        }
    }
    shelves.sort_by_key(|(rank, regular, _)| (*rank, *regular));
    for (slot, (_, _, id)) in slots.into_iter().zip(shelves) {
        order[slot] = id;
    }
    order
}

pub fn open() {
    EDIT.with(|e| *e.borrow_mut() = Edit::default());
    load(false);
}

fn load(reset: bool) {
    crate::app::on_ui(move |w| {
        let p = w.global::<HomePage>();
        p.set_editing(true);
        p.set_edit_loading(!reset);
        p.set_edit_busy(reset);
        p.set_edit_error("".into());
        if !reset {
            p.set_edit_list(ModelRc::default());
        }
    });
    let server = ctx().server();
    // Not `spawn_page`: a live update can reload the page under the open editor.
    spawn_session(
        async move {
            let page = crate::catalog::home_rows(ctx().state(), server.clone()).await?;
            let libs = if reset {
                Some(crate::silo::libraries_list(ctx().app.clone(), ctx().state(), server).await?)
            } else {
                None
            };
            Ok((page, libs))
        },
        |w, r| {
            let p = w.global::<HomePage>();
            p.set_edit_loading(false);
            p.set_edit_busy(false);
            match r {
                Ok((mut page, libs)) => {
                    page.rows.sort_by_key(|r| r.position);
                    EDIT.with(|e| {
                        let mut e = e.borrow_mut();
                        e.order = if let Some(libs) = libs {
                            super::shell::apply_libraries(w, &libs);
                            library_order(&page.rows, &libs)
                        } else {
                            page.rows.iter().map(|r| r.id.clone()).collect()
                        };
                        e.hidden = page.rows.iter().filter(|r| r.hidden).map(|r| r.id.clone()).collect();
                        e.page = Some(page);
                    });
                    show();
                }
                Err(e) => p.set_edit_error(error_text(w, &e)),
            }
        },
    );
}

/// Also when the profile or server changes: the rows belong to the one they were loaded for.
pub(super) fn close() {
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
    spawn_session(fut, move |w, r| {
        let p = w.global::<HomePage>();
        p.set_edit_busy(false);
        match r {
            Ok(()) => {
                close();
                super::home::forget_cache();
                if crate::app::current() == Some(Route::Home) {
                    // The page can get shorter (hidden rows); the scroll view does not clamp by itself.
                    w.global::<crate::PageScroll>().set_y(0.0);
                    crate::app::reload();
                }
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
    fn reload_groups_generated_rows_in_sidebar_order_before_save() {
        let libs = [
            ("4", "Movies - segmnt", "movies"),
            ("5", "TV - segmnt", "tv"),
            ("1", "Movies", "movies"),
            ("2", "TV Shows", "tv"),
            ("3", "Audiobooks", "audiobooks"),
        ]
        .map(|(id, name, kind)| crate::silo::LibraryView {
            id: id.into(),
            name: name.into(),
            kind: kind.into(),
        });
        let shelf = |id: &str, config| HomeRowSetting {
            config: Some(config),
            ..row(id, false)
        };
        let rows = [
            row("gems", false),
            shelf("movies", serde_json::json!({"filter_library_id":1})),
            shelf("tv", serde_json::json!({"generated_library_id":"2"})),
            HomeRowSetting {
                is_custom: true,
                ..shelf("mine", serde_json::json!({"library_ids":[3]}))
            },
            shelf("listening", serde_json::json!({"continue_type":"listening"})),
            shelf("books", serde_json::json!({"filter_library_id":3})),
            shelf("new", serde_json::json!({"generated_library_id":4})),
            shelf("new-release", serde_json::json!({"library_ids":[4]})),
            row("Recently Added in TV - segmnt", false),
        ];
        let order = library_order(&rows, &libs);
        assert_eq!(
            order,
            [
                "gems",
                "new",
                "new-release",
                "mine",
                "Recently Added in TV - segmnt",
                "movies",
                "tv",
                "listening",
                "books"
            ]
        );
        let writes = build_overrides(&rows, &[], &order, &HashSet::from(["books".into()]), new_id);
        assert_eq!(writes[1].section_id, "new");
        assert_eq!(writes[1].position, Some(1));
        assert!(writes[8].hidden);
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
