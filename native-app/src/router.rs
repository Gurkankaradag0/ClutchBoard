//! Routes (path strings such as `/p/name/tag`) and the history stack. Every entry keeps its
//! scroll position: push starts at the top, back and forward restore it.

use clutchboard_core::api::{MODES, parse_mode};
use clutchboard_core::stores::same_riot_id;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Index into [`MODES`] of the match type last chosen; newly opened profiles start with it.
static DEFAULT_MODE: AtomicUsize = AtomicUsize::new(1);

pub fn default_mode() -> &'static str {
    MODES[DEFAULT_MODE.load(Ordering::Relaxed)]
}

/// Takes a stored or chosen mode: `""` / `all` = everything, missing or unknown = competitive.
pub fn set_default_mode(mode: Option<&str>) {
    let mode = parse_mode(mode);
    DEFAULT_MODE.store(MODES.iter().position(|m| *m == mode).unwrap_or(1), Ordering::Relaxed);
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProfileTab {
    Overview,
    Matches,
    Players,
    /// Matches shared with this puuid.
    PlayerWith(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Route {
    Search,
    /// `mode` is a Henrik mode filter, `""` = all.
    Profile {
        name: String,
        tag: String,
        tab: ProfileTab,
        mode: &'static str,
        /// Who is meant, when the link knows: the name can be old or someone else's by now.
        puuid: Option<String>,
    },
    Match {
        region: String,
        id: String,
    },
    Settings,
    Me,
    /// `of`: (puuid, `Name#TAG`) of another player's live match.
    Live {
        of: Option<(String, String)>,
    },
    GameSettings,
    /// Widget gallery (screenshot harness only).
    #[cfg(feature = "shots")]
    Gallery,
}

#[cfg(test)]
fn encode(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(any(test, feature = "shots"))]
fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let Some(v) = text.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

impl Route {
    /// The profile page of a player, on the overview with the match type last chosen.
    pub fn profile(name: impl Into<String>, tag: impl Into<String>) -> Route {
        Route::Profile { name: name.into(), tag: tag.into(), tab: ProfileTab::Overview, mode: default_mode(), puuid: None }
    }

    /// [`Route::profile`] for a link that knows the player.
    pub fn player(puuid: impl Into<String>, name: impl Into<String>, tag: impl Into<String>) -> Route {
        let mut route = Route::profile(name, tag);
        if let Route::Profile { puuid: slot, .. } = &mut route {
            *slot = Some(puuid.into()).filter(|p| !p.is_empty());
        }
        route
    }

    /// Parses `/p/Name/TAG/matches?mode=all` and the other app paths.
    #[cfg(any(test, feature = "shots"))]
    pub fn parse(path: &str) -> Option<Route> {
        let (path, query) = path.split_once('?').unwrap_or((path, ""));
        let parts: Vec<String> = path.trim_matches(['#', '/']).split('/').map(decode).collect();
        let param = |key: &str| query.split('&').find_map(|p| p.strip_prefix(key)?.strip_prefix('=')).map(decode);
        let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
        Some(match parts.as_slice() {
            [""] | ["search"] => Route::Search,
            ["p", name, tag, rest @ ..] => {
                let tab = match rest {
                    [] => ProfileTab::Overview,
                    ["matches"] => ProfileTab::Matches,
                    ["players"] => ProfileTab::Players,
                    ["players", mate] => ProfileTab::PlayerWith((*mate).to_owned()),
                    _ => return None,
                };
                Route::Profile { name: (*name).to_owned(), tag: (*tag).to_owned(), tab, mode: param("mode").map_or_else(default_mode, |m| parse_mode(Some(&m))), puuid: param("id") }
            }
            ["match", region, id] => Route::Match { region: (*region).to_owned(), id: (*id).to_owned() },
            ["settings"] => Route::Settings,
            ["me"] => Route::Me,
            ["live"] => Route::Live { of: param("of").map(|of| (of, param("name").unwrap_or_default())) },
            ["game-settings"] => Route::GameSettings,
            #[cfg(feature = "shots")]
            ["gallery"] => Route::Gallery,
            _ => return None,
        })
    }

    #[cfg(test)]
    fn path(&self) -> String {
        match self {
            Route::Search => "/".into(),
            Route::Profile { name, tag, tab, mode, puuid } => {
                let tab = match tab {
                    ProfileTab::Overview => String::new(),
                    ProfileTab::Matches => "/matches".into(),
                    ProfileTab::Players => "/players".into(),
                    ProfileTab::PlayerWith(mate) => format!("/players/{}", encode(mate)),
                };
                let mode = if mode.is_empty() { "all" } else { mode };
                let id = puuid.as_ref().map_or_else(String::new, |p| format!("&id={}", encode(p)));
                format!("/p/{}/{}{tab}?mode={mode}{id}", encode(name), encode(tag))
            }
            Route::Match { region, id } => format!("/match/{}/{}", encode(region), encode(id)),
            Route::Settings => "/settings".into(),
            Route::Me => "/me".into(),
            Route::Live { of: None } => "/live".into(),
            Route::Live { of: Some((puuid, name)) } => format!("/live?of={}&name={}", encode(puuid), encode(name)),
            Route::GameSettings => "/game-settings".into(),
            #[cfg(feature = "shots")]
            Route::Gallery => "/gallery".into(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub route: Route,
    /// Unique per history entry.
    pub key: u64,
    /// Scroll offset of the page, kept while it is left.
    pub scroll: f32,
    /// What the link passed along (the profile's puuid on a match page).
    pub state: Option<String>,
}

#[derive(Debug)]
pub struct Nav {
    entries: Vec<Entry>,
    index: usize,
    next_key: u64,
}

impl Nav {
    pub fn new(route: Route) -> Self {
        Self { entries: vec![Entry { route, key: 0, scroll: 0.0, state: None }], index: 0, next_key: 1 }
    }

    pub fn current(&self) -> &Entry {
        &self.entries[self.index]
    }

    pub fn current_mut(&mut self) -> &mut Entry {
        &mut self.entries[self.index]
    }

    /// A player turned out to be called `name#tag`: every entry about them, by puuid or by the
    /// name that was asked for, now says so.
    pub fn name_player(&mut self, asked: (&str, &str), id: &str, name: &str, tag: &str) {
        for entry in &mut self.entries {
            if let Route::Profile { name: n, tag: t, puuid, .. } = &mut entry.route {
                let same = match puuid {
                    Some(p) => p == id,
                    None => same_riot_id((n, t), asked),
                };
                if same {
                    name.clone_into(n);
                    tag.clone_into(t);
                    *puuid = Some(id.to_owned());
                }
            }
        }
    }

    pub fn push(&mut self, route: Route) {
        self.push_with(route, None);
    }

    /// `push` with `state`.
    pub fn push_with(&mut self, route: Route, state: Option<String>) {
        self.entries.truncate(self.index + 1);
        self.entries.push(Entry { route, key: self.next_key, scroll: 0.0, state });
        self.next_key += 1;
        self.index += 1;
    }

    pub fn can_back(&self) -> bool {
        self.index > 0
    }

    pub fn back(&mut self) {
        if self.can_back() {
            self.index -= 1;
        }
    }

    pub fn forward(&mut self) {
        if self.index + 1 < self.entries.len() {
            self.index += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_round_trip() {
        for route in [
            Route::Search,
            Route::Profile { name: "cvp yk/ü".into(), tag: "1#2".into(), tab: ProfileTab::PlayerWith("abc".into()), mode: "", puuid: Some("p-1".into()) },
            Route::Profile { name: "izy".into(), tag: "1228".into(), tab: ProfileTab::Overview, mode: "competitive", puuid: None },
            Route::Match { region: "eu".into(), id: "x".into() },
            Route::Live { of: Some(("p".into(), "a b#c".into())) },
            Route::Live { of: None },
            Route::GameSettings,
        ] {
            assert_eq!(Route::parse(&route.path()), Some(route.clone()), "{}", route.path());
        }
        assert_eq!(Route::parse("/nope"), None);
    }

    fn mode_of(route: &Route) -> &'static str {
        match route {
            Route::Profile { mode, .. } => mode,
            _ => panic!("not a profile"),
        }
    }

    /// One test for everything that touches the global.
    #[test]
    fn match_type_is_remembered() {
        use clutchboard_core::stores::Stores;
        let dir = std::env::temp_dir().join(format!("clutchboard-mode-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let restart = || set_default_mode(Stores::open(&dir).prefs().match_mode.as_deref());

        restart();
        let mut nav = Nav::new(Route::profile("a", "b"));
        assert_eq!(mode_of(&nav.current().route), "competitive");

        // Chosen on one profile: every profile opened afterwards has it, history keeps its own.
        set_default_mode(Some(""));
        Stores::open(&dir).update_prefs(|p| p.match_mode = Some(default_mode().to_owned()));
        nav.push(Route::profile("c", "d"));
        assert_eq!(mode_of(&nav.current().route), "");
        assert_eq!(mode_of(&Route::parse("/p/e/f").unwrap()), "");
        nav.back();
        assert_eq!(mode_of(&nav.current().route), "competitive");

        set_default_mode(None);
        restart();
        assert_eq!(mode_of(&Route::profile("g", "h")), "");

        for (stored, expected) in [("all", ""), ("deathmatch", "deathmatch"), ("nonsense", "competitive")] {
            Stores::open(&dir).update_prefs(|p| p.match_mode = Some(stored.to_owned()));
            restart();
            assert_eq!(mode_of(&Route::profile("a", "b")), expected, "{stored}");
        }
        set_default_mode(None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_rename_reaches_every_history_entry_about_the_player() {
        let mut nav = Nav::new(Route::profile("Old", "1"));
        nav.push(Route::player("a", "Old", "1"));
        // Somebody else owns the old name now.
        nav.push(Route::player("z", "Old", "1"));
        nav.name_player(("old", "1"), "a", "New", "2");
        assert_eq!(nav.current().route, Route::player("z", "Old", "1"));
        for _ in 0..2 {
            nav.back();
            assert_eq!(nav.current().route, Route::player("a", "New", "2"));
        }
    }

    #[test]
    fn history() {
        let mut nav = Nav::new(Route::Search);
        nav.current_mut().scroll = 40.0;
        nav.push(Route::Me);
        assert!(nav.can_back());
        nav.back();
        assert_eq!(nav.current().scroll, 40.0);
        nav.push(Route::Settings);
        nav.forward();
        assert_eq!(nav.current().route, Route::Settings);
    }
}
