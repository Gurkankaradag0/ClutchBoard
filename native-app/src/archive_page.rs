use crate::henrik::Henrik;
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

pub const PAGE_SIZE: usize = 10;

pub struct ArchivePage {
    pub total: usize,
    pub complete: bool,
    pub matches: Vec<Value>,
}

#[derive(Clone, Debug)]
pub struct WeaponKills {
    pub id: String,
    pub name: String,
    pub kills: u64,
}

/// Aggregate a player's weapon kills from the selected mode's archived match files. Reads one
/// match at a time and retains only the weapon counters, never a collection of match payloads.
pub fn weapon_kills(root: &Path, puuid: &str, mode: &str) -> Result<Vec<WeaponKills>, String> {
    if !safe_id(puuid) {
        return Err("Invalid player id".into());
    }
    let path = root.join("lists").join(format!("{puuid}.json"));
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.to_string()),
    };
    let index: Value =
        serde_json::from_str(&text).map_err(|error| format!("Invalid archive index: {error}"))?;
    let key = if mode.is_empty() { "all" } else { mode };
    let Some(ids) = index[key]["ids"].as_array() else {
        return Ok(Vec::new());
    };
    let mut counts: BTreeMap<String, WeaponKills> = BTreeMap::new();
    for id in ids
        .iter()
        .filter_map(Value::as_str)
        .filter(|id| safe_id(id))
    {
        let Some(bytes) = std::fs::read(root.join("matches").join(format!("{id}.json"))).ok()
        else {
            continue;
        };
        let Ok(game) = serde_json::from_slice::<Value>(&bytes) else {
            continue;
        };
        for kill in game["kills"].as_array().into_iter().flatten() {
            if kill.pointer("/killer/puuid").and_then(Value::as_str) != Some(puuid)
                || kill.pointer("/victim/puuid").and_then(Value::as_str) == Some(puuid)
            {
                continue;
            }
            let weapon = &kill["weapon"];
            if weapon["type"].as_str() != Some("Weapon") {
                continue;
            }
            let (Some(id), Some(name)) = (weapon["id"].as_str(), weapon["name"].as_str()) else {
                continue;
            };
            let row = counts.entry(id.to_owned()).or_insert_with(|| WeaponKills {
                id: id.to_owned(),
                name: name.to_owned(),
                kills: 0,
            });
            row.kills += 1;
        }
    }
    let mut rows: Vec<_> = counts.into_values().collect();
    rows.sort_by(|a, b| b.kills.cmp(&a.kills).then_with(|| a.name.cmp(&b.name)));
    rows.truncate(6);
    Ok(rows)
}

#[derive(Clone)]
struct ArchiveList {
    ids: Vec<String>,
    complete: bool,
}

fn safe_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
}

/// Reads one list index and at most ten match files. Match payloads outside this page never enter
/// memory. `mode` is the archive key used by the existing app (`all` for an empty filter).
pub fn load_page(
    root: &Path,
    puuid: &str,
    mode: &str,
    offset: usize,
) -> Result<ArchivePage, String> {
    if !safe_id(puuid) {
        return Err("Invalid player id".into());
    }
    let path = root.join("lists").join(format!("{puuid}.json"));
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(ArchivePage {
                total: 0,
                complete: false,
                matches: Vec::new(),
            });
        }
        Err(error) => return Err(error.to_string()),
    };
    let index: Value =
        serde_json::from_str(&text).map_err(|error| format!("Invalid archive index: {error}"))?;
    let key = if mode.is_empty() { "all" } else { mode };
    let list = &index[key];
    let ids = list["ids"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let total = ids.len();
    let complete = list["complete"].as_bool().unwrap_or(false);
    let matches_root = root.join("matches");
    let matches = ids
        .iter()
        .skip(offset)
        .take(PAGE_SIZE)
        .filter_map(Value::as_str)
        .filter(|id| safe_id(id))
        .filter_map(|id| read_match(&matches_root, id))
        .collect();
    Ok(ArchivePage {
        total,
        complete,
        matches,
    })
}

/// Refresh the newest matches until this mode meets an id already stored on disk. A first visit
/// downloads one page. Each response is slimmed and written before the next request starts.
pub async fn sync_latest(
    root: &Path,
    puuid: &str,
    region: &str,
    mode: &str,
    henrik: &Henrik,
) -> Result<(), String> {
    if !safe_id(puuid) {
        return Err("Invalid player id".into());
    }
    let index_path = root.join("lists").join(format!("{puuid}.json"));
    let mut indexes = read_indexes(&index_path)?;
    let key = mode_key(mode);
    let old = indexes.get(key).cloned().unwrap_or(ArchiveList {
        ids: Vec::new(),
        complete: false,
    });
    let known: HashSet<&str> = old.ids.iter().map(String::as_str).collect();
    let mut fresh_ids = Vec::new();
    let mut joined = false;
    let mut complete = old.complete;

    for start in (0..300).step_by(PAGE_SIZE) {
        let page = fetch_matches(region, puuid, mode, start, henrik).await?;
        let seen_at = page
            .iter()
            .position(|item| match_id(item).is_some_and(|id| known.contains(id)));
        let new_count = seen_at.unwrap_or(page.len());
        for item in page.iter().take(new_count) {
            let Some(id) = match_id(item) else { continue };
            if !safe_id(id) {
                continue;
            }
            write_slim(root, id, item)?;
            fresh_ids.push(id.to_owned());
        }
        if seen_at.is_some() || old.ids.is_empty() || page.len() < PAGE_SIZE {
            joined = true;
            if old.ids.is_empty() && page.len() < PAGE_SIZE {
                complete = true;
            }
            break;
        }
    }

    fresh_ids.extend(old.ids);
    indexes.insert(
        key.to_owned(),
        ArchiveList {
            ids: fresh_ids,
            complete: joined && complete,
        },
    );
    write_indexes(&index_path, &indexes)
}

