//! One page per route. A page lives while its route (the profile: its player) stays on screen.

#[cfg(feature = "shots")]
pub mod gallery;
pub mod game_settings;
pub mod live;
pub mod match_page;
pub mod me;
pub mod profile;
pub mod search;
pub mod settings;

use crate::app::Cx;
use crate::router::Route;

pub enum Page {
    Search(search::SearchPage),
    Profile(profile::ProfilePage),
    Match(Route, match_page::MatchPage),
    Settings(settings::SettingsPage),
    Me(me::MePage),
    Live(Route, live::LivePage),
    GameSettings(game_settings::GameSettingsPage),
    #[cfg(feature = "shots")]
    Gallery(gallery::GalleryPage),
}

impl Page {
    pub fn new(route: &Route) -> Page {
        match route {
            Route::Search => Page::Search(Default::default()),
            Route::Profile { name, tag, puuid, .. } => Page::Profile(profile::ProfilePage::new(name, tag, puuid.as_deref())),
            Route::Match { .. } => Page::Match(route.clone(), Default::default()),
            Route::Settings => Page::Settings(Default::default()),
            Route::Me => Page::Me(Default::default()),
            Route::Live { .. } => Page::Live(route.clone(), Default::default()),
            Route::GameSettings => Page::GameSettings(Default::default()),
            #[cfg(feature = "shots")]
            Route::Gallery => Page::Gallery(Default::default()),
        }
    }

    /// Whether this instance (and its state) keeps drawing `route`.
    pub fn accepts(&self, route: &Route) -> bool {
        match (self, route) {
            (Page::Search(_), Route::Search) | (Page::Settings(_), Route::Settings) | (Page::Me(_), Route::Me) | (Page::GameSettings(_), Route::GameSettings) => true,
            (Page::Profile(p), Route::Profile { name, tag, puuid, .. }) => p.is_for(name, tag, puuid.as_deref()),
            (Page::Match(r, _), _) | (Page::Live(r, _), _) => r == route,
            #[cfg(feature = "shots")]
            (Page::Gallery(_), Route::Gallery) => true,
            _ => false,
        }
    }

    /// Drops loaded data that is read again when the page shows. What the user chose or typed
    /// stays.
    pub fn release(&mut self) {
        match self {
            Page::Profile(p) => p.release(),
            Page::Match(_, p) => p.release(),
            _ => {}
        }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        match self {
            Page::Search(p) => p.ui(ui, cx),
            Page::Profile(p) => p.ui(ui, cx),
            Page::Match(_, p) => p.ui(ui, cx),
            Page::Settings(p) => p.ui(ui, cx),
            Page::Me(p) => p.ui(ui, cx),
            Page::Live(_, p) => p.ui(ui, cx),
            Page::GameSettings(p) => p.ui(ui, cx),
            #[cfg(feature = "shots")]
            Page::Gallery(p) => p.ui(ui, cx),
        }
    }
}
