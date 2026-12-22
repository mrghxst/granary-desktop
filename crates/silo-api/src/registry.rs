//! Saved servers and non-secret account metadata: `%APPDATA%\Granary\servers.json` (ADR-0004).
//! Servers are keyed by `server_id` (`GET /api/v2/system/identity`), so the same deployment reached at another
//! address updates its record instead of creating a duplicate.
use crate::error::{ApiError, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AccountRecord {
    pub user_id: String,
    pub username: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ServerRecord {
    pub server_id: String,
    /// Normalised origin (`scheme://host[:port]`).
    pub origin: String,
    pub server_version: String,
    pub contract_digest: String,
    /// The signed-in account; its refresh token lives in the credential store under `<server_id>/<user_id>`.
    #[serde(default)]
    pub account: Option<AccountRecord>,
    /// Last selected profile (the PIN, if any, is asked again after a restart).
    #[serde(default)]
    pub last_profile_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Registry {
    pub version: u32,
    #[serde(default)]
    pub servers: Vec<ServerRecord>,
    #[serde(default)]
    pub active: Option<String>,
    /// The file exists but could not be read: never overwrite it with this empty registry.
    #[serde(skip)]
    unreadable: bool,
}

impl Default for Registry {
    fn default() -> Self {
        Self {
            version: 1,
            servers: Vec::new(),
            active: None,
            unreadable: false,
        }
    }
}

impl Registry {
    /// Load, or start empty when the file is missing. A corrupt or newer-version file is kept as `servers.json.bad`
    /// and replaced by an empty registry, so the app still starts and nothing is silently lost. A file that cannot be
    /// read (locked by a virus scanner) stays where it is, and [`Self::save`] refuses until the next start.
    pub fn load(path: &Path) -> Self {
        let text = match read_retrying(path) {
            Ok(Some(t)) => t,
            Ok(None) => return Self::default(),
            Err(e) => {
                tracing::error!(error = %e, "servers.json cannot be read; starting with no servers, saving is off");
                return Self {
                    unreadable: true,
                    ..Self::default()
                };
            }
        };
        match serde_json::from_str::<Self>(&text) {
            Ok(r) if r.version <= Self::default().version => r,
            Ok(r) => {
                tracing::warn!(
                    version = r.version,
                    "servers.json written by a newer version; starting with no servers"
                );
                let _ = std::fs::rename(path, path.with_extension("json.bad"));
                Self::default()
            }
            Err(e) => {
                tracing::warn!(error = %e, "servers.json unreadable; starting with no servers");
                let _ = std::fs::rename(path, path.with_extension("json.bad"));
                Self::default()
            }
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if self.unreadable {
            return Err(ApiError::Storage("servers.json could not be read at start".into()));
        }
        let json = serde_json::to_vec_pretty(self).map_err(|e| ApiError::Storage(e.to_string()))?;
        write_atomic(path, &json).map_err(|e| ApiError::Storage(e.to_string()))
    }

    pub fn get(&self, server_id: &str) -> Option<&ServerRecord> {
        self.servers.iter().find(|s| s.server_id == server_id)
    }

    pub fn get_mut(&mut self, server_id: &str) -> Option<&mut ServerRecord> {
        self.servers.iter_mut().find(|s| s.server_id == server_id)
    }

    /// Insert or update by `server_id`. The account of an existing record is kept only while the origin is unchanged:
    /// a refresh token is bound to the address it was issued for and must never be sent to a new one (review
    /// phase-4 H1). Makes it the active server.
    pub fn upsert(&mut self, record: ServerRecord) -> &ServerRecord {
        let id = record.server_id.clone();
        if let Some(existing) = self.get_mut(&id) {
            if existing.origin != record.origin {
                existing.account = None;
                existing.last_profile_id = None;
            }
            existing.origin = record.origin;
            existing.server_version = record.server_version;
            existing.contract_digest = record.contract_digest;
        } else {
            self.servers.push(record);
        }
        self.active = Some(id.clone());
        let idx = self.servers.iter().position(|s| s.server_id == id).unwrap_or_default();
        &self.servers[idx]
    }

    pub fn remove(&mut self, server_id: &str) -> Option<ServerRecord> {
        let idx = self.servers.iter().position(|s| s.server_id == server_id)?;
        let removed = self.servers.remove(idx);
        if self.active.as_deref() == Some(server_id) {
            self.active = self.servers.first().map(|s| s.server_id.clone());
        }
        Some(removed)
    }
}

/// Write via a temporary file and rename, so a crash never leaves a half-written file.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);

    if let Some(dir) = path.parent()
        && !dir.as_os_str().is_empty()
    {
        std::fs::create_dir_all(dir)?;
    }
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let seq = NEXT.fetch_add(1, Ordering::Relaxed);
    let tmp = path.with_file_name(format!("{name}.{}.{seq}.tmp", std::process::id()));
    let mut file = std::fs::File::create(&tmp)?;
    if let Err(e) = file.write_all(bytes).and_then(|()| file.sync_all()) {
        drop(file);
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    drop(file);
    // A virus scanner or backup tool may hold the old file for a moment.
    let mut tries = 0;
    loop {
        match std::fs::rename(&tmp, path) {
            Ok(()) => return Ok(()),
            Err(e) if tries == 10 => {
                let _ = std::fs::remove_file(&tmp);
                return Err(e);
            }
            Err(_) => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        }
    }
}

/// A text file; `None` when there is none. A failed read (another program holds a lock) is tried again for a second.
/// Bytes that are not text become replacement characters, for the parser to refuse.
pub fn read_retrying(path: &Path) -> std::io::Result<Option<String>> {
    let mut tries = 0;
    loop {
        match std::fs::read(path) {
            Ok(bytes) => return Ok(Some(String::from_utf8_lossy(&bytes).into_owned())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) if tries == 10 => return Err(e),
            Err(_) => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(id: &str, origin: &str) -> ServerRecord {
        ServerRecord {
            server_id: id.into(),
            origin: origin.into(),
            server_version: "abc".into(),
            contract_digest: "d".into(),
            account: None,
            last_profile_id: None,
        }
    }

    #[test]
    fn upsert_dedupes_by_server_id_and_drops_account_on_new_origin() {
        let mut r = Registry::default();
        r.upsert(rec("s1", "https://a"));
        if let Some(s) = r.get_mut("s1") {
            s.account = Some(AccountRecord {
                user_id: "1".into(),
                username: "alice".into(),
            });
        }
        r.upsert(rec("s2", "https://b"));
        r.upsert(rec("s1", "https://a"));
        assert!(
            r.get("s1").is_some_and(|s| s.account.is_some()),
            "same origin keeps the account"
        );
        r.upsert(rec("s1", "https://a2"));
        assert_eq!(r.servers.len(), 2);
        assert_eq!(r.get("s1").map(|s| s.origin.as_str()), Some("https://a2"));
        assert!(
            r.get("s1").is_some_and(|s| s.account.is_none()),
            "new origin drops the account"
        );
        assert_eq!(r.active.as_deref(), Some("s1"));
        r.remove("s1");
        assert_eq!(r.active.as_deref(), Some("s2"));
    }

    #[test]
    fn save_load_round_trip_and_corrupt_file() {
        let dir = std::env::temp_dir().join(format!("granary-reg-{}", uuid::Uuid::new_v4()));
        let path = dir.join("servers.json");
        let mut r = Registry::default();
        r.upsert(rec("s1", "https://a"));
        assert!(r.save(&path).is_ok());
        assert_eq!(Registry::load(&path), r);
        let _ = std::fs::write(&path, "garbage");
        assert_eq!(Registry::load(&path), Registry::default());
        assert!(path.with_extension("json.bad").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_unreadable_file_is_never_overwritten() {
        let dir = std::env::temp_dir().join(format!("granary-reg-{}", uuid::Uuid::new_v4()));
        let path = dir.join("servers.json");
        // A folder in its place fails every read, as a lock does.
        assert!(std::fs::create_dir_all(&path).is_ok());
        let mut r = Registry::load(&path);
        r.upsert(rec("s1", "https://a"));
        // Readable again, as after the scan: still not overwritten.
        assert!(std::fs::remove_dir(&path).is_ok() && std::fs::write(&path, "mine").is_ok());
        assert!(r.save(&path).is_err());
        assert_eq!(std::fs::read_to_string(&path).ok().as_deref(), Some("mine"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