/// Fetch and persist one page beyond the currently archived ids. It returns the new total and
/// completion marker; the caller then reads the requested page back from disk.
pub async fn fetch_older_page(
    root: &Path,
    puuid: &str,
    region: &str,
    mode: &str,
    henrik: &Henrik,
) -> Result<(usize, bool), String> {
    if !safe_id(puuid) {
        return Err("Invalid player id".into());
    }
    let index_path = root.join("lists").join(format!("{puuid}.json"));
    let mut indexes = read_indexes(&index_path)?;
    let key = mode_key(mode);
    let mut list = indexes.get(key).cloned().unwrap_or(ArchiveList {
        ids: Vec::new(),
        complete: false,
    });
    if list.complete {
        return Ok((list.ids.len(), true));
    }

    let start = list.ids.len();
    let page = fetch_matches(region, puuid, mode, start, henrik).await?;
    let mut known: HashSet<String> = list.ids.iter().cloned().collect();
    let mut added = 0;
    for item in &page {
        let Some(id) = match_id(item) else { continue };
        if !safe_id(id) {
            continue;
        }
        write_slim(root, id, item)?;
        if known.insert(id.to_owned()) {
            list.ids.push(id.to_owned());
            added += 1;
        }
    }
    if page.len() < PAGE_SIZE || added == 0 {
        list.complete = true;
    }
    let result = (list.ids.len(), list.complete);
    indexes.insert(key.to_owned(), list);
    write_indexes(&index_path, &indexes)?;
    Ok(result)
}

async fn fetch_matches(
    region: &str,
    puuid: &str,
    mode: &str,
    start: usize,
    henrik: &Henrik,
) -> Result<Vec<Value>, String> {
    let mut query = vec![
        ("size".to_owned(), PAGE_SIZE.to_string()),
        ("start".to_owned(), start.to_string()),
    ];
    if !mode.is_empty() {
        query.push(("mode".to_owned(), mode.to_owned()));
    }
    let response = henrik
        .get(
            &[
                "v4".into(),
                "by-puuid".into(),
                "matches".into(),
                region.into(),
                "pc".into(),
                puuid.into(),
            ],
            &query,
            Some(0),
            true,
        )
        .await
        .map_err(|error| format!("HenrikDev match request failed: {error:?}"))?;
    Ok(response
        .get("data")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default())
}

fn mode_key(mode: &str) -> &str {
    if mode.is_empty() {
        "all"
    } else {
        mode
    }
}

fn match_id(value: &Value) -> Option<&str> {
    value.pointer("/metadata/match_id").and_then(Value::as_str)
}

fn write_slim(root: &Path, id: &str, value: &Value) -> Result<(), String> {
    let dir = root.join("matches");
    std::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    let path = dir.join(format!("{id}.json"));
    if path.exists() {
        return Ok(());
    }
    let mut slim = value.clone();
    if let Some(kills) = slim.get_mut("kills").and_then(Value::as_array_mut) {
        for kill in kills {
            if let Some(object) = kill.as_object_mut() {
                object.remove("player_locations");
            }
        }
    }
    if let Some(rounds) = slim.get_mut("rounds").and_then(Value::as_array_mut) {
        for round in rounds {
            if let Some(object) = round.as_object_mut() {
                object.insert("stats".into(), Value::Array(Vec::new()));
            }
        }
    }
    let bytes = serde_json::to_vec(&slim).map_err(|error| error.to_string())?;
    std::fs::write(path, bytes).map_err(|error| error.to_string())
}

fn read_indexes(path: &Path) -> Result<std::collections::BTreeMap<String, ArchiveList>, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Default::default()),
        Err(error) => return Err(error.to_string()),
    };
    let value: Value =
        serde_json::from_str(&text).map_err(|error| format!("Invalid archive index: {error}"))?;
    let mut indexes = std::collections::BTreeMap::new();
    if let Some(object) = value.as_object() {
        for (key, entry) in object {
            let ids = entry
                .get("ids")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .filter(|id| safe_id(id))
                .map(str::to_owned)
                .collect();
            let complete = entry
                .get("complete")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            indexes.insert(key.clone(), ArchiveList { ids, complete });
        }
    }
    Ok(indexes)
}

fn write_indexes(
    path: &Path,
    indexes: &std::collections::BTreeMap<String, ArchiveList>,
) -> Result<(), String> {
    let parent = path.parent().ok_or("Invalid archive path")?;
    std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    let mut value = serde_json::Map::new();
    for (key, list) in indexes {
        value.insert(
            key.clone(),
            serde_json::json!({ "ids": list.ids, "complete": list.complete }),
        );
    }
    let temp = path.with_extension("json.tmp");
    let bytes = serde_json::to_vec(&Value::Object(value)).map_err(|error| error.to_string())?;
    std::fs::write(&temp, bytes).map_err(|error| error.to_string())?;
    std::fs::rename(temp, path).map_err(|error| error.to_string())
}

fn read_match(root: &Path, id: &str) -> Option<Value> {
    let path: PathBuf = root.join(format!("{id}.json"));
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}
