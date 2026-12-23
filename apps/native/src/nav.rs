//! Where the user is and how they got there: a history of routes, each with the scroll position it was left at, so
//! Back returns to the same spot and a new page starts at the top.

#[derive(Debug, Clone, PartialEq)]
pub enum Route {
    Servers,
    AddServer,
    /// `revoked`: the server ended the stored session (as opposed to "never signed in").
    Login {
        server: String,
        revoked: bool,
    },
    /// `auto`: the app came here by itself (start, lost profile): the profile used last is picked again.
    Profiles {
        server: String,
        auto: bool,
    },
    Home,
    Library {
        id: String,
        tab: String,
    },
    /// A home or library row's full list ("explore all"), or a library collection.
    Explore {
        source: String,
        id: String,
        library: String,
        title: String,
    },
    Search {
        q: String,
    },
    Item {
        id: String,
    },
    Person {
        id: String,
    },
    /// Favorites, watchlist or history.
    List {
        source: String,
    },
    Calendar,
    WatchParty,
    Requests,
    Notifications,
    Recommendations,
    RecommendationSection {
        kind: String,
        key: String,
        title: String,
    },
    Collections,
    /// A personal collection (`library` empty; its name is read) or a library's (named by `title`).
    Collection {
        id: String,
        library: String,
        title: String,
    },
    BoxSet {
        id: String,
        library: String,
    },
    Settings,
    About,
    Reader {
        id: String,
    },
}

impl Route {
    /// The page component in app.slint.
    pub fn page(&self) -> &'static str {
        match self {
            Self::Servers => "servers",
            Self::AddServer => "add-server",
            Self::Login { .. } => "login",
            Self::Profiles { .. } => "profiles",
            Self::Home => "home",
            Self::Library { tab, .. } if tab == "recommended" || tab == "collections" => "library-rows",
            Self::Library { .. } => "library-grid",
            Self::Explore { .. } => "explore",
            Self::Search { .. } => "search",
            Self::Item { .. } => "item",
            Self::Person { .. } => "person",
            Self::List { .. } => "list",
            Self::Calendar => "calendar",
            Self::WatchParty => "watch-party",
            Self::Requests => "requests",
            Self::Notifications => "notifications",
            Self::Recommendations => "recommendations",
            Self::RecommendationSection { .. } => "recommendation-section",
            Self::Collections => "collections",
            Self::Collection { .. } | Self::BoxSet { .. } => "collection",
            Self::Settings => "settings",
            Self::About => "about",
            Self::Reader { .. } => "reader",
        }
    }

    /// The sidebar entry this page belongs to ("" for detail pages reached from anywhere).
    pub fn section(&self) -> String {
        match self {
            Self::Home => "home".into(),
            Self::Library { id, .. } => format!("library:{id}"),
            Self::List { source } => source.clone(),
            Self::Calendar => "calendar".into(),
            Self::WatchParty => "watch-party".into(),
            Self::Requests => "requests".into(),
            Self::Notifications => "notifications".into(),
            Self::Recommendations | Self::RecommendationSection { .. } => "recommendations".into(),
            Self::Collections | Self::Collection { .. } => "collections".into(),
            Self::Settings => "settings".into(),
            Self::About => "about".into(),
            Self::Profiles { .. } => "profiles".into(),
            Self::Servers => "servers".into(),
            _ => String::new(),
        }
    }

    /// Top-level pages (sidebar destinations) replace the history instead of stacking on it.
    pub fn top_level(&self) -> bool {
        matches!(
            self,
            Self::Home
                | Self::Library { .. }
                | Self::List { .. }
                | Self::Calendar
                | Self::WatchParty
                | Self::Requests
                | Self::Notifications
                | Self::Recommendations
                | Self::Collections
                | Self::Settings
                | Self::About
                | Self::Servers
        )
    }
}

#[derive(Debug, Clone)]
pub struct Entry {
    pub route: Route,
    pub scroll: f32,
    /// The control that had the focus, for Back.
    pub focus: Option<crate::spatial::Spot>,
}

