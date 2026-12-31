//! Typed view of the local Riot Client data: live match, loadouts, hidden names and premades
//! Riot payloads are PascalCase and change between patches, so
//! everything is optional.

use crate::api::{Api, henrik_region};
use crate::henrik::ApiError;
use crate::json::nd;
use crate::models::{Account, Match};
use crate::riot_local::RiotLocal;
use futures_util::future::join_all;
use indexmap::IndexMap;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Poll while closed (status) / while open (live match).
pub const STATUS_POLL: Duration = Duration::from_secs(5);
pub const LIVE_POLL: Duration = Duration::from_secs(10);
pub const CLIENT_POLL: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Identity {
    #[serde(rename = "Subject", deserialize_with = "nd")]
    pub subject: String,
    #[serde(rename = "PlayerCardID")]
    pub player_card_id: Option<String>,
    #[serde(rename = "PlayerTitleID")]
    pub player_title_id: Option<String>,
    #[serde(rename = "AccountLevel")]
    pub account_level: Option<i64>,
    #[serde(rename = "Incognito", deserialize_with = "nd")]
    pub incognito: bool,
    #[serde(rename = "HideAccountLevel", deserialize_with = "nd")]
    pub hide_account_level: bool,
    #[serde(rename = "PreferredLevelBorderID")]
    pub preferred_level_border_id: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct LivePlayer {
    #[serde(rename = "Subject", deserialize_with = "nd")]
    pub subject: String,
    #[serde(rename = "TeamID")]
    pub team_id: Option<String>,
    #[serde(rename = "CharacterID", deserialize_with = "nd")]
    pub character_id: String,
    #[serde(rename = "CharacterSelectionState", deserialize_with = "nd")]
    pub character_selection_state: String,
    #[serde(rename = "PlayerIdentity", deserialize_with = "nd")]
    pub identity: Identity,
    #[serde(rename = "CompetitiveTier")]
    pub competitive_tier: Option<i64>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct AllyTeam {
    #[serde(rename = "TeamID", deserialize_with = "nd")]
    pub team_id: String,
    #[serde(rename = "Players", deserialize_with = "nd")]
    pub players: Vec<LivePlayer>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct MatchData {
    #[serde(rename = "MapID", deserialize_with = "nd")]
    pub map_id: String,
    #[serde(rename = "ModeID", deserialize_with = "nd")]
    pub mode_id: String,
    #[serde(rename = "QueueID", deserialize_with = "nd")]
    pub queue_id: String,
    #[serde(rename = "Players")]
    pub players: Option<Vec<LivePlayer>>,
    #[serde(rename = "AllyTeam")]
    pub ally_team: Option<AllyTeam>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct LiveName {
    #[serde(rename = "Subject", deserialize_with = "nd")]
    pub subject: String,
    #[serde(rename = "GameName", deserialize_with = "nd")]
    pub game_name: String,
    #[serde(rename = "TagLine", deserialize_with = "nd")]
    pub tag_line: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct LiveMatch {
    /// `core-game` | `pregame`
    #[serde(deserialize_with = "nd")]
    pub phase: String,
    #[serde(deserialize_with = "nd")]
    pub puuid: String,
    /// Player whose match this is (you or a searched profile).
    #[serde(deserialize_with = "nd")]
    pub target: String,
    #[serde(deserialize_with = "nd")]
    pub region: String,
    #[serde(rename = "match", deserialize_with = "nd")]
    pub game: MatchData,
    pub loadouts: Value,
    pub names: Option<Vec<LiveName>>,
    /// puuid -> partyId (your party and friends' presences).
    #[serde(deserialize_with = "nd")]
    pub parties: IndexMap<String, String>,
}

impl LiveMatch {
    pub fn players(&self) -> &[LivePlayer] {
        self.game.players.as_deref().or_else(|| self.game.ally_team.as_ref().map(|t| t.players.as_slice())).unwrap_or_default()
    }

    fn team_of<'a>(&'a self, p: &'a LivePlayer) -> &'a str {
        p.team_id.as_deref().or_else(|| self.game.ally_team.as_ref().map(|t| t.team_id.as_str())).unwrap_or_default()
    }

    /// The tracked player's team id.
    pub fn my_team(&self) -> Option<&str> {
        let me = if self.target.is_empty() { &self.puuid } else { &self.target };
        self.players().iter().find(|p| &p.subject == me).map(|p| self.team_of(p))
    }

    /// `(team id, players)`, the tracked player's team first.
    pub fn teams(&self) -> Vec<(&str, Vec<&LivePlayer>)> {
        let mut teams: IndexMap<&str, Vec<&LivePlayer>> = IndexMap::new();
        for p in self.players() {
            teams.entry(self.team_of(p)).or_default().push(p);
        }
        let mine = self.my_team();
        let mut out: Vec<_> = teams.into_iter().collect();
        out.sort_by_key(|t| Some(t.0) != mine);
        out
    }

    /// Riot ID from the match itself (hidden players aren't in it).
    pub fn name_of(&self, puuid: &str) -> Option<&LiveName> {
        self.names.iter().flatten().find(|n| n.subject == puuid)
    }

    /// Streamer mode, for anyone but yourself / the tracked player.
    pub fn is_hidden(&self, p: &LivePlayer) -> bool {
        p.identity.incognito && p.subject != self.puuid && p.subject != self.target
    }

    /// Others confirmed in the same party.
    fn duos(&self, puuid: &str) -> Vec<String> {
        let Some(party) = self.parties.get(puuid) else { return Vec::new() };
        self.parties.iter().filter(|(p, pid)| *pid == party && *p != puuid).map(|(p, _)| p.clone()).collect()
    }
}

// ---- Loadouts ----

const CHROMA_TYPE: &str = "3ad1b2b2-acdb-4524-852f-954a76ddae0a";
const BUDDY_TYPE: &str = "dd3bf334-87f3-40bd-b043-682a57a8dc3a";
const SPRAY_TYPE: &str = "d5f120f8-ff8c-4aac-92ea-f2b5acbe9475";
const EMPTY_IDS: [&str; 3] = ["", "00000000-0000-0000-0000-000000000000", "90f0a554-41b3-355b-6846-74a27aa3f7b9"];

/// Vandal, Phantom, Operator, Sheriff: shown first per player; the rest on demand.
pub const FEATURED_WEAPONS: [&str; 4] =
    ["9c82e19d-4575-0200-1a81-3eacf00cf872", "ee8e8d15-496b-07ac-e5f6-8fae5d4c7b1a", "a03b24d3-4319-996d-0f8c-94bbfba1dfc7", "e336c6b8-418d-9340-d77f-7a9e4cfe0702"];

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Equipped {
    /// Lowercase.
    pub weapon_id: String,
    pub chroma_id: Option<String>,
    pub skin_id: Option<String>,
    pub buddy_level_id: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExpressionKind {
    Spray,
    Flex,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ExpressionItem {
    pub id: String,
    pub kind: ExpressionKind,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct PlayerLoadout {
    pub guns: Vec<Equipped>,
    pub expressions: Vec<ExpressionItem>,
}

fn text(v: &Value) -> Option<String> {
    v.as_str().map(str::to_owned)
}

/// Newer payloads use AESSelections (sprays + flex), older ones SpraySelections.
fn expressions(sprays: &Value, aes: &Value) -> Vec<ExpressionItem> {
    let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
    let aes = list(aes);
    let items: Vec<ExpressionItem> = if aes.is_empty() {
        list(sprays).iter().map(|s| ExpressionItem { id: text(&s["SprayID"]).unwrap_or_default(), kind: ExpressionKind::Spray }).collect()
    } else {
        aes.iter()
            .map(|e| ExpressionItem {
                id: text(&e["AssetID"]).unwrap_or_default(),
                kind: if e["TypeID"].as_str().is_some_and(|t| t.to_lowercase() == SPRAY_TYPE) { ExpressionKind::Spray } else { ExpressionKind::Flex },
            })
            .collect()
    };
    items.into_iter().filter(|i| !EMPTY_IDS.contains(&i.id.to_lowercase().as_str())).collect()
}

/// Your own loadout (`personalization` shape).
pub fn from_personal(l: &Value) -> PlayerLoadout {
    let guns = l["Guns"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|g| Equipped { weapon_id: g["ID"].as_str().unwrap_or_default().to_lowercase(), chroma_id: text(&g["ChromaID"]), skin_id: text(&g["SkinID"]), buddy_level_id: text(&g["CharmLevelID"]) })
        .collect();
    PlayerLoadout { guns, expressions: expressions(&l["Sprays"], &l["ActiveExpressions"]) }
}

fn from_match(l: &Value) -> PlayerLoadout {
    let guns = l["Items"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(weapon, item)| {
            let of = |kind: &str| item["Sockets"].as_object().and_then(|s| s.values().find(|s| s["Item"]["TypeID"] == kind)).and_then(|s| text(&s["Item"]["ID"]));
            Equipped { weapon_id: weapon.to_lowercase(), chroma_id: of(CHROMA_TYPE), skin_id: None, buddy_level_id: of(BUDDY_TYPE) }
        })
        .collect();
    PlayerLoadout { guns, expressions: expressions(&l["Sprays"]["SpraySelections"], &l["Expressions"]["AESSelections"]) }
}

/// puuid -> loadout, for both pregame and core-game shapes.
pub fn match_loadouts(live: &LiveMatch) -> IndexMap<String, PlayerLoadout> {
    live.loadouts["Loadouts"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let l = entry.get("Loadout").unwrap_or(entry);
            Some((l["Subject"].as_str()?.to_owned(), from_match(l)))
        })
        .collect()
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct LoadoutName {
    #[serde(rename = "gameName", default, deserialize_with = "nd")]
    pub game_name: String,
    #[serde(rename = "tagLine", default, deserialize_with = "nd")]
    pub tag_line: String,
}

#[derive(Debug, Clone, Default)]
pub struct MyLoadout {
    pub puuid: String,
    pub region: String,
    /// From the local chat session; `None` if chat wasn't ready.
    pub name: Option<LoadoutName>,
    pub identity: Identity,
    pub loadout: PlayerLoadout,
}

fn typed<T: DeserializeOwned>(value: Option<Value>, what: &str) -> Result<Option<T>, String> {
    value.map(|v| serde_json::from_value(v).map_err(|e| format!("{what}: {e}"))).transpose()
}

impl RiotLocal {
    /// `Ok(None)`: not running / not in a match.
    pub async fn live(&self, target: Option<&str>) -> Result<Option<LiveMatch>, String> {
        typed(self.live_match(target.map(str::to_owned)).await?, "live match")
    }

    pub async fn equipped(&self) -> Result<Option<MyLoadout>, String> {
        let Some(v) = self.my_loadout().await? else { return Ok(None) };
        Ok(Some(MyLoadout {
            puuid: text(&v["puuid"]).unwrap_or_default(),
            region: text(&v["region"]).unwrap_or_default(),
            name: serde_json::from_value(v["name"].clone()).ok().flatten(),
            identity: serde_json::from_value(v["loadout"]["Identity"].clone()).unwrap_or_default(),
            loadout: from_personal(&v["loadout"]),
        }))
    }

    /// `(game name, tag)` from Riot's name-service.
    pub async fn riot_id(&self, puuid: &str) -> Result<Option<(String, String)>, String> {
        Ok(self.name(puuid).await?.map(|n| (text(&n["GameName"]).unwrap_or_default(), text(&n["TagLine"]).unwrap_or_default())))
    }
}

// ---- Hidden names ----

#[derive(Debug, Clone, PartialEq)]
pub enum Reveal {
    Pending,
    Name {
        name: String,
        tag: String,
    },
    /// Why each step failed, shown in the tooltip.
    Failed(Vec<String>),
}

/// Henrik by puuid (cached, forced, v1), then the duo's Henrik match history, then Riot's
/// name-service as a last resort.
pub async fn reveal_name(api: &Api, riot: Option<&RiotLocal>, puuid: &str, region: &str, duos: &[String]) -> Reveal {
    reveal_with_retry(api, riot, puuid, region, duos).await.0
}

/// [`reveal_name`] and, when a failure may pass, how soon to try again.
async fn reveal_with_retry(api: &Api, riot: Option<&RiotLocal>, puuid: &str, region: &str, duos: &[String]) -> (Reveal, Option<Duration>) {
    let mut failed = Vec::new();
    let mut retry: Option<Duration> = None;
    let mut note = |e: &ApiError| {
        if let Some(after) = retry_after(e) {
            retry = Some(retry.map_or(after, |r| r.max(after)));
        }
    };
    let force = [("force", "true".to_owned())];
    let tries = [("Henrik v2", "v2", &[][..], false), ("Henrik v2 force", "v2", &force[..], true), ("Henrik v1", "v1", &[][..], false)];
    for (label, version, query, fresh) in tries {
        match api.henrik.get(&[version, "by-puuid", "account", puuid], query, Some(3600), fresh).await {
            Ok(r) => match r["data"]["name"].as_str().filter(|n| !n.is_empty()) {
                Some(name) => {
                    if let Ok(account) = Account::deserialize(&r["data"]) {
                        api.observe(&account);
                    }
                    return (Reveal::Name { name: name.to_owned(), tag: r["data"]["tag"].as_str().unwrap_or_default().to_owned() }, None);
                }
                None => failed.push(format!("{label}: empty")),
            },
            Err(e) => {
                note(&e);
                failed.push(format!("{label}: {}", e.kind()));
            }
        }
    }
    for duo in duos {
        match api.matches(region, duo, "", 0, false).await {
            Ok(matches) => match matches.iter().flat_map(|m| &m.players).find(|p| p.puuid == puuid).filter(|p| !p.name.is_empty()) {
                Some(p) => return (Reveal::Name { name: p.name.clone(), tag: p.tag.clone() }, None),
                None => failed.push("duo history: not found".to_owned()),
            },
            Err(e) => {
                note(&e);
                failed.push(format!("duo history: {}", e.kind()));
            }
        }
    }
    if let Some(riot) = riot {
        match riot.riot_id(puuid).await {
            Ok(Some((name, tag))) => return (Reveal::Name { name, tag }, None),
            Ok(None) => failed.push("name-service: empty".to_owned()),
            Err(e) => failed.push(format!("name-service: {e}")),
        }
    }
    (Reveal::Failed(failed), retry)
}

// ---- Premades ----

/// A player's recent matches.
pub type Recent<'a> = &'a [Arc<Match>];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LobbyParty {
    /// 0..5, the scoreboard's party palette.
    pub color: usize,
    pub size: usize,
    /// Seen queuing together in recent matches, not confirmed by your party or a friend's presence.
    pub inferred: bool,
}

/// Parties of 2+ in the lobby -> per puuid. Known parties are joined with players who shared a
/// party id in one of the `histories` (each player's recent matches, same order as `puuids`).
pub fn lobby_parties(puuids: &[&str], known: &IndexMap<String, String>, histories: &[Option<Recent<'_>>]) -> IndexMap<String, LobbyParty> {
    let lobby: HashSet<&str> = puuids.iter().copied().collect();
    let mut parent: HashMap<&str, &str> = puuids.iter().map(|p| (*p, *p)).collect();
    fn find<'a>(parent: &HashMap<&'a str, &'a str>, mut x: &'a str) -> &'a str {
        while let Some(&up) = parent.get(x) {
            if up == x {
                break;
            }
            x = up;
        }
        x
    }
    let union = |parent: &mut HashMap<_, _>, a, b| {
        let (a, b) = (find(parent, a), find(parent, b));
        parent.insert(a, b);
    };
    for &a in puuids {
        for &b in puuids {
            if a < b && known.get(a).is_some_and(|pid| known.get(b) == Some(pid)) {
                union(&mut parent, a, b);
            }
        }
    }
    for (i, &puuid) in puuids.iter().enumerate() {
        for m in histories.get(i).copied().flatten().unwrap_or_default() {
            let Some(me) = m.players.iter().find(|x| x.puuid == puuid).filter(|x| !x.party_id.is_empty()) else { continue };
            for x in &m.players {
                if x.puuid != puuid
                    && x.party_id == me.party_id
                    && let Some(&other) = lobby.get(x.puuid.as_str())
                {
                    union(&mut parent, puuid, other);
                }
            }
        }
    }
    let mut groups: IndexMap<&str, Vec<&str>> = IndexMap::new();
    for &p in puuids {
        groups.entry(find(&parent, p)).or_default().push(p);
    }
    let mut out = IndexMap::new();
    for (next, members) in groups.values().filter(|m| m.len() >= 2).enumerate() {
        let pids: HashSet<Option<&String>> = members.iter().map(|p| known.get(*p)).collect();
        let party = LobbyParty { color: next % 5, size: members.len(), inferred: pids.len() > 1 || pids.contains(&None) };
        for p in members {
            out.insert((*p).to_owned(), party);
        }
    }
    out
}

// ---- Lobby intel ----

const HISTORY_STALE: Duration = Duration::from_secs(10 * 60);
const MIN_RETRY: Duration = Duration::from_secs(15);

/// `NotFound` is an answer and is kept like one; anything else passes, so it is asked again after
/// the rate limit's reset. The Henrik client still holds every request to the 30/min quota.
fn retry_after(error: &ApiError) -> Option<Duration> {
    match error {
        ApiError::NotFound { .. } => None,
        ApiError::RateLimited { retry_after } => Some(MIN_RETRY.max(Duration::from_secs(*retry_after))),
        ApiError::NoKey | ApiError::Http { .. } | ApiError::Network { .. } => Some(MIN_RETRY),
    }
}

#[derive(Debug, Clone, Default)]
pub struct LobbyView {
    /// Hidden players only; missing = not asked yet.
    pub names: IndexMap<String, Reveal>,
    pub parties: IndexMap<String, LobbyParty>,
    pub loading: bool,
}

type History = Result<Arc<Vec<Arc<Match>>>, ApiError>;

#[derive(Default)]
struct Intel {
    /// puuid -> (expires, recent matches or the error)
    histories: HashMap<String, (Instant, History)>,
    reveals: HashMap<String, (Instant, Reveal)>,
    busy: HashSet<String>,
}

/// Hidden names and premades, filled in while the Live Match page or panel is open. Each lobby
/// player's last 10 matches are read once.
#[derive(Default)]
pub struct LobbyIntel {
    intel: Mutex<Intel>,
}

fn name_in(matches: &[Arc<Match>], puuid: &str) -> Option<Reveal> {
    // A hidden player's own entry in their matches carries the Riot ID.
    matches.iter().filter_map(|m| m.players.iter().find(|p| p.puuid == puuid)).find(|p| !p.name.is_empty()).map(|p| Reveal::Name { name: p.name.clone(), tag: p.tag.clone() })
}

impl LobbyIntel {
    /// Forgets the lookups that ran out, except those of `keep`.
    fn forget_expired(&self, keep: &[&str]) {
        let now = Instant::now();
        let mut intel = self.intel.lock().unwrap();
        intel.histories.retain(|puuid, h| now < h.0 || keep.contains(&puuid.as_str()));
        intel.reveals.retain(|puuid, r| now < r.0 || keep.contains(&puuid.as_str()));
    }

    /// Forgets the lookups that ran out (the window went to the tray).
    pub fn prune(&self) {
        self.forget_expired(&[]);
    }

    /// Looks up whatever is missing or older than 10 minutes. `changed` runs after each step.
    pub async fn refresh(&self, api: &Api, riot: Option<&RiotLocal>, live: &LiveMatch, changed: &(dyn Fn() + Sync)) {
        let region = henrik_region(&live.region);
        // Earlier lobbies would otherwise stay until exit.
        let here: Vec<&str> = live.players().iter().map(|p| p.subject.as_str()).collect();
        self.forget_expired(&here);
        let lookups = live.players().iter().map(|p| async move {
            let puuid = p.subject.as_str();
            let cached = {
                let mut intel = self.intel.lock().unwrap();
                if !intel.busy.insert(puuid.to_owned()) {
                    return;
                }
                intel.histories.get(puuid).filter(|h| Instant::now() < h.0).map(|h| h.1.clone())
            };
            let history = match cached {
                Some(h) => h,
                None => {
                    let h = api.matches(region, puuid, "", 0, false).await.map(Arc::new);
                    let keep = h.as_ref().err().and_then(retry_after).unwrap_or(HISTORY_STALE);
                    self.intel.lock().unwrap().histories.insert(puuid.to_owned(), (Instant::now() + keep, h.clone()));
                    changed();
                    h
                }
            };
            let known = history.as_ref().ok().and_then(|m| name_in(m, puuid)).is_some();
            let asked = self.intel.lock().unwrap().reveals.get(puuid).is_some_and(|r| Instant::now() < r.0);
            if live.is_hidden(p) && !known && !asked {
                self.reveal(api, riot, live, puuid, changed).await;
            }
            self.intel.lock().unwrap().busy.remove(puuid);
        });
        join_all(lookups).await;
        changed();
    }

    /// The manual retry button.
    pub async fn reveal(&self, api: &Api, riot: Option<&RiotLocal>, live: &LiveMatch, puuid: &str, changed: &(dyn Fn() + Sync)) {
        self.intel.lock().unwrap().reveals.insert(puuid.to_owned(), (Instant::now() + HISTORY_STALE, Reveal::Pending));
        changed();
        let (result, retry) = reveal_with_retry(api, riot, puuid, henrik_region(&live.region), &live.duos(puuid)).await;
        self.intel.lock().unwrap().reveals.insert(puuid.to_owned(), (Instant::now() + retry.unwrap_or(HISTORY_STALE), result));
        changed();
    }

    /// What is known right now (cheap; call when something changed).
    pub fn view(&self, live: &LiveMatch) -> LobbyView {
        let intel = self.intel.lock().unwrap();
        let players = live.players();
        let puuids: Vec<&str> = players.iter().map(|p| p.subject.as_str()).collect();
        let histories: Vec<Option<Recent>> = puuids.iter().map(|p| intel.histories.get(*p).and_then(|h| h.1.as_ref().ok()).map(|m| m.as_slice())).collect();
        let mut names = IndexMap::new();
        for (i, p) in players.iter().enumerate().filter(|(_, p)| live.is_hidden(p)) {
            let found = histories[i].and_then(|m| name_in(m, &p.subject)).or_else(|| intel.reveals.get(&p.subject).map(|r| r.1.clone()));
            if let Some(found) = found.or_else(|| intel.busy.contains(&p.subject).then_some(Reveal::Pending)) {
                names.insert(p.subject.clone(), found);
            }
        }
        LobbyView { names, parties: lobby_parties(&puuids, &live.parties, &histories), loading: puuids.iter().any(|p| intel.busy.contains(*p)) }
    }
}

#[cfg(test)]
mod retry_tests {
    use super::*;

    #[test]
    fn only_answers_are_cached() {
        assert_eq!(retry_after(&ApiError::NotFound { message: String::new() }), None);
        assert_eq!(retry_after(&ApiError::Network { message: String::new() }), Some(MIN_RETRY));
        assert_eq!(retry_after(&ApiError::Http { status: 500, message: String::new() }), Some(MIN_RETRY));
        assert_eq!(retry_after(&ApiError::RateLimited { retry_after: 3 }), Some(MIN_RETRY));
        assert_eq!(retry_after(&ApiError::RateLimited { retry_after: 50 }), Some(Duration::from_secs(50)));
    }

    #[tokio::test]
    async fn a_failed_history_expires_after_the_retry_delay_not_ten_minutes() {
        let dir = tempfile_dir();
        let henrik = Arc::new(crate::henrik::Henrik::new(dir.join("cache"), dir.join("settings.json")));
        henrik.set_key("").unwrap(); // no request leaves: every lookup fails with `NoKey`
        let api = Api::new(henrik);
        let live: LiveMatch = serde_json::from_value(serde_json::json!({
            "phase": "ingame", "puuid": "me", "target": "", "region": "eu",
            "match": { "Players": [{ "Subject": "p1", "TeamID": "Blue", "CharacterID": "c", "PlayerIdentity": {} }] },
            "loadouts": {}, "names": null, "parties": {}
        }))
        .unwrap();
        let intel = LobbyIntel::default();
        intel.refresh(&api, None, &live, &|| {}).await;
        let expires = intel.intel.lock().unwrap().histories["p1"].0;
        assert!(expires <= Instant::now() + MIN_RETRY);
    }

    fn tempfile_dir() -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("cb-retry-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }
}
