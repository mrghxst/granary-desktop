//! The app: host state (the same modules the WebView build used), the main window, navigation and the bridge
//! between the async host and the Slint UI thread.
use crate::nav::{History, Route};
use crate::shim::{AppHandle, Manager, async_runtime};
use crate::{AppWindow, Nav, PageScroll, Toast};
use slint::ComponentHandle;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

pub struct Ctx {
    pub app: AppHandle,
    pub win: slint::Weak<AppWindow>,
    pub history: Mutex<History>,
    server: Mutex<String>,
    /// Bumped on every page change; async results for an older page are dropped.
    page_gen: AtomicU64,
    scale: AtomicU32,
}

static CTX: OnceLock<Ctx> = OnceLock::new();

/// The app context. Set once in [`run`] before the UI exists.
pub fn ctx() -> &'static Ctx {
    match CTX.get() {
        Some(c) => c,
        // Every caller runs after `run` set the context; reaching this is a startup-order bug.
        None => unreachable_ctx(),
    }
}

#[cold]
fn unreachable_ctx() -> ! {
    tracing::error!("app context used before startup");
    crate::logging::flush();
    std::process::abort()
}

impl Ctx {
    pub fn server(&self) -> String {
        self.server.lock().map(|s| s.clone()).unwrap_or_default()
    }
    pub fn set_server(&self, id: &str) {
        if let Ok(mut s) = self.server.lock() {
            *s = id.to_owned();
        }
    }
    pub fn scale(&self) -> f32 {
        f32::from_bits(self.scale.load(Ordering::Relaxed)).max(1.0)
    }
    pub fn page_gen(&self) -> u64 {
        self.page_gen.load(Ordering::SeqCst)
    }
    /// Managed state lives for the whole process (shim::Manager::manage leaks it once).
    pub fn state<T: Send + Sync + 'static>(&self) -> crate::shim::State<'static, T> {
        self.app.state::<T>()
    }
}

// Serialize writes to each destination without making local settings wait for network saves.
#[derive(PartialEq, Eq, Hash)]
pub enum Save {
    Settings,
    Reader,
    Audio,
    Party,
    SubtitleStyle,
}
thread_local! {
    static SAVES: std::cell::RefCell<std::collections::HashMap<Save, async_runtime::JoinHandle<()>>> = Default::default();
}
pub fn save(key: Save, task: impl Future<Output = ()> + Send + 'static) {
    SAVES.with_borrow_mut(|jobs| {
        let previous = jobs.remove(&key);
        jobs.insert(
            key,
            async_runtime::spawn(async move {
                if let Some(prev) = previous {
                    let _ = prev.await;
                }
                task.await;
            }),
        );
    });
}
/// Done once every save queued under `key` so far has finished.
pub fn saved(key: Save) -> impl Future<Output = ()> + Send + 'static {
    let (done, wait) = tokio::sync::oneshot::channel::<()>();
    save(key, async move { drop(done) });
    async move {
        let _ = wait.await;
    }
}
pub fn finish_ui() {
    crate::pages::reader::flush();
    crate::player::flush_book();
    crate::party::leave_active();
    if crate::playback::commands::window_state(&ctx().app).is_ok_and(|mode| !mode.mini)
        && let Some(p) = crate::winstate::current()
    {
        crate::winstate::save(&p);
    }
    let jobs = SAVES.take();
    async_runtime::block_on(async {
        if tokio::time::timeout(std::time::Duration::from_secs(2), async {
            for job in jobs.into_values() {
                let _ = job.await;
            }
        })
        .await
        .is_err()
        {
            tracing::warn!("timed out saving final state");
        }
    });
}

/// Run `f` on the UI thread with the main window (dropped silently once the window is gone).
pub fn on_ui(f: impl FnOnce(&AppWindow) + Send + 'static) {
    let win = ctx().win.clone();
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(w) = win.upgrade() {
            f(&w);
            // A change made outside an input event does not always repaint by itself (seen with artwork arriving).
            w.window().request_redraw();
        }
    });
}