#[derive(Debug, Default)]
pub struct History {
    stack: Vec<Entry>,
}

impl History {
    pub fn current(&self) -> Option<&Route> {
        self.stack.last().map(|e| &e.route)
    }

    /// Go to `route`, remembering `scroll` for the page being left. A top-level page starts a fresh trail (with the
    /// page left as the one Back returns to); a detail page stacks.
    pub fn push(&mut self, route: Route, scroll: f32) {
        if let Some(last) = self.stack.last_mut() {
            if last.route == route {
                return;
            }
            last.scroll = scroll;
        }
        if matches!(route, Route::Home) {
            // Home is the root of navigation: never stack Settings or another page underneath it.
            self.stack.clear();
        } else if route.top_level() {
            let keep = self.stack.pop();
            self.stack.clear();
            if let Some(k) = keep.filter(|k| k.route.top_level() && k.route != route) {
                self.stack.push(k);
            }
        }
        self.stack.push(Entry {
            route,
            scroll: 0.0,
            focus: None,
        });
    }

    /// Replace the current page (no Back step for it).
    pub fn replace(&mut self, route: Route) {
        self.stack.pop();
        self.stack.push(Entry {
            route,
            scroll: 0.0,
            focus: None,
        });
    }

    /// Start over at `route` (server list, sign-in).
    pub fn reset(&mut self, route: Route) {
        self.stack.clear();
        self.stack.push(Entry {
            route,
            scroll: 0.0,
            focus: None,
        });
    }

    /// Back one step: the route and the scroll position it was left at.
    pub fn back(&mut self) -> Option<Entry> {
        if self.stack.len() < 2 {
            return None;
        }
        self.stack.pop();
        self.stack.last().cloned()
    }

    pub fn can_back(&self) -> bool {
        self.stack.len() > 1
    }

    /// Remember the focused control of the page about to be left.
    pub fn keep_focus(&mut self, focus: Option<crate::spatial::Spot>) {
        if let Some(last) = self.stack.last_mut() {
            last.focus = focus;
        }
    }

    /// Update the current page's route in place (filters, tabs) without a new history step.
    pub fn amend(&mut self, route: Route) {
        if let Some(last) = self.stack.last_mut() {
            last.route = route;
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)] // test code
mod tests {
    use super::*;

    fn item(id: &str) -> Route {
        Route::Item { id: id.into() }
    }

    #[test]
    fn back_returns_to_the_scroll_position_it_was_left_at() {
        let mut h = History::default();
        h.reset(Route::Home);
        h.push(item("a"), 640.0);
        h.push(item("b"), 120.0);
        let e = h.back().unwrap();
        assert_eq!(e.route, item("a"));
        assert_eq!(e.scroll, 120.0);
        let e = h.back().unwrap();
        assert_eq!(e.route, Route::Home);
        assert_eq!(e.scroll, 640.0);
        assert!(h.back().is_none());
    }

    #[test]
    fn a_sidebar_page_starts_a_fresh_trail_with_one_step_back() {
        let mut h = History::default();
        h.reset(Route::Home);
        h.push(item("a"), 0.0);
        h.push(item("b"), 0.0);
        h.push(Route::Calendar, 0.0);
        assert_eq!(h.current(), Some(&Route::Calendar));
        // b was a detail page: the trail is gone, nothing to go back to.
        assert!(!h.can_back());
        h.push(Route::Requests, 0.0);
        assert!(h.can_back());
        assert_eq!(h.back().unwrap().route, Route::Calendar);
    }

    #[test]
    fn home_is_always_the_root_with_no_back_step() {
        let mut h = History::default();
        h.reset(Route::Settings);
        h.push(Route::Home, 0.0);
        assert_eq!(h.current(), Some(&Route::Home));
        assert!(!h.can_back());
        assert!(h.back().is_none());
    }

    #[test]
    fn the_same_page_twice_is_one_step() {
        let mut h = History::default();
        h.reset(Route::Home);
        h.push(item("a"), 0.0);
        h.push(item("a"), 0.0);
        assert_eq!(h.back().unwrap().route, Route::Home);
    }
}
