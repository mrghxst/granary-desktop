//! Tauri commands for the player and the app wiring of [`PlayerHost`] (mpv backend, video window, media keys,
//! keep-awake, mini player).
use super::controller::{Environment, StartArgs, SubtitleChoice};
use super::host::{BackendFactory, Cmd, MediaItem, PlayerHost, Ui};
use crate::catalog::PlayRequest;
use crate::shim::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, State};
use crate::silo::{CmdResult, CommandError, SiloState};
use granary_silo_api::ApiError;
use serde::Serialize;
use std::sync::{Arc, Mutex};

pub const EVENT_ACTIVITY: &str = "player://activity";
pub const EVENT_WINDOW: &str = "player://window";

/// The UI side of the host in the app: Tauri events, overlay/cursor policy, SMTC and keep-awake.
struct TauriUi {
    app: AppHandle,
    #[cfg(windows)]
    media: Option<super::platform::MediaControls>,
    #[cfg(windows)]
    awake: Mutex<Option<super::platform::KeepAwake>>,
}

impl Ui for TauriUi {
    fn emit(&self, event: &str, payload: serde_json::Value) {
        if let Err(e) = self.app.emit(event, payload) {
            tracing::warn!(event, error = %e, "event not delivered to the UI");
        }
    }

    fn playing_changed(&self, active: bool, playing: bool, item: Option<&MediaItem>) {
        if !active {
            // Nothing is playing: the preview decoder, its threads and its frames go now, not at the next hover.
            self.app.state::<super::preview::PreviewState>().close();
        }
        #[cfg(windows)]
        {
            // Phase changes (seeking, buffering, paused) do not require a
            // window move or a focus change. Only attach/detach on a load/stop.
            if item.is_some() || !active {
                let _ = self.app.run_on_main_thread(move || super::video::set_playing(active));
            }
            if let Ok(mut a) = self.awake.lock() {
                if a.is_none() && playing {
                    *a = super::platform::KeepAwake::new();
                }
                if let Some(a) = a.as_mut() {
                    a.set(playing);
                }
            }
            if let Some(m) = &self.media {
                if !active {
                    m.set_item(None, false, false);
                } else if let Some(i) = item {
                    show_item(m, i);
                }
            }
        }
        #[cfg(not(windows))]
        let _ = (active, playing, item);
    }

    fn position_changed(&self, playing: bool, position: f64, duration: f64) {
        #[cfg(windows)]
        if let Some(m) = &self.media {
            m.set_status(playing, position, duration);
        }
        #[cfg(not(windows))]
        let _ = (playing, position, duration);
    }

    #[cfg(windows)]
    fn item_changed(&self, item: &MediaItem) {
        if let Some(m) = &self.media {
            show_item(m, item);
        }
    }
}

#[cfg(windows)]
fn show_item(media: &super::platform::MediaControls, item: &MediaItem) {
    let title = if item.title.is_empty() {
        "Granary"
    } else {
        item.title.as_str()
    };
    media.set_item(Some((title, &item.subtitle)), item.has_previous, item.has_next);
}

/// Position, size and maximized flag of the window before the mini player.
type SavedWindow = (PhysicalPosition<i32>, PhysicalSize<u32>, bool);

