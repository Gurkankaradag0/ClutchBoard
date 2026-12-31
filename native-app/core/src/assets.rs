//! valorant-api.com: image URLs (uuids match the ids Henrik returns) and the static content the
//! app looks things up in, cached in memory per language for the session.

use crate::json::{lenient, nd};
use indexmap::IndexMap;
use serde::{Deserialize, de::DeserializeOwned};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const MEDIA: &str = "https://media.valorant-api.com";
const API: &str = "https://valorant-api.com/v1";
/// Current competitive tier table (last entry of `/v1/competitivetiers`); update if Riot ships a
/// new one.
const TIER_TABLE: &str = "03621f52-342b-cf4e-4f86-9350a49c6d04";

/// Image URLs.
pub mod img {
    use super::{MEDIA, TIER_TABLE};
    use crate::local::{ExpressionItem, ExpressionKind};

    pub fn agent(id: &str) -> String {
        format!("{MEDIA}/agents/{id}/displayicon.png")
    }
    pub fn agent_portrait(id: &str) -> String {
        format!("{MEDIA}/agents/{id}/fullportrait.png")
    }
    pub fn map(id: &str) -> String {
        format!("{MEDIA}/maps/{id}/listviewicon.png")
    }
    pub fn map_splash(id: &str) -> String {
        format!("{MEDIA}/maps/{id}/splash.png")
    }
    pub fn weapon(id: &str) -> String {
        format!("{MEDIA}/weapons/{id}/displayicon.png")
    }
    pub fn weapon_kill(id: &str) -> String {
        format!("{MEDIA}/weapons/{id}/killstreamicon.png")
    }
    pub fn card_small(id: &str) -> String {
        format!("{MEDIA}/playercards/{id}/smallart.png")
    }
    pub fn card_wide(id: &str) -> String {
        format!("{MEDIA}/playercards/{id}/wideart.png")
    }
    pub fn card_large(id: &str) -> String {
        format!("{MEDIA}/playercards/{id}/largeart.png")
    }
    /// Tiers 0-2 are unranked and share one icon.
    pub fn tier(tier: i64) -> String {
        format!("{MEDIA}/competitivetiers/{TIER_TABLE}/{}/largeicon.png", if tier < 3 { 0 } else { tier })
    }
    pub fn tier_small(tier: i64) -> String {
        format!("{MEDIA}/competitivetiers/{TIER_TABLE}/{}/smallicon.png", if tier < 3 { 0 } else { tier })
    }
    pub fn buddy(level_id: &str) -> String {
        format!("{MEDIA}/buddylevels/{level_id}/displayicon.png")
    }
    pub fn expression(e: &ExpressionItem) -> String {
        let kind = match e.kind {
            ExpressionKind::Spray => "sprays",
            ExpressionKind::Flex => "flex",
        };
        format!("{MEDIA}/{kind}/{}/displayicon.png", e.id)
    }
    pub fn level_border(id: &str) -> String {
        format!("{MEDIA}/levelborders/{id}/levelnumberappearance.png")
    }
}

lenient! {
    pub struct TierRow {
        pub tier: i64,
        #[serde(rename = "tierName")]
        pub tier_name: String,
        /// `RRGGBBAA`
        pub color: String,
    }
}

/// `#rrggbb`
pub fn tier_color(row: &TierRow) -> Option<String> {
    Some(format!("#{}", row.color.get(..6)?))
}

