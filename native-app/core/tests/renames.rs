use clutchboard_core::Profile;
use clutchboard_core::archive::Archive;
use clutchboard_core::henrik::ApiError;
use clutchboard_core::listmatch::ListMatch;
use clutchboard_core::models::{Account, Match, MatchPlayer};
use clutchboard_core::profile::{Accounts, open};
use clutchboard_core::stats::teammates;
use clutchboard_core::stores::{RecentEntry, Stores};
use clutchboard_core::suggest::suggest;
use clutchboard_core::sync::{ArchiveService, MatchSource};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("cb-core-renames-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn account(puuid: &str, name: &str, updated: &str) -> Account {
    Account { puuid: puuid.into(), name: name.into(), tag: "TAG".into(), region: "eu".into(), updated_at: updated.into(), ..Default::default() }
}

fn game(started: &str, players: &[(&str, &str)]) -> Arc<Match> {
    let mut m = Match::default();
    m.metadata.started_at = started.into();
    m.metadata.region = "eu".into();
    m.players = players.iter().map(|(puuid, name)| MatchPlayer { puuid: (*puuid).into(), name: (*name).into(), tag: "TAG".into(), ..Default::default() }).collect();
    Arc::new(m)
}

/// Henrik: who owns which name now. Like the real client it tells the stores what it saw.
struct Fake<'a> {
    stores: &'a Stores,
    now: Vec<Account>,
    by_puuid_fails: Option<ApiError>,
    asked: Mutex<Vec<String>>,
}

fn fake(stores: &Stores, now: Vec<Account>) -> Fake<'_> {
    Fake { stores, now, by_puuid_fails: None, asked: Mutex::default() }
}

fn not_found() -> ApiError {
    ApiError::NotFound { message: "no such account".into() }
}

impl Fake<'_> {
    fn answer(&self, found: Option<&Account>) -> Result<Account, ApiError> {
        let found = found.cloned().ok_or_else(not_found)?;
        self.stores.observe_account(&found);
        Ok(found)
    }
}

impl Accounts for Fake<'_> {
    async fn by_name(&self, name: &str, tag: &str, _fresh: bool) -> Result<Account, ApiError> {
        self.asked.lock().unwrap().push(format!("name {name}#{tag}"));
        self.answer(self.now.iter().find(|a| a.name.eq_ignore_ascii_case(name) && a.tag.eq_ignore_ascii_case(tag)))
    }

    async fn by_puuid(&self, puuid: &str, _fresh: bool) -> Result<Account, ApiError> {
        self.asked.lock().unwrap().push(format!("puuid {puuid}"));
        if let Some(error) = &self.by_puuid_fails {
            return Err(error.clone());
        }
        self.answer(self.now.iter().find(|a| a.puuid == puuid))
    }
}

const OLD: &str = "2026-01-01T10:00:00Z";
const LATER: &str = "2026-06-01T10:00:00Z";

fn archive(d: &Path) -> Arc<Archive> {
    Arc::new(Archive::new(d.join("archive")))
}

fn block<T>(future: impl Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread().build().unwrap().block_on(future)
}

fn shown(p: &Profile) -> (&str, &str, Option<&str>) {
    (&p.account.puuid, &p.account.name, p.renamed_from.as_ref().map(|r| r.0.as_str()))
}

#[test]
fn a_link_opens_the_player_even_when_the_old_name_has_a_new_owner() {
    let d = dir("link");
    let s = Stores::open(&d);
    s.index_matches(&[game(OLD, &[("a", "Alpha")])]);
    // "a" is Bravo now and somebody else took "Alpha".
    let henrik = fake(&s, vec![account("a", "Bravo", LATER), account("z", "Alpha", LATER)]);
    let p = block(open(&henrik, &s, &archive(&d), "Alpha", "TAG", Some("a"), false)).unwrap();
    assert_eq!(shown(&p), ("a", "Bravo", Some("Alpha")));
    assert_eq!(*henrik.asked.lock().unwrap(), ["puuid a"], "one request, never by the old name");
    // Typed, the name means whoever owns it now.
    let p = block(open(&henrik, &s, &archive(&d), "alpha", "tag", None, false)).unwrap();
    assert_eq!(shown(&p), ("z", "Alpha", None));
}

#[test]
fn a_failing_lookup_by_puuid_only_accepts_the_same_player() {
    let d = dir("fallback");
    let s = Stores::open(&d);
    let down = ApiError::Http { status: 500, message: String::new() };
    let mut henrik = fake(&s, vec![account("z", "Alpha", LATER)]);
    henrik.by_puuid_fails = Some(down.clone());
    assert_eq!(block(open(&henrik, &s, &archive(&d), "Alpha", "TAG", Some("a"), false)).unwrap_err(), down);
    henrik.now = vec![account("a", "Alpha", LATER)];
    assert_eq!(block(open(&henrik, &s, &archive(&d), "Alpha", "TAG", Some("a"), false)).unwrap().account.puuid, "a");
    henrik.by_puuid_fails = Some(not_found());
    henrik.asked.lock().unwrap().clear();
    assert_eq!(block(open(&henrik, &s, &archive(&d), "Alpha", "TAG", Some("a"), false)).unwrap_err(), not_found());
    assert_eq!(henrik.asked.lock().unwrap().len(), 1);
}

