//! Device identity sent with every request (silo-api.md §1.4, ADR-0004 "Device identity").
use crate::error::{ApiError, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// Value of `X-Silo-Client`: the client name the prompt asks for (`<APP_NAME> for Windows`).
pub const CLIENT_NAME: &str = "Granary for Windows";
/// Value of `X-Silo-Client-Family`; one of `tv|mobile|tablet|desktop|web`
/// (`silo-server/internal/api/handlers/settings_values_seam.go@6791aac` L183).
pub const CLIENT_FAMILY: &str = "desktop";
/// Value of `X-Silo-Device-Platform` (free-form, ≤40 chars).
pub const DEVICE_PLATFORM: &str = "windows";

/// Identity headers of this installation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceIdentity {
    /// Random UUID v4 created on first run and persisted.
    pub id: String,
    /// `X-Silo-Device-Name` (≤120 chars): the computer name, so the server's device list is recognisable.
    pub name: String,
    pub client_version: String,
}

#[derive(Serialize, Deserialize)]
struct DeviceFile {
    device_id: String,
}

impl DeviceIdentity {
    /// Load `device.json` from `path`, creating it with a new UUID when it is missing or invalid. When the file cannot
    /// be read or written, the identity lasts until the app closes.
    pub fn load_or_create(path: &Path, client_version: &str) -> Self {
        let id = Self::stored_id(path).unwrap_or_else(|e| {
            tracing::warn!(error = %e, "device identity not stored");
            uuid::Uuid::new_v4().to_string()
        });
        Self {
            id,
            name: device_name(),
            client_version: client_version.to_owned(),
        }
    }

    fn stored_id(path: &Path) -> Result<String> {
        let existing = match crate::registry::read_retrying(path) {
            Ok(Some(s)) => serde_json::from_str::<DeviceFile>(&s)
                .ok()
                .filter(|f| uuid::Uuid::parse_str(&f.device_id).is_ok()),
            Ok(None) => None,
            Err(e) => return Err(ApiError::Storage(e.to_string())),
        };
        if let Some(f) = existing {
            return Ok(f.device_id);
        }
        let device_id = uuid::Uuid::new_v4().to_string();
        let file = DeviceFile { device_id };
        let json = serde_json::to_string_pretty(&file).map_err(|e| ApiError::Storage(e.to_string()))?;
        crate::registry::write_atomic(path, json.as_bytes()).map_err(|e| ApiError::Storage(e.to_string()))?;
        Ok(file.device_id)
    }

    /// Identity for tests and the mock server.
    pub fn fixed(id: &str) -> Self {
        Self {
            id: id.to_owned(),
            name: "test-pc".into(),
            client_version: "0.0.0-test".into(),
        }
    }
}

fn device_name() -> String {
    header_text(&std::env::var("COMPUTERNAME").unwrap_or_default())
}

/// The name goes into an HTTP header, which only holds ASCII: with one letter more ("BÜRO-PC") no request would leave.
fn header_text(name: &str) -> String {
    let name: String = name
        .chars()
        .map(|c| if c.is_ascii_graphic() || c == ' ' { c } else { '?' })
        .take(120)
        .collect();
    let name = name.trim();
    if name.chars().any(|c| c.is_ascii_alphanumeric()) {
        name.into()
    } else {
        "Windows PC".into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn any_computer_name_fits_a_header() {
        for (name, sent) in [
            ("BÜRO-PC", "B?RO-PC"),
            ("書斎", "Windows PC"),
            ("", "Windows PC"),
            (" LAB 1\n", "LAB 1?"),
        ] {
            assert_eq!(header_text(name), sent);
            assert!(reqwest::header::HeaderValue::from_str(&header_text(name)).is_ok_and(|v| v.to_str().is_ok()));
        }
    }

    #[test]
    fn device_id_is_created_once_and_reused() {
        let dir = std::env::temp_dir().join(format!("granary-device-{}", uuid::Uuid::new_v4()));
        let path = dir.join("device.json");
        let a = DeviceIdentity::load_or_create(&path, "1.0.0");
        let b = DeviceIdentity::load_or_create(&path, "1.0.0");
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(a.id, b.id);
        assert!(uuid::Uuid::parse_str(&a.id).is_ok() && a.name.len() <= 120);
    }

    #[test]
    fn an_unusable_device_file_does_not_stop_the_start() {
        let dir = std::env::temp_dir().join(format!("granary-device-{}", uuid::Uuid::new_v4()));
        let _ = std::fs::create_dir_all(dir.join("device.json"));
        let d = DeviceIdentity::load_or_create(&dir.join("device.json"), "1.0.0");
        let _ = std::fs::remove_dir_all(&dir);
        assert!(uuid::Uuid::parse_str(&d.id).is_ok());
    }

    #[test]
    fn corrupt_device_file_is_replaced() {
        let dir = std::env::temp_dir().join(format!("granary-device-{}", uuid::Uuid::new_v4()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("device.json");
        let _ = std::fs::write(&path, "{not json");
        let d = DeviceIdentity::load_or_create(&path, "1.0.0");
        let _ = std::fs::remove_dir_all(&dir);
        assert!(uuid::Uuid::parse_str(&d.id).is_ok());
    }
}
