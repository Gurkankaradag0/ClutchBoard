//! Friends and direct messages: grouping, status lines, unread counts (port of the overlay panels).

use crate::api::queue_label;
use crate::json::nd;
use crate::label::Label;
use crate::riot_local::RiotLocal;
use indexmap::IndexSet;
use serde::Deserialize;
use std::collections::HashMap;
use std::time::Duration;

pub const FRIENDS_POLL: Duration = Duration::from_secs(10);
pub const MESSAGES_POLL: Duration = Duration::from_secs(3);

/// `state` `None` = offline. `product` `mobile` = Riot Mobile. `party`: (size, max).
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Friend {
    #[serde(deserialize_with = "nd")]
    pub puuid: String,
    #[serde(deserialize_with = "nd")]
    pub pid: String,
    #[serde(deserialize_with = "nd")]
    pub game_name: String,
    #[serde(deserialize_with = "nd")]
    pub game_tag: String,
    #[serde(deserialize_with = "nd")]
    pub note: String,
    pub state: Option<String>,
    pub product: Option<String>,
    /// lobby | queue | select | game
    pub activity: Option<String>,
    pub party: Option<(u64, u64)>,
    pub queue: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct FriendList {
    #[serde(default, deserialize_with = "nd")]
    pub me: String,
    #[serde(default, deserialize_with = "nd")]
    pub friends: Vec<Friend>,
}

/// `time` is epoch ms as a string; `cid` of a direct message is the friend's pid.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct ChatMessage {
    #[serde(deserialize_with = "nd")]
    pub id: String,
    #[serde(deserialize_with = "nd")]
    pub cid: String,
    #[serde(deserialize_with = "nd")]
    pub puuid: String,
    #[serde(deserialize_with = "nd")]
    pub body: String,
    #[serde(deserialize_with = "nd")]
    pub time: String,
    #[serde(rename = "type", deserialize_with = "nd")]
    pub kind: String,
}

impl ChatMessage {
    pub fn time_ms(&self) -> i64 {
        self.time.parse().unwrap_or(0)
    }
}

impl RiotLocal {
    pub async fn friend_list(&self) -> Result<Option<FriendList>, String> {
        self.friends().await?.map(|v| serde_json::from_value(v).map_err(|e| format!("friends: {e}"))).transpose()
    }

    /// Oldest first. `cid` `None` = every conversation.
    pub async fn chat_messages(&self, cid: Option<&str>) -> Result<Option<Vec<ChatMessage>>, String> {
        let Some(v) = self.messages(cid).await? else { return Ok(None) };
        let mut list: Vec<ChatMessage> = v.as_array().into_iter().flatten().filter_map(|m| serde_json::from_value(m.clone()).ok()).collect();
        list.sort_by_key(ChatMessage::time_ms);
        Ok(Some(list))
    }
}

/// cid -> messages from the friend newer than the last one read.
pub fn unread_counts(messages: &[ChatMessage], me: &str, seen: &HashMap<String, i64>) -> HashMap<String, usize> {
    let mut out = HashMap::new();
    for m in messages {
        let read = seen.get(&m.cid).or_else(|| seen.get("*")).copied().unwrap_or(0);
        if m.puuid != me && m.time_ms() > read {
            *out.entry(m.cid.clone()).or_insert(0) += 1;
        }
    }
    out
}

fn product_name(product: &str) -> &str {
    match product {
        "valorant" => "VALORANT",
        "league_of_legends" => "League of Legends",
        "tft" => "Teamfight Tactics",
        "riot_client" => "Riot Client",
        "mobile" => "Riot Mobile",
        "bacon" => "Legends of Runeterra",
        "lion" => "2XKO",
        other => other,
    }
}

