//! The player's "Find subtitles" and "Subtitle style" panels (the WebView player's `FindSubtitlesMenu` and
//! `SubtitleStyleMenu`): search the server's providers and download a result, translate the track that is on, and
//! the subtitle appearance saved for this computer. Every write is one call to an operation of `catalog.rs`.
use crate::app::{ctx, toast_error};
use crate::player::with_global;
use crate::{Choice, FindResult, Player as PlayerGlobal};
use granary_silo_api::catalog::{SubtitleDownload, SubtitleSearchResult, SubtitleTranslate};
use slint::{ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// Languages offered for search and translation (the WebView player's list); the interface language comes first.
const LANGUAGES: [&str; 19] = [
    "en", "de", "fr", "es", "it", "pt", "nl", "sv", "da", "nb", "fi", "pl", "cs", "ru", "tr", "ja", "ko", "zh", "ar",
];
/// How often a running translation is asked for its progress.
const POLL: Duration = Duration::from_secs(2);

#[derive(Default)]
struct Find {
    language: String,
    results: Vec<SubtitleSearchResult>,
    /// The file the panel works on; a new file starts over.
    file: String,
}

thread_local! {
    static FIND: RefCell<Find> = RefCell::new(Find::default());
    /// The stored appearance as edited (members missing take the contract default in the host).
    static STYLE: RefCell<serde_json::Map<String, serde_json::Value>> = RefCell::new(serde_json::Map::new());
}

pub fn wire(p: &PlayerGlobal<'_>) {
    p.on_open_find(open_find);
    p.on_find_language(|l| {
        FIND.with(|f| f.borrow_mut().language = l.to_string());
        show_language();
    });
    p.on_find_search(search);
    p.on_find_download(|i| download(usize::try_from(i).unwrap_or(usize::MAX)));
    p.on_find_translate(translate);
    p.on_open_style(open_style);
    p.on_style_set(|k, v| style_set(&k, &v));
    p.on_style_reset(style_reset);
}

fn ui(f: impl FnOnce(PlayerGlobal<'_>) + Send + 'static) {
    let _ = slint::invoke_from_event_loop(move || with_global(f));
}

fn languages_first(ui_language: &str) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = LANGUAGES.iter().copied().filter(|l| *l == ui_language).collect();
    out.extend(LANGUAGES.iter().copied().filter(|l| *l != ui_language));
    out
}

fn show_language() {
    let lang = FIND.with(|f| f.borrow().language.clone());
    let list: Vec<Choice> = languages_first(crate::pages::settings::ui_language_now())
        .into_iter()
        .map(|l| Choice {
            value: l.into(),
            label: crate::play::language_name(Some(l)).into(),
            selected: l == lang,
        })
        .collect();
    with_global(|p| {
        p.set_find_language_name(crate::play::language_name(Some(&lang)).into());
        p.set_find_languages(ModelRc::new(VecModel::from(list)));
    });
}

fn open_find() {
    let Some((server, file, source, _)) = crate::player::subtitle_context() else {
        return;
    };
    let fresh = FIND.with(|f| {
        let mut f = f.borrow_mut();
        let fresh = f.file != file;
        if fresh {
            *f = Find {
                language: crate::pages::settings::ui_language_now().into(),
                results: Vec::new(),
                file,
            };
        }
        fresh
    });
    show_language();
    with_global(|p| {
        p.set_find_has_source(source.is_some());
        if fresh {
            p.set_find_results(ModelRc::default());
            p.set_find_searched(false);
            p.set_find_warnings(SharedString::default());
            p.set_translate_status(SharedString::default());
        }
        p.set_find_state("loading".into());
        p.set_menu("find".into());
    });
    let mine = crate::player::generation();
    crate::shim::async_runtime::spawn(async move {
        let features = crate::catalog::subtitle_features(ctx().state(), server).await;
        if mine != crate::player::generation() {
            return;
        }
        match features {
            Ok(f) => {
                let search = f.search.allowed && f.search.state == "available";
                let translate = f.translate.allowed && f.translate.state == "available";
                ui(move |p| {
                    p.set_can_search(search);
                    p.set_can_translate(translate);
                    p.set_find_state(if search || translate { "ready" } else { "unavailable" }.into());
                });
            }
            Err(e) => {
                close_menu("find");
                toast_error(&e);
            }
        }
    });
}

/// "English · OpenSubtitles · SRT · SDH · 1,204 downloads" (the count's words come from the UI).
fn detail(r: &SubtitleSearchResult) -> String {
    let lang = crate::play::language_name(Some(&r.language));
    [
        if lang.is_empty() { r.language.clone() } else { lang },
        r.provider.clone(),
        r.format.to_uppercase(),
        if r.hearing_impaired {
            "SDH".into()
        } else {
            String::new()
        },
    ]
    .into_iter()
    .filter(|s| !s.is_empty())
    .collect::<Vec<_>>()
    .join(" · ")
}

fn search() {
    let Some((server, file, _, _)) = crate::player::subtitle_context() else {
        return;
    };
    let lang = FIND.with(|f| f.borrow().language.clone());
    with_global(|p| p.set_find_busy(true));
    let mine = crate::player::generation();
    crate::shim::async_runtime::spawn(async move {
        let found = crate::catalog::subtitle_search(ctx().state(), server, file, vec![lang]).await;
        let _ = slint::invoke_from_event_loop(move || {
            // Results of the file before: its panel is gone, and they must not be added to this one.
            if mine != crate::player::generation() {
                return;
            }
            with_global(|p| p.set_find_busy(false));
            match found {
                Ok(r) => {
                    let rows: Vec<FindResult> = r
                        .results
                        .iter()
                        .map(|s| FindResult {
                            title: if s.release_name.is_empty() {
                                crate::play::language_name(Some(&s.language)).into()
                            } else {
                                s.release_name.clone().into()
                            },
                            detail: detail(s).into(),
                            downloads: i32::try_from(s.downloads).unwrap_or(i32::MAX),
                        })
                        .collect();
                    with_global(|p| {
                        p.set_find_results(ModelRc::new(VecModel::from(rows)));
                        p.set_find_searched(true);
                        p.set_find_warnings(r.warnings.join(" ").into());
                    });
                    FIND.with(|f| f.borrow_mut().results = r.results);
                }
                Err(e) => toast_error(&e),
            }
        });
    });
}

fn download(i: usize) {
    let Some((server, file, _, _)) = crate::player::subtitle_context() else {
        return;
    };
    let Some(r) = FIND.with(|f| f.borrow().results.get(i).cloned()) else {
        return;
    };
    with_global(|p| p.set_find_busy(true));
    let body = SubtitleDownload {
        media_file_id: file,
        provider: r.provider,
        subtitle_id: r.id,
        language: r.language,
        release_name: r.release_name,
        score: r.score,
        hearing_impaired: r.hearing_impaired,
    };
    let mine = crate::player::generation();
    crate::shim::async_runtime::spawn(async move {
        let stored = crate::catalog::subtitle_download(ctx().state(), server, body).await;
        if mine != crate::player::generation() {
            return;
        }
        ui(|p| p.set_find_busy(false));
        match stored {
            Ok(s) => added(s.id),
            Err(e) => toast_error(&e),
        }
    });
}

/// A subtitle was stored: say so and switch to it.
fn added(id: String) {
    ui(|p| {
        crate::player::toast(p.get_word_subtitle_added());
        p.set_menu(SharedString::default());
    });
    crate::player::pick_stored(id);
}

fn translate() {
    let mine = crate::player::generation();
    let Some((server, file, Some(source), position)) = crate::player::subtitle_context() else {
        return;
    };
    let target = FIND.with(|f| f.borrow().language.clone());
    with_global(|p| p.set_find_busy(true));
    let body = SubtitleTranslate {
        media_file_id: file.clone(),
        source_index: source.combined_index,
        source_language: source.language.unwrap_or_default(),
        target_language: target,
        start_position: position.max(0.0),
    };
    crate::shim::async_runtime::spawn(async move {
        let result = crate::catalog::subtitle_translate(ctx().state(), server.clone(), body).await;
        if mine != crate::player::generation() || !crate::player::is_playing_atomic() {
            return;
        }
        let mut job = match result {
            Ok(j) => j,
            Err(e) => {
                ui(|p| p.set_find_busy(false));
                toast_error(&e);
                return;
            }
        };
        loop {
            if mine != crate::player::generation() || !crate::player::is_playing_atomic() {
                return;
            }
            let (status, percent) = (job.status.clone(), (job.progress * 100.0).round() as i32);
            let shown: &'static str = match status.as_str() {
                "completed" => "done",
                "failed" | "cancelled" => "failed",
                _ => "running",
            };
            ui(move |p| {
                p.set_translate_status(shown.into());
                p.set_translate_percent(percent);
                p.set_find_busy(shown == "running");
            });
            match shown {
                "done" => {
                    if let Some(id) = job.result_subtitle_id {
                        added(id);
                    }
                    return;
                }
                "failed" => {
                    if let Some(m) = job.error_message.filter(|m| !m.is_empty()) {
                        crate::player::toast(m);
                    }
                    return;
                }
                _ => {}
            }
            tokio::time::sleep(POLL).await;
            // A new file or playback stopped: the job goes on on the server, this panel no longer follows it.
            if mine != crate::player::generation() || !crate::player::is_playing_atomic() {
                return;
            }
            match crate::catalog::subtitle_ai_job(ctx().state(), server.clone(), job.id.clone()).await {
                Ok(j) => job = j,
                Err(e) => {
                    ui(|p| p.set_find_busy(false));
                    toast_error(&e);
                    return;
                }
            }
        }
    });
}