/// Run `fut` on the async runtime and hand its result to `then` on the UI thread.
pub fn spawn<T: Send + 'static>(
    fut: impl std::future::Future<Output = T> + Send + 'static,
    then: impl FnOnce(&AppWindow, T) + Send + 'static,
) {
    async_runtime::spawn(async move {
        let v = fut.await;
        on_ui(move |w| then(w, v));
    });
}

/// Like [`spawn`], but the result is dropped when the user has left the page in the meantime.
pub fn spawn_page<T: Send + 'static>(
    fut: impl std::future::Future<Output = T> + Send + 'static,
    then: impl FnOnce(&AppWindow, T) + Send + 'static,
) {
    let generation = ctx().page_gen();
    spawn(fut, move |w, v| {
        if ctx().page_gen() == generation {
            then(w, v);
        } else {
            tracing::debug!(generation, now = ctx().page_gen(), "result for a page already left");
        }
    });
}

/// Ends once the user has left the page that `generation` belongs to: large downloads for it are dropped then.
pub async fn page_left(generation: u64) {
    while ctx().page_gen() == generation {
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    }
}

/// Bumped when a server or profile is entered or left.
static SESSION: AtomicU64 = AtomicU64::new(0);
pub fn session_changed() {
    SESSION.fetch_add(1, Ordering::SeqCst);
}
pub fn session_id() -> u64 {
    SESSION.load(Ordering::SeqCst)
}

/// Like [`spawn`], but the result is dropped when another server or profile was entered in the meantime.
pub fn spawn_session<T: Send + 'static>(
    fut: impl std::future::Future<Output = T> + Send + 'static,
    then: impl FnOnce(&AppWindow, T) + Send + 'static,
) {
    let session = session_id();
    spawn(fut, move |w, v| {
        if session_id() == session {
            then(w, v);
        }
    });
}

pub fn set_offline(offline: bool) {
    on_ui(move |w| {
        let nav = w.global::<Nav>();
        if nav.get_offline() != offline {
            nav.set_offline(offline);
        }
    });
}

pub fn toast(text: impl Into<slint::SharedString>) {
    static SHOWN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let text = text.into();
    crate::player::mirror(text.clone());
    on_ui(move |w| {
        let t = w.global::<Toast>();
        t.set_text(text);
        t.set_shown(true);
        // A newer message keeps its full time.
        let mine = SHOWN.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
        let weak = w.as_weak();
        slint::Timer::single_shot(std::time::Duration::from_secs(4), move || {
            if let Some(w) = weak.upgrade()
                && SHOWN.load(std::sync::atomic::Ordering::SeqCst) == mine
            {
                w.global::<Toast>().set_shown(false);
            }
        });
    });
}

/// Show an error code as a toast (translated by the UI's Errors table).
pub fn toast_error(e: &crate::silo::CommandError) {
    let (code, detail) = (e.code.clone(), error_detail(e));
    on_ui(move |w| {
        let text = w.global::<crate::Errors>().invoke_message(code.into(), detail.into());
        toast(text);
    });
}

/// The `{}` detail an error text shows: the HTTP status, or the host's reason for player errors.
pub fn error_detail(e: &crate::silo::CommandError) -> String {
    match e.code.as_str() {
        "http_error" => e.status.map(|s| s.to_string()).unwrap_or_default(),
        _ => e.message.clone(),
    }
}

/// Errors that send the user to sign-in or to the profile picker instead of being shown inline.
pub fn needs_sign_in(e: &crate::silo::CommandError) -> bool {
    matches!(e.code.as_str(), "signed_out" | "not_signed_in" | "unauthorized")
}
pub fn needs_profile(e: &crate::silo::CommandError) -> bool {
    matches!(e.code.as_str(), "profile_required" | "profile_verification_required")
}

/// Handle an error that means "sign in again" or "choose the profile again". Returns `true` when it did.
pub fn reauth(e: &crate::silo::CommandError) -> bool {
    let server = ctx().server();
    if needs_profile(e) {
        navigate_reset(Route::Profiles { server, auto: true });
        true
    } else if needs_sign_in(e) {
        navigate_reset(Route::Login {
            server,
            revoked: e.code == "signed_out",
        });
        true
    } else {
        false
    }
}

// ---------------------------------------------------------------- navigation

