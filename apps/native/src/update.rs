//! In-app updates (ADR-0015): the release feed is checked in the background, a newer version is downloaded and its
//! minisign signature verified (the same feed format and key the Tauri updater used, see [`feed`]), and "Restart to
//! update" runs the NSIS installer in passive mode, which reopens Granary when it is done. Before the installer starts, playback is stopped (final position reported,
//! display state restored) and the log is flushed, as on a normal quit.
//!
//! Debug builds never check the real feed, so a development build cannot replace the installed app; they check only
//! the feed named by `GRANARY_UPDATE_FEED`, for testing.

use crate::shim::{AppHandle, Emitter, Manager};
use serde::Serialize;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::silo::CommandError;

/// Event carrying every [`UpdateStatus`] change.
pub const EVENT_UPDATE: &str = "update-status";
/// The first automatic check waits until startup and the first screens are done.
const FIRST_CHECK: Duration = Duration::from_secs(20);
/// Automatic checks while the app stays open.
const RECHECK: Duration = Duration::from_secs(6 * 60 * 60);
/// Download progress is reported at most this often.
const PROGRESS_EVERY: Duration = Duration::from_millis(250);

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(tag = "phase", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum UpdateStatus {
    /// Nothing checked yet.
    #[default]
    Idle,
    /// A development build without a test feed: updates come only through the installer.
    Unavailable,
    Checking,
    UpToDate,
    Downloading {
        version: String,
        notes: Option<String>,
        received: u64,
        total: Option<u64>,
    },
    /// Downloaded and verified: "Restart to update" installs it.
    Ready {
        version: String,
        notes: Option<String>,
    },
    Installing {
        version: String,
    },
    Failed {
        message: String,
    },
}

#[derive(Default)]
pub struct UpdateState {
    status: Mutex<UpdateStatus>,
    /// The verified update and its installer, kept until the restart.
    ready: Mutex<Option<(bool, Update, Vec<u8>)>>,
    checking: tokio::sync::Mutex<()>,
    cancel: tokio::sync::Notify,
}

impl UpdateState {
    fn status(&self) -> UpdateStatus {
        self.status.lock().map(|s| s.clone()).unwrap_or_default()
    }
}

fn set(app: &AppHandle, status: UpdateStatus) {
    if let Some(state) = app.try_state::<UpdateState>()
        && let Ok(mut s) = state.status.lock()
    {
        *s = status.clone();
    }
    let _ = app.emit(EVENT_UPDATE, &status);
}

/// The feed to check: the configured one in release builds, `GRANARY_UPDATE_FEED` only in debug builds.
fn test_feed() -> Option<String> {
    if cfg!(debug_assertions) {
        std::env::var("GRANARY_UPDATE_FEED").ok().filter(|s| !s.is_empty())
    } else {
        None
    }
}

fn updates_possible() -> bool {
    !crate::mock_mode() && (!cfg!(debug_assertions) || test_feed().is_some())
}

/// Stop an in-flight download before exposing a new channel or checking its feed.
pub fn preferences_changed(app: AppHandle, changed: bool, automatic: bool) {
    crate::shim::async_runtime::spawn(async move {
        let Some(state) = app.try_state::<UpdateState>() else {
            return;
        };
        if changed {
            state.cancel.notify_waiters();
            let _guard = state.checking.lock().await;
            if let Ok(mut ready) = state.ready.lock() {
                *ready = None;
            }
            set(&app, UpdateStatus::Idle);
        }
        if automatic {
            check(&app).await;
        }
    });
}

fn endpoint(beta: bool) -> &'static str {
    if beta { feed::BETA_ENDPOINT } else { feed::ENDPOINT }
}

/// Check the feed and, when a newer version is listed, download and verify it. One run at a time; a downloaded update
/// is kept, so later checks only report it.
pub async fn check(app: &AppHandle) -> UpdateStatus {
    let Some(state) = app.try_state::<UpdateState>() else {
        return UpdateStatus::Idle;
    };
    if !updates_possible() {
        set(app, UpdateStatus::Unavailable);
        return UpdateStatus::Unavailable;
    }
    let Ok(_guard) = state.checking.try_lock() else {
        return state.status();
    };
    let cancelled = state.cancel.notified();
    if state.ready.lock().map(|r| r.is_some()).unwrap_or(false) {
        return state.status();
    }
    let result = tokio::select! {
        biased;
        _ = cancelled => return UpdateStatus::Idle,
        result = check_and_download(app) => result,
    };
    let status = match result {
        Ok(s) => s,
        Err(message) => {
            tracing::warn!(error = %message, "update check failed");
            UpdateStatus::Failed { message }
        }
    };
    set(app, status.clone());
    status
}