/// The members the style panel edits, as stored or the contract's default (`subtitle_style.rs`).
fn show_style(effective: &str, device_override: bool) {
    let map = serde_json::from_str::<serde_json::Value>(effective)
        .ok()
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();
    let get = |k: &str, default: &str| -> SharedString {
        map.get(k)
            .and_then(|v| v.as_str())
            .unwrap_or(default)
            .to_ascii_lowercase()
            .into()
    };
    let (size, color, background, position) = (
        get("fontSize", "large"),
        get("fontColor", "#ffffff"),
        get("backgroundStyle", "box"),
        get("position", "bottom"),
    );
    STYLE.with(|s| *s.borrow_mut() = map);
    with_global(|p| {
        p.set_style_size(size);
        p.set_style_color(color);
        p.set_style_background(background);
        p.set_style_position(position);
        p.set_style_override(device_override);
        p.set_style_loaded(true);
    });
}

/// Its data could not be loaded: close the panel, if it is still the open one.
fn close_menu(name: &'static str) {
    ui(move |p| {
        if p.get_menu() == name {
            p.set_menu("".into());
        }
    });
}

fn open_style() {
    let Some((server, ..)) = crate::player::subtitle_context() else {
        return;
    };
    with_global(|p| {
        p.set_style_loaded(false);
        p.set_menu("style".into());
    });
    crate::shim::async_runtime::spawn(async move {
        match crate::catalog::subtitle_appearance(ctx().state(), server).await {
            Ok(a) => ui(move |_| show_style(&a.effective_value, a.has_device_override)),
            Err(e) => {
                close_menu("style");
                toast_error(&e);
            }
        }
    });
}