/// Window geometry saved while the mini player is up.
#[derive(Default)]
pub struct WindowModes {
    mini: Mutex<Option<SavedWindow>>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowState {
    pub fullscreen: bool,
    pub mini: bool,
}

/// What Granary sets before the user's `mpv.conf` (ADR-0002 L2). The bundled `mpv.conf` ships next to the executable.
#[cfg(windows)]
fn mpv_presets(app_version: &str, hwdec: &str) -> Vec<(String, String)> {
    use granary_player::options;
    let settings = [
        ("hwdec", hwdec),
        // FFmpeg reconnects dropped HTTP connections itself before mpv reports an error (ADR-0008), and retries
        // transient statuses (timeout, rate limit, gateway errors from a reverse proxy) in place, keeping the
        // demuxer cache, before the controller's heavier reload takes over. `%23%` quotes the 23-character list.
        (
            "stream-lavf-o",
            "reconnect=1,reconnect_streamed=1,reconnect_on_network_error=1,\
             reconnect_on_http_error=%23%408,429,500,502,503,504,reconnect_delay_max=8",
        ),
        ("network-timeout", "30"),
        ("idle", "yes"),
        ("gpu-shader-cache", "yes"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v.to_owned()))
    .chain({
        let (ahead, back) = options::demuxer_cache_mib(super::platform::total_memory().unwrap_or(8 << 30));
        [
            ("demuxer-max-bytes".to_owned(), format!("{ahead}MiB")),
            ("demuxer-max-back-bytes".to_owned(), format!("{back}MiB")),
        ]
    })
    .chain([
        ("user-agent".to_owned(), format!("Granary/{app_version}")),
        // `config=no` leaves mpv without a cache directory, so libplacebo compiled every D3D11 shader again on
        // each playback (about 1.4 s before the first frame, docs/perf.md). Keep the compiled shaders per user.
        (
            "gpu-shader-cache-dir".to_owned(),
            crate::paths::local_dir()
                .join("shader-cache")
                .to_string_lossy()
                .into_owned(),
        ),
    ])
    .collect();
    let bundled = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|d| d.join("mpv.conf")))
        .filter(|p| p.is_file());
    options::presets(settings, bundled.as_deref())
}

/// The power user's own mpv options.
pub fn user_conf_path() -> std::path::PathBuf {
    crate::paths::config_dir().join("mpv.conf")
}

#[cfg(windows)]
fn mpv_factory(presets: Vec<(String, String)>, output: Arc<super::output::Output>) -> BackendFactory {
    use granary_player::mpv::Mpv;
    use granary_player::options;
    use granary_player::user_conf::UserConf;
    Box::new(move |tx| {
        let wid = super::video::video_hwnd().0 as isize;
        if wid == 0 {
            return Err("the video window does not exist".into());
        }
        let read = output.read_user_conf();
        let mut used = read.clone();
        let start = |conf: &UserConf| Mpv::new(&options::with_user_conf(wid, presets.clone(), conf.file.as_deref()));
        let mpv = match start(&used) {
            // A file mpv does not start with must not stop playback: start again without it and say so in the log.
            Err(e) if used.file.is_some() => {
                tracing::warn!(error = %e, "mpv did not start with the user mpv.conf; ignoring that file");
                used = UserConf {
                    problems: vec![e.to_string()],
                    ..UserConf::default()
                };
                start(&used).map_err(|e| e.to_string())?
            }
            r => r.map_err(|e| e.to_string())?,
        };
        if used.file.is_some() {
            // Names only: a value may be a password.
            tracing::info!(options = ?used.changes.keys(), refused = used.problems.len(), "user mpv.conf in use");
        }
        if used.owned.contains_key("video-latency-hacks") {
            mpv.keep_quick_option();
        }
        output.set_user_conf(read, used);
        for (name, format) in granary_player::state::OBSERVED.iter().chain(super::host::UI_PROPERTIES) {
            mpv.observe(name, *format).map_err(|e| e.to_string())?;
        }
        let gone = tx.clone();
        mpv.spawn_events(move |e| {
            let shutdown = matches!(e, granary_player::MpvEvent::Shutdown);
            let _ = tx.send(Cmd::Event(std::time::Instant::now(), e));
            if shutdown {
                let _ = gone.send(Cmd::BackendGone(std::time::Instant::now()));
            }
        })
        .map_err(|e| e.to_string())?;
        {
            use granary_player::PlayerBackend;
            super::rendering::remember_configured(|k| mpv.get_property(k));
        }
        tracing::info!(wid, "mpv created");
        Ok(mpv as Arc<dyn granary_player::PlayerBackend>)
    })
}

#[cfg(not(windows))]
fn mpv_factory(_presets: Vec<(String, String)>, _output: Arc<super::output::Output>) -> BackendFactory {
    Box::new(|_| Err("libmpv playback is only supported on Windows".into()))
}