async fn check_and_download(app: &AppHandle) -> Result<UpdateStatus, String> {
    set(app, UpdateStatus::Checking);
    let beta = match app.try_state::<crate::settings::SettingsStore>() {
        Some(store) => store.get().await.update_beta,
        None => false,
    };
    let url = test_feed().unwrap_or_else(|| endpoint(beta).to_owned());
    let Some(update) = feed::check(&url, app.version()).await? else {
        tracing::info!("no update available");
        return Ok(UpdateStatus::UpToDate);
    };
    let version = update.version.clone();
    let notes = update.body.clone().filter(|b| !b.trim().is_empty());
    tracing::info!(%version, "update available; downloading");
    let mut received: u64 = 0;
    let mut last = Instant::now() - PROGRESS_EVERY;
    set(
        app,
        UpdateStatus::Downloading {
            version: version.clone(),
            notes: notes.clone(),
            received: 0,
            total: None,
        },
    );
    // `download` verifies the signature against the release key before returning the bytes.
    let bytes = update
        .download(|chunk, total| {
            received += chunk as u64;
            if last.elapsed() >= PROGRESS_EVERY {
                last = Instant::now();
                set(
                    app,
                    UpdateStatus::Downloading {
                        version: version.clone(),
                        notes: notes.clone(),
                        received,
                        total,
                    },
                );
            }
        })
        .await
        .map_err(|e| e.to_string())?;
    tracing::info!(%version, bytes = bytes.len(), "update downloaded and verified");
    if let Some(state) = app.try_state::<UpdateState>()
        && let Ok(mut r) = state.ready.lock()
    {
        *r = Some((beta, update, bytes));
    }
    Ok(UpdateStatus::Ready { version, notes })
}

/// Automatic checks: once shortly after startup, then every few hours, while the setting allows it.
pub fn spawn_automatic(app: AppHandle) {
    crate::shim::async_runtime::spawn_blocking(clean_old_installers);
    if !updates_possible() {
        set(&app, UpdateStatus::Unavailable);
        return;
    }
    crate::shim::async_runtime::spawn(async move {
        tokio::time::sleep(FIRST_CHECK).await;
        loop {
            let enabled = match app.try_state::<crate::settings::SettingsStore>() {
                Some(store) => store.get().await.auto_update,
                None => false,
            };
            if enabled {
                check(&app).await;
            }
            tokio::time::sleep(RECHECK).await;
        }
    });
}

fn clean_old_installers() {
    let Ok(entries) = std::fs::read_dir(std::env::temp_dir()) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(id) = name.to_str().and_then(|s| s.strip_prefix("granary-update-")) else {
            continue;
        };
        if uuid::Uuid::parse_str(id).is_err() || !entry.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let path = entry.path();
        if !entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|d| d.as_secs() > 86400)
        {
            continue;
        }
        if let Ok(files) = std::fs::read_dir(&path) {
            for file in files.flatten() {
                let f = file.file_name();
                if file.file_type().is_ok_and(|t| t.is_file())
                    && f.to_str()
                        .and_then(|n| n.strip_prefix("Granary_"))
                        .and_then(|n| n.strip_suffix("_x64-setup.exe"))
                        .is_some_and(|v| semver::Version::parse(v).is_ok())
                {
                    let _ = std::fs::remove_file(file.path());
                }
            }
            let _ = std::fs::remove_dir(path);
        }
    }
}

pub fn update_status(state: crate::shim::State<'_, UpdateState>) -> UpdateStatus {
    state.status()
}

pub async fn update_check(app: AppHandle) -> Result<UpdateStatus, CommandError> {
    Ok(check(&app).await)
}

