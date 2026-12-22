//! Type the intro, recap, credits and preview times of a movie or episode on its page, as the web app's marker
//! editor does (`silo-server/web/src/components/markers/MarkerEditor.tsx@749db96a`, the WebView build's
//! `MarkerEditor.tsx` and `lib/markers.ts`). Offered when the server allows `marker_edit` (asked once per server).
use crate::app::{ctx, on_ui, spawn_page, toast_error};
use crate::{AppWindow, Item, MarkerField};
use granary_silo_api::catalog::{FileMarkers, MarkerRange};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};

/// The segments the server stores, in the order the editor lists them.
const KINDS: [&str; 4] = ["intro", "recap", "credits", "preview"];

#[derive(Default)]
struct Editor {
    item: String,
    stored: Option<FileMarkers>,
    /// Start and end text per kind, in [`KINDS`] order.
    fields: Vec<(String, String)>,
}

thread_local! {
    static EDITOR: RefCell<Editor> = RefCell::new(Editor::default());
    /// Whether each server lets this profile edit markers.
    static ALLOWED: RefCell<HashMap<String, bool>> = RefCell::new(HashMap::new());
}

fn segment<'a>(m: &'a FileMarkers, kind: &str) -> &'a granary_silo_api::catalog::MarkerSegment {
    match kind {
        "intro" => &m.intro,
        "recap" => &m.recap,
        "credits" => &m.credits,
        _ => &m.preview,
    }
}

