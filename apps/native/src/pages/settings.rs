//! Settings: appearance, playback, display, audio, subtitles, updates.
use crate::AppWindow;
use crate::settings::Settings;

/// Apply the settings that change the whole UI (theme, poster tags).
pub fn apply(_w: &AppWindow, _s: &Settings) {}

/// The update phase reported by the updater (Settings shows it next to "Check for updates").
pub fn update_phase(_w: &AppWindow, _phase: &str) {}

pub fn wire(_w: &AppWindow) {}
