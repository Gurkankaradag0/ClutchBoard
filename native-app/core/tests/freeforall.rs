//! Deathmatch: every player has a team of their own, so only the party says who queued together.

use clutchboard_core::models::Match;
use clutchboard_core::stats::{Relation, is_free_for_all, mate_stats, party_groups, teammates};
use serde_json::json;

/// `(puuid, team, party)` per player; one team entry per distinct team.
fn game(id: &str, players: &[(&str, &str, &str)]) -> Match {
    let mut teams: Vec<&str> = players.iter().map(|p| p.1).collect();
    teams.sort_unstable();
    teams.dedup();
    serde_json::from_value(json!({
        "metadata": {"match_id": id},
        "players": players.iter().map(|(puuid, team, party)| json!({"puuid": puuid, "team_id": team, "party_id": party})).collect::<Vec<_>>(),
        "teams": teams.iter().map(|t| json!({"team_id": t, "won": *t == "Blue", "rounds": {"won": 13, "lost": 5}})).collect::<Vec<_>>(),
    }))
    .unwrap()
}

#[test]
fn a_party_in_a_deathmatch_is_together_without_a_team_or_a_result() {
    let m = game("dm", &[("me", "me", "p"), ("b", "b", "p"), ("c", "c", "p"), ("d", "d", "q"), ("e", "e", ""), ("f", "f", "")]);
    assert!(is_free_for_all(&m));
    let parties = party_groups(&m);
    let mut grouped: Vec<(&str, usize, usize)> = parties.iter().map(|(puuid, p)| (puuid.as_str(), p.color, p.size)).collect();
    grouped.sort_unstable();
    assert_eq!(grouped, [("b", 0, 3), ("c", 0, 3), ("me", 0, 3)]);

    let mates = teammates(&[m], "me");
    assert_eq!(mates.len(), 5);
    for mate in &mates {
        let friend = matches!(mate.puuid.as_str(), "b" | "c");
        let relation = if friend { Relation::Together } else { Relation::Enemy };
        assert_eq!(mate.matches["dm"], relation, "{}", mate.puuid);
        assert_eq!((mate.met, mate.together, mate.enemy), (1, u32::from(friend), u32::from(!friend)), "{}", mate.puuid);
        assert_eq!((mate.same_team, mate.wins, mate.losses), (0, 0, 0), "{}", mate.puuid);
        assert!(mate_stats(mate).win.is_nan());
    }
}

#[test]
fn a_party_split_over_two_teams_of_a_custom_game_stays_enemies() {
    let m = game("custom", &[("me", "Blue", "p"), ("b", "Blue", "p"), ("c", "Red", "p"), ("d", "Red", "p")]);
    assert!(!is_free_for_all(&m));
    let parties = party_groups(&m);
    assert_ne!(parties["me"].color, parties["c"].color);
    assert_eq!((parties["me"].size, parties["c"].size), (2, 2));

    let mates = teammates(&[m], "me");
    let of = |puuid: &str| mates.iter().find(|m| m.puuid == puuid).unwrap();
    assert_eq!((of("b").together, of("b").same_team, of("b").wins), (1, 1, 1));
    for puuid in ["c", "d"] {
        assert_eq!(of(puuid).matches["custom"], Relation::Enemy);
        assert_eq!((of(puuid).together, of(puuid).enemy), (0, 1));
    }
}
