//! The player controls window over the video, and starting playback.
use crate::AppWindow;

/// Keeps the controls window alive for the app's lifetime.
pub struct Player;

pub fn create(_main: &AppWindow) -> Result<Player, Box<dyn std::error::Error>> {
    Ok(Player)
}

/// Player and Watch Together events from the host.
pub fn on_event(_event: &str, _payload: serde_json::Value) {}

pub fn play(_id: String, _from_start: bool) {}
