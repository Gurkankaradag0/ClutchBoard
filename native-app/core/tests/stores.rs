use clutchboard_core::stores::{MAX_RECENT, RecentEntry, Stores, parse_riot_id};
use std::collections::HashMap;
use std::path::PathBuf;

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("cb-core-stores-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn entry(n: usize) -> RecentEntry {
    RecentEntry { name: format!("Name{n}"), tag: "TAG".into(), puuid: format!("p{n}"), region: "eu".into(), ..Default::default() }
}

#[test]
fn recent_limit_keeps_favorites() {
    let s = Stores::open(&dir("limit"));
    s.remember(entry(0));
    s.toggle_favorite("p0");
    let dropped: Vec<String> = (1..=MAX_RECENT + 2).flat_map(|n| s.remember(entry(n))).collect();
    assert_eq!(dropped, ["p1", "p2"]);
    assert_eq!(s.recent().len(), MAX_RECENT + 1);
    // The same Riot ID under another puuid is another player (the ID was given up and taken).
    let dropped = s.remember(RecentEntry { puuid: "new".into(), name: "name0".into(), ..entry(0) });
    assert_eq!(dropped, ["p3"]);
    assert!(!s.recent()[0].favorite);
    assert!(s.recent().iter().any(|e| e.puuid == "p0" && e.favorite));
    assert_eq!(s.clear().len(), MAX_RECENT);
    assert_eq!(s.recent().len(), 1);
}

#[test]
fn reads_062_files_and_merges_the_webview_export() {
    let d = dir("compat");
    std::fs::write(d.join("native-recent.json"), r#"[{"name":"A","tag":"1","puuid":"a","region":"eu","card":"","level":3,"favorite":true,"at":5}]"#).unwrap();
    std::fs::write(d.join("native-preferences.json"), r#"{"language":"tr","match_mode":"unrated"}"#).unwrap();
    std::fs::write(
        d.join("native-imported.json"),
        r#"{"schema_version":1,"values":{"clutchboard:lang":"en","clutchboard:recent":{"state":{"entries":[{"name":"A","tag":"1","puuid":"a","favorite":false,"at":9,"level":4},{"name":"B","tag":"2","puuid":"b","at":7}]},"version":1},"clutchboard:seen":{"state":{"players":{"s":{"puuid":"s","name":"S","tag":"3","seen":1}}},"version":1},"clutchboard:chat-seen":{"*":100,"c":500}}}"#,
    )
    .unwrap();
    let s = Stores::open(&d);
    let recent = s.recent();
    assert_eq!(recent.iter().map(|e| (e.puuid.as_str(), e.favorite, e.level)).collect::<Vec<_>>(), [("a", true, 4), ("b", false, 0)]);
    assert_eq!(s.prefs().lang.as_deref(), Some("tr"));
    assert_eq!(s.prefs().match_mode.as_deref(), Some("unrated"));
    assert_eq!(s.seen_count(), 1);
    assert_eq!(s.chat_seen()["c"], 500);

    let values: HashMap<String, String> = [
        ("clutchboard:recent", r#"{"state":{"entries":[{"name":"C","tag":"3","puuid":"c","favorite":true,"at":1},{"name":"A","tag":"1","puuid":"a","favorite":false,"at":2}]}}"#),
        ("clutchboard:chat-seen", r#"{"*":50,"c":400,"d":2}"#),
        ("clutchboard:lang", "en"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v.to_owned()))
    .collect();
    s.import_local_storage(&values).unwrap();
    let again = Stores::open(&d);
    assert_eq!(again.recent().iter().filter(|e| e.favorite).count(), 2);
    assert_eq!(again.recent().len(), 3);
    assert_eq!(again.prefs().lang.as_deref(), Some("tr"));
    assert_eq!((again.chat_seen()["*"], again.chat_seen()["c"], again.chat_seen()["d"]), (50, 500, 2));
}

#[test]
fn riot_ids() {
    assert_eq!(parse_riot_id(" i love#jett #TR1 "), Some(("i love#jett".into(), "TR1".into())));
    assert_eq!(parse_riot_id("ab#TR1"), None);
    assert_eq!(parse_riot_id("abc"), None);
}

#[cfg(windows)]
#[test]
fn a_locked_store_is_left_alone_and_a_corrupt_one_is_kept_aside() {
    use std::os::windows::fs::OpenOptionsExt;
    let d = dir("unreadable");
    let recent = d.join("recent.json");
    let original = r#"{"version":1,"entries":[]}"#;
    std::fs::write(&recent, original).unwrap();
    std::fs::write(d.join("players.json"), "{broken").unwrap();

    let held = std::fs::OpenOptions::new().read(true).share_mode(0).open(&recent).unwrap();
    let s = Stores::open(&d);
    drop(held);
    s.remember(entry(1));
    assert_eq!(std::fs::read_to_string(&recent).unwrap(), original, "not overwritten for the rest of the session");

    let aside = std::fs::read_dir(&d).unwrap().flatten().find(|f| f.file_name().to_string_lossy().starts_with("players.json.corrupt-"));
    assert_eq!(std::fs::read_to_string(aside.expect("renamed").path()).unwrap(), "{broken");
}
