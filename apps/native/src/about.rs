//! About screen, update check and the log viewer (Phase 8, ADR-0005).
//!
//! - Links open in the default browser through a fixed allow-list ([`Link`]); the UI never passes a URL.
//! - Updates are `update.rs` (ADR-0015); this page also links to the releases.
//! - Log lines are already redacted when written ([`crate::redact`]); they are redacted again on the way out, so a
//!   file written by an older build cannot leak through the viewer or the export.
use crate::paths;
use crate::redact::redact;
use crate::silo::{CmdResult, CommandError};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The repository (AGPL §13 source offer) and its releases page.
pub const SOURCE_URL: &str = "https://github.com/mrghxst/granary-desktop";
pub const RELEASES_URL: &str = "https://github.com/mrghxst/granary-desktop/releases";
pub const LICENSE_URL: &str = "https://www.gnu.org/licenses/agpl-3.0.html";
/// The commit this binary was built from (build.rs): a full SHA, `<sha>-dirty`, or `unknown`.
pub const BUILD_COMMIT: &str = env!("GRANARY_COMMIT");

/// The exact source tree of this build (AGPL source offer, ADR-0005); the repository root without a commit.
pub fn source_url() -> String {
    source_url_for(BUILD_COMMIT)
}

fn source_url_for(commit: &str) -> String {
    if commit.len() == 40 && commit.bytes().all(|b| b.is_ascii_hexdigit()) {
        format!("{SOURCE_URL}/tree/{commit}")
    } else {
        SOURCE_URL.to_owned()
    }
}

/// Third-party notices shipped with the build (also installed next to the exe by the installer).
const NOTICES: &str = include_str!("../../../THIRD_PARTY_NOTICES.md");

/// At most this many lines go to the viewer.
const MAX_VIEW_LINES: usize = 2000;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AboutInfo {
    pub version: String,
    pub license: &'static str,
    pub commit: &'static str,
    pub source_url: String,
    pub releases_url: &'static str,
    pub notices: &'static str,
    pub log_dir: String,
}

pub fn about_info() -> AboutInfo {
    AboutInfo {
        version: env!("CARGO_PKG_VERSION").to_owned(),
        license: "AGPL-3.0-or-later",
        commit: BUILD_COMMIT,
        source_url: source_url(),
        releases_url: RELEASES_URL,
        notices: NOTICES,
        log_dir: paths::log_dir().display().to_string(),
    }
}

/// The only external places the UI may open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Link {
    Source,
    Releases,
    License,
    LogFolder,
    ConfigFolder,
}

impl Link {
    fn target(self) -> String {
        match self {
            Self::Source => source_url(),
            Self::Releases => RELEASES_URL.into(),
            Self::License => LICENSE_URL.into(),
            Self::LogFolder => paths::log_dir().display().to_string(),
            Self::ConfigFolder => paths::config_dir().display().to_string(),
        }
    }
}

pub fn open_link(link: Link) -> CmdResult<()> {
    let target = link.target();
    if matches!(link, Link::LogFolder | Link::ConfigFolder) {
        let _ = std::fs::create_dir_all(&target);
    }
    tracing::info!(?link, "opening external link");
    shell_open(&target).map_err(CommandError::internal)
}

