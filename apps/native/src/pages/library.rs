//! A library: recommended rows, the full grid with filters, and its collections.
use crate::AppWindow;
use crate::silo::LibraryView as Library;
use std::sync::Mutex;

static LIBRARIES: Mutex<Vec<Library>> = Mutex::new(Vec::new());

/// The sidebar's libraries, for the library page's title and kind.
pub fn remember_libraries(libs: &[Library]) {
    if let Ok(mut l) = LIBRARIES.lock() {
        *l = libs.to_vec();
    }
}

pub fn library(id: &str) -> Option<Library> {
    LIBRARIES.lock().ok()?.iter().find(|l| l.id == id).cloned()
}

pub fn wire(_w: &AppWindow) {}