lenient! {
    pub struct AgentInfo {
        pub uuid: String,
        #[serde(rename = "displayName")]
        pub display_name: String,
        #[serde(rename = "developerName")]
        pub developer_name: String,
        #[serde(rename = "displayIcon")]
        pub display_icon: String,
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Chroma {
    uuid: String,
    #[serde(rename = "displayName", deserialize_with = "nd")]
    name: String,
    #[serde(rename = "displayIcon")]
    icon: Option<String>,
    #[serde(rename = "fullRender")]
    render: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Level {
    uuid: String,
    #[serde(rename = "displayIcon")]
    icon: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Skin {
    uuid: String,
    #[serde(rename = "displayName", deserialize_with = "nd")]
    name: String,
    #[serde(rename = "displayIcon")]
    icon: Option<String>,
    #[serde(rename = "contentTierUuid")]
    content_tier: Option<String>,
    #[serde(deserialize_with = "nd")]
    chromas: Vec<Chroma>,
    #[serde(deserialize_with = "nd")]
    levels: Vec<Level>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Shop {
    cost: i64,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Weapon {
    uuid: String,
    #[serde(rename = "displayName", deserialize_with = "nd")]
    name: String,
    #[serde(deserialize_with = "nd")]
    category: String,
    #[serde(rename = "displayIcon", deserialize_with = "nd")]
    icon: String,
    #[serde(rename = "shopData")]
    shop: Option<Shop>,
    #[serde(deserialize_with = "nd")]
    skins: Vec<Skin>,
}

#[derive(Deserialize)]
struct ContentTier {
    uuid: String,
    #[serde(rename = "highlightColor", default, deserialize_with = "nd")]
    color: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SkinInfo {
    pub weapon_id: String,
    pub weapon_name: String,
    pub category: String,
    pub cost: i64,
    pub skin_name: String,
    pub image: String,
    /// `#rrggbb`
    pub tier_color: Option<String>,
}

const CATEGORY_ORDER: [&str; 7] = ["Sidearm", "SMG", "Shotgun", "Rifle", "Sniper", "Heavy", "Melee"];

/// Buy menu columns (categories top to bottom).
pub const BUY_MENU: [&[&str]; 4] = [&["Sidearm", "Melee"], &["SMG", "Shotgun"], &["Rifle"], &["Sniper", "Heavy"]];

pub fn category_rank(category: &str) -> i32 {
    let c = category.replace("EEquippableCategory::", "");
    CATEGORY_ORDER.iter().position(|x| *x == c).map_or(-1, |i| i as i32)
}

/// chroma/skin/level uuid -> image + name; `order` is the buy menu order (category, price).
#[derive(Debug, Default)]
pub struct SkinIndex {
    pub by_id: HashMap<String, SkinInfo>,
    pub weapons: IndexMap<String, SkinInfo>,
    pub order: Vec<String>,
}

impl SkinIndex {
    pub fn resolve(&self, e: &crate::local::Equipped) -> Option<&SkinInfo> {
        let get = |id: &Option<String>| id.as_ref().filter(|i| !i.is_empty()).and_then(|i| self.by_id.get(&i.to_lowercase()));
        get(&e.chroma_id).or_else(|| get(&e.skin_id)).or_else(|| self.weapons.get(&e.weapon_id))
    }

    fn build(weapons: Vec<Weapon>, tiers: Vec<ContentTier>) -> Self {
        let colors: HashMap<String, String> = tiers.into_iter().filter_map(|t| Some((t.uuid, format!("#{}", t.color.get(..6)?)))).collect();
        let mut index = Self::default();
        for w in weapons {
            let base = SkinInfo {
                weapon_id: w.uuid.clone(),
                weapon_name: w.name.clone(),
                category: w.category.replace("EEquippableCategory::", ""),
                cost: w.shop.as_ref().map_or(0, |s| s.cost),
                skin_name: w.name.clone(),
                image: w.icon.clone(),
                tier_color: None,
            };
            index.weapons.insert(w.uuid.clone(), base.clone());
            for s in w.skins {
                let info = |image: Option<&String>| SkinInfo {
                    skin_name: s.name.clone(),
                    image: image.or(s.icon.as_ref()).unwrap_or(&w.icon).clone(),
                    tier_color: s.content_tier.as_ref().and_then(|t| colors.get(t).cloned()),
                    ..base.clone()
                };
                let first = s.chromas.first().and_then(|c| c.render.as_ref());
                index.by_id.insert(s.uuid.clone(), info(first.or(s.icon.as_ref())));
                for c in &s.chromas {
                    let mut i = info(c.render.as_ref().or(c.icon.as_ref()));
                    if !c.name.is_empty() {
                        i.skin_name = c.name.clone();
                    }
                    index.by_id.insert(c.uuid.clone(), i);
                }
                for l in &s.levels {
                    index.by_id.insert(l.uuid.clone(), info(first.or(l.icon.as_ref())));
                }
            }
        }
        let mut order: Vec<&SkinInfo> = index.weapons.values().collect();
        order.sort_by_key(|w| (category_rank(&w.category), w.cost));
        index.order = order.into_iter().map(|w| w.weapon_id.clone()).collect();
        index
    }
}

fn api_lang(lang: &str) -> &'static str {
    if lang.starts_with("tr") { "tr-TR" } else { "en-US" }
}

type Cache<T> = Mutex<HashMap<String, Arc<T>>>;

pub struct Assets {
    http: reqwest::Client,
    tiers: Cache<IndexMap<i64, TierRow>>,
    agents: Cache<Vec<AgentInfo>>,
    titles: Cache<Option<String>>,
    skins: Cache<SkinIndex>,
}

fn cached<T>(cache: &Cache<T>, key: &str) -> Option<Arc<T>> {
    cache.lock().unwrap().get(key).cloned()
}

fn keep<T>(cache: &Cache<T>, key: String, value: T) -> Arc<T> {
    let value = Arc::new(value);
    cache.lock().unwrap().insert(key, value.clone());
    value
}

#[derive(Deserialize)]
struct Envelope<T> {
    data: T,
}

#[derive(Deserialize)]
struct TierTable {
    uuid: String,
    #[serde(default)]
    tiers: Vec<TierRow>,
}

#[derive(Deserialize)]
struct Title {
    #[serde(rename = "titleText")]
    text: Option<String>,
}

impl Default for Assets {
    fn default() -> Self {
        Self::new()
    }
}

impl Assets {
    pub fn new() -> Self {
        Self {
            http: reqwest::Client::builder().timeout(Duration::from_secs(20)).build().expect("reqwest client"),
            tiers: Default::default(),
            agents: Default::default(),
            titles: Default::default(),
            skins: Default::default(),
        }
    }

    async fn get<T: DeserializeOwned>(&self, url: &str) -> Result<T, String> {
        let once = || async {
            let res = self.http.get(url).send().await.map_err(|e| format!("valorant-api: {e}"))?;
            if !res.status().is_success() {
                return Err(format!("valorant-api {}", res.status().as_u16()));
            }
            res.json::<Envelope<T>>().await.map(|e| e.data).map_err(|e| format!("valorant-api: {e}"))
        };
        match once().await {
            Err(_) => once().await,
            ok => ok,
        }
    }

    pub async fn tiers(&self, lang: &str) -> Result<Arc<IndexMap<i64, TierRow>>, String> {
        let lang = api_lang(lang);
        if let Some(hit) = cached(&self.tiers, lang) {
            return Ok(hit);
        }
        let tables: Vec<TierTable> = self.get(&format!("{API}/competitivetiers?language={lang}")).await?;
        let table = tables.iter().position(|t| t.uuid == TIER_TABLE).or_else(|| tables.len().checked_sub(1));
        let rows = table.map(|i| tables[i].tiers.iter().map(|r| (r.tier, r.clone())).collect()).unwrap_or_default();
        Ok(keep(&self.tiers, lang.into(), rows))
    }

    pub async fn agents(&self, lang: &str) -> Result<Arc<Vec<AgentInfo>>, String> {
        let lang = api_lang(lang);
        if let Some(hit) = cached(&self.agents, lang) {
            return Ok(hit);
        }
        let list = self.get(&format!("{API}/agents?isPlayableCharacter=true&language={lang}")).await?;
        Ok(keep(&self.agents, lang.into(), list))
    }

    /// Text of a player title; `None` for the empty title.
    pub async fn title(&self, id: &str, lang: &str) -> Result<Arc<Option<String>>, String> {
        let lang = api_lang(lang);
        let key = format!("{id}/{lang}");
        if let Some(hit) = cached(&self.titles, &key) {
            return Ok(hit);
        }
        if !id.chars().all(|c| c.is_ascii_hexdigit() || c == '-') {
            return Err("invalid title id".into());
        }
        let title: Title = self.get(&format!("{API}/playertitles/{id}?language={lang}")).await?;
        Ok(keep(&self.titles, key, title.text))
    }

    pub async fn skins(&self, lang: &str) -> Result<Arc<SkinIndex>, String> {
        let lang = api_lang(lang);
        if let Some(hit) = cached(&self.skins, lang) {
            return Ok(hit);
        }
        let weapons_url = format!("{API}/weapons?language={lang}");
        let tiers_url = format!("{API}/contenttiers");
        let (weapons, tiers) = futures_util::future::join(self.get::<Vec<Weapon>>(&weapons_url), self.get::<Vec<ContentTier>>(&tiers_url)).await;
        Ok(keep(&self.skins, lang.into(), SkinIndex::build(weapons?, tiers?)))
    }
}
