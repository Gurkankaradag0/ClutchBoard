use clutchboard_core::crosshair;
use clutchboard_core::game_settings::*;
use clutchboard_core::riot_local::ClientStatus;
use serde_json::json;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

const PUUID: &str = "00000000-0000-0000-0000-00000000000a";

#[derive(Clone)]
struct Fake {
    client: Arc<Mutex<Option<ClientStatus>>>,
    settings: Arc<Mutex<Blob>>,
}

impl Cloud for Fake {
    async fn client_status(&self) -> Result<Option<ClientStatus>, String> {
        Ok(self.client.lock().unwrap().clone())
    }
    async fn settings_get(&self) -> Result<Option<(String, Blob)>, String> {
        let current = self.client.lock().unwrap().as_ref().map(|c| (c.puuid.clone(), self.settings.lock().unwrap().clone()));
        // A real request suspends here: a second writer would read the same settings.
        tokio::task::yield_now().await;
        Ok(current)
    }
    async fn settings_put(&self, _: &str, settings: &Blob) -> Result<(), String> {
        *self.settings.lock().unwrap() = settings.clone();
        Ok(())
    }
}

fn setup(name: &str) -> (PathBuf, Fake, GameSettings<Fake>) {
    let d = std::env::temp_dir().join(format!("cb-core-gs-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    let account = d.join("config").join(format!("{PUUID}-eu"));
    std::fs::create_dir_all(account.join("Windows")).unwrap();
    std::fs::create_dir_all(account.join("WindowsClient")).unwrap();
    std::fs::write(account.join(r"Windows\RiotUserSettings.ini"), "[Settings]\r\nEAresFloatSettingName::MouseSensitivity=0.5\r\n").unwrap();
    let gus = account.join(r"WindowsClient\GameUserSettings.ini");
    std::fs::write(&gus, "[/Script/ShooterGame.ShooterGameUserSettings]\r\nbUseVSync=False\r\nLastConfirmedFullscreenMode=2\r\n").unwrap();
    let mut perms = std::fs::metadata(&gus).unwrap().permissions();
    perms.set_readonly(true);
    std::fs::set_permissions(&gus, perms).unwrap();
    let fake = Fake { client: Default::default(), settings: Default::default() };
    fake.settings.lock().unwrap().insert("floatSettings".into(), json!([{"settingEnum": "EAresFloatSettingName::MouseSensitivity", "value": 0.5}]));
    fake.settings.lock().unwrap().insert("unknownField".into(), json!("kept"));
    let gs = GameSettings::new(fake.clone(), d.join("gs"), ConfigRoot(Some(d.join("config"))), d.join("downloads"));
    (d, fake, gs)
}

fn signed_in(game_running: bool) -> ClientStatus {
    ClientStatus { puuid: PUUID.into(), name: Some("Name".into()), tag: Some("TAG".into()), game_running }
}

fn sens(v: f64) -> Patch {
    Patch { set: vec![Entry { setting_enum: "EAresFloatSettingName::MouseSensitivity".into(), value: json!(v) }], remove: vec![] }
}

#[tokio::test]
async fn pending_edits_wait_for_sign_in() {
    let (_, fake, gs) = setup("pending");
    let account = gs.accounts().remove(0);
    assert_eq!(gs.root.window_mode(PUUID), Some(2));
    for v in [0.6, 0.7] {
        let r = gs.edit_settings(&account, None, &sens(v), None, "mouse").await.unwrap();
        assert_eq!((r.cloud, r.local), (CloudOutcome::Pending, LocalOutcome::Applied));
    }
    let state = gs.state().unwrap();
    assert_eq!(state.pending[PUUID].len(), 1, "patches merge into one job");
    assert!(GameSettings::<Fake>::watcher_active(&state));
    assert_eq!(gs.backups(PUUID).len(), 2);

    *fake.client.lock().unwrap() = Some(signed_in(false));
    let events = gs.watch(Some(&signed_in(false)), "Fallback").await;
    assert!(matches!(&events[..], [WatchEvent::Applied { .. }]), "{events:?}");
    assert!(gs.state().unwrap().pending.is_empty());
    let settings = fake.settings.lock().unwrap();
    assert_eq!(settings["floatSettings"][0]["value"], json!(0.7));
    assert_eq!(settings["unknownField"], json!("kept"));
    assert_eq!(gs.state().unwrap().names[PUUID].name, "Name");
}

#[tokio::test]
async fn default_preset_applies_once_and_video_keeps_the_readonly_flag() {
    let (d, fake, gs) = setup("auto");
    let account = gs.accounts().remove(0);
    let mut gus = Gus::new();
    gus.entry("/Script/ShooterGame.ShooterGameUserSettings".into()).or_default().insert("bUseVSync".into(), "True".into());
    let mut blob = Blob::new();
    blob.insert("stringSettings".into(), json!([{"settingEnum": PROFILE_KEY, "value": json!({"currentProfile": 0, "profiles": [crosshair::default_profile("Mine")]}).to_string()}]));
    let preset = Preset::new("Default", vec![Category::Crosshair, Category::Video], PresetData { blob, gus: Some(gus) }, None);
    let id = preset.id.clone();
    gs.save_preset(preset).unwrap();
    gs.set_default(Some(&id)).unwrap();
    gs.set_auto_enabled(true).unwrap();

    *fake.client.lock().unwrap() = Some(signed_in(false));
    let events = gs.watch(Some(&signed_in(false)), "Fallback").await;
    assert!(matches!(&events[..], [WatchEvent::Applied { crosshair_full: false, .. }]), "{events:?}");
    let file = d.join("config").join(&account.dir).join(r"WindowsClient\GameUserSettings.ini");
    assert!(std::fs::read_to_string(&file).unwrap().contains("bUseVSync=True"));
    assert!(std::fs::metadata(&file).unwrap().permissions().readonly());
    assert_eq!(gs.state().unwrap().applied[PUUID], id);
    // Signed out and back in: nothing left to do.
    assert!(gs.watch(None, "Fallback").await.is_empty());
    assert!(gs.watch(Some(&signed_in(false)), "Fallback").await.is_empty());
}

#[tokio::test]
async fn refuses_writes_while_the_game_runs() {
    let (d, fake, gs) = setup("running");
    let account = gs.accounts().remove(0);
    *fake.client.lock().unwrap() = Some(signed_in(true));
    assert_eq!(gs.local_write(&account.dir, Some("x"), None).await, Err(ERR_GAME_RUNNING.to_owned()));
    assert_eq!(gs.delete_account(&account).await, Err(ERR_GAME_RUNNING.to_owned()));
    assert!(gs.local_write("..\\elsewhere", Some("x"), None).await.is_err());
    *fake.client.lock().unwrap() = None;
    gs.delete_account(&account).await.unwrap();
    assert!(!d.join("config").join(&account.dir).exists());
}

#[test]
fn export_import_and_corrupt_state() {
    let (d, _, gs) = setup("export");
    let preset = Preset::new("a b/c", vec![Category::Mouse], PresetData::default(), None);
    let path = gs.export(&preset).unwrap();
    assert_eq!(path.file_name().unwrap(), "ClutchBoard-a_b_c.json");
    let back = gs.import(&std::fs::read_to_string(path).unwrap()).unwrap();
    assert_eq!((back.name.as_str(), back.categories.as_slice()), ("a b/c", [Category::Mouse].as_slice()));
    assert!(gs.import("{}").is_err());
    let state = d.join("gs").join("state.json");
    std::fs::write(&state, "{oops").unwrap();
    assert!(gs.set_auto_enabled(true).is_err());
    assert_eq!(std::fs::read_to_string(&state).unwrap(), "{oops", "never overwritten");
}

#[tokio::test]
async fn concurrent_rebinds_both_survive_and_both_are_backed_up() {
    let (_, fake, gs) = setup("concurrent");
    let account = gs.accounts().remove(0);
    let client = signed_in(false);
    *fake.client.lock().unwrap() = Some(client.clone());
    let op = |action: &str| vec![KeyOp::Set { character: GENERAL.into(), action: action.into(), index: 0, bind: Bind { key: "F".into(), ..Default::default() } }];
    let (a, b) = tokio::join!(gs.edit_keybinds(&account, Some(&client), op("Jump"), "keys"), gs.edit_keybinds(&account, Some(&client), op("Walk"), "keys"));
    a.unwrap();
    b.unwrap();
    let maps = fake.settings.lock().unwrap()["actionMappings"].clone();
    let names: Vec<&str> = maps.as_array().unwrap().iter().filter_map(|m| m["name"].as_str()).collect();
    assert_eq!(names, ["Jump", "Walk"]);
    assert_eq!(gs.backups(PUUID).len(), 2);
}

#[tokio::test]
async fn restoring_backs_up_first_and_refuses_an_empty_backup() {
    let (_, fake, gs) = setup("restore");
    let account = gs.accounts().remove(0);
    *fake.client.lock().unwrap() = Some(signed_in(false));
    let before = fake.settings.lock().unwrap().clone();
    let empty = Backup { at: 0.0, kind: BackupKind::Cloud, settings: Some(Blob::new()), ini: None, gus: None };
    assert_eq!(gs.restore_backup(&account, &empty).await, Err(ERR_EMPTY_BACKUP.to_owned()));
    assert_eq!(*fake.settings.lock().unwrap(), before);
    assert!(gs.backups(PUUID).is_empty());

    let mut old = Blob::new();
    old.insert("unknownField".into(), json!("older"));
    let backup = Backup { settings: Some(old.clone()), ..empty };
    gs.restore_backup(&account, &backup).await.unwrap();
    assert_eq!(*fake.settings.lock().unwrap(), old);
    assert_eq!(gs.backups(PUUID)[0].settings.as_ref(), Some(&before), "what was replaced");
}