/// The user's `mpv.conf` in Notepad: `.conf` files rarely have a program of their own. A new one has examples only.
pub fn open_user_conf() -> CmdResult<()> {
    use std::io::Write;
    let file = crate::playback::commands::user_conf_path();
    let open = || {
        std::fs::create_dir_all(paths::config_dir())?;
        match std::fs::File::create_new(&file) {
            Ok(mut f) => f.write_all(granary_player::options::USER_CONF.as_bytes())?,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
        std::process::Command::new("notepad.exe").arg(&file).spawn().map(drop)
    };
    open().map_err(|e| CommandError::internal(e.to_string()))
}

/// Opens a trailer on YouTube in the default browser. The UI passes only the video key; the URL is built here.
pub fn open_trailer(key: String) -> CmdResult<()> {
    if !crate::trailer::valid_key(&key) {
        return Err(CommandError::invalid("not a YouTube video id".into()));
    }
    tracing::info!("opening trailer");
    shell_open(&format!("https://www.youtube.com/watch?v={key}")).map_err(CommandError::internal)
}

#[cfg(windows)]
fn shell_open(target: &str) -> Result<(), String> {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{HSTRING, w};
    let target = HSTRING::from(target);
    // SAFETY: all pointers are valid NUL-terminated wide strings for the duration of the call; no window handle.
    let r = unsafe { ShellExecuteW(None, w!("open"), &target, None, None, SW_SHOWNORMAL) };
    // ShellExecuteW reports success with a value greater than 32.
    if r.0 as usize > 32 {
        Ok(())
    } else {
        Err(format!("ShellExecuteW failed ({})", r.0 as usize))
    }
}

#[cfg(not(windows))]
fn shell_open(_target: &str) -> Result<(), String> {
    Err("not supported on this platform".into())
}

/// Log files, oldest first (daily rotation: `granary.YYYY-MM-DD.log`).
fn log_files(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.filter_map(Result::ok)
                .map(|e| e.path())
                .filter(|p| {
                    p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.starts_with("granary") && n.ends_with(".log"))
                })
                .collect()
        })
        .unwrap_or_default();
    files.sort();
    files
}

/// The last `max` lines over all log files, redacted.
pub fn tail(dir: &Path, max: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for f in log_files(dir).iter().rev() {
        let Ok(text) = std::fs::read_to_string(f) else { continue };
        let mut lines: Vec<String> = text
            .lines()
            .rev()
            .take(max - out.len())
            .map(|l| redact(l).into_owned())
            .collect();
        lines.reverse();
        lines.extend(out);
        out = lines;
        if out.len() >= max {
            break;
        }
    }
    out
}

pub async fn logs_tail(lines: Option<u32>) -> CmdResult<Vec<String>> {
    let max = lines.map_or(500, |n| n as usize).clamp(1, MAX_VIEW_LINES);
    crate::shim::async_runtime::spawn_blocking(move || tail(&paths::log_dir(), max))
        .await
        .map_err(|e| CommandError::internal(e.to_string()))
}

/// Write every log file, redacted, into one text file under `dest_dir` and return its path.
pub fn export(dir: &Path, dest_dir: &Path, stamp: &str) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dest_dir)?;
    let dest = dest_dir.join(format!("granary-logs-{stamp}.txt"));
    let mut text = format!("Granary {} log export ({stamp})\n", env!("CARGO_PKG_VERSION"));
    for f in log_files(dir) {
        let name = f.file_name().and_then(|n| n.to_str()).unwrap_or("?").to_owned();
        text.push_str(&format!("\n===== {name} =====\n"));
        if let Ok(body) = std::fs::read_to_string(&f) {
            for line in body.lines() {
                text.push_str(&redact(line));
                text.push('\n');
            }
        }
    }
    std::fs::write(&dest, text)?;
    Ok(dest)
}

fn downloads_dir() -> PathBuf {
    use std::os::windows::ffi::OsStringExt;
    use windows::Win32::UI::Shell::{FOLDERID_Downloads, KF_FLAG_DEFAULT, SHGetKnownFolderPath};
    // SAFETY: Windows allocates the path; it is copied, then freed once.
    unsafe {
        SHGetKnownFolderPath(&FOLDERID_Downloads, KF_FLAG_DEFAULT, None).map(|p| {
            let dir = PathBuf::from(std::ffi::OsString::from_wide(p.as_wide()));
            windows::Win32::System::Com::CoTaskMemFree(Some(p.0.cast()));
            dir
        })
    }
    .unwrap_or_else(|_| paths::local_dir())
}

