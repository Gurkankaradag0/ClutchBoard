use clutchboard_core::archive::Archive;
use clutchboard_core::henrik::ApiError;
use clutchboard_core::sync::{ArchiveService, MatchSource};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use tokio::sync::Semaphore;

const P: &str = "aaaa";

fn id(n: usize) -> String {
    format!("{n:04x}")
}

/// A puuid and what its pages wait for.
type Hold = Option<(String, Arc<Semaphore>)>;

/// Newest first; `history` grows at the front like Henrik's.
#[derive(Clone, Default)]
struct Fake {
    history: Arc<Mutex<Vec<usize>>>,
    calls: Arc<Mutex<Vec<usize>>>,
    fail: Arc<Mutex<bool>>,
    /// Pages of this player wait for a permit.
    hold: Arc<Mutex<Hold>>,
}

impl MatchSource for Fake {
    async fn page(&self, _: &str, puuid: &str, _: &str, start: usize) -> Result<Vec<Value>, ApiError> {
        self.calls.lock().unwrap().push(start);
        let hold = self.hold.lock().unwrap().clone().filter(|h| h.0 == puuid);
        if let Some((_, open)) = hold {
            drop(open.acquire().await);
        }
        if *self.fail.lock().unwrap() {
            return Err(ApiError::Network { message: "down".into() });
        }
        let history = self.history.lock().unwrap();
        Ok(history.iter().skip(start).take(10).map(|n| json!({"metadata": {"match_id": id(*n)}, "kills": [{"round": 0, "player_locations": [1]}], "rounds": [{"id": 0, "stats": [1]}]})).collect())
    }
}

fn ids(s: &ArchiveService<Fake>) -> Vec<String> {
    ids_of(s, P)
}

fn ids_of(s: &ArchiveService<Fake>, puuid: &str) -> Vec<String> {
    s.state(puuid, "").matches.iter().map(|m| m.id().to_owned()).collect()
}

fn released(s: &ArchiveService<Fake>, puuid: &str) -> bool {
    let state = s.state(puuid, "");
    state.released.is_some() && state.matches.is_empty()
}