/// Create the video window, media controls and the host. Runs in `setup` on the UI thread, after the main window.
pub fn install(app: &crate::shim::App, app_version: String, hwdec: String, libmpv_ok: bool) -> Result<(), String> {
    let handle = app.handle().clone();
    #[cfg(windows)]
    let media = {
        let main = app
            .get_webview_window("main")
            .ok_or("main window missing")?
            .hwnd()
            .map_err(|e| e.to_string())?
            .0 as isize;
        super::video::attach()?;
        let h = handle.clone();
        super::video::on_moved(move || {
            if let Some(host) = h.try_state::<PlayerHost>() {
                host.send(Cmd::WindowMoved);
            }
        });
        let h = handle.clone();
        super::video::on_activity(move |a| {
            let _ = h.emit(EVENT_ACTIVITY, a);
        });
        let h = handle.clone();
        match super::platform::MediaControls::new(main, move |button| {
            if let Some(host) = h.try_state::<PlayerHost>() {
                host.send(Cmd::MediaKey(button));
            }
        }) {
            Ok(m) => Some(m),
            Err(e) => {
                tracing::warn!(error = %e, "media controls unavailable");
                None
            }
        }
    };
    let ui = Arc::new(TauriUi {
        app: handle.clone(),
        #[cfg(windows)]
        media,
        #[cfg(windows)]
        awake: Mutex::new(None),
    });
    // mpv itself reads the user's file, so there is none without it.
    let presets = libmpv_ok.then(|| mpv_presets(&app_version, &hwdec));
    let output = Arc::new(display_output(app, presets.clone()));
    let factory: BackendFactory = if let Some(presets) = presets {
        mpv_factory(presets, output.clone())
    } else {
        Box::new(|_| Err("libmpv is not available".into()))
    };
    let hardware = Arc::new(std::sync::OnceLock::new());
    #[cfg(windows)]
    let settings_handle = handle.clone();
    let env = Arc::new(move || {
        #[cfg(windows)]
        {
            Environment {
                app_version: app_version.clone(),
                os_version: super::platform::os_version(),
                output: super::platform::output_facts(
                    settings_handle
                        .try_state::<crate::settings::SettingsStore>()
                        .is_none_or(|s| s.current().display.hdr_mode != "off"),
                ),
                hardware: hardware.get_or_init(super::platform::probe_hardware_decoders).clone(),
                audio_mix_channels: Some(super::platform::audio_mix_channels),
            }
        }
        #[cfg(not(windows))]
        {
            let _ = &hardware;
            Environment {
                app_version: app_version.clone(),
                ..Environment::default()
            }
        }
    });
    #[cfg(windows)]
    crate::window::watch_display(&output);
    let host = crate::shim::async_runtime::block_on(async move { PlayerHost::start(ui, factory, env, output) });
    app.manage(host);
    app.manage(WindowModes::default());
    Ok(())
}

/// The display/audio output of the player (Phase 7): the Windows display controller, the monitor of the main window
/// and the current settings; the restore marker is the one startup repair reads.
fn display_output(app: &crate::shim::App, presets: Option<Vec<(String, String)>>) -> super::output::Output {
    use granary_display::session::Timing;
    let marker = crate::paths::local_dir().join(granary_display::marker::FILE_NAME);
    let handle = app.handle().clone();
    let settings: super::output::SettingsOf = Box::new(move || {
        handle
            .try_state::<crate::settings::SettingsStore>()
            .map(|s| s.current())
            .unwrap_or_default()
    });
    #[cfg(windows)]
    {
        use granary_display::win::{WindowsDisplayController, gdi_name_for_window};
        let main = app
            .get_webview_window("main")
            .and_then(|w| w.hwnd().ok())
            .map_or(0, |h| h.0 as isize);
        super::output::Output::new(
            if crate::mock_mode()
                || (cfg!(debug_assertions) && std::env::var_os("GRANARY_DEV_SECOND_INSTANCE").is_some())
            {
                None
            } else {
                Some(Arc::new(WindowsDisplayController))
            },
            marker,
            Timing::default(),
            Box::new(move || gdi_name_for_window(main)),
            settings,
        )
        .with_render_env(super::rendering::Env {
            gpu: super::rendering::known_gpu(super::platform::probe_gpu),
        })
        .with_user_conf(Box::new(move || {
            presets
                .as_ref()
                .map(|p| granary_player::user_conf::UserConf::read(&user_conf_path(), p))
                .unwrap_or_default()
        }))
    }
    #[cfg(not(windows))]
    {
        super::output::Output::new(None, marker, Timing::default(), Box::new(|| None), settings)
    }
}

