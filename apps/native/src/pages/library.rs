//! A library: recommended rows, the full grid with filters, and its collections.
use crate::AppWindow;
use crate::silo::LibraryView as Library;
use std::collections::HashMap;
use std::sync::Mutex;

static LIBRARIES: Mutex<Vec<Library>> = Mutex::new(Vec::new());
static TABS: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);

/// The sidebar's libraries, for the library page's title and kind.
pub fn remember_libraries(libs: &[Library]) {
    if let Ok(mut l) = LIBRARIES.lock() {
        *l = libs.to_vec();
    }
}

pub fn library(id: &str) -> Option<Library> {
    LIBRARIES.lock().ok()?.iter().find(|l| l.id == id).cloned()
}

/// Remember which tab (Recommended, Library, Collections) was last open in each library.
pub fn remember_tab(id: &str, tab: &str) {
    if let Ok(mut guard) = TABS.lock() {
        guard
            .get_or_insert_with(HashMap::new)
            .insert(id.to_owned(), tab.to_owned());
    }
}

pub fn tab_for(id: &str) -> String {
    TABS.lock()
        .ok()
        .and_then(|g| g.as_ref().and_then(|m| m.get(id).cloned()))
        .unwrap_or_default()
}

pub fn forget_tabs() {
    if let Ok(mut guard) = TABS.lock()
        && let Some(m) = guard.as_mut()
    {
        m.clear();
    }
}

pub fn wire(_w: &AppWindow) {}