/// Whole seconds as `m:ss` or `h:mm:ss`; empty for none.
fn format_clock(seconds: Option<f64>) -> String {
    let Some(s) = seconds else { return String::new() };
    let total = s.max(0.0).round() as u64;
    let (h, m, s) = (total / 3600, (total % 3600) / 60, total % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// `m:ss`, `h:mm:ss` or plain seconds; `Ok(None)` for an empty field, `Err` for anything else.
fn parse_clock(text: &str) -> Result<Option<f64>, ()> {
    let t = text.trim();
    if t.is_empty() {
        return Ok(None);
    }
    let parts: Vec<&str> = t.split(':').collect();
    if parts.len() > 3 {
        return Err(());
    }
    let mut total = 0.0;
    for p in parts {
        let n: f64 = p.trim().parse().map_err(|_| ())?;
        if p.trim().is_empty() || !n.is_finite() || n < 0.0 {
            return Err(());
        }
        total = total * 60.0 + n;
    }
    Ok(Some(total))
}

/// What to save: emptied fields clear a stored segment, untouched ones (compared at whole seconds) stay as they are
/// so they keep their source. `Err((kind, problem))` names the first field that is wrong.
#[allow(clippy::type_complexity)]
fn edits(
    fields: &[(String, String)],
    stored: &FileMarkers,
) -> Result<(BTreeMap<String, MarkerRange>, Vec<String>), (&'static str, &'static str)> {
    let mut set = BTreeMap::new();
    let mut clear = Vec::new();
    for (kind, (start, end)) in KINDS.iter().zip(fields) {
        let had = segment(stored, kind);
        let had_any = had.start_seconds.is_some() || had.end_seconds.is_some();
        if start.trim().is_empty() && end.trim().is_empty() {
            if had_any {
                clear.push((*kind).to_owned());
            }
            continue;
        }
        let (Ok(Some(s)), Ok(Some(e))) = (parse_clock(start), parse_clock(end)) else {
            return Err((kind, "both"));
        };
        if e <= s {
            return Err((kind, "order"));
        }
        let round = |v: Option<f64>| v.map(f64::round);
        if round(had.start_seconds) == Some(s) && round(had.end_seconds) == Some(e) {
            continue;
        }
        set.insert(
            (*kind).to_owned(),
            MarkerRange {
                start_seconds: s,
                end_seconds: e,
            },
        );
    }
    Ok((set, clear))
}

/// Forget cached marker-edit permissions when switching profiles or leaving a server.
pub fn forget_allowed() {
    ALLOWED.with(|a| a.borrow_mut().clear());
}

/// The page of a movie or episode opened: offer the editor when the server allows it.
pub fn offer(w: &AppWindow, item: &str, kind: &str) {
    let p = w.global::<Item>();
    p.set_markers_open(false);
    // A save still running for the title before it.
    p.set_markers_busy(false);
    let playable = matches!(kind, "movie" | "episode");
    let server = ctx().server();
    let known = ALLOWED.with(|a| a.borrow().get(&server).copied());
    EDITOR.with(|e| {
        *e.borrow_mut() = Editor {
            item: item.to_owned(),
            ..Editor::default()
        }
    });
    match known {
        Some(ok) => p.set_markers_editable(ok && playable),
        None if playable => {
            p.set_markers_editable(false);
            let s = server.clone();
            spawn_page(crate::catalog::markers_editable(ctx().state(), server), move |w, r| {
                if let Ok(ok) = r {
                    ALLOWED.with(|a| a.borrow_mut().insert(s, ok));
                    w.global::<Item>().set_markers_editable(ok);
                }
            });
        }
        None => p.set_markers_editable(false),
    }
}

fn show_fields(w: &AppWindow) {
    let rows: Vec<MarkerField> = EDITOR.with(|e| {
        e.borrow()
            .fields
            .iter()
            .zip(KINDS)
            .map(|((s, e), k)| MarkerField {
                kind: k.into(),
                start: s.into(),
                end: e.into(),
            })
            .collect()
    });
    w.global::<Item>().set_marker_fields(ModelRc::new(VecModel::from(rows)));
}

fn open() {
    let item = EDITOR.with(|e| {
        let mut e = e.borrow_mut();
        e.stored = None;
        e.item.clone()
    });
    on_ui(|w| {
        let p = w.global::<Item>();
        p.set_markers_open(true);
        p.set_marker_error(SharedString::default());
        p.set_marker_fields(ModelRc::default());
    });
    spawn_page(
        crate::catalog::item_markers(ctx().state(), ctx().server(), item),
        |w, r| match r {
            Ok(m) => {
                // Opened twice: the first answer is being edited already.
                if EDITOR.with(|e| e.borrow().stored.is_some()) {
                    return;
                }
                EDITOR.with(|e| {
                    let mut e = e.borrow_mut();
                    e.fields = KINDS
                        .iter()
                        .map(|k| {
                            let s = segment(&m, k);
                            (format_clock(s.start_seconds), format_clock(s.end_seconds))
                        })
                        .collect();
                    e.stored = Some(m);
                });
                show_fields(w);
            }
            Err(e) => {
                w.global::<Item>().set_markers_open(false);
                toast_error(&e);
            }
        },
    );
}

fn save(w: &AppWindow) {
    let p = w.global::<Item>();
    let (item, result) = EDITOR.with(|e| {
        let e = e.borrow();
        let r = e.stored.as_ref().map(|s| edits(&e.fields, s));
        (e.item.clone(), r)
    });
    let Some(result) = result else { return };
    let (set, clear) = match result {
        Ok(v) => v,
        Err((kind, problem)) => {
            p.set_marker_error(p.invoke_marker_problem(kind.into(), problem.into()));
            return;
        }
    };
    if set.is_empty() && clear.is_empty() {
        p.set_markers_open(false);
        return;
    }
    p.set_marker_error(SharedString::default());
    p.set_markers_busy(true);
    // Not `spawn_page`: a failed save must be told even when the page was left.
    crate::app::spawn_session(
        crate::catalog::item_markers_save(ctx().state(), ctx().server(), item.clone(), set, clear),
        move |w, r| {
            let p = w.global::<Item>();
            let here = EDITOR.with(|e| e.borrow().item == item);
            if here {
                p.set_markers_busy(false);
            }
            match r {
                Ok(_) => {
                    if here {
                        p.set_markers_open(false);
                    }
                    crate::app::toast(p.get_word_markers_saved());
                }
                Err(e) => toast_error(&e),
            }
        },
    );
}

pub fn wire(w: &AppWindow) {
    let p = w.global::<Item>();
    p.on_edit_markers(open);
    p.on_marker_edited(|i, start, text| {
        EDITOR.with(|e| {
            if let Some(f) = e.borrow_mut().fields.get_mut(usize::try_from(i).unwrap_or(usize::MAX)) {
                if start {
                    f.0 = text.to_string()
                } else {
                    f.1 = text.to_string()
                }
            }
        });
    });
    p.on_marker_clear(|i| {
        EDITOR.with(|e| {
            if let Some(f) = e.borrow_mut().fields.get_mut(usize::try_from(i).unwrap_or(usize::MAX)) {
                *f = (String::new(), String::new());
            }
        });
        on_ui(show_fields);
    });
    p.on_markers_save(|| on_ui(save));
    p.on_markers_cancel(|| on_ui(|w| w.global::<Item>().set_markers_open(false)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use granary_silo_api::catalog::MarkerSegment;

    #[test]
    fn clocks_round_trip() {
        assert_eq!(format_clock(Some(65.4)), "1:05");
        assert_eq!(format_clock(Some(3725.0)), "1:02:05");
        assert_eq!(format_clock(None), "");
        assert_eq!(parse_clock("1:02:05"), Ok(Some(3725.0)));
        assert_eq!(parse_clock("90"), Ok(Some(90.0)));
        assert_eq!(parse_clock(" "), Ok(None));
        assert!(parse_clock("1::2").is_err() && parse_clock("a:10").is_err() && parse_clock("1:2:3:4").is_err());
    }

    #[test]
    fn edits_set_changed_clear_emptied_and_keep_untouched() {
        let stored = FileMarkers {
            intro: MarkerSegment {
                start_seconds: Some(10.2),
                end_seconds: Some(70.0),
                ..MarkerSegment::default()
            },
            credits: MarkerSegment {
                start_seconds: Some(1000.0),
                end_seconds: Some(1100.0),
                ..MarkerSegment::default()
            },
            ..FileMarkers::default()
        };
        let f = |s: &str, e: &str| (s.to_owned(), e.to_owned());
        let fields = vec![f("0:10", "1:10"), f("0:00", "0:30"), f("", ""), f("", "")];
        let (set, clear) = edits(&fields, &stored).unwrap_or_default();
        assert_eq!(
            set.keys().collect::<Vec<_>>(),
            vec!["recap"],
            "intro is untouched at whole seconds"
        );
        assert_eq!(clear, vec!["credits"]);
        assert_eq!(
            edits(&[f("1:00", ""), f("", ""), f("", ""), f("", "")], &stored),
            Err(("intro", "both"))
        );
        assert_eq!(
            edits(&[f("2:00", "1:00"), f("", ""), f("", ""), f("", "")], &stored),
            Err(("intro", "order"))
        );
    }
}