/// One monitor for the per-monitor display settings.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MonitorView {
    /// Settings key (reboot-stable monitor device path).
    pub key: String,
    pub name: String,
    pub hdr_supported: bool,
    pub hdr_enabled: bool,
    pub refresh_hz: f64,
    /// Refresh rates at the current resolution.
    pub modes_hz: Vec<f64>,
    /// DXGI peak / black luminance (nits); unstable for ~1.5 s after an HDR toggle.
    pub peak_nits: f32,
    pub black_nits: f32,
    pub sdr_white_nits: f64,
    /// The player window is on this monitor.
    pub current: bool,
}

pub async fn display_list(app: AppHandle) -> CmdResult<Vec<MonitorView>> {
    #[cfg(windows)]
    {
        use granary_display::DisplayController;
        use granary_display::win::{WindowsDisplayController, gdi_name_for_window};
        let main = app
            .get_webview_window("main")
            .and_then(|w| w.hwnd().ok())
            .map(|h| h.0 as isize);
        let list = crate::shim::async_runtime::spawn_blocking(move || {
            let current = main.and_then(gdi_name_for_window);
            WindowsDisplayController.displays().map(|ds| {
                ds.into_iter()
                    .map(|d| MonitorView {
                        modes_hz: WindowsDisplayController::refresh_rates(&d.gdi_name)
                            .into_iter()
                            .map(|r| (r.hz() * 1000.0).round() / 1000.0)
                            .collect(),
                        current: current.as_deref().is_some_and(|c| c.eq_ignore_ascii_case(&d.gdi_name)),
                        key: d.monitor_path,
                        name: d.friendly_name,
                        hdr_supported: d.hdr_supported,
                        hdr_enabled: d.hdr_enabled,
                        refresh_hz: (d.refresh.hz() * 1000.0).round() / 1000.0,
                        peak_nits: d.max_luminance,
                        black_nits: d.min_luminance,
                        sdr_white_nits: d.sdr_white_nits,
                    })
                    .collect::<Vec<_>>()
            })
        })
        .await
        .map_err(|e| CommandError::plain("internal", e.to_string()))?;
        list.map_err(|e| CommandError::plain("display_error", e.to_string()))
    }
    #[cfg(not(windows))]
    {
        let _ = app;
        Ok(Vec::new())
    }
}

/// The GPU facts behind the rendering settings (which video processing options to offer).
pub fn player_gpu() -> super::rendering::Gpu {
    #[cfg(windows)]
    let probe = super::platform::probe_gpu;
    #[cfg(not(windows))]
    let probe = super::rendering::Gpu::default;
    super::rendering::known_gpu(probe)
}

/// The user's `mpv.conf` as it is now, for Settings.
pub async fn player_user_conf(host: State<'_, PlayerHost>) -> granary_player::user_conf::UserConf {
    super::output::run_blocking(|| host.output().shown_user_conf())
}

pub async fn player_audio_devices(host: State<'_, PlayerHost>) -> CmdResult<Vec<super::host::AudioDevice>> {
    Ok(host.ask(Cmd::AudioDevices).await.unwrap_or_default())
}

fn host_error(e: String) -> CommandError {
    CommandError::plain("player_error", e)
}

pub async fn player_play(
    host: State<'_, PlayerHost>,
    silo: State<'_, SiloState>,
    request: PlayRequest,
    current: impl FnOnce() -> bool,
) -> CmdResult<()> {
    request.validate()?;
    let session = silo.with_session(&request.server_id, |s| async move { Ok(s) }).await?;
    if !current() {
        return Ok(());
    }
    let profile_id = session.profile().map(|p| p.id).ok_or(ApiError::ProfileRequired)?;
    tracing::info!(
        item_id = %request.item_id,
        file_id = %request.file_id,
        start = request.start_seconds,
        audio = ?request.audio_index,
        subtitle = ?request.subtitle_index,
        "play requested"
    );
    let args = StartArgs {
        item_id: request.item_id.clone(),
        file_id: request.file_id.clone(),
        profile_id,
        start_seconds: request.start_seconds,
        audio_index: request.audio_index,
        subtitle_index: request.subtitle_index,
        quality: request.quality.clone().unwrap_or_else(|| "auto".into()),
        cap_kbps: request.max_bitrate_kbps,
        ignore_learned_limit: request.ignore_learned_limit,
        keep_adjustments: request.keep_adjustments,
        client_progress: request.client_progress,
    };
    let item = MediaItem {
        title: request.title.clone().unwrap_or_default(),
        subtitle: request.subtitle.clone().unwrap_or_default(),
        has_previous: request.has_previous,
        has_next: request.has_next,
    };
    let r = host
        .ask(|reply| Cmd::Play {
            session,
            args,
            item,
            reply,
        })
        .await
        .ok_or_else(|| CommandError::internal("player host stopped".into()))?;
    r.map_err(|(code, message)| CommandError::plain(&code, message))
}

