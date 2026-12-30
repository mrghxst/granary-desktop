//! Settings and About. Both pages are cards of rows ([`Setting`]) built here from what is known; every change saves
//! at once and the page is drawn again from the saved value.
use crate::app::{ctx, error_detail, spawn, spawn_page, spawn_session};
use crate::nav::Route;
use crate::playback::commands::MonitorView;
use crate::playback::host::AudioDevice;
use crate::playback::rendering::{Gpu, Vendor};
use crate::quality::QualitySettings;
use crate::settings::{MonitorSettings, Settings};
use crate::shim::Manager;
use crate::update::UpdateStatus;
use crate::{AppWindow, CardActions, Choice, Prefs, Setting, SettingGroup, Theme};
use granary_player::user_conf::UserConf;
use granary_silo_api::playback::PlaybackConnection;
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::rc::Rc;

const QUALITY_PREFERRED: &str = "playback.preferred_quality";
const QUALITY_BITRATE: &str = "playback.max_bitrate_kbps";
const QUALITY_BUFFERING: &str = "playback.buffering_quality_mode";
const BITRATE_PRESETS: [i64; 11] = [
    120_000, 80_000, 40_000, 20_000, 12_000, 8_000, 4_000, 2_000, 1_500, 800, 400,
];
const CODECS: [&str; 5] = ["ac3", "eac3", "dts", "dts-hd", "truehd"];
const STILL_WATCHING: [u32; 11] = [0, 1, 2, 3, 4, 5, 6, 8, 10, 15, 20];

#[derive(Default)]
struct Page {
    about: bool,
    s: Option<Settings>,
    monitors: Option<Vec<MonitorView>>,
    devices: Vec<AudioDevice>,
    gpu: Option<Gpu>,
    quality: Option<QualitySettings>,
    conn: Option<PlaybackConnection>,
    cache: Option<(u64, u64)>,
    seekr: Option<bool>,
    /// The user's mpv.conf, once read.
    conf: Option<UserConf>,
    update: UpdateStatus,
    logs: Option<Vec<String>>,
    busy: bool,
}

struct LiveModels {
    groups: Rc<VecModel<SettingGroup>>,
    rows: Vec<(String, Rc<VecModel<Setting>>)>,
}

thread_local! {
    static PAGE: RefCell<Page> = RefCell::new(Page::default());
    static MODELS: RefCell<Option<LiveModels>> = const { RefCell::new(None) };
}

fn window() -> Option<AppWindow> {
    ctx().win.upgrade()
}

/// Apply the settings that change the whole UI (language, theme, poster tags, artwork).
/// Only switches the bundled translation when the effective language actually changed — calling
/// `select_bundled_translation` unconditionally invalidates every `@tr(...)` binding and causes a full-window repaint.
pub fn apply(w: &AppWindow, s: &Settings) {
    let theme = w.global::<Theme>();
    if theme.get_theme_id().as_str() != s.theme {
        crate::themes::apply(&theme, &s.theme);
        crate::player::sync_theme(w);
    }
    let actions = w.global::<CardActions>();
    if actions.get_show_tags() != s.poster_tags {
        actions.set_show_tags(s.poster_tags);
    }
    actions.set_edge_artwork(s.edge_artwork);
    let lang = ui_language(&s.language, sys_locale::get_locale().as_deref());
    let mut applied = APPLIED_LANG.lock().unwrap_or_else(|e| e.into_inner());
    if *applied != lang {
        *applied = lang;
        drop(applied);
        let _ = slint::select_bundled_translation(lang);
    }
}

/// What [`apply`] chose last; empty before it ran.
static APPLIED_LANG: std::sync::Mutex<&'static str> = std::sync::Mutex::new("");

/// The interface language in use now: "de" or "en" (any thread).
pub(crate) fn ui_language_now() -> &'static str {
    match *APPLIED_LANG.lock().unwrap_or_else(|e| e.into_inner()) {
        "de" => "de",
        _ => "en",
    }
}

/// The bundled language to show: German for a German choice or system, English ("en" = the source strings) otherwise.
fn ui_language(setting: &str, system: Option<&str>) -> &'static str {
    let lang = if setting == "system" {
        system.unwrap_or("")
    } else {
        setting
    };
    if lang.split(['-', '_']).next() == Some("de") {
        "de"
    } else {
        "en"
    }
}

/// The updater moved on: draw the page again if it shows the update card.
pub fn update_phase(w: &AppWindow, _phase: &str) {
    if crate::app::current().is_some_and(|r| matches!(r, Route::Settings | Route::About)) {
        PAGE.with(|p| p.borrow_mut().update = crate::update::update_status(ctx().state()));
        render(w);
    }
}

/// "4 Mbps", "1.5 Mbps", "800 kbps" (as the WebView build).
pub fn kbps_label(kbps: i64) -> String {
    if kbps <= 0 {
        String::new()
    } else if kbps < 1000 {
        format!("{kbps} kbps")
    } else if kbps < 10_000 {
        let tenths = kbps / 100;
        if tenths % 10 == 0 {
            format!("{} Mbps", tenths / 10)
        } else {
            format!("{}.{} Mbps", tenths / 10, tenths % 10)
        }
    } else {
        format!("{} Mbps", kbps / 1000)
    }
}

/// "12 MB", "1.5 GB".
fn size_label(bytes: u64) -> String {
    let mb = bytes as f64 / 1_000_000.0;
    if mb < 1000.0 {
        format!("{mb:.0} MB")
    } else {
        format!("{:.1} GB", mb / 1000.0)
    }
}

/// A number as typed ("0,05" too); `None` for an empty field, `Some(Err)` for text that is not a number.
fn parse_number(text: &str) -> Option<Result<f64, ()>> {
    let t = text.trim();
    if t.is_empty() {
        return None;
    }
    Some(
        t.replace(',', ".")
            .parse::<f64>()
            .ok()
            .filter(|n| n.is_finite())
            .ok_or(()),
    )
}

// --- rows ---------------------------------------------------------------------------------------------------------

struct Rows<'a> {
    p: &'a Prefs<'a>,
    rows: Vec<Setting>,
}