/// Install the downloaded update: the app closes, the installer runs without questions and reopens Granary.
pub async fn update_install(app: AppHandle, state: crate::shim::State<'_, UpdateState>) -> Result<(), CommandError> {
    let taken = state
        .ready
        .lock()
        .map_err(|_| CommandError::internal("update state poisoned".into()))?
        .take();
    let Some((channel, update, bytes)) = taken else {
        return Err(CommandError::invalid("no downloaded update".into()));
    };
    if let Some(store) = app.try_state::<crate::settings::SettingsStore>()
        && store.get().await.update_beta != channel
    {
        set(&app, UpdateStatus::Idle);
        return Err(CommandError::invalid("update channel changed".into()));
    }
    let version = update.version.clone();
    set(
        &app,
        UpdateStatus::Installing {
            version: version.clone(),
        },
    );
    tracing::info!(%version, "installing update");
    // `install` exits the process once the installer has started; it only returns on failure.
    let quit = app.clone();
    let result = crate::shim::async_runtime::spawn_blocking(move || {
        update.install(&bytes, move || {
            let (tx, rx) = std::sync::mpsc::channel();
            crate::app::on_ui(move |_| {
                crate::app::finish_ui();
                let _ = tx.send(());
            });
            let _ = rx.recv_timeout(Duration::from_secs(3));
            // As on a normal quit: final position, server session released, display state restored, log flushed.
            if let Some(host) = quit.try_state::<crate::playback::host::PlayerHost>() {
                host.shutdown_blocking(Duration::from_secs(5));
            }
            tracing::info!("Granary closing for the update");
            crate::logging::flush();
        })
    })
    .await
    .map_err(|e| e.to_string())
    .and_then(|r| r);
    let message = match result {
        Ok(()) => return Ok(()),
        Err(m) => m,
    };
    tracing::error!(error = %message, "update could not be installed");
    set(
        &app,
        UpdateStatus::Failed {
            message: message.clone(),
        },
    );
    Err(CommandError::internal(message))
}

use feed::Update;

/// The release feed (`latest.json`, the Tauri updater's format): version, notes, and per platform the installer URL
/// and its minisign signature.
mod feed {
    use base64::Engine;
    use base64::engine::general_purpose::STANDARD;
    use serde::Deserialize;

    pub const ENDPOINT: &str = "https://mrghxst.github.io/granary-desktop/updates/latest.json";
    /// The newest release including pre-releases (site/scripts/update-feed.mjs).
    pub const BETA_ENDPOINT: &str = "https://mrghxst.github.io/granary-desktop/updates/beta.json";
    /// The release signing key (public half), unchanged from the Tauri builds so existing installs keep updating.
    const PUBKEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IDVBOEE2RDZGRjY0NzFBQjQKUldTMEdrZjJiMjJLV3VPZlRmSVdlT0daS2RDWllFcWJIUGlVTng1WU1wbDU5SnpvLzB6cHEyVzUK";
    const PLATFORM: &str = "windows-x86_64";
    /// Installers larger than this are refused (today's is ~40 MB).
    const MAX_BYTES: u64 = 400 * 1024 * 1024;

    #[derive(Deserialize)]
    struct Latest {
        version: String,
        notes: Option<String>,
        platforms: std::collections::HashMap<String, Platform>,
    }

    #[derive(Deserialize)]
    struct Platform {
        signature: String,
        url: String,
    }

    pub struct Update {
        pub version: String,
        pub body: Option<String>,
        url: String,
        signature: String,
    }

    fn client() -> Result<reqwest::Client, String> {
        reqwest::Client::builder()
            .user_agent(concat!("Granary/", env!("CARGO_PKG_VERSION")))
            .timeout(std::time::Duration::from_secs(600))
            .build()
            .map_err(|e| e.to_string())
    }

    /// The listed update when it is newer than `current`.
    pub async fn check(url: &str, current: &str) -> Result<Option<Update>, String> {
        let latest: Latest = client()?
            .get(url)
            .timeout(std::time::Duration::from_secs(20))
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(|e| e.to_string())?
            .json()
            .await
            .map_err(|e| format!("feed: {e}"))?;
        let newer = newer(&latest.version, current)?;
        if !newer {
            return Ok(None);
        }
        let p = latest
            .platforms
            .get(PLATFORM)
            .ok_or_else(|| format!("no {PLATFORM} build in the feed"))?;
        if !p.url.starts_with("https://") {
            return Err("installer URL is not https".into());
        }
        Ok(Some(Update {
            version: latest.version.trim_start_matches('v').to_owned(),
            body: latest.notes,
            url: p.url.clone(),
            signature: p.signature.clone(),
        }))
    }

    pub fn newer(listed: &str, current: &str) -> Result<bool, String> {
        let parse =
            |v: &str| semver::Version::parse(v.trim_start_matches('v')).map_err(|e| format!("version {v}: {e}"));
        Ok(parse(listed)? > parse(current)?)
    }