#[test]
fn a_typed_old_name_needs_exactly_one_player_who_had_it() {
    let d = dir("typed");
    let s = Stores::open(&d);
    s.index_matches(&[game(OLD, &[("a", "Alpha")])]);
    // The rename was never seen here: the stored name is the old one.
    let henrik = fake(&s, vec![account("a", "Bravo", LATER), account("b", "Charlie", LATER)]);
    let p = block(open(&henrik, &s, &archive(&d), "ALPHA", "tag", None, false)).unwrap();
    assert_eq!(shown(&p), ("a", "Bravo", Some("ALPHA")));
    // Again, now that it is a former name.
    assert_eq!(block(open(&henrik, &s, &archive(&d), "Alpha", "TAG", None, false)).unwrap().account.puuid, "a");
    assert_eq!(block(open(&henrik, &s, &archive(&d), "Nobody", "TAG", None, false)).unwrap_err(), not_found());
    // Two players had it: no guessing.
    s.index_matches(&[game("2025-01-01T10:00:00Z", &[("b", "Alpha")])]);
    assert_eq!(block(open(&henrik, &s, &archive(&d), "Alpha", "TAG", None, false)).unwrap_err(), not_found());
}

#[test]
fn newer_names_win_everywhere_and_survive_a_restart() {
    let d = dir("persist");
    let s = Stores::open(&d);
    s.index_matches(&[game(OLD, &[("a", "Alpha"), ("h", "")])]);
    s.remember(RecentEntry { puuid: "a".into(), name: "Alpha".into(), tag: "TAG".into(), region: "eu".into(), ..Default::default() });
    let rev = s.names_rev();
    s.observe_account(&account("a", "Bravo", LATER));
    assert!(s.names_rev() > rev);
    // An older match and a cached lookup from before must not bring the old name back.
    s.index_matches(&[game("2026-03-01T10:00:00Z", &[("a", "Alpha")])]);
    s.observe_account(&account("a", "Alpha", OLD));
    s.remember(RecentEntry { puuid: "a".into(), name: "Alpha".into(), tag: "TAG".into(), region: "eu".into(), ..Default::default() });
    // Hidden players never get in, and only known players follow the running client.
    s.observe_live([("a", "", ""), ("stranger", "Delta", "TAG")]);
    assert_eq!(s.seen_count(), 1);

    for s in [s, Stores::open(&d)] {
        assert_eq!(s.current_name("a"), Some(("Bravo".into(), "TAG".into())));
        assert_eq!(s.recent().len(), 1);
        assert_eq!(s.recent()[0].name, "Bravo");
        let recent = s.recent();
        for typed in ["Alpha", "bra", "alpha#ta"] {
            let found = s.with_seen(|seen| suggest(typed, &recent, seen));
            assert_eq!(found.iter().map(|f| (f.puuid.as_str(), f.name.as_str())).collect::<Vec<_>>(), [("a", "Bravo")], "{typed}");
        }
        assert_eq!(s.owners_of("Alpha", "TAG"), ["a"]);
    }
}

#[test]
fn files_from_0_7_0_load_unchanged() {
    let d = dir("v070");
    let players = r#"{"version":1,"players":[{"puuid":"a","name":"Alpha","tag":"TAG","card":"c","tier":3,"tierName":"Iron 1","region":"eu","seen":100}]}"#;
    let recent = r#"{"version":1,"entries":[{"name":"Bravo","tag":"TAG","puuid":"a","region":"eu","card":"c","level":2,"favorite":true,"at":200}]}"#;
    let write = |name: &str, body: &str| std::fs::write(d.join(name), body).unwrap();
    write("players.json", players);
    write("recent.json", recent);
    let read = |name: &str| std::fs::read_to_string(Path::new(&d).join(name)).unwrap();
    let s = Stores::open(&d);
    assert_eq!((read("players.json"), read("recent.json")), (players.into(), recent.into()), "opening writes nothing");
    // The recent entry is newer than the last match seen: its name is the current one.
    assert_eq!(s.current_name("a").unwrap().0, "Bravo");
    assert_eq!(s.owners_of("Alpha", "TAG"), ["a"]);
    assert!(s.recent()[0].favorite);
}

#[test]
fn an_overlong_history_is_capped() {
    let d = dir("cap");
    let s = Stores::open(&d);
    for i in 0..10 {
        s.index_matches(&[game(&format!("2026-01-{:02}T10:00:00Z", i + 1), &[("a", &format!("Name{i}"))])]);
    }
    assert_eq!(s.with_seen(|m| m["a"].former.len()), clutchboard_core::stores::MAX_FORMER);
}