impl Rows<'_> {
    fn word(&self, key: &str) -> SharedString {
        self.p.invoke_word(key.into())
    }
    fn push(&mut self, kind: &str, key: &str, label: SharedString, hint: SharedString) -> &mut Setting {
        self.rows.push(Setting {
            key: key.into(),
            kind: kind.into(),
            label,
            hint,
            enabled: true,
            ..Setting::default()
        });
        let last = self.rows.len() - 1;
        &mut self.rows[last]
    }
    fn toggle(&mut self, key: &str, word: &str, hint: Option<&str>, on: bool) -> &mut Setting {
        let (l, h) = (self.word(word), hint.map(|h| self.word(h)).unwrap_or_default());
        let r = self.push("toggle", key, l, h);
        r.on = on;
        r
    }
    fn choice(
        &mut self,
        key: &str,
        label: SharedString,
        hint: SharedString,
        value: &str,
        opts: Vec<(String, SharedString)>,
    ) -> &mut Setting {
        let shown = opts
            .iter()
            .find(|(v, _)| v == value)
            .map(|(_, l)| l.clone())
            .unwrap_or_else(|| value.into());
        let choices: Vec<Choice> = opts
            .into_iter()
            .map(|(v, l)| Choice {
                selected: v == value,
                value: v.into(),
                label: l,
            })
            .collect();
        let r = self.push("choice", key, label, hint);
        r.shown = shown;
        r.choices = ModelRc::new(VecModel::from(choices));
        r
    }
    /// A choice whose option labels are word keys.
    fn pick(&mut self, key: &str, word: &str, hint: Option<&str>, value: &str, opts: &[(&str, &str)]) -> &mut Setting {
        let (l, h) = (self.word(word), hint.map(|h| self.word(h)).unwrap_or_default());
        let opts = opts.iter().map(|(v, w)| ((*v).to_owned(), self.word(w))).collect();
        self.choice(key, l, h, value, opts)
    }
    fn button(&mut self, key: &str, label: SharedString, hint: SharedString, shown: SharedString) -> &mut Setting {
        let r = self.push("button", key, label, hint);
        r.shown = shown;
        r
    }
    /// The last row belongs to the user's mpv.conf when that sets `option`: shown with its value, not changeable.
    fn owned(&mut self, page: &Page, option: &str) -> bool {
        let conf = page.conf.as_ref();
        let conf = conf.filter(|_| page.s.as_ref().is_some_and(|s| s.player.user_conf));
        let Some(value) = conf.and_then(|c| c.owned.get(option)).map(|v| short(v)) else {
            return false;
        };
        let hint = self.p.invoke_user_conf_sets(option.into(), value.into());
        if let Some(row) = self.rows.last_mut() {
            row.hint = hint;
            row.enabled = false;
            row.on = !matches!(value, "" | "no");
            row.shown = value.into();
            // A ratio does not belong in the field for the black level.
            row.value = if option == "target-contrast" { "" } else { value }.into();
        }
        true
    }
    fn code(&mut self, label: SharedString, text: String) {
        self.push("code", "", label, SharedString::default()).value = text.into();
    }
    fn note(&mut self, text: SharedString) {
        self.push("note", "", text, SharedString::default());
    }
    fn heading(&mut self, label: SharedString, hint: SharedString) {
        self.push("heading", "", label, hint);
    }
    fn fact(&mut self, label: SharedString, value: impl Into<SharedString>) {
        self.push("fact", "", label, SharedString::default()).value = value.into();
    }
    fn group(&mut self, out: &mut Vec<SettingGroup>, id: &str, title: SharedString, intro: SharedString) {
        out.push(SettingGroup {
            id: id.into(),
            title,
            intro,
            rows: ModelRc::new(VecModel::from(std::mem::take(&mut self.rows))),
        });
    }
}

/// mpv writes 1.3 as 1.300000.
fn short(value: &str) -> &str {
    if value.contains('.') && value.parse::<f64>().is_ok() {
        value.trim_end_matches('0').trim_end_matches('.')
    } else {
        value
    }
}

fn same_choices(a: &ModelRc<Choice>, b: &ModelRc<Choice>) -> bool {
    if a.row_count() != b.row_count() {
        return false;
    }
    for i in 0..a.row_count() {
        let (Some(x), Some(y)) = (a.row_data(i), b.row_data(i)) else {
            return false;
        };
        if x.value != y.value || x.label != y.label || x.selected != y.selected {
            return false;
        }
    }
    true
}

fn same_setting(a: &Setting, b: &Setting) -> bool {
    a.key == b.key
        && a.kind == b.kind
        && a.label == b.label
        && a.hint == b.hint
        && a.value == b.value
        && a.shown == b.shown
        && a.on == b.on
        && a.enabled == b.enabled
        && a.extra == b.extra
        && a.order == b.order
        && a.can_up == b.can_up
        && a.can_down == b.can_down
        && same_choices(&a.choices, &b.choices)
}