/// Change the quality of what plays: a pick from the quality menu, or the buffering controller's lowering or restore.
pub async fn player_quality(host: State<'_, PlayerHost>, request: super::controller::QualityRequest) -> CmdResult<()> {
    let bounded = |k: Option<i64>| k.is_none_or(|k| (1..=1_000_000).contains(&k));
    if !bounded(request.estimate_kbps)
        || !bounded(request.observed_kbps)
        || request
            .estimate_source
            .as_deref()
            .is_some_and(|s| !matches!(s, "observed_rebuffer" | "probe"))
    {
        return Err(CommandError::invalid("quality request".into()));
    }
    host.ask(|reply| Cmd::Quality { request, reply })
        .await
        .unwrap_or_else(|| Err("player host stopped".into()))
        .map_err(|e| CommandError::plain("quality_change_failed", e))
}

/// How media is arriving now (`None` while nothing plays).
pub async fn player_network(host: State<'_, PlayerHost>) -> CmdResult<Option<super::host::NetworkReading>> {
    Ok(host.ask(Cmd::Network).await.flatten())
}

pub async fn player_stop(host: State<'_, PlayerHost>) -> CmdResult<()> {
    host.ask(|r| Cmd::Stop { reply: Some(r) }).await;
    Ok(())
}

/// The profile's subtitle appearance (a stored JSON value) for this file and the next ones.
pub fn player_subtitle_style(host: State<'_, PlayerHost>, value: String) {
    // Longer than any appearance the contract allows: read as the default rather than parsed.
    let value = if value.len() > 2048 { String::new() } else { value };
    host.send(Cmd::SubtitleStyle(value));
}

pub fn player_pause(host: State<'_, PlayerHost>, paused: Option<bool>) {
    host.send(Cmd::Pause(paused));
}

pub async fn player_seek(
    host: State<'_, PlayerHost>,
    previews: State<'_, super::preview::PreviewState>,
    seconds: f64,
    relative: bool,
) -> CmdResult<()> {
    if !seconds.is_finite() {
        return Err(CommandError::invalid("seek target".into()));
    }
    previews.yield_to_player();
    host.ask(|reply| Cmd::Seek {
        seconds,
        relative,
        reply,
    })
    .await
    .unwrap_or_else(|| Err("player host stopped".into()))
    .map_err(host_error)
}

pub async fn player_set(host: State<'_, PlayerHost>, name: String, value: String) -> CmdResult<()> {
    host.ask(|reply| Cmd::Set { name, value, reply })
        .await
        .unwrap_or_else(|| Err("player host stopped".into()))
        .map_err(host_error)
}

/// `false` when the change failed; the host has reported why.
pub async fn player_audio(host: State<'_, PlayerHost>, index: u32) -> bool {
    host.ask(|reply| Cmd::Audio { index, reply }).await.unwrap_or(false)
}

pub async fn player_subtitle(host: State<'_, PlayerHost>, choice: SubtitleChoice) -> CmdResult<()> {
    host.ask(|reply| Cmd::Subtitle { choice, reply })
        .await
        .unwrap_or_else(|| Err("player host stopped".into()))
        .map_err(host_error)
}

/// A subtitle was added on the server (download, translation): refresh the playing plan's subtitle list.
pub async fn player_subtitles_refresh(
    host: State<'_, PlayerHost>,
) -> CmdResult<Vec<granary_silo_api::playback::SubtitleInventoryItem>> {
    host.ask(Cmd::RefreshSubtitles)
        .await
        .unwrap_or_else(|| Err("player host stopped".into()))
        .map_err(host_error)
}

pub async fn player_stats(
    host: State<'_, PlayerHost>,
    preview: State<'_, super::preview::PreviewState>,
) -> CmdResult<serde_json::Value> {
    let mut stats = host.ask(Cmd::Stats).await.unwrap_or_default();
    if let Some(map) = stats.as_object_mut() {
        for (k, v) in preview.summary() {
            map.insert(k.to_owned(), serde_json::json!(v));
        }
    }
    Ok(stats)
}

