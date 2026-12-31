//! Invented local data for the screenshot harness (`--fixture closed|pregame|ingame`).

use clutchboard_core::chat::{ChatMessage, FriendList};
use clutchboard_core::local::{LiveMatch, LobbyParty, LobbyView, MyLoadout, Reveal, from_personal};
use clutchboard_core::models::{Account, Match, Mmr};
use clutchboard_core::riot_local::LocalStatus;
use indexmap::IndexMap;
use serde_json::{Value, json};
use std::sync::{Arc, OnceLock};

pub struct Fixture {
    pub status: Option<LocalStatus>,
    pub loadout: Option<MyLoadout>,
    pub live: Option<LiveMatch>,
    pub friends: Option<FriendList>,
    pub messages: Option<Vec<ChatMessage>>,
    pub account: Account,
    pub matches: Vec<Arc<Match>>,
    data: Value,
}

static CURRENT: OnceLock<Fixture> = OnceLock::new();

pub fn get() -> Option<&'static Fixture> {
    CURRENT.get()
}

fn parse<T: serde::de::DeserializeOwned>(value: &Value) -> Option<T> {
    serde_json::from_value(value.clone()).ok()
}

/// False for an unknown name. `closed`: Valorant and the Riot Client are not running.
pub fn load(name: &str) -> bool {
    let data: Value = serde_json::from_str(include_str!("fixtures/local.json")).unwrap_or_default();
    let open = match name {
        "closed" => false,
        "pregame" | "ingame" => true,
        _ => return false,
    };
    let mine = &data["loadout"];
    let loadout = open.then(|| MyLoadout {
        puuid: mine["puuid"].as_str().unwrap_or_default().to_owned(),
        region: mine["region"].as_str().unwrap_or_default().to_owned(),
        name: parse(&mine["name"]),
        identity: parse(&mine["loadout"]["Identity"]).unwrap_or_default(),
        loadout: from_personal(&mine["loadout"]),
    });
    CURRENT
        .set(Fixture {
            status: parse(&data["status"]).filter(|_| open),
            loadout,
            live: parse(&data[name]).filter(|_| open),
            friends: parse(&data["friends"]).filter(|_| open),
            messages: parse(&data["messages"]).filter(|_| open),
            account: parse(&data["account"]).unwrap_or_default(),
            matches: data["matches"].as_array().into_iter().flatten().filter_map(parse).map(Arc::new).collect(),
            data,
        })
        .is_ok()
}

impl Fixture {
    pub fn mmr(&self, puuid: &str) -> Mmr {
        const NAMES: [(i64, &str); 4] = [(21, "Ascendant 1"), (18, "Diamond 1"), (15, "Platinum 1"), (24, "Immortal 1")];
        let n: usize = puuid.rsplit('-').next().and_then(|t| t.parse().ok()).unwrap_or(0);
        let tier = self.data["tiers"][n % 10].as_i64().unwrap_or(0);
        let name = NAMES.iter().find(|t| t.0 == tier).map_or("Gold 1", |t| t.1);
        parse(&json!({ "current": { "tier": { "id": tier, "name": name }, "rr": 42 }, "peak": { "tier": { "id": 24, "name": "Immortal 1" }, "rr": 10 } })).unwrap_or_default()
    }

    /// One revealed name, one failed lookup, the known party and a guessed one.
    pub fn lobby(&self, game: &LiveMatch) -> LobbyView {
        let puuids: Vec<&str> = game.players().iter().map(|p| p.subject.as_str()).collect();
        let mut names = IndexMap::new();
        let mut parties = IndexMap::new();
        for (i, puuid) in puuids.iter().enumerate() {
            match i {
                3 => drop(names.insert((*puuid).to_owned(), Reveal::Name { name: "Gizli Kahraman".to_owned(), tag: "GZL".to_owned() })),
                6 => drop(names.insert((*puuid).to_owned(), Reveal::Failed(vec!["Henrik v2: notFound".to_owned(), "name-service: empty".to_owned()]))),
                _ => {}
            }
            let party = match i {
                0 | 1 => Some((0, false)),
                5 | 6 => Some((1, true)),
                _ => None,
            };
            if let Some((color, inferred)) = party {
                parties.insert((*puuid).to_owned(), LobbyParty { color, size: 2, inferred });
            }
        }
        LobbyView { names, parties, loading: false }
    }
}