pub(crate) fn apply_accessibility(w: &AppWindow) {
    let theme = w.global::<crate::Theme>();
    // From the sofa: the largest text the layout is made for.
    theme.set_text_scale(if crate::tv::on() {
        1.15
    } else {
        crate::window::text_scale()
    });
    theme.set_high_contrast(crate::window::high_contrast());
    theme.set_reduce_motion(crate::window::reduced_motion());
}

fn scroll_now(w: &AppWindow) -> f32 {
    -w.global::<PageScroll>().get_y()
}

/// Show `route` (UI thread): the page, its sidebar entry, Back, then load its data.
fn show(w: &AppWindow, route: &Route, scroll: f32, focus: Option<crate::spatial::Spot>) {
    ctx().page_gen.fetch_add(1, Ordering::SeqCst);
    if !matches!(route, Route::Item { .. }) {
        crate::theme_music::stop(false);
    }
    let nav = w.global::<Nav>();
    w.global::<crate::CardActions>().set_menu_open(false);
    nav.set_page(route.page().into());
    // Before the new page exists: a field on it may take the focus for itself.
    // The search opens its page while the user is still typing.
    if !(matches!(route, Route::Search { .. }) && crate::spatial::typing(w.window())) {
        w.invoke_focus_page();
    }
    nav.set_section(route.section().into());
    let signed_in = !matches!(
        route,
        Route::Servers | Route::AddServer | Route::Login { .. } | Route::Profiles { .. }
    ) && !ctx().server().is_empty();
    let can_back = ctx().history.lock().map(|h| h.can_back()).unwrap_or(false) && (!signed_in || !route.top_level());
    nav.set_can_back(can_back);
    nav.set_signed_in(signed_in);
    if !matches!(route, Route::Search { .. }) {
        crate::pages::cancel_search();
        if !nav.get_search_text().is_empty() {
            nav.set_search_text("".into());
        }
    }
    w.global::<PageScroll>().set_y(0.0);
    crate::pages::load(w, route);
    if scroll > 0.0 {
        // Content arrives after the first frame: apply the saved position again while the page grows (up to 2 s).
        restore_scroll(scroll, ctx().page_gen(), 0);
    }
    crate::tv::land(w, focus);
}

fn restore_scroll(scroll: f32, generation: u64, tries: u32) {
    on_ui(move |w| {
        if ctx().page_gen() != generation {
            return;
        }
        w.global::<PageScroll>().set_y(-scroll);
        if (-w.global::<PageScroll>().get_y() - scroll).abs() > 2.0 && tries < 20 {
            let weak = w.as_weak();
            slint::Timer::single_shot(std::time::Duration::from_millis(100), move || {
                if weak.upgrade().is_some() {
                    restore_scroll(scroll, generation, tries + 1);
                }
            });
        }
    });
}

/// Go to a page (from the UI thread or any other).
pub fn navigate(route: Route) {
    on_ui(move |w| {
        let scroll = scroll_now(w);
        let focus = crate::spatial::focus_spot(w.window(), w.get_sidebar_width());
        if let Ok(mut h) = ctx().history.lock() {
            h.keep_focus(focus);
            h.push(route.clone(), scroll);
        }
        show(w, &route, 0.0, None);
    });
}

/// Replace the current page (sign-in → profiles → home): no Back step to it.
pub fn navigate_replace(route: Route) {
    on_ui(move |w| {
        if let Ok(mut h) = ctx().history.lock() {
            h.replace(route.clone());
        }
        show(w, &route, 0.0, None);
    });
}

/// Start over at `route` (server list, sign-in, profile picker).
pub fn navigate_reset(route: Route) {
    on_ui(move |w| {
        if let Ok(mut h) = ctx().history.lock() {
            h.reset(route.clone());
        }
        show(w, &route, 0.0, None);
    });
}

pub fn back() {
    on_ui(|w| {
        let previous = current();
        let entry = ctx().history.lock().ok().and_then(|mut h| h.back());
        if let Some(e) = entry {
            let anchor = match previous {
                Some(Route::Item { id })
                    if matches!(
                        e.route.page(),
                        "library-grid" | "explore" | "list" | "search" | "person" | "collection"
                    ) =>
                {
                    crate::pages::browse::anchor(&id)
                }
                _ => None,
            };
            show(w, &e.route, e.scroll, e.focus);
            if let Route::Search { q } = &e.route {
                w.global::<Nav>().set_search_text(q.as_str().into());
            }
            crate::pages::browse::restore(anchor);
        }
    });
}