/// Store the edited appearance for this computer and apply what the server answers.
fn save(value: Option<String>) {
    let Some((server, ..)) = crate::player::subtitle_context() else {
        return;
    };
    // One after the other, and an answer counts only while no newer edit was made.
    static EDITS: AtomicU64 = AtomicU64::new(0);
    let mine = EDITS.fetch_add(1, Ordering::SeqCst) + 1;
    crate::app::save(crate::app::Save::SubtitleStyle, async move {
        let saved = match value {
            Some(v) => crate::catalog::subtitle_appearance_set(ctx().state(), server, v).await,
            None => match crate::catalog::subtitle_appearance_reset(ctx().state(), server.clone()).await {
                Ok(()) => crate::catalog::subtitle_appearance(ctx().state(), server).await,
                Err(e) => Err(e),
            },
        };
        match saved {
            Ok(_) if mine != EDITS.load(Ordering::SeqCst) => {}
            Ok(a) => {
                crate::playback::commands::player_subtitle_style(ctx().state(), a.effective_value.clone());
                ui(move |_| show_style(&a.effective_value, a.has_device_override));
            }
            Err(e) => toast_error(&e),
        }
    });
}

fn style_set(key: &str, value: &str) {
    if !["fontSize", "fontColor", "backgroundStyle", "position"].contains(&key) {
        return;
    }
    let json = STYLE.with(|s| {
        let mut s = s.borrow_mut();
        s.insert(key.to_owned(), serde_json::Value::String(value.to_owned()));
        serde_json::Value::Object(s.clone()).to_string()
    });
    save(Some(json));
}

fn style_reset() {
    save(None);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_interface_language_comes_first() {
        let l = languages_first("de");
        assert_eq!(l[0], "de");
        assert_eq!(l[1], "en");
        assert_eq!(l.len(), LANGUAGES.len());
        assert_eq!(languages_first("xx").len(), LANGUAGES.len());
    }

    #[test]
    fn result_detail_names_language_provider_format() {
        let r = SubtitleSearchResult {
            language: "de".into(),
            provider: "opensubtitles".into(),
            format: "srt".into(),
            hearing_impaired: true,
            ..Default::default()
        };
        assert_eq!(detail(&r), "German · opensubtitles · SRT · SDH");
    }
}