fn patch_rows(live: &Rc<VecModel<Setting>>, next: &[Setting]) {
    let same_shape = live.row_count() == next.len()
        && next
            .iter()
            .enumerate()
            .all(|(i, n)| live.row_data(i).is_some_and(|o| o.key == n.key && o.kind == n.kind));
    if same_shape {
        for (i, n) in next.iter().enumerate() {
            let changed = live.row_data(i).is_none_or(|o| !same_setting(&o, n));
            if changed {
                live.set_row_data(i, n.clone());
            }
        }
        return;
    }
    // Diff minimally by common prefix and suffix so untouched rows keep their widget state and animations.
    let old_len = live.row_count();
    let new_len = next.len();
    let mut prefix = 0;
    while prefix < old_len
        && prefix < new_len
        && live
            .row_data(prefix)
            .is_some_and(|o| o.key == next[prefix].key && o.kind == next[prefix].kind)
    {
        if live.row_data(prefix).is_none_or(|o| !same_setting(&o, &next[prefix])) {
            live.set_row_data(prefix, next[prefix].clone());
        }
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < (old_len - prefix)
        && suffix < (new_len - prefix)
        && live
            .row_data(old_len - 1 - suffix)
            .is_some_and(|o| o.key == next[new_len - 1 - suffix].key && o.kind == next[new_len - 1 - suffix].kind)
    {
        let old_i = old_len - 1 - suffix;
        let new_i = new_len - 1 - suffix;
        if live.row_data(old_i).is_none_or(|o| !same_setting(&o, &next[new_i])) {
            live.set_row_data(old_i, next[new_i].clone());
        }
        suffix += 1;
    }
    let old_mid_end = old_len - suffix;
    let new_mid_end = new_len - suffix;
    let common_mid = (old_mid_end - prefix).min(new_mid_end - prefix);
    for k in 0..common_mid {
        live.set_row_data(prefix + k, next[prefix + k].clone());
    }
    if old_mid_end - prefix > common_mid {
        for _ in 0..(old_mid_end - prefix - common_mid) {
            live.remove(prefix + common_mid);
        }
    } else if new_mid_end - prefix > common_mid {
        for k in common_mid..(new_mid_end - prefix) {
            live.insert(prefix + k, next[prefix + k].clone());
        }
    }
}

fn sync_groups(p: &Prefs, next: Vec<SettingGroup>) {
    MODELS.with(|cell| {
        let mut guard = cell.borrow_mut();
        let next_rows_vec: Vec<(String, SharedString, SharedString, Vec<Setting>)> = next
            .into_iter()
            .map(|g| {
                let rows: Vec<Setting> = (0..g.rows.row_count()).filter_map(|i| g.rows.row_data(i)).collect();
                (g.id.to_string(), g.title, g.intro, rows)
            })
            .collect();

        let same_ids = guard.as_ref().is_some_and(|m| {
            m.rows.len() == next_rows_vec.len()
                && m.rows
                    .iter()
                    .zip(next_rows_vec.iter())
                    .all(|((id, _), (nid, ..))| id == nid)
        });

        if same_ids && let Some(m) = guard.as_mut() {
            for (i, (_, title, intro, rows)) in next_rows_vec.into_iter().enumerate() {
                patch_rows(&m.rows[i].1, &rows);
                if let Some(mut cur) = m.groups.row_data(i)
                    && (cur.title != title || cur.intro != intro)
                {
                    cur.title = title;
                    cur.intro = intro;
                    m.groups.set_row_data(i, cur);
                }
            }
            return;
        }

        // Reuse existing per-group row models by group id when groups are added/removed (e.g. during async load).
        let mut existing: std::collections::HashMap<String, Rc<VecModel<Setting>>> =
            guard.take().map(|m| m.rows.into_iter().collect()).unwrap_or_default();

        let groups_model = Rc::new(VecModel::default());
        let mut rows_index = Vec::with_capacity(next_rows_vec.len());
        for (id, title, intro, rows) in next_rows_vec {
            let row_model = match existing.remove(&id) {
                Some(live) => {
                    patch_rows(&live, &rows);
                    live
                }
                None => Rc::new(VecModel::from(rows)),
            };
            groups_model.push(SettingGroup {
                id: id.clone().into(),
                title,
                intro,
                rows: ModelRc::from(row_model.clone()),
            });
            rows_index.push((id, row_model));
        }
        p.set_groups(ModelRc::from(groups_model.clone()));
        *guard = Some(LiveModels {
            groups: groups_model,
            rows: rows_index,
        });
    });
}

fn render(w: &AppWindow) {
    let p = w.global::<Prefs>();
    let (about, groups) = PAGE.with(|page| {
        let page = page.borrow();
        let groups = if page.about {
            about_groups(&p, &page)
        } else {
            settings_groups(w, &p, &page)
        };
        (page.about, groups)
    });
    let title = p.invoke_word(if about { "about.title" } else { "settings.title" }.into());
    if p.get_title() != title {
        p.set_title(title);
    }
    let query = p.get_query().trim().to_lowercase();
    let mut groups = groups;
    if !about && !query.is_empty() {
        // Keep related controls together, including source priorities and their switches.
        groups.retain(|group| {
            let matches = |text: &str| text.to_lowercase().contains(&query);
            matches(&group.title)
                || matches(&group.intro)
                || group
                    .rows
                    .iter()
                    .any(|row| matches(&row.label) || matches(&row.hint) || matches(&row.shown))
        });
    }
    sync_groups(&p, groups);
}

fn settings_groups(w: &AppWindow, p: &Prefs, page: &Page) -> Vec<SettingGroup> {
    let Some(s) = &page.s else { return Vec::new() };
    let mut out = Vec::new();
    let mut r = Rows { p, rows: Vec::new() };
    general(&mut r, s);
    r.group(&mut out, "general", r.word("general"), SharedString::default());
    servers(&mut r, p, page);
    r.group(&mut out, "servers", r.word("servers"), SharedString::default());
    if let Some(q) = &page.quality {
        streaming(&mut r, w, p, page, q);
        r.group(&mut out, "streaming", r.word("q.title"), r.word("q.intro"));
    }
    player(&mut r, p, page, s);
    r.group(&mut out, "player", r.word("player"), SharedString::default());
    display(&mut r, p, page, s);
    r.group(&mut out, "display", r.word("display"), SharedString::default());
    audio(&mut r, page, s);
    r.group(&mut out, "audio", r.word("audio"), r.word("audioLiveHint"));
    let opts = (5..=20)
        .map(|n| {
            (
                format!("{:.1}", f64::from(n) / 10.0),
                format!("{:.1}×", f64::from(n) / 10.0).into(),
            )
        })
        .collect();
    let l = r.word("subScale");
    r.choice(
        "subtitles.scale",
        l,
        SharedString::default(),
        &format!("{:.1}", s.subtitles.scale),
        opts,
    );
    r.owned(page, "sub-scale");
    r.toggle("subtitles.preferSdh", "preferSdh", None, s.subtitles.prefer_sdh);
    r.group(&mut out, "subtitles", r.word("subtitles"), SharedString::default());
    update_rows(&mut r, p, page);
    r.group(&mut out, "updates", r.word("update.title"), r.word("update.hint"));
    advanced(&mut r, page, s);
    r.group(&mut out, "advanced", r.word("advanced"), r.word("advancedIntro"));
    out
}

/// The user's own mpv.conf (ADR-0002, amendment 3).
fn advanced(r: &mut Rows, page: &Page, s: &Settings) {
    r.toggle("player.userConf", "userConf", Some("userConfHint"), s.player.user_conf);
    let path = crate::playback::commands::user_conf_path();
    let (l, open) = (r.word("userConfFile"), path.is_file());
    let b = r.word(if open { "userConfOpen" } else { "userConfCreate" });
    let x = r.word("userConfFolder");
    r.button("userConf", l, path.display().to_string().into(), b).extra = x;
    let Some(conf) = page.conf.as_ref().filter(|_| s.player.user_conf && open) else {
        return;
    };
    if !conf.changes.is_empty() {
        r.heading(r.word("userConfChanges"), SharedString::default());
        let lines: Vec<String> = conf
            .changes
            .iter()
            .map(|(k, v)| format!("{k} = {}", short(v)))
            .collect();
        r.code(r.word("userConfChanges"), lines.join("\n"));
    } else if conf.file.is_some() {
        r.note(r.word("userConfNothing"));
    }
    if !conf.problems.is_empty() {
        let unused = conf.file.is_none();
        r.heading(
            r.word(if unused { "userConfUnused" } else { "userConfProblems" }),
            SharedString::default(),
        );
        r.code(r.word("userConfProblems"), conf.problems.join("\n"));
    }
    if !conf.kept.is_empty() {
        r.note(r.p.invoke_user_conf_kept(conf.kept.join(", ").into()));
    }
}

fn general(r: &mut Rows, s: &Settings) {
    r.pick(
        "language",
        "language",
        None,
        &s.language,
        &[("system", "languageSystem"), ("en", "languageEn"), ("de", "languageDe")],
    );
    r.pick("theme", "theme", Some("themeHint"), &s.theme, crate::themes::CHOICES);
    r.toggle("tvMode", "tvMode", Some("tvModeHint"), s.tv_mode);
    r.toggle("posterTags", "posterTags", Some("posterTagsHint"), s.poster_tags);
    r.toggle("edgeArtwork", "edgeArtwork", Some("edgeArtworkHint"), s.edge_artwork);
    r.toggle("themeMusic", "themeMusic", Some("themeMusicHint"), s.theme_music);
    if s.theme_music {
        r.toggle(
            "themeMusicLoop",
            "themeMusicLoop",
            Some("themeMusicLoopHint"),
            s.theme_music_loop,
        );
    }
    r.toggle("autoUpdate", "autoUpdate", Some("autoUpdateHint"), s.auto_update);
    r.pick(
        "updateChannel",
        "updateChannel",
        Some("channelHint"),
        if s.update_beta { "beta" } else { "stable" },
        &[("stable", "stableChannel"), ("beta", "betaChannel")],
    );
}

fn servers(r: &mut Rows, p: &Prefs, page: &Page) {
    let (l, b) = (r.word("serversHint"), r.word("manageServers"));
    r.button("servers", l, SharedString::default(), b);
    if let Some((used, limit)) = page.cache {
        let label = format!(
            "{} · {}",
            r.word("artworkCache"),
            p.invoke_cache_used(size_label(used).into())
        );
        let (h, b) = (p.invoke_cache_hint(size_label(limit).into()), r.word("clearCache"));
        r.button("cacheClear", label.into(), h, b).enabled = !page.busy;
    }
}

fn streaming(r: &mut Rows, w: &AppWindow, p: &Prefs, page: &Page, q: &QualitySettings) {
    let over = |k: &str| q.device_overrides.iter().any(|o| o == k);
    let profile = r.word("q.useProfile");
    let opts = vec![
        ("auto".to_owned(), r.word("q.auto")),
        ("2160p".to_owned(), "4K (2160p)".into()),
        ("1080p".to_owned(), "1080p".into()),
        ("720p".to_owned(), "720p".into()),
        ("480p".to_owned(), "480p".into()),
    ];
    let (l, h) = (r.word("q.preferred"), r.word("q.preferredHint"));
    let row = r.choice("q:preferred", l, h, &q.preferred_quality, opts);
    row.enabled = !page.busy;
    if over(QUALITY_PREFERRED) {
        row.extra = profile.clone();
    }
    let mut opts = vec![("none".to_owned(), r.word("q.noLimit"))];
    opts.extend(BITRATE_PRESETS.iter().map(|k| (k.to_string(), kbps_label(*k).into())));
    if let Some(k) = q.max_bitrate_kbps.filter(|k| !BITRATE_PRESETS.contains(k)) {
        opts.push((k.to_string(), kbps_label(k).into()));
    }
    let value = q.max_bitrate_kbps.map_or("none".to_owned(), |k| k.to_string());
    let (l, h) = (r.word("q.maxBitrate"), r.word("q.maxBitrateHint"));
    let row = r.choice("q:bitrate", l, h, &value, opts);
    row.enabled = !page.busy;
    if over(QUALITY_BITRATE) {
        row.extra = profile.clone();
    }
    if let Some(mode) = &q.buffering_mode {
        let hint = format!("q.bufferingHint.{mode}");
        let row = r.pick(
            "q:buffering",
            "q.buffering",
            Some(&hint),
            mode,
            &[
                ("always", "q.bufferingMode.always"),
                ("ask", "q.bufferingMode.ask"),
                ("never", "q.bufferingMode.never"),
            ],
        );
        row.enabled = !page.busy;
        if over(QUALITY_BUFFERING) {
            row.extra = profile;
        }
    }
    let Some(c) = &page.conn else { return };
    let budget = match c.auto_budget_kbps {
        Some(k) => p.invoke_budget(kbps_label(k).into()),
        None => r.word("q.noBudget"),
    };
    let label = r.word("q.connection");
    match &c.learned_limit {
        Some(l) => {
            let date = crate::dates::local_civil(&l.observed_at)
                .map(|(_, m, d)| {
                    let s = w.global::<crate::Strings>();
                    s.invoke_day(d, s.invoke_month(m)).to_string()
                })
                .unwrap_or_else(|| l.observed_at.clone());
            let hint = format!(
                "{} {}",
                p.invoke_learned(kbps_label(l.kbps).into(), date.into()),
                budget
            );
            let b = r.word("q.resetLearned");
            r.button("q:resetLearned", label, hint.into(), b).enabled = !page.busy;
        }
        None => {
            let value = r.word("q.noLearned");
            r.push("fact", "", label, budget).value = value;
        }
    }
}

fn player(r: &mut Rows, p: &Prefs, page: &Page, s: &Settings) {
    let pl = &s.player;
    let gpu = page.gpu.clone().unwrap_or_default();
    r.pick(
        "player.hwdec",
        "hwdec",
        Some("hwdecHint"),
        &pl.hwdec,
        &[
            ("auto-safe", "hwdecAuto"),
            ("auto-copy-safe", "hwdecCopy"),
            ("no", "hwdecOff"),
        ],
    );
    r.owned(page, "hwdec");
    r.pick(
        "player.renderQuality",
        "renderQuality",
        Some(if gpu.uma {
            "renderQualityHintIntegrated"
        } else {
            "renderQualityHint"
        }),
        &pl.render_quality,
        &[
            ("auto", "renderAuto"),
            ("fast", "renderFast"),
            ("balanced", "renderBalanced"),
            ("high", "renderHigh"),
            ("max", "renderMax"),
        ],
    );
    if gpu.vendor == Vendor::Intel || (gpu.vendor == Vendor::Nvidia && gpu.rtx_vsr) {
        let name = if gpu.vendor == Vendor::Nvidia {
            "superResolutionNvidia"
        } else {
            "superResolutionIntel"
        };
        r.toggle(
            "player.superResolution",
            name,
            Some("superResolutionHint"),
            pl.super_resolution,
        );
    }
    if gpu.rtx_hdr {
        r.toggle("player.rtxHdr", "rtxHdr", Some("rtxHdrHint"), pl.rtx_hdr);
    }
    r.toggle(
        "player.dolbyVision",
        "dolbyVision",
        Some("dolbyVisionHint"),
        pl.dolby_vision,
    );
    r.toggle("player.autoplayNext", "autoplayNext", None, pl.autoplay_next);
    if pl.autoplay_next {
        let opts = STILL_WATCHING
            .iter()
            .map(|n| {
                let label = if *n == 0 {
                    r.word("stillWatchingNever")
                } else {
                    p.invoke_after_episodes(*n as i32)
                };
                (n.to_string(), label)
            })
            .collect();
        let (l, h) = (r.word("stillWatching"), r.word("stillWatchingHint"));
        r.choice("player.stillWatching", l, h, &pl.still_watching_after.to_string(), opts);
    }
    r.toggle(
        "player.seekPreviews",
        "seekPreviews",
        Some("seekPreviewsHint"),
        pl.seek_previews,
    );
    if pl.seek_previews {
        r.heading(r.word("previewSources"), SharedString::default());
        let total = pl.preview_sources.len();
        for (i, src) in pl.preview_sources.iter().enumerate() {
            let (word, hint) = match src.id.as_str() {
                "server" => ("previewSourceServer", "previewSourceServerHint"),
                "seekr" => ("previewSourceSeekr", "previewSourceSeekrHint"),
                _ => ("previewSourceLocal", "previewSourceLocalHint"),
            };
            let (l, h) = (r.word(word), r.word(hint));
            let row = r.push("source", &format!("src:{}", src.id), l, h);
            row.on = src.enabled;
            row.enabled = !page.busy;
            row.order = (i + 1) as i32;
            row.can_up = i > 0;
            row.can_down = i + 1 < total;
        }
        if pl.preview_sources.iter().any(|src| src.id == "seekr") {
            let saved = page.seekr == Some(true);
            let state = r.word(if saved { "seekrKeySaved" } else { "seekrKeyNone" });
            let hint = format!("{} {}", r.word("seekrKeyHint"), state);
            let (l, ph, rm) = (r.word("seekrKey"), r.word("seekrKeyPlaceholder"), r.word("remove"));
            let row = r.push("secret", "seekrKey", l, hint.into());
            row.shown = ph;
            row.enabled = !page.busy;
            if saved {
                row.extra = rm;
            }
        }
        r.toggle(
            "player.ambientLetterbox",
            "ambientLetterbox",
            Some("ambientLetterboxHint"),
            pl.ambient_letterbox,
        );
    }
    let opts = [5u32, 10, 15, 30]
        .iter()
        .map(|n| (n.to_string(), p.invoke_seconds(*n as i32)))
        .collect();
    let l = r.word("seekStep");
    r.choice(
        "player.seekStep",
        l,
        SharedString::default(),
        &pl.seek_step.to_string(),
        opts,
    );
}

fn display(r: &mut Rows, p: &Prefs, page: &Page, s: &Settings) {
    let d = &s.display;
    r.pick(
        "display.hdrMode",
        "hdrMode",
        Some("hdrModeHint"),
        &d.hdr_mode,
        &[("off", "hdrOff"), ("content", "hdrContent"), ("always", "hdrAlways")],
    );
    r.pick(
        "display.refresh",
        "refresh",
        Some("refreshHint"),
        &d.refresh,
        &[
            ("auto", "refreshAuto"),
            ("match", "refreshMatch"),
            ("never", "refreshNever"),
        ],
    );
    let (l, h) = (r.word("monitors"), r.word("monitorsHint"));
    r.heading(l, h);
    let Some(list) = &page.monitors else {
        return r.note(r.word("status.loading"));
    };
    if list.is_empty() {
        return r.note(r.word("monitorNone"));
    }
    for m in list {
        let prefs = d.monitors.get(&m.key).cloned().unwrap_or_else(default_monitor);
        let name = m.name.clone();
        let title = if m.current {
            format!("{name} ({})", r.word("monitorCurrent"))
        } else {
            name
        };
        let hdr = r.word(if !m.hdr_supported {
            "monitorNoHdr"
        } else if m.hdr_enabled {
            "monitorHdrOn"
        } else {
            "monitorHdrOff"
        });
        let hz = if m.refresh_hz.fract() == 0.0 {
            format!("{:.0}", m.refresh_hz)
        } else {
            format!("{:.3}", m.refresh_hz)
        };
        let facts = p.invoke_monitor_facts(
            hz.into(),
            m.peak_nits.round() as i32,
            m.sdr_white_nits.round() as i32,
            hdr,
        );
        r.heading(title.into(), facts);
        let k = &m.key;
        r.toggle(&format!("mon:{k}:vrr"), "vrr", Some("vrrHint"), prefs.vrr);
        r.pick(
            &format!("mon:{k}:refresh"),
            "refresh",
            None,
            &prefs.refresh,
            &[
                ("default", "refreshDefault"),
                ("auto", "refreshAuto"),
                ("match", "refreshMatch"),
                ("never", "refreshNever"),
            ],
        );
        if m.hdr_supported {
            let hint = p.invoke_automatic(format!("{}", m.peak_nits.round()).into());
            let l = r.word("peakNits");
            r.push("number", &format!("mon:{k}:peak"), l, hint).value =
                prefs.peak_nits.map(|n| n.to_string()).unwrap_or_default().into();
            r.owned(page, "target-peak");
            let hint = p.invoke_automatic(format!("{:.4}", m.black_nits).into());
            let l = r.word("blackNits");
            r.push("number", &format!("mon:{k}:black"), l, hint).value =
                prefs.black_nits.map(|n| n.to_string()).unwrap_or_default().into();
            r.owned(page, "target-contrast");
        }
    }
}

fn audio(r: &mut Rows, page: &Page, s: &Settings) {
    let a = &s.audio;
    let mut opts = vec![("auto".to_owned(), r.word("audioDeviceAuto"))];
    opts.extend(page.devices.iter().filter(|d| d.name != "auto").map(|d| {
        let label = if d.description.is_empty() {
            &d.name
        } else {
            &d.description
        };
        (d.name.clone(), SharedString::from(label.as_str()))
    }));
    if !opts.iter().any(|(v, _)| *v == a.device) {
        opts.push((a.device.clone(), a.device.as_str().into()));
    }
    let l = r.word("audioDevice");
    r.choice("audio.device", l, SharedString::default(), &a.device, opts);
    r.owned(page, "audio-device");
    let opts = vec![
        ("auto".to_owned(), r.word("channelsAuto")),
        ("stereo".to_owned(), r.word("channelsStereo")),
        ("5.1".to_owned(), "5.1".into()),
        ("7.1".to_owned(), "7.1".into()),
    ];
    let l = r.word("channels");
    r.choice("audio.channels", l, SharedString::default(), &a.channels, opts);
    r.owned(page, "audio-channels");
    r.toggle(
        "audio.normalizeDownmix",
        "normalizeDownmix",
        Some("normalizeDownmixHint"),
        a.normalize_downmix,
    );
    r.owned(page, "audio-normalize-downmix");
    r.toggle(
        "audio.passthrough",
        "passthrough",
        Some("passthroughHint"),
        a.passthrough,
    );
    if !r.owned(page, "audio-spdif") && a.passthrough {
        let l = r.word("passthroughCodecs");
        r.heading(l, SharedString::default());
        for c in CODECS {
            let row = r.push(
                "toggle",
                &format!("codec:{c}"),
                c.to_uppercase().into(),
                SharedString::default(),
            );
            row.on = a.passthrough_codecs.iter().any(|x| x == c);
        }
    }
    r.toggle("audio.exclusive", "exclusive", Some("exclusiveHint"), a.exclusive);
    r.owned(page, "audio-exclusive");
}

fn default_monitor() -> MonitorSettings {
    MonitorSettings {
        refresh: "default".into(),
        ..MonitorSettings::default()
    }
}

fn update_rows(r: &mut Rows, p: &Prefs, page: &Page) {
    let (status, can_check, ready) = match &page.update {
        UpdateStatus::Idle => (r.word("update.idle"), true, false),
        UpdateStatus::Unavailable => (r.word("update.unavailable"), false, false),
        UpdateStatus::Checking => (r.word("update.checking"), false, false),
        UpdateStatus::UpToDate => (r.word("update.upToDate"), true, false),
        UpdateStatus::Downloading { version, .. } => (p.invoke_downloading(version.into()), false, false),
        UpdateStatus::Ready { version, .. } => (p.invoke_ready(version.into()), false, true),
        UpdateStatus::Installing { .. } => (r.word("update.restarting"), false, false),
        UpdateStatus::Failed { message } => (p.invoke_failed(message.into()), true, false),
    };
    let label = p.invoke_update_version(env!("CARGO_PKG_VERSION").into());
    let notes = r.word("update.releaseNotes");
    if ready {
        let b = r.word("update.restart");
        r.button("updateInstall", label, status, b).extra = notes;
    } else {
        let b = r.word("about.checkUpdates");
        let row = r.button("updateCheck", label, status, b);
        row.enabled = can_check;
        row.extra = notes;
    }
}

fn about_groups(p: &Prefs, page: &Page) -> Vec<SettingGroup> {
    let info = crate::about::about_info();
    let mut out = Vec::new();
    let mut r = Rows { p, rows: Vec::new() };
    let short = info.commit.get(..7).unwrap_or(info.commit);
    r.fact(r.word("about.version"), format!("{} ({short})", info.version));
    let info_state = ctx().state::<crate::commands::AppInfo>();
    let mpv = &info_state.inner().libmpv;
    let player = match (&mpv.api_version, &mpv.error) {
        (_, Some(e)) => e.clone(),
        (Some(v), None) => format!("libmpv {v}"),
        (None, None) => "libmpv".to_owned(),
    };
    r.fact(r.word("about.player"), player);
    r.fact(r.word("about.license"), info.license);
    r.note(r.word("about.compatible"));
    let (l, b, x) = (
        r.word("about.sourceOffer"),
        r.word("about.source"),
        r.word("about.licenseText"),
    );
    r.button("source", l, SharedString::default(), b).extra = x;
    r.group(&mut out, "granary", "Granary".into(), SharedString::default());

    update_rows(&mut r, p, page);
    r.group(&mut out, "updates", r.word("update.title"), r.word("update.hint"));

    let shown = r.word(if page.logs.is_some() {
        "about.refreshLogs"
    } else {
        "about.showLogs"
    });
    let x = r.word("about.openLogFolder");
    let l = r.word("about.recentLog");
    r.button("logsShow", l, SharedString::default(), shown).extra = x;
    let b = r.word("about.exportLogs");
    let l = r.word("about.logFile");
    r.button("logsExport", l, SharedString::default(), b);
    if let Some(lines) = &page.logs {
        if lines.is_empty() {
            r.note(r.word("about.noLogs"));
        } else {
            let l = r.word("about.logs");
            r.push("code", "", l, SharedString::default()).value = lines.join("\n").into();
        }
    }
    r.group(&mut out, "logs", r.word("about.logs"), r.word("about.logsHint"));

    let l = r.word("about.notices");
    r.push("code", "", l, SharedString::default()).value = info.notices.into();
    r.group(&mut out, "notices", r.word("about.notices"), SharedString::default());
    out
}

// --- loading and saving --------------------------------------------------------------------------------------------

pub fn load(w: &AppWindow, about: bool) {
    let p = w.global::<Prefs>();
    p.set_error("".into());
    p.set_about(about);
    p.set_query("".into());
    // These settings are already in memory. Display them before any device or network calls.
    PAGE.with(|x| {
        let mut x = x.borrow_mut();
        // The log lines stay while About is reloaded in place.
        let logs = if x.about && about { x.logs.take() } else { None };
        *x = Page {
            about,
            s: Some(ctx().state::<crate::settings::SettingsStore>().current()),
            logs,
            update: crate::update::update_status(ctx().state()),
            ..Page::default()
        };
    });
    render(w);
    crate::commands::app_ready();
    if about {
        return;
    }
    spawn_page(async { crate::playback::commands::player_gpu() }, |w, gpu| {
        PAGE.with(|x| x.borrow_mut().gpu = Some(gpu));
        render(w);
    });
    spawn_page(crate::playback::commands::display_list(ctx().app.clone()), |w, r| {
        PAGE.with(|x| x.borrow_mut().monitors = Some(r.unwrap_or_default()));
        render(w);
    });
    // No player when it could not be set up; the rest of Settings still works.
    if let Some(host) = ctx().app.try_state() {
        spawn_page(crate::playback::commands::player_audio_devices(host), |w, r| {
            PAGE.with(|x| x.borrow_mut().devices = r.unwrap_or_default());
            render(w);
            // Asking started the player if there was none, so it is known whether mpv takes the file.
            read_conf();
        });
    }
    spawn_page(crate::catalog::artwork_cache_info(ctx().app.clone()), |w, r| {
        PAGE.with(|x| x.borrow_mut().cache = r.ok());
        render(w);
    });
    spawn_page(crate::seekr::seekr_key_status(ctx().state()), |w, r| {
        PAGE.with(|x| x.borrow_mut().seekr = r.ok());
        render(w);
    });
    let server = ctx().server();
    if server.is_empty() || !w.global::<crate::Nav>().get_signed_in() || w.global::<crate::Nav>().get_offline() {
        return;
    }
    spawn_page(
        crate::quality::quality_settings(ctx().state(), server.clone()),
        move |w, r| {
            match r {
                Ok(q) => PAGE.with(|x| x.borrow_mut().quality = Some(q)),
                Err(e) => show_error(w, &e),
            }
            render(w);
        },
    );
    spawn_page(crate::quality::playback_connection(ctx().state(), server), |w, r| {
        PAGE.with(|x| x.borrow_mut().conn = r.ok().flatten());
        render(w);
    });
}

/// Read the user's mpv.conf again when Settings is open: also when the window is back in front, perhaps from the editor.
pub fn read_conf() {
    if PAGE.with(|x| x.borrow().s.is_none() || x.borrow().about)
        || !crate::app::current().is_some_and(|r| matches!(r, Route::Settings))
    {
        return;
    }
    let Some(host) = ctx().app.try_state() else { return };
    spawn_page(crate::playback::commands::player_user_conf(host), |w, conf| {
        PAGE.with(|x| x.borrow_mut().conf = Some(conf));
        render(w);
    });
}

fn show_error(w: &AppWindow, e: &crate::silo::CommandError) {
    if !crate::app::reauth(e) {
        w.global::<Prefs>().set_error(
            w.global::<crate::Errors>()
                .invoke_message(e.code.clone().into(), error_detail(e).into()),
        );
    }
}

fn redraw() {
    if let Some(w) = window() {
        render(&w);
    }
}

fn rollback(page: &mut Page, failed: &Settings, saved: &Settings) -> bool {
    if page.s.as_ref() != Some(failed) {
        return false;
    }
    page.s = Some(saved.clone());
    true
}

/// Change the settings with `f` and save them; the page and the whole UI follow the saved value without
/// tearing down the page controls.
fn change(f: impl FnOnce(&mut Settings)) {
    let Some(mut s) = PAGE.with(|x| x.borrow().s.clone()) else {
        return;
    };

    f(&mut s);
    PAGE.with(|x| x.borrow_mut().s = Some(s.clone()));
    if let Some(w) = window() {
        apply(&w, &s);
        render(&w);
    }
    crate::app::save(crate::app::Save::Settings, async move {
        let previous = ctx().state::<crate::settings::SettingsStore>().current();
        let previous = (previous.update_beta, previous.auto_update, previous.player.user_conf);
        let r = crate::settings::settings_set(ctx().state(), ctx().app.try_state(), s.clone()).await;
        crate::app::on_ui(move |w| match r {
            Ok(saved) => {
                if previous.0 != saved.update_beta || (!previous.1 && saved.auto_update) {
                    crate::update::preferences_changed(
                        ctx().app.clone(),
                        previous.0 != saved.update_beta,
                        saved.auto_update,
                    );
                }
                if previous.2 != saved.player.user_conf {
                    read_conf();
                }
                if PAGE.with(|x| x.borrow().s.as_ref() != Some(&s)) {
                    return;
                }
                apply(w, &saved);
                let changed = PAGE.with(|x| {
                    let mut x = x.borrow_mut();
                    let diff = x.s.as_ref() != Some(&saved);
                    x.s = Some(saved);
                    diff
                });
                if changed {
                    render(w);
                }
            }
            Err(e) => {
                let saved = ctx().state::<crate::settings::SettingsStore>().current();
                if PAGE.with_borrow_mut(|page| rollback(page, &s, &saved)) {
                    apply(w, &saved);
                    render(w);
                }
                show_error(w, &e);
            }
        });
    });
}

/// The saved preferences of one monitor (created on first change, named as Windows names it).
fn monitor(s: &mut Settings, key: &str, f: impl FnOnce(&mut MonitorSettings)) {
    let name = PAGE.with(|x| {
        x.borrow()
            .monitors
            .as_ref()
            .and_then(|l| l.iter().find(|m| m.key == key).map(|m| m.name.clone()))
    });
    let m = s.display.monitors.entry(key.to_owned()).or_insert_with(default_monitor);
    if let Some(n) = name {
        m.name = n;
    }
    f(m);
}

pub(crate) fn toggled(key: &str, on: bool) {
    if key == "tvMode"
        && let Some(w) = window()
    {
        crate::tv::set(&w, on);
    }
    if let Some(k) = key.strip_prefix("mon:").and_then(|r| r.strip_suffix(":vrr")) {
        let k = k.to_owned();
        return change(move |s| monitor(s, &k, |m| m.vrr = on));
    }
    if let Some(c) = key.strip_prefix("codec:") {
        let c = c.to_owned();
        return change(move |s| {
            let list = &mut s.audio.passthrough_codecs;
            list.retain(|x| *x != c);
            if on {
                list.push(c);
            }
        });
    }
    if let Some(id) = key.strip_prefix("src:") {
        let id = id.to_owned();
        return change(move |s| {
            if let Some(src) = s.player.preview_sources.iter_mut().find(|x| x.id == id) {
                src.enabled = on;
            }
        });
    }
    let key = key.to_owned();
    change(move |s| match key.as_str() {
        "tvMode" => s.tv_mode = on,
        "posterTags" => s.poster_tags = on,
        "edgeArtwork" => s.edge_artwork = on,
        "themeMusic" => s.theme_music = on,
        "themeMusicLoop" => s.theme_music_loop = on,
        "autoUpdate" => s.auto_update = on,

        "player.superResolution" => s.player.super_resolution = on,
        "player.rtxHdr" => s.player.rtx_hdr = on,
        "player.dolbyVision" => s.player.dolby_vision = on,
        "player.userConf" => s.player.user_conf = on,
        "player.autoplayNext" => s.player.autoplay_next = on,
        "player.seekPreviews" => s.player.seek_previews = on,
        "player.ambientLetterbox" => s.player.ambient_letterbox = on,
        "audio.normalizeDownmix" => s.audio.normalize_downmix = on,
        "audio.passthrough" => s.audio.passthrough = on,
        "audio.exclusive" => s.audio.exclusive = on,
        "subtitles.preferSdh" => s.subtitles.prefer_sdh = on,
        other => tracing::warn!(key = other, "unknown settings switch"),
    });
}

fn chosen(key: &str, v: String) {
    if let Some(q) = key.strip_prefix("q:") {
        let (k, value) = match q {
            "preferred" => (QUALITY_PREFERRED, serde_json::Value::String(v)),
            "bitrate" => (
                QUALITY_BITRATE,
                v.parse::<i64>()
                    .map_or(serde_json::Value::Null, serde_json::Value::from),
            ),
            _ => (QUALITY_BUFFERING, serde_json::Value::String(v)),
        };
        return quality(k, Some(value));
    }
    if let Some(k) = key.strip_prefix("mon:").and_then(|r| r.strip_suffix(":refresh")) {
        let k = k.to_owned();
        return change(move |s| monitor(s, &k, |m| m.refresh = v));
    }
    let key = key.to_owned();
    change(move |s| match key.as_str() {
        "updateChannel" => s.update_beta = v == "beta",
        "language" => s.language = v,
        "theme" => s.theme = v,
        "player.hwdec" => s.player.hwdec = v,
        "player.renderQuality" => s.player.render_quality = v,
        "player.stillWatching" => s.player.still_watching_after = v.parse().unwrap_or(s.player.still_watching_after),
        "player.seekStep" => s.player.seek_step = v.parse().unwrap_or(s.player.seek_step),
        "display.hdrMode" => s.display.hdr_mode = v,
        "display.refresh" => s.display.refresh = v,
        "audio.device" => s.audio.device = v,
        "audio.channels" => s.audio.channels = v,
        "subtitles.scale" => s.subtitles.scale = v.parse().unwrap_or(s.subtitles.scale),
        other => tracing::warn!(key = other, "unknown settings choice"),
    });
}

fn valid_number(key: &str, text: &str) -> bool {
    let range = if key.ends_with(":peak") {
        80.0..=10_000.0
    } else {
        0.0..=5.0
    };
    parse_number(text).is_none_or(|n| n.is_ok_and(|n| range.contains(&n)))
}

fn entered(key: &str, text: String) {
    if key == "seekrKey" {
        return seekr_key(Some(text));
    }
    let Some(rest) = key.strip_prefix("mon:") else { return };
    let (k, peak) = match (rest.strip_suffix(":peak"), rest.strip_suffix(":black")) {
        (Some(k), _) => (k, true),
        (_, Some(k)) => (k, false),
        _ => return,
    };
    if !valid_number(key, &text) {
        let word = if peak { "invalidPeak" } else { "invalidBlack" };
        crate::app::on_ui(move |w| crate::app::toast(w.global::<Prefs>().invoke_word(word.into())));
        return redraw();
    }
    let value = parse_number(&text).and_then(Result::ok);
    let current = PAGE.with(|x| {
        x.borrow().s.as_ref().map(|s| {
            let m = s.display.monitors.get(k);
            if peak {
                m.and_then(|m| m.peak_nits)
            } else {
                m.and_then(|m| m.black_nits)
            }
        })
    });
    if current == Some(value) {
        return;
    }
    let k = k.to_owned();
    change(move |s| {
        monitor(s, &k, |m| {
            if peak {
                m.peak_nits = value;
            } else {
                m.black_nits = value;
            }
        })
    });
}

fn busy(on: bool) {
    PAGE.with(|x| x.borrow_mut().busy = on);
    redraw();
}

/// Set a streaming-quality value for this computer, or clear it (`None`) so the profile's value applies.
fn quality(key: &'static str, value: Option<serde_json::Value>) {
    busy(true);
    let clear = value.is_none();
    spawn_session(
        crate::quality::quality_setting_set(ctx().state(), ctx().server(), key.into(), value, Some(clear)),
        move |w, r| {
            match r {
                Ok(q) => PAGE.with(|x| x.borrow_mut().quality = Some(q)),
                Err(e) => show_error(w, &e),
            }
            busy(false);
        },
    );
}

fn seekr_key(key: Option<String>) {
    busy(true);
    let removing = key.is_none();
    spawn(
        async move {
            let accepted = crate::seekr::seekr_key_set(ctx().state(), ctx().state(), key).await?;
            crate::seekr::seekr_key_status(ctx().state())
                .await
                .map(|saved| (accepted, saved))
        },
        move |w, r| {
            match r {
                Ok((accepted, saved)) => {
                    PAGE.with(|x| x.borrow_mut().seekr = Some(saved));
                    if !accepted && !removing {
                        crate::app::toast(w.global::<Prefs>().invoke_word("seekrKeyInvalid".into()));
                    }
                }
                Err(e) => show_error(w, &e),
            }
            busy(false);
        },
    );
}

fn open(link: crate::about::Link) {
    if let Err(e) = crate::about::open_link(link) {
        crate::app::toast_error(&e);
    }
}

fn pressed(key: &str) {
    match key {
        "servers" => crate::app::navigate(Route::Servers),
        "cacheClear" => {
            busy(true);
            spawn(crate::catalog::artwork_cache_clear(ctx().app.clone()), |_, _| {
                spawn(crate::catalog::artwork_cache_info(ctx().app.clone()), |_, r| {
                    PAGE.with(|x| x.borrow_mut().cache = r.ok());
                    busy(false);
                });
            });
        }
        "q:preferred#extra" => quality(QUALITY_PREFERRED, None),
        "q:bitrate#extra" => quality(QUALITY_BITRATE, None),
        "q:buffering#extra" => quality(QUALITY_BUFFERING, None),
        "q:resetLearned" => {
            busy(true);
            let server = ctx().server();
            spawn_session(
                async move {
                    crate::quality::playback_learned_limit_reset(ctx().state(), server.clone()).await?;
                    crate::quality::playback_connection(ctx().state(), server).await
                },
                |w, r| {
                    match r {
                        Ok(c) => PAGE.with(|x| x.borrow_mut().conn = c),
                        Err(e) => show_error(w, &e),
                    }
                    busy(false);
                },
            );
        }
        "seekrKey#extra" => seekr_key(None),
        "updateCheck" => {
            PAGE.with(|x| x.borrow_mut().update = UpdateStatus::Checking);
            redraw();
            spawn(crate::update::update_check(ctx().app.clone()), |w, r| {
                if let Ok(s) = r {
                    PAGE.with(|x| x.borrow_mut().update = s);
                }
                render(w);
            });
        }
        "updateInstall" => spawn(
            crate::update::update_install(ctx().app.clone(), ctx().state()),
            |_, r| {
                if let Err(e) = r {
                    crate::app::toast_error(&e);
                }
            },
        ),
        "updateCheck#extra" | "updateInstall#extra" => open(crate::about::Link::Releases),
        "userConf" => {
            let new = !crate::playback::commands::user_conf_path().is_file();
            match crate::about::open_user_conf() {
                Ok(()) => {
                    // Whoever creates the file wants it used.
                    if new {
                        change(|s| s.player.user_conf = true);
                    }
                    // "Create" is "Open" from now on.
                    read_conf();
                }
                Err(e) => crate::app::toast_error(&e),
            }
        }
        "userConf#extra" => open(crate::about::Link::ConfigFolder),
        "source" => open(crate::about::Link::Source),
        "source#extra" => open(crate::about::Link::License),
        "logsShow#extra" => open(crate::about::Link::LogFolder),
        "logsShow" => spawn(crate::about::logs_tail(Some(200)), |w, r| {
            PAGE.with(|x| x.borrow_mut().logs = Some(r.unwrap_or_default()));
            render(w);
        }),
        "logsExport" => spawn(crate::about::logs_export(), |w, r| match r {
            Ok(path) => crate::app::toast(w.global::<Prefs>().invoke_exported(path.into())),
            Err(e) => crate::app::toast_error(&e),
        }),
        other => tracing::warn!(key = other, "unknown settings button"),
    }
}

fn reorder_preview_source(list: &mut [crate::settings::PreviewSource], id: &str, by: i32) {
    let Some(i) = list.iter().position(|x| x.id == id) else {
        return;
    };
    let next = (i as isize + by as isize).clamp(0, list.len().saturating_sub(1) as isize) as usize;
    if next != i {
        list.swap(i, next);
    }
}

fn moved(key: &str, by: i32) {
    if let Some(id) = key.strip_prefix("src:") {
        let id = id.to_owned();
        change(move |s| reorder_preview_source(&mut s.player.preview_sources, &id, by));
    }
}

pub fn wire(w: &AppWindow) {
    let p = w.global::<Prefs>();
    p.on_search(|_| {
        if let Some(w) = window() {
            w.global::<crate::PageScroll>().set_y(0.);
            render(&w);
        }
    });
    p.on_retry(crate::app::reload);
    p.on_toggled(|k, on| toggled(&k, on));
    p.on_chosen(|k, v| chosen(&k, v.to_string()));
    p.on_valid_number(|k, t| valid_number(&k, &t));
    p.on_entered(|k, t| entered(&k, t.to_string()));
    p.on_pressed(|k| pressed(&k));
    p.on_moved(|k, by| moved(&k, by));
}

#[cfg(test)]
pub(crate) fn preview_defaults(w: &AppWindow) {
    let p = w.global::<Prefs>();
    let page = Page {
        s: Some(Settings::default()),
        ..Default::default()
    };
    p.set_title(p.invoke_word("settings.title".into()));
    sync_groups(&p, settings_groups(w, &p, &page));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_follows_the_choice_then_the_system() {
        assert_eq!(ui_language("system", Some("de-CH")), "de");
        assert_eq!(ui_language("system", Some("fr-FR")), "en");
        assert_eq!(ui_language("system", None), "en");
        assert_eq!(ui_language("en", Some("de-DE")), "en");
        assert_eq!(ui_language("de", Some("en-US")), "de");
    }

    #[test]
    fn patch_rows_updates_in_place_without_replacing_untouched_rows() {
        let row = |k: &str, on: bool| Setting {
            key: k.into(),
            kind: "toggle".into(),
            label: k.into(),
            on,
            enabled: true,
            ..Setting::default()
        };
        let live = Rc::new(VecModel::from(vec![
            row("posterTags", false),
            row("themeMusic", false),
            row("autoUpdate", true),
        ]));
        // Toggle themeMusic on and insert themeMusicLoop between themeMusic and autoUpdate.
        let next = vec![
            row("posterTags", false),
            row("themeMusic", true),
            row("themeMusicLoop", true),
            row("autoUpdate", true),
        ];
        patch_rows(&live, &next);
        let keys: Vec<(String, bool)> = (0..live.row_count())
            .filter_map(|i| live.row_data(i).map(|r| (r.key.to_string(), r.on)))
            .collect();
        assert_eq!(
            keys,
            vec![
                ("posterTags".into(), false),
                ("themeMusic".into(), true),
                ("themeMusicLoop".into(), true),
                ("autoUpdate".into(), true),
            ]
        );
        // Toggle themeMusic off and remove themeMusicLoop.
        let back = vec![
            row("posterTags", false),
            row("themeMusic", false),
            row("autoUpdate", true),
        ];
        patch_rows(&live, &back);
        let keys: Vec<(String, bool)> = (0..live.row_count())
            .filter_map(|i| live.row_data(i).map(|r| (r.key.to_string(), r.on)))
            .collect();
        assert_eq!(
            keys,
            vec![
                ("posterTags".into(), false),
                ("themeMusic".into(), false),
                ("autoUpdate".into(), true),
            ]
        );
    }

    #[test]
    fn failed_edit_does_not_overwrite_a_later_edit() {
        let saved = Settings::default();
        let mut first = saved.clone();
        first.update_beta = !saved.update_beta;
        let mut second = first.clone();
        second.auto_update = !saved.auto_update;
        let mut page = Page {
            s: Some(second.clone()),
            ..Default::default()
        };
        assert!(!rollback(&mut page, &first, &saved));
        assert_eq!(page.s.as_ref(), Some(&second));
        assert!(rollback(&mut page, &second, &saved));
        assert_eq!(page.s, Some(saved));
    }

    #[test]
    fn preview_sources_reorder_within_bounds() {
        use crate::settings::PreviewSource;
        let mut list = vec![
            PreviewSource {
                id: "server".into(),
                enabled: true,
            },
            PreviewSource {
                id: "seekr".into(),
                enabled: true,
            },
            PreviewSource {
                id: "local".into(),
                enabled: true,
            },
        ];
        fn ids(l: &[crate::settings::PreviewSource]) -> Vec<&str> {
            l.iter().map(|s| s.id.as_str()).collect()
        }
        reorder_preview_source(&mut list, "local", -1);
        assert_eq!(ids(&list), vec!["server", "local", "seekr"]);
        reorder_preview_source(&mut list, "server", -1);
        assert_eq!(ids(&list), vec!["server", "local", "seekr"]);
        reorder_preview_source(&mut list, "seekr", 1);
        assert_eq!(ids(&list), vec!["server", "local", "seekr"]);
        reorder_preview_source(&mut list, "local", 1);
        assert_eq!(ids(&list), vec!["server", "seekr", "local"]);
    }

    #[test]
    fn rates_sizes_and_numbers_read_like_the_web_app() {
        assert_eq!(kbps_label(800), "800 kbps");
        assert_eq!(kbps_label(1_500), "1.5 Mbps");
        assert_eq!(kbps_label(4_000), "4 Mbps");
        assert_eq!(kbps_label(120_000), "120 Mbps");
        assert_eq!(kbps_label(0), "");
        assert_eq!(size_label(12_400_000), "12 MB");
        assert_eq!(size_label(1_500_000_000), "1.5 GB");
        assert_eq!(parse_number(" "), None);
        assert_eq!(parse_number("0,05"), Some(Ok(0.05)));
        assert_eq!(parse_number("abc"), Some(Err(())));
    }
}