/// Update the current route in place (tabs, filters) so Back finds them again; no reload.
pub fn amend(route: Route) {
    if let Ok(mut h) = ctx().history.lock() {
        h.amend(route);
    }
}

pub fn current() -> Option<Route> {
    ctx().history.lock().ok().and_then(|h| h.current().cloned())
}

pub fn invalidate_page() {
    ctx().page_gen.fetch_add(1, Ordering::SeqCst);
}

/// Reload the page on screen in place (live updates, retry).
pub fn reload() {
    on_ui(|w| {
        if let Some(r) = current() {
            invalidate_page();
            crate::pages::load(w, &r);
        }
    });
}

// ---------------------------------------------------------------- startup

/// Server/account state (ADR-0004): HTTP client with this installation's device identity, refresh tokens in
/// Windows Credential Manager, server list in `%APPDATA%\Granary\servers.json`. Mock mode: the in-process mock.
fn silo_state(version: &str) -> Result<crate::silo::SiloState, Box<dyn std::error::Error>> {
    use granary_silo_api::credentials::{CredentialStore, MemoryStore};
    use granary_silo_api::device::DeviceIdentity;
    use granary_silo_api::{HttpSiloApi, SiloApi};
    use std::sync::Arc;

    let registry = crate::paths::config_dir().join("servers.json");
    if crate::mock_mode() {
        tracing::warn!("GRANARY_MOCK_SERVER=1: using the in-process mock server");
        let media = std::env::var_os("GRANARY_MOCK_MEDIA")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test-media"));
        let api: Arc<dyn SiloApi> = Arc::new(
            granary_silo_api::mock::MockSiloApi::demo()
                .with_media_dir(media)
                .with_link_kbps(
                    std::env::var("GRANARY_MOCK_LINK_KBPS")
                        .ok()
                        .and_then(|v| v.parse().ok()),
                ),
        );
        let store: Arc<dyn CredentialStore> = Arc::new(MemoryStore::default());
        return Ok(crate::silo::SiloState::new(
            api,
            store,
            crate::paths::local_dir().join("mock-servers.json"),
        ));
    }
    let device = DeviceIdentity::load_or_create(&crate::paths::config_dir().join("device.json"), version);
    let api: Arc<dyn SiloApi> = Arc::new(HttpSiloApi::new(device)?);
    let store: Arc<dyn CredentialStore> = match granary_silo_api::credentials::WindowsCredentialStore::new() {
        Ok(s) => Arc::new(s),
        Err(e) => {
            tracing::error!(error = %e, "Credential Manager unavailable; sign-ins last until the app closes");
            Arc::new(MemoryStore::default())
        }
    };
    Ok(crate::silo::SiloState::new(api, store, registry))
}

pub fn hwnd_of(w: &slint::Window) -> Option<isize> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match w.window_handle().window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
        _ => None,
    }
}

