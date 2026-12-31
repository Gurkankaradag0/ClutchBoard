use clutchboard_core::api::{Api, queue_label};
use clutchboard_core::henrik::{ApiError, Henrik, KeyState};
use std::path::PathBuf;
use std::sync::Arc;

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("cb-core-henrik-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn client(d: &std::path::Path) -> Henrik {
    Henrik::new(d.join("cache"), d.join("settings.json"))
}

#[test]
fn existing_settings_load() {
    for (name, body) in [
        ("plain", r#"{"hdev_api_key":"HDEV-test"}"#.to_owned()),
        ("bom", "\u{feff}{\"hdev_api_key\":\"HDEV-test\"}".to_owned()),
        ("extra", r#"{"hdev_api_key":"HDEV-test","theme":"x","nested":{"a":1}}"#.to_owned()),
    ] {
        let d = dir(name);
        std::fs::write(d.join("settings.json"), body).unwrap();
        let h = client(&d);
        assert!(h.has_key(), "{name}");
        assert_eq!(h.key_state(), KeyState::Loaded);
    }
}

#[test]
fn key_states_are_told_apart() {
    let d = dir("states");
    assert_eq!(client(&d).key_state(), KeyState::Missing);
    std::fs::write(d.join("settings.json"), "{}").unwrap();
    assert_eq!(client(&d).key_state(), KeyState::NoKey);
    std::fs::write(d.join("settings.json"), "{broken").unwrap();
    assert_eq!(client(&d).key_state(), KeyState::Unreadable);
}

#[test]
fn saving_keeps_unknown_fields() {
    let d = dir("save");
    std::fs::write(d.join("settings.json"), "\u{feff}{\"hdev_api_key\":\"HDEV-old\",\"other\":{\"a\":[1,2]}}").unwrap();
    let h = client(&d);
    h.set_key("  HDEV-new ").unwrap();
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(d.join("settings.json")).unwrap()).unwrap();
    assert_eq!(v["hdev_api_key"], "HDEV-new");
    assert_eq!(v["other"]["a"][1], 2);
    h.set_key("").unwrap();
    assert!(!h.has_key());
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(d.join("settings.json")).unwrap()).unwrap();
    assert!(v["hdev_api_key"].is_null());
    assert_eq!(v["other"]["a"][0], 1);
}

#[tokio::test]
async fn cache_serves_without_a_key_and_forget_removes_a_player() {
    let d = dir("cache");
    let h = Arc::new(client(&d));
    let puuid = "00000000-0000-0000-0000-000000000001";
    let path = ["v2", "by-puuid", "account", puuid];
    h.seed_cache(&path, &[], r#"{"data":{"puuid":"x","name":null,"tag":"T","account_level":5}}"#);
    let acc = Api::new(h.clone()).account_by_puuid(puuid).await;
    if h.has_key() {
        return; // a developer key in the environment
    }
    let acc = acc.unwrap();
    assert_eq!((acc.name.as_str(), acc.account_level), ("", 5));
    assert_eq!(h.usage().1.len(), 1);
    h.forget(&[puuid.to_owned()]);
    assert_eq!(h.usage().0, 0);
    assert_eq!(h.get(&path, &[], Some(60), false).await, Err(ApiError::NoKey));
}

#[test]
fn queue_labels() {
    let l = queue_label("skirmish_2v2", "");
    assert_eq!((l.key.as_deref(), l.fallback.as_str()), (Some("modes.skirmish_2v2"), "Skirmish 2v2"));
}
