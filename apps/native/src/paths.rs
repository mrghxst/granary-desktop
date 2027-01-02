//! Per-user locations: config in `%APPDATA%\Granary`, logs and runtime state in `%LOCALAPPDATA%\Granary`.
use std::path::PathBuf;

/// Still the old name: under another one an update would start without settings and servers (docs/rename.md).
pub const APP_DIR: &str = "Granary";

fn known(var: &str) -> PathBuf {
    // Both variables always exist in a Windows user session; fall back to the temp dir rather than fail startup.
    std::env::var_os(var)
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(APP_DIR)
}

/// `%APPDATA%\Granary` (roaming): settings, server list.
pub fn config_dir() -> PathBuf {
    known("APPDATA")
}

/// `%LOCALAPPDATA%\Granary` (machine-local): logs, caches, display restore marker.
pub fn local_dir() -> PathBuf {
    known("LOCALAPPDATA")
}

/// `%LOCALAPPDATA%\Granary\logs`.
pub fn log_dir() -> PathBuf {
    local_dir().join("logs")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_update_finds_what_the_last_version_saved() {
        // Written out: changing one of these names needs a migration first (docs/rename.md).
        assert!(config_dir().ends_with("Granary"));
        assert!(log_dir().ends_with("Granary/logs"));
        assert_eq!(granary_silo_api::credentials::SERVICE, "Granary");
    }
}