pub(crate) fn window_state(app: &AppHandle) -> CmdResult<WindowState> {
    let w = app
        .get_webview_window("main")
        .ok_or_else(|| CommandError::internal("main window missing".into()))?;
    let mini = app
        .try_state::<WindowModes>()
        .is_some_and(|m| m.mini.lock().is_ok_and(|g| g.is_some()));
    Ok(WindowState {
        fullscreen: w.is_fullscreen().unwrap_or(false),
        mini,
    })
}

fn emit_window(app: &AppHandle) -> CmdResult<WindowState> {
    let s = window_state(app)?;
    let _ = app.emit(EVENT_WINDOW, &s);
    Ok(s)
}

pub fn player_fullscreen(app: AppHandle, fullscreen: Option<bool>) -> CmdResult<WindowState> {
    let w = app
        .get_webview_window("main")
        .ok_or_else(|| CommandError::internal("main window missing".into()))?;
    let next = fullscreen.unwrap_or(!w.is_fullscreen().unwrap_or(false));
    if next {
        // Fullscreen and the mini player exclude each other.
        let _ = player_mini(app.clone(), false);
    }
    w.set_fullscreen(next)
        .map_err(|e| CommandError::internal(e.to_string()))?;
    emit_window(&app)
}

/// The main window's minimum size (`tauri.conf.json` minWidth/minHeight), lifted while the mini player is shown.
const MIN_WINDOW: crate::shim::LogicalSize<f64> = crate::shim::LogicalSize {
    width: 960.0,
    height: 600.0,
};

/// Always-on-top mini player in the bottom-right corner of the current monitor; `false` restores the window.
pub fn player_mini(app: AppHandle, enabled: bool) -> CmdResult<WindowState> {
    let w = app
        .get_webview_window("main")
        .ok_or_else(|| CommandError::internal("main window missing".into()))?;
    let modes = app
        .try_state::<WindowModes>()
        .ok_or_else(|| CommandError::internal("window modes missing".into()))?;
    let err = |e: crate::shim::Error| CommandError::internal(e.to_string());
    let mut saved = modes
        .mini
        .lock()
        .map_err(|_| CommandError::internal("window modes poisoned".into()))?;
    match (enabled, saved.is_some()) {
        (true, false) => {
            if w.is_fullscreen().unwrap_or(false) {
                w.set_fullscreen(false).map_err(err)?;
            }
            let maximized = w.is_maximized().unwrap_or(false);
            if maximized {
                w.unmaximize().map_err(err)?;
            }
            *saved = Some((
                w.outer_position().map_err(err)?,
                w.outer_size().map_err(err)?,
                maximized,
            ));
            let scale = w.scale_factor().unwrap_or(1.0);
            // The configured minimum size would clamp the mini player to 960x600 (phase-6 review M4).
            w.set_min_size(None::<crate::shim::Size>).map_err(err)?;
            w.set_size(PhysicalSize::new((480.0 * scale) as u32, (270.0 * scale) as u32))
                .map_err(err)?;
            // Place it by the size Windows actually applied (frame included), not the requested one.
            let size = w.outer_size().map_err(err)?;
            if let Ok(Some(m)) = w.current_monitor() {
                let area = m.work_area();
                let margin = (24.0 * scale) as i32;
                w.set_position(PhysicalPosition::new(
                    area.position.x + area.size.width as i32 - size.width as i32 - margin,
                    area.position.y + area.size.height as i32 - size.height as i32 - margin,
                ))
                .map_err(err)?;
            }
            w.set_always_on_top(true).map_err(err)?;
        }
        (false, true) => {
            if let Some((pos, size, maximized)) = *saved {
                w.set_always_on_top(false).map_err(err)?;
                w.set_size(size).map_err(err)?;
                w.set_position(pos).map_err(err)?;
                w.set_min_size(Some(MIN_WINDOW)).map_err(err)?;
                if maximized {
                    w.maximize().map_err(err)?;
                }
                // Forget the geometry only once it is back, so a failed restore can be retried.
                *saved = None;
            }
        }
        _ => {}
    }
    drop(saved);
    emit_window(&app)
}