/// Henrik's match pages for one profile, newest first.
#[derive(Clone, Default)]
struct History(Arc<Mutex<Vec<serde_json::Value>>>);

impl History {
    /// Matches `n`, with the players called as they were then.
    fn play(&self, days: std::ops::RangeInclusive<u32>, owner: &str, mate: &str) {
        for day in days {
            let player = |puuid: &str, name: &str, kills: u32| json!({"puuid": puuid, "name": name, "tag": "TAG", "team_id": "Blue", "party_id": "p", "stats": {"kills": kills, "deaths": 2}});
            let m = json!({
                "metadata": {"match_id": format!("m{day}"), "started_at": format!("2026-02-{day:02}T10:00:00Z"), "region": "eu"},
                "players": [player("me", owner, 1), player("mate", mate, day), player("", "", 1), player("", "", 1)],
                "teams": [{"team_id": "Blue", "won": day % 2 == 0, "rounds": {"won": 13, "lost": 5}}, {"team_id": "Red", "won": day % 2 != 0}],
            });
            self.0.lock().unwrap().insert(0, m);
        }
    }
}

impl MatchSource for History {
    async fn page(&self, _: &str, _: &str, _: &str, start: usize) -> Result<Vec<serde_json::Value>, ApiError> {
        Ok(self.0.lock().unwrap().iter().skip(start).take(10).cloned().collect())
    }
}

#[test]
fn a_mate_who_renamed_stays_one_row() {
    let d = dir("mate");
    let history = History::default();
    let stores = Arc::new(Stores::open(&d));
    let service = ArchiveService::new(Arc::new(Archive::new(d.join("archive"))), history.clone());
    let index = stores.clone();
    service.set_on_matches(move |m| index.index_matches(m));
    stores.remember(RecentEntry { puuid: "me".into(), name: "Owner".into(), tag: "TAG".into(), region: "eu".into(), ..Default::default() });

    history.play(1..=3, "Owner", "Xxx");
    block(service.ensure("eu", "me", "", 0));
    // Both rename; three more are played and synced while the page is open.
    history.play(4..=6, "Newowner", "Yyy");
    block(service.ensure("eu", "me", "", 1));

    let one_row = |matches: &[Arc<ListMatch>]| {
        let mut mates = teammates(matches, "me");
        stores.rename_mates(matches, &mut mates);
        assert_eq!(mates.len(), 1, "one row, and nobody made of the players without a puuid");
        let m = &mates[0];
        assert_eq!((m.puuid.as_str(), m.name.as_str(), m.met, m.together, m.wins, m.losses), ("mate", "Yyy", 6, 6, 3, 3));
        assert_eq!((m.kills, m.deaths, m.my_kills, m.matches.len()), (21, 12, 6, 6));
    };
    let mut matches = service.state("me", "").matches.to_vec();
    assert_eq!(matches.len(), 6, "the owner's archive is still one list");
    one_row(&matches);
    // Whatever the order, the newest match names the row, even without the index.
    matches.reverse();
    assert_eq!(teammates(&matches, "me")[0].name, "Yyy");
    matches.swap(0, 3);
    one_row(&matches);

    assert_eq!(stores.current_name("me").unwrap().0, "Newowner");
    assert_eq!(stores.recent().iter().map(|e| (e.puuid.as_str(), e.name.as_str())).collect::<Vec<_>>(), [("me", "Newowner")]);
    let recent = stores.recent();
    for (typed, puuid, name) in [("Xxx", "mate", "Yyy"), ("Yyy", "mate", "Yyy"), ("Owner", "me", "Newowner")] {
        let found = stores.with_seen(|seen| suggest(typed, &recent, seen));
        assert_eq!(found.iter().map(|f| (f.puuid.as_str(), f.name.as_str())).collect::<Vec<_>>(), [(puuid, name)], "{typed}");
    }
    assert_eq!(stores.seen_count(), 2);
}

#[test]
fn a_typed_old_name_known_only_from_an_archived_match() {
    let d = dir("archived");
    std::fs::create_dir_all(d.join("archive").join("matches")).unwrap();
    std::fs::write(d.join("archive").join("matches").join("m1.json"), r#"{"metadata":{"match_id":"m1"},"players":[{"puuid":"a","name":"Alpha","tag":"TAG"}]}"#).unwrap();
    let s = Stores::open(&d);
    // Indexed since under the new name only, as 0.7.0 left it.
    s.index_matches(&[game(LATER, &[("a", "Bravo")])]);
    let henrik = fake(&s, vec![account("a", "Bravo", LATER)]);
    let p = block(open(&henrik, &s, &archive(&d), "alpha", "tag", None, false)).unwrap();
    assert_eq!(shown(&p), ("a", "Bravo", Some("alpha")));
}
