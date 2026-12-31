use clutchboard_core::chat::{ChatMessage, Friend, friend_groups, unread_counts};
use clutchboard_core::local::{LiveMatch, lobby_parties, match_loadouts};
use clutchboard_core::models::Match;
use indexmap::IndexMap;
use serde_json::json;
use std::collections::HashMap;
use std::sync::Arc;

#[test]
fn parties_from_presence_and_history() {
    let known: IndexMap<String, String> = [("a", "x"), ("b", "x"), ("z", "q")].into_iter().map(|(a, b)| (a.to_owned(), b.to_owned())).collect();
    let m: Arc<Match> = Arc::new(serde_json::from_value(json!({"players": [{"puuid": "c", "party_id": "h"}, {"puuid": "d", "party_id": "h"}, {"puuid": "e", "party_id": "i"}]})).unwrap());
    let history = [m];
    let out = lobby_parties(&["a", "b", "c", "d", "e"], &known, &[None, None, Some(&history[..]), None, None]);
    assert_eq!(out.len(), 4);
    assert_eq!((out["a"].color, out["a"].size, out["a"].inferred), (0, 2, false));
    assert_eq!((out["c"].color, out["c"].inferred), (1, true));
}

#[test]
fn live_match_shapes() {
    let live: LiveMatch = serde_json::from_value(json!({
        "phase": "pregame", "puuid": "me", "target": "me", "region": "tr",
        "match": {"AllyTeam": {"TeamID": "Blue", "Players": [{"Subject": "me"}, {"Subject": "o", "PlayerIdentity": {"Incognito": true}}]}},
        "loadouts": {"Loadouts": [{"Subject": "me", "Items": {"ABC": {"Sockets": {"s": {"Item": {"ID": "chroma", "TypeID": "3ad1b2b2-acdb-4524-852f-954a76ddae0a"}}}}}}]},
        "names": null, "parties": {}
    }))
    .unwrap();
    assert_eq!(live.my_team(), Some("Blue"));
    assert_eq!(live.teams().len(), 1);
    assert!(live.is_hidden(&live.players()[1]));
    assert_eq!(match_loadouts(&live)["me"].guns[0].chroma_id.as_deref(), Some("chroma"));
}

#[test]
fn friends_grouping_and_unread() {
    let friend = |pid: &str, name: &str, state: Option<&str>, product: Option<&str>| Friend {
        pid: pid.into(),
        game_name: name.into(),
        state: state.map(str::to_owned),
        product: product.map(str::to_owned),
        ..Default::default()
    };
    let friends =
        [friend("1", "zed", Some("chat"), Some("valorant")), friend("2", "Ali", Some("chat"), Some("valorant")), friend("3", "off", None, None), friend("4", "mob", Some("away"), Some("mobile"))];
    let msg = |cid: &str, puuid: &str, time: &str| ChatMessage { cid: cid.into(), puuid: puuid.into(), time: time.into(), ..Default::default() };
    let seen: HashMap<String, i64> = [("*".to_owned(), 10)].into();
    let unread = unread_counts(&[msg("1", "f", "11"), msg("1", "me", "12"), msg("2", "f", "9")], "me", &seen);
    assert_eq!(unread, [("1".to_owned(), 1)].into());
    let groups = friend_groups(&friends, &unread);
    assert_eq!(groups.iter().map(|g| g.key.as_str()).collect::<Vec<_>>(), ["valorant", "online", "offline"]);
    assert_eq!(groups[0].rows[0].friend.pid, "1", "unread first");
    assert_eq!(groups[1].rows[0].status.len(), 2);
}