/// Export the redacted logs to the Downloads folder and return the file path.
pub async fn logs_export() -> CmdResult<String> {
    let stamp = chrono_stamp();
    let path = crate::shim::async_runtime::spawn_blocking(move || export(&paths::log_dir(), &downloads_dir(), &stamp))
        .await
        .map_err(|e| CommandError::internal(e.to_string()))?
        .map_err(|e| CommandError::internal(e.to_string()))?;
    tracing::info!(file = %path.display(), "logs exported");
    Ok(path.display().to_string())
}

/// `YYYYMMDD-HHMMSS` (UTC) without a date crate.
fn chrono_stamp() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let (days, rem) = (secs / 86_400, secs % 86_400);
    let (y, m, d) = crate::dates::civil_from_days(days as i64);
    format!(
        "{y:04}{m:02}{d:02}-{:02}{:02}{:02}",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

#[cfg(test)]
#[allow(clippy::unwrap_used)] // test code
mod tests {
    use super::*;

    #[test]
    fn trailer_keys_are_strict() {
        assert!(crate::trailer::valid_key("dQw4w9WgXcQ"));
        assert!(crate::trailer::valid_key("a-b_C1d2E3f"));
        for bad in [
            "",
            "abc",
            "dQw4w9WgXcQ&x=1",
            "../../etc",
            "a b c d e f",
            "https://evil.example/",
            "aaaaaaaaaaaaaaaaaaaaaaa",
        ] {
            assert!(!crate::trailer::valid_key(bad), "{bad}");
        }
    }

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("granary-about-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn tail_spans_files_in_order_and_redacts() {
        let d = temp("tail");
        std::fs::write(d.join("granary.2026-11-06.log"), "a1\na2\n").unwrap();
        std::fs::write(d.join("granary.2026-11-07.log"), "b1\naccess_token=abc123secret\n").unwrap();
        std::fs::write(d.join("other.txt"), "ignored\n").unwrap();
        let t = tail(&d, 3);
        assert_eq!(t.len(), 3);
        assert_eq!(t[0], "a2");
        assert_eq!(t[1], "b1");
        assert!(!t[2].contains("abc123secret"), "{}", t[2]);
        assert_eq!(tail(&d, 10).len(), 4);
    }

    #[test]
    fn export_writes_one_redacted_file() {
        let d = temp("export");
        let out = d.join("out");
        std::fs::write(
            d.join("granary.2026-11-07.log"),
            "x\nAuthorization: Bearer abc.def.ghi\n",
        )
        .unwrap();
        let p = export(&d, &out, "20261107-120000").unwrap();
        let text = std::fs::read_to_string(&p).unwrap();
        assert!(p.ends_with("granary-logs-20261107-120000.txt"));
        assert!(text.contains("===== granary.2026-11-07.log ====="));
        assert!(!text.contains("abc.def.ghi"), "{text}");
    }

    #[test]
    fn the_stamp_has_a_fixed_width() {
        assert_eq!(chrono_stamp().len(), 15);
    }

    #[test]
    fn links_are_a_fixed_allow_list() {
        assert!(
            Link::Releases
                .target()
                .starts_with("https://github.com/mrghxst/granary-desktop/")
        );
        assert!(serde_json::from_str::<Link>("\"https://evil.example\"").is_err());
        assert!(NOTICES.contains("libmpv"));
    }

    #[test]
    fn source_link_points_at_the_build_commit() {
        let sha = "0123456789abcdef0123456789abcdef01234567";
        assert_eq!(
            source_url_for(sha),
            format!("https://github.com/mrghxst/granary-desktop/tree/{sha}")
        );
        assert_eq!(source_url_for("unknown"), SOURCE_URL);
        assert_eq!(source_url_for(&format!("{sha}-dirty")), SOURCE_URL);
        assert!(Link::Source.target().starts_with(SOURCE_URL));
    }
}
