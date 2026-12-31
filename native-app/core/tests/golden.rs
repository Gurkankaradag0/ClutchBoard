//! Fixtures recorded from the original TypeScript (`lib/stats.ts`, `lib/crosshair.ts`).

use clutchboard_core::{crosshair, listmatch::ListMatch, models::Match, stats};
use serde_json::{Value, json};

fn close(a: &Value, b: &Value, at: &str) {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => assert!((x.as_f64().unwrap() - y.as_f64().unwrap()).abs() < 1e-9, "{at}: {x} != {y}"),
        (Value::Object(x), Value::Object(y)) => {
            let keys: std::collections::BTreeSet<&String> = x.keys().chain(y.keys()).collect();
            for k in keys {
                close(x.get(k).unwrap_or(&Value::Null), y.get(k).unwrap_or(&Value::Null), &format!("{at}.{k}"));
            }
        }
        (Value::Array(x), Value::Array(y)) => {
            assert_eq!(x.len(), y.len(), "{at}.len");
            x.iter().zip(y).enumerate().for_each(|(i, (x, y))| close(x, y, &format!("{at}[{i}]")));
        }
        _ => assert_eq!(a, b, "{at}"),
    }
}

#[test]
fn match_stats() {
    let fixture: Value = serde_json::from_str(include_str!("fixtures/matches.json")).unwrap();
    let ms: Vec<Match> = serde_json::from_value(fixture["matches"].clone()).unwrap();
    let want = &fixture["expected"];
    let me = want["puuid"].as_str().unwrap();
    // Deliberate difference again: the TypeScript saw no parties in a deathmatch (`freeforall.rs`).
    let mut without_dm_parties = ms.clone();
    for m in without_dm_parties.iter_mut().filter(|m| stats::is_free_for_all(&**m)) {
        m.players.iter_mut().for_each(|p| p.party_id.clear());
    }
    for (i, m) in ms.iter().enumerate() {
        let r = stats::match_result(m, me);
        let mut got = json!({"outcome": r.outcome, "us": r.us, "them": r.them});
        if let Some(p) = r.placement {
            got["placement"] = json!(p);
        }
        // Deliberate difference from the TypeScript: it never saw a deathmatch as one, because
        // Henrik gives each player a team, and reported rounds instead of the placement.
        if stats::is_free_for_all(m) {
            assert!(r.placement.is_some());
        } else {
            close(&got, &want["results"][i], "result");
        }
        let lines: Vec<Value> = stats::match_lines(m)
            .iter()
            .map(|l| json!({"puuid": l.player.puuid, "perf": l.perf, "grade": l.grade, "acs": l.acs, "adr": l.adr, "hs": l.hs, "kast": l.kast, "fk": l.fk, "fd": l.fd, "plusMinus": l.plus_minus, "multiKills": l.multi_kills}))
            .collect();
        close(&json!(lines), &want["lines"][i], "lines");
        close(&serde_json::to_value(stats::party_groups(&without_dm_parties[i])).unwrap(), &want["parties"][i], "parties");
        let v = stats::mvps(m);
        close(&json!({"match": v.match_mvp, "team": v.team.iter().collect::<Vec<_>>()}), &want["mvps"][i], "mvps");
    }
    let mates: Vec<Value> = stats::teammates(&without_dm_parties, me)
        .iter()
        .map(|r| json!({"puuid": r.puuid, "met": r.met, "together": r.together, "sameTeam": r.same_team, "enemy": r.enemy, "wins": r.wins, "losses": r.losses}))
        .collect();
    close(&json!(mates), &want["mates"], "mates");
    close(&serde_json::to_value(stats::weapon_kills(&ms, me)).unwrap(), &want["weapons"], "weapons");
}