#[tokio::test]
async fn sync_load_more_and_forget() {
    let root = std::env::temp_dir().join(format!("cb-core-archive-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let fake = Fake::default();
    *fake.history.lock().unwrap() = (0..25).rev().collect();
    let service = ArchiveService::new(Arc::new(Archive::new(root.clone())), fake.clone());

    // First visit: one page.
    service.ensure("eu", P, "", 0).await;
    assert_eq!(ids(&service), (15..25).rev().map(id).collect::<Vec<_>>());
    assert!(service.state(P, "").has_more);
    service.ensure("eu", P, "", 0).await;
    assert_eq!(fake.calls.lock().unwrap().len(), 1, "fresh enough: no second sync");

    service.load_more("eu", P, "").await;
    service.load_more("eu", P, "").await;
    assert_eq!(ids(&service).len(), 25);
    assert!(!service.state(P, "").has_more);

    // 23 new matches: pages until a known one shows up.
    *fake.history.lock().unwrap() = (0..48).rev().collect();
    fake.calls.lock().unwrap().clear();
    service.ensure("eu", P, "", 1).await;
    assert_eq!(*fake.calls.lock().unwrap(), [0, 10, 20]);
    assert_eq!(ids(&service), (0..48).rev().map(id).collect::<Vec<_>>());
    assert!(!service.state(P, "").has_more);

    // Stored slim, and read back by a new service.
    let file: Value = serde_json::from_slice(&std::fs::read(root.join("matches").join(format!("{}.json", id(3)))).unwrap()).unwrap();
    assert!(file["kills"][0].get("player_locations").is_none());
    assert_eq!(file["rounds"][0]["stats"], json!([]));
    // The list holds a light match; the page still gets the kills.
    let full = service.archive.match_file(&id(3)).unwrap();
    assert_eq!((full.kills.len(), full.rounds.len()), (1, 1));
    *fake.fail.lock().unwrap() = true;
    let again = ArchiveService::new(Arc::new(Archive::new(root.clone())), fake.clone());
    again.ensure("eu", P, "", 0).await;
    assert_eq!(ids(&again).len(), 48);
    assert_eq!(again.state(P, "").error.map(|e| e.kind()), Some("network"));

    again.forget(&[P.to_owned()]);
    again.archive.delete(&[P.to_owned()]).unwrap();
    assert_eq!(std::fs::read_dir(root.join("matches")).unwrap().count(), 0);
}

#[tokio::test]
async fn only_the_last_two_profiles_stay_in_memory() {
    let root = std::env::temp_dir().join(format!("cb-core-lru-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let fake = Fake::default();
    *fake.history.lock().unwrap() = (0..10).rev().collect();
    let service = ArchiveService::new(Arc::new(Archive::new(root.clone())), fake.clone());
    service.ensure("eu", "aaaa", "", 0).await;
    let first = ids_of(&service, "aaaa");
    service.ensure("eu", "bbbb", "", 0).await;
    // Both profiles share the parsed matches.
    assert!(Arc::ptr_eq(&service.state("aaaa", "").matches[0], &service.state("bbbb", "").matches[0]));
    service.ensure("eu", "cccc", "", 0).await;
    assert!(released(&service, "aaaa"));
    assert_eq!(ids_of(&service, "bbbb"), first);
    assert_eq!(ids_of(&service, "cccc"), first);

    // Opened again: the same view, from disk.
    service.reload("aaaa", "").await;
    assert_eq!(ids_of(&service, "aaaa"), first);
    service.ensure("eu", "aaaa", "", 0).await;
    assert_eq!(fake.calls.lock().unwrap().len(), 3, "no request for a profile synced just now");
    assert!(released(&service, "bbbb"));

    service.release().await;
    assert!(released(&service, "aaaa") && released(&service, "cccc"));
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn a_profile_being_synced_is_not_dropped() {
    let root = std::env::temp_dir().join(format!("cb-core-busy-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let fake = Fake::default();
    *fake.history.lock().unwrap() = (0..10).rev().collect();
    let service = Arc::new(ArchiveService::new(Arc::new(Archive::new(root.clone())), fake.clone()));
    service.ensure("eu", "aaaa", "", 0).await;

    let open = Arc::new(Semaphore::new(0));
    *fake.hold.lock().unwrap() = Some(("aaaa".into(), open.clone()));
    *fake.history.lock().unwrap() = (0..12).rev().collect();
    let running = tokio::spawn({
        let service = service.clone();
        async move { service.ensure("eu", "aaaa", "", 1).await }
    });
    while !service.state("aaaa", "").syncing {
        tokio::task::yield_now().await;
    }
    service.ensure("eu", "bbbb", "", 0).await;
    service.ensure("eu", "cccc", "", 0).await;
    service.release().await;
    assert!(!released(&service, "aaaa"));
    assert!(released(&service, "bbbb"));

    open.add_permits(10);
    running.await.unwrap();
    assert_eq!(ids_of(&service, "aaaa").len(), 12);
    std::fs::remove_dir_all(root).unwrap();
}

/// Nothing known within 300 matches: the list starts over.
#[tokio::test]
async fn gap_starts_over() {
    let root = std::env::temp_dir().join(format!("cb-core-gap-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let fake = Fake::default();
    *fake.history.lock().unwrap() = (0..10).rev().collect();
    let service = ArchiveService::new(Arc::new(Archive::new(root)), fake.clone());
    service.ensure("eu", P, "", 0).await;
    *fake.history.lock().unwrap() = (0..500).rev().collect();
    service.ensure("eu", P, "", 1).await;
    assert_eq!(ids(&service).len(), 300);
    assert!(service.state(P, "").has_more);
}

#[tokio::test]
async fn an_archived_match_opens_from_disk_without_a_request() {
    use clutchboard_core::henrik::ApiError;
    let root = std::env::temp_dir().join(format!("cb-core-detail-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let id = "11111111-2222-3333-4444-555555555555";
    let matches = root.join("data").join("archive").join("matches");
    std::fs::create_dir_all(&matches).unwrap();
    std::fs::write(matches.join(format!("{id}.json")), format!(r#"{{"metadata":{{"match_id":"{id}","region":"eu"}}}}"#)).unwrap();
    let paths = clutchboard_core::CorePaths { data: root.join("data"), cache: root.join("cache"), local_app_data: None, downloads: root.clone() };
    // No key: anything that reaches Henrik fails.
    let core = clutchboard_core::Core::new(paths);
    assert_eq!(core.match_detail("eu", id).await.unwrap().id(), id);
    assert_eq!(core.match_detail("eu", "99999999-2222-3333-4444-555555555555").await.unwrap_err(), ApiError::NoKey);
}