pub fn run(version: String, libmpv: crate::commands::LibmpvStatus) -> Result<(), Box<dyn std::error::Error>> {
    // GPU renderer first (4K high-refresh target); the software renderer when no GPU context can be made.
    // The player controls window is see-through over the video and has no taskbar button.
    fn attributes(
        a: slint::winit_030::winit::window::WindowAttributes,
    ) -> slint::winit_030::winit::window::WindowAttributes {
        use slint::winit_030::winit::platform::windows::WindowAttributesExtWindows;
        if a.title == crate::player::TITLE {
            a.with_transparent(true).with_skip_taskbar(true)
        } else {
            a
        }
    }
    let want_software = std::env::var("GRANARY_RENDERER")
        .map(|v| v.eq_ignore_ascii_case("software"))
        .unwrap_or(false);
    let backend = if want_software {
        slint::BackendSelector::new()
            .backend_name("winit".into())
            .renderer_name("software".into())
            .with_winit_window_attributes_hook(attributes)
            .select()
    } else {
        slint::BackendSelector::new()
            .backend_name("winit".into())
            .renderer_name("skia-opengl".into())
            .with_winit_window_attributes_hook(attributes)
            .select()
    };
    if let Err(e) = backend {
        tracing::warn!(error = %e, "GPU renderer unavailable; using the software renderer");
        slint::BackendSelector::new()
            .backend_name("winit".into())
            .renderer_name("software".into())
            .with_winit_window_attributes_hook(attributes)
            .select()?;
    }

    let app = AppHandle::new(version.clone());
    app.manage(silo_state(&version)?);
    app.manage(crate::settings::SettingsStore::load(
        crate::paths::config_dir().join("settings.json"),
    ));
    let libmpv_ok = libmpv.error.is_none();
    app.manage(crate::commands::AppInfo {
        version: version.clone(),
        libmpv,
    });
    app.manage(crate::playback::events::EventsState::default());
    app.manage(crate::together::TogetherState::default());
    app.manage(crate::books::BookState::default());
    app.manage(crate::playback::preview::PreviewState::default());
    std::thread::spawn(crate::playback::preview::sweep_temp);
    app.manage(crate::artcache::ArtCache::default());
    app.manage(crate::seekr::SeekrState::default());
    app.manage(crate::update::UpdateState::default());

    let win = AppWindow::new()?;
    let _ = CTX.set(Ctx {
        app: app.clone(),
        win: win.as_weak(),
        history: Mutex::new(History::default()),
        server: Mutex::new(String::new()),
        page_gen: AtomicU64::new(0),
        scale: AtomicU32::new(1.0f32.to_bits()),
    });
    app.set_listener(crate::events::dispatch);

    let settings = async_runtime::block_on(app.state::<crate::settings::SettingsStore>().get());
    crate::pages::settings::apply(&win, &settings);
    apply_accessibility(&win);

    crate::pages::wire(&win);
    win.show()?;

    // Closing the main window ends the app; the hidden player controls window must not keep it running.
    win.window().on_close_requested(|| {
        let _ = slint::quit_event_loop();
        slint::CloseRequestResponse::HideWindow
    });

    // winit creates the native window once the event loop runs: attach to it from there.
    let player = std::rc::Rc::new(std::cell::RefCell::new(None));
    let failed = std::rc::Rc::new(std::cell::RefCell::new(None));
    let keep_timer;
    {
        let weak = win.as_weak();
        let player = player.clone();
        let failed = failed.clone();
        let app = app.clone();
        let hwdec = settings.player.hwdec.clone();
        // Poll each frame until winit has made the window (it does so once the loop runs; give up after 5 s).
        let timer = std::rc::Rc::new(slint::Timer::default());
        let me = std::rc::Rc::downgrade(&timer);
        let started = std::time::Instant::now();
        let mut args = Some((version, hwdec));
        timer.start(
            slint::TimerMode::Repeated,
            std::time::Duration::from_millis(16),
            move || {
                let Some(win) = weak.upgrade() else { return };
                if args.is_none() {
                    return;
                }
                if hwnd_of(win.window()).is_none() && started.elapsed() < std::time::Duration::from_secs(5) {
                    return;
                }
                let Some((version, hwdec)) = args.take() else { return };
                if let Some(t) = me.upgrade() {
                    t.stop();
                }
                if let Err(e) = attach(&win, &app, version, hwdec, libmpv_ok, &player) {
                    *failed.borrow_mut() = Some(e);
                    let _ = slint::quit_event_loop();
                }
            },
        );
        // Lives until the event loop ends (stopped once attached).
        keep_timer = Some(timer);
    }

    let ended = slint::run_event_loop_until_quit();
    drop(keep_timer);

    finish_ui();
    drop(player);
    if let Some(host) = app.try_state::<crate::playback::host::PlayerHost>() {
        // Report the final position, release the server session and restore the display state before the process
        // ends (an unfinished restore is repaired from the marker at the next start).
        host.shutdown_blocking(std::time::Duration::from_secs(5));
    }
    ended?;
    match failed.take() {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

/// Did the interface get as far as working? An error before that is most likely the graphics driver.
pub fn started() -> bool {
    CTX.get()
        .is_some_and(|c| c.app.try_state::<crate::playback::host::PlayerHost>().is_some())
}

fn attach(
    win: &AppWindow,
    app: &AppHandle,
    version: String,
    hwdec: String,
    libmpv_ok: bool,
    player: &std::cell::RefCell<Option<crate::player::Player>>,
) -> Result<(), Box<dyn std::error::Error>> {
    let main = hwnd_of(win.window()).ok_or("main window handle")?;
    crate::window::attach_main(main);
    // Drop the old menu *before* hit testing a new right press, so the same
    // event reaches the next poster even when the old panel covered it.
    use slint::winit_030::{
        EventResult, WinitWindowAccessor,
        winit::event::{ElementState, MouseButton, WindowEvent},
    };
    let menu_window = win.as_weak();
    win.window().on_winit_window_event(move |_, event| {
        if matches!(
            event,
            WindowEvent::Focused(false)
                | WindowEvent::Resized(_)
                | WindowEvent::MouseWheel { .. }
                | WindowEvent::MouseInput {
                    state: ElementState::Pressed,
                    button: MouseButton::Right,
                    ..
                }
        ) && let Some(w) = menu_window.upgrade()
        {
            w.global::<crate::CardActions>().set_menu_open(false);
        }
        if matches!(event, WindowEvent::Focused(true)) {
            crate::pages::settings::read_conf();
        }
        if let Some(w) = menu_window.upgrade()
            && crate::tv::window_event(w.window(), event, crate::app::back)
        {
            return EventResult::PreventDefault;
        }
        EventResult::Propagate
    });
    if let Some(p) = crate::winstate::load().or_else(crate::winstate::first) {
        crate::window::apply_placement(p.x, p.y, p.width, p.height, p.maximized);
    }
    {
        // Seen now and then: the UI keeps the size from before the frame change (a white strip at the edge).
        let weak = win.as_weak();
        slint::Timer::single_shot(std::time::Duration::from_millis(600), move || {
            let Some(w) = weak.upgrade() else { return };
            let s = w.window().size();
            let client = crate::window::client_size();
            if (s.width as i32, s.height as i32) != client {
                tracing::warn!(?client, slint = ?(s.width, s.height), "window size out of step; resizing again");
                crate::window::nudge();
            }
            w.window().request_redraw();
        });
    }
    ctx()
        .scale
        .store(win.window().scale_factor().to_bits(), Ordering::Relaxed);
    {
        let weak = win.as_weak();
        static QUEUED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        crate::window::on_change(move || {
            if QUEUED.swap(true, Ordering::Relaxed) {
                return;
            }
            let weak = weak.clone();
            let _ = slint::invoke_from_event_loop(move || {
                QUEUED.store(false, Ordering::Relaxed);
                crate::playback::video::moved();
                if let Some(w) = weak.upgrade() {
                    let nav = w.global::<Nav>();
                    nav.set_maximized(crate::window::is_maximized());
                    if crate::window::preferences_changed() {
                        apply_accessibility(&w);
                        crate::player::sync_theme(&w);
                    }
                    crate::tv::fit(w.window());
                    let scale = w.window().scale_factor().to_bits();
                    // Home stays as drawn otherwise: its pictures are too small on a screen with a higher scale.
                    if ctx().scale.swap(scale, Ordering::Relaxed) != scale && current() == Some(Route::Home) {
                        reload();
                    }
                    crate::pages::title_zones(&w);
                }
            });
        });
        let weak = win.as_weak();
        crate::window::on_max_hover(move |v| {
            let weak = weak.clone();
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(w) = weak.upgrade() {
                    w.global::<Nav>().set_max_hover(v);
                }
            });
        });
    }

    // Asks the server for the first screen while the player's window is made; the answers are shown after this.
    crate::pages::start(win);
    *player.borrow_mut() = Some(crate::player::create(win)?);
    if let Err(e) = crate::playback::commands::install(app, version, hwdec, libmpv_ok) {
        // The library still works; playback reports the error when requested.
        tracing::error!(error = %e, "player host could not be installed");
    }
    crate::update::spawn_automatic(app.clone());
    let setting = async_runtime::block_on(app.state::<crate::settings::SettingsStore>().get()).tv_mode;
    crate::tv::set(win, crate::tv::wanted(setting));
    crate::pad::start();

    Ok(())
}