    /// Verify `bytes` against a signature from the feed (base64 of the `.sig` file) with the release key.
    pub fn verify(bytes: &[u8], signature_b64: &str) -> Result<(), String> {
        let decode = |s: &str| -> Result<String, String> {
            let raw = STANDARD.decode(s.trim()).map_err(|e| e.to_string())?;
            String::from_utf8(raw).map_err(|e| e.to_string())
        };
        let key_text = decode(PUBKEY)?;
        let key_line = key_text.lines().nth(1).ok_or("public key malformed")?;
        let key = minisign_verify::PublicKey::from_base64(key_line).map_err(|e| e.to_string())?;
        let sig = minisign_verify::Signature::decode(&decode(signature_b64)?).map_err(|e| e.to_string())?;
        key.verify(bytes, &sig, true).map_err(|e| format!("signature: {e}"))
    }

    impl Update {
        /// Download the installer, reporting `(chunk, total)`, and verify its signature before returning it.
        pub async fn download(&self, mut progress: impl FnMut(usize, Option<u64>)) -> Result<Vec<u8>, String> {
            use futures_util::StreamExt;
            let resp = client()?
                .get(&self.url)
                .send()
                .await
                .and_then(reqwest::Response::error_for_status)
                .map_err(|e| e.to_string())?;
            let total = resp.content_length();
            if total.is_some_and(|t| t > MAX_BYTES) {
                return Err("installer too large".into());
            }
            let mut bytes = Vec::with_capacity(total.unwrap_or(0) as usize);
            let mut stream = resp.bytes_stream();
            while let Some(chunk) = stream.next().await {
                let chunk = chunk.map_err(|e| e.to_string())?;
                if bytes.len() as u64 + chunk.len() as u64 > MAX_BYTES {
                    return Err("installer too large".into());
                }
                bytes.extend_from_slice(&chunk);
                progress(chunk.len(), total);
            }
            verify(&bytes, &self.signature)?;
            Ok(bytes)
        }

        /// Write the verified installer to a fresh temp folder, run it in passive mode (it reopens Granary), and exit.
        /// Returns only on failure. Release the player and its display before NSIS checks for a running app.
        pub fn install(&self, bytes: &[u8], before_exit: impl FnOnce()) -> Result<(), String> {
            let dir = std::env::temp_dir().join(format!("granary-update-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let exe = dir.join(format!("Granary_{}_x64-setup.exe", self.version));
            std::fs::write(&exe, bytes).map_err(|e| e.to_string())?;
            // NSIS: /P passive (progress only), /R reopen Granary afterwards (installer.nsi).
            before_exit();
            std::process::Command::new(&exe)
                .args(["/P", "/UPDATE", "/R"])
                .spawn()
                .map_err(|e| e.to_string())?;
            std::process::exit(0);
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)] // test code
mod tests {
    use super::*;

    #[test]
    fn status_serialises_for_the_ui() {
        let v = serde_json::to_value(UpdateStatus::Downloading {
            version: "0.7.0".into(),
            notes: None,
            received: 5,
            total: Some(10),
        })
        .unwrap();
        assert_eq!(
            v,
            serde_json::json!({"phase": "downloading", "version": "0.7.0", "notes": null, "received": 5, "total": 10})
        );
        assert_eq!(
            serde_json::to_value(UpdateStatus::UpToDate).unwrap(),
            serde_json::json!({"phase": "upToDate"})
        );
    }

    #[test]
    fn debug_builds_never_use_the_real_feed() {
        if cfg!(debug_assertions) && std::env::var_os("GRANARY_UPDATE_FEED").is_none() {
            assert!(test_feed().is_none());
            assert!(!updates_possible());
        }
    }

    #[test]
    fn channel_selects_the_expected_feed() {
        assert!(super::endpoint(false).ends_with("/latest.json"));
        assert!(super::endpoint(true).ends_with("/beta.json"));
    }

    #[test]
    fn versions_compare_as_semver() {
        assert!(feed::newer("0.9.0", "0.8.3").unwrap());
        assert!(feed::newer("v0.10.0", "0.9.9").unwrap());
        assert!(!feed::newer("0.8.3", "0.8.3").unwrap());
        assert!(!feed::newer("0.8.2", "0.8.3").unwrap());
        assert!(feed::newer("garbage", "0.8.3").is_err());
        assert!(feed::newer("2.0.0-beta.4", "2.0.0-beta.3").unwrap());
        assert!(feed::newer("2.0.0-beta.10", "2.0.0-beta.9").unwrap());
        assert!(feed::newer("2.0.0", "2.0.0-beta.4").unwrap());
        assert!(!feed::newer("2.0.0-beta.4", "2.0.0").unwrap());
    }

    #[test]
    fn an_unsigned_or_tampered_installer_is_refused() {
        assert!(feed::verify(b"installer", "bm90IGEgc2lnbmF0dXJl").is_err());
        assert!(feed::verify(b"installer", "").is_err());
    }
}