/// League / TFT queue ids with a translated name (`chat.lolQueues.<id>`).
const LOL_QUEUES: [&str; 15] = ["0", "400", "420", "430", "440", "450", "480", "490", "700", "900", "1700", "1090", "1100", "1130", "1160"];
/// Games get a group each, in this order; unknown ones after.
const GAMES: [&str; 3] = ["valorant", "league_of_legends", "tft"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusIcon {
    /// Green.
    Online,
    /// Blue: in game or queue.
    Playing,
    /// Crescent.
    Away,
    /// Ring.
    Offline,
}

/// Riot Client and Riot Mobile go under "online".
pub fn group_of(f: &Friend) -> &str {
    if f.state.is_none() {
        return "offline";
    }
    match f.product.as_deref() {
        Some(p) if !["", "riot_client", "mobile"].contains(&p) => p,
        _ => "online",
    }
}

pub fn status_icon(f: &Friend) -> StatusIcon {
    match f.state.as_deref() {
        Some("away") => StatusIcon::Away,
        None => StatusIcon::Offline,
        // Riot sets dnd on its own while in a game or queue, so it reads as "busy playing".
        Some(s) if s == "dnd" || f.activity.as_deref().is_some_and(|a| a != "lobby") => StatusIcon::Playing,
        Some(_) => StatusIcon::Online,
    }
}

/// "Away · Riot Mobile", "In game · Party 3/5"; join with " · ". Empty for offline friends.
pub fn status_parts(f: &Friend) -> Vec<Label> {
    let mut out = Vec::new();
    let Some(state) = f.state.as_deref() else { return out };
    if state == "away" {
        out.push(Label::key("chat.away"));
    }
    // The game name is already the group title.
    let group = group_of(f);
    if (group == "online" || group == "offline")
        && let Some(p) = f.product.as_deref().filter(|p| !p.is_empty())
    {
        out.push(Label::raw(product_name(p)));
    }
    if let Some(a) = &f.activity {
        out.push(Label::key(format!("chat.activity.{a}")));
    }
    if let Some(q) = f.queue.as_deref().filter(|q| !q.is_empty()) {
        match q.strip_prefix("lol:") {
            Some(id) if LOL_QUEUES.contains(&id) => out.push(Label::key(format!("chat.lolQueues.{id}"))),
            Some(_) => {}
            None => out.push(queue_label(q, "")),
        }
    }
    if let Some((size, max)) = f.party {
        out.push(Label::key("chat.party").arg("size", size).arg("max", max));
    }
    out
}

/// Close to `localeCompare`: letters first, accents and case only break ties.
fn collation_key(name: &str) -> String {
    name.chars()
        .flat_map(char::to_lowercase)
        .filter(|c| *c != '\u{307}')
        .map(|c| match c {
            'ç' => 'c',
            'ğ' => 'g',
            'ı' | 'í' | 'ì' | 'î' | 'ï' => 'i',
            'ö' | 'ó' | 'ò' | 'ô' | 'õ' | 'ø' => 'o',
            'ş' => 's',
            'ü' | 'ú' | 'ù' | 'û' => 'u',
            'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'ñ' => 'n',
            other => other,
        })
        .collect()
}

#[derive(Debug, Clone)]
pub struct FriendRow {
    pub friend: Friend,
    pub unread: usize,
    pub icon: StatusIcon,
    pub status: Vec<Label>,
}

#[derive(Debug, Clone)]
pub struct FriendGroup {
    /// `valorant`, ..., `online`, `offline`
    pub key: String,
    pub title: Label,
    pub rows: Vec<FriendRow>,
}

/// Non-empty groups; inside each: unread first, then online > busy > away > offline, then name.
pub fn friend_groups(friends: &[Friend], unread: &HashMap<String, usize>) -> Vec<FriendGroup> {
    let order = |f: &Friend| match f.state.as_deref() {
        Some("chat") => 0,
        Some("dnd") => 1,
        Some("away") => 2,
        _ => 3,
    };
    let count = |f: &Friend| unread.get(&f.pid).copied().unwrap_or(0);
    let mut sorted: Vec<&Friend> = friends.iter().collect();
    sorted.sort_by_cached_key(|f| (std::cmp::Reverse(count(f)), order(f), collation_key(&f.game_name), f.game_name.clone()));
    let mut keys: IndexSet<&str> = GAMES.into_iter().collect();
    keys.extend(sorted.iter().map(|f| group_of(f)).filter(|k| *k != "online" && *k != "offline"));
    keys.extend(["online", "offline"]);
    keys.into_iter()
        .filter_map(|key| {
            let rows: Vec<FriendRow> =
                sorted.iter().filter(|f| group_of(f) == key).map(|f| FriendRow { friend: (*f).clone(), unread: count(f), icon: status_icon(f), status: status_parts(f) }).collect();
            let title = match key {
                "online" | "offline" => Label::key(format!("chat.{key}")),
                _ => Label::raw(product_name(key)),
            };
            (!rows.is_empty()).then(|| FriendGroup { key: key.to_owned(), title, rows })
        })
        .collect()
}