/// Lists hold matches without kills and rounds; every number on them must not notice.
#[test]
fn the_light_form_gives_the_same_list_numbers() {
    let fixture: Value = serde_json::from_str(include_str!("fixtures/matches.json")).unwrap();
    let full: Vec<Match> = serde_json::from_value(fixture["matches"].clone()).unwrap();
    // As read from an archive file, and as converted from a full match.
    let read: Vec<ListMatch> = serde_json::from_value(fixture["matches"].clone()).unwrap();
    let converted: Vec<ListMatch> = full.iter().map(ListMatch::from).collect();
    let everyone: std::collections::BTreeSet<&str> = full.iter().flat_map(|m| m.players.iter().map(|p| p.puuid.as_str())).collect();
    for light in [&read, &converted] {
        for (f, l) in full.iter().zip(light) {
            assert_eq!(stats::round_count(f), stats::round_count(l));
            assert_eq!(stats::is_free_for_all(f), stats::is_free_for_all(l));
            let (a, b) = (stats::mvps(f), stats::mvps(l));
            assert_eq!((a.match_mvp, a.team), (b.match_mvp, b.team));
        }
        for me in &everyone {
            for (f, l) in full.iter().zip(light) {
                assert_eq!(stats::match_result(f, me), stats::match_result(l, me));
            }
            assert_eq!(stats::known_outcomes(&full, me), stats::known_outcomes(light, me));
            assert_eq!(stats::avg_performance(&full, me), stats::avg_performance(light, me));
            assert_eq!(stats::weapon_kills(&full, me), stats::weapon_kills(light, me));
            assert_eq!(stats::day_summary(&full, me), stats::day_summary(light, me));
            assert_eq!(serde_json::to_value(stats::teammates(&full, me)).unwrap(), serde_json::to_value(stats::teammates(light, me)).unwrap());
        }
    }
}

#[test]
fn crosshair_codes() {
    let fixture: Vec<Value> = serde_json::from_str(include_str!("fixtures/crosshair.json")).unwrap();
    for case in fixture {
        let code = case["code"].as_str().unwrap();
        let profile = crosshair::decode(code, "X");
        close(&serde_json::to_value(&profile).unwrap(), &case["profile"], code);
        assert_eq!(profile.as_ref().map(crosshair::encode).as_deref(), case["again"].as_str(), "{code}");
    }
}

#[test]
fn fixed_and_grouped_numbers() {
    for (n, d, want) in [(0.05, 1, "0.1"), (0.15, 1, "0.1"), (1.005, 2, "1.00"), (2.5, 0, "3"), (-2.5, 0, "-3"), (-0.04, 1, "-0.0"), (99.995, 2, "100.00"), (9.995, 2, "9.99")] {
        assert_eq!(stats::fmt(n, d), want, "{n}");
    }
    assert_eq!(stats::fmt(f64::NAN, 1), "\u{2014}");
    assert_eq!(stats::fmt_int(1234567.0, "tr"), "1.234.567");
    assert_eq!(stats::fmt_int(1234567.0, "en"), "1,234,567");
}

#[test]
fn deathmatch_is_placed_by_score_although_every_player_has_a_team() {
    let player = |id: &str, score: u32| json!({"puuid": id, "team_id": id, "stats": {"score": score, "kills": score / 100, "deaths": 5}});
    let team = |id: &str, won: bool| json!({"team_id": id, "won": won, "rounds": {"won": 1, "lost": 0}});
    let m: Match = serde_json::from_value(json!({
        "metadata": {"match_id": "dm"},
        "players": [player("a", 900), player("b", 2000), player("c", 1500)],
        "teams": [team("a", false), team("b", false), team("c", false)],
    }))
    .unwrap();
    assert!(stats::is_free_for_all(&m));
    let r = stats::match_result(&m, "c");
    assert_eq!((r.placement, r.outcome, r.us, r.them), (Some(2), stats::Outcome::Loss, 15, 5));
    assert_eq!(stats::match_result(&m, "b").outcome, stats::Outcome::Win);
}

#[test]
fn fmt_rounds_the_exact_binary_value() {
    // `toFixed`: 1.005 is stored just below the half, 1.125 and 2.5 exactly on it.
    for (n, digits, want) in [(1.005, 2, "1.00"), (1.125, 2, "1.13"), (2.5, 0, "3"), (-1.45, 1, "-1.4"), (0.999_999_999_999_999_9, 2, "1.00")] {
        assert_eq!(stats::fmt(n, digits), want, "{n}");
    }
}
