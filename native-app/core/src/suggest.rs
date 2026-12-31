//! Search autocomplete from recent searches and seen players.

use crate::stores::{RecentEntry, SeenPlayer};
use indexmap::IndexMap;
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Favorite,
    Recent,
    Seen,
}

#[derive(Debug, Clone, Serialize)]
pub struct Suggestion {
    pub puuid: String,
    pub name: String,
    pub tag: String,
    pub card: String,
    pub tier: Option<i64>,
    pub tier_name: Option<String>,
    pub region: String,
    pub source: Source,
}

const LIMIT: usize = 8;

fn from_recent(e: &RecentEntry) -> Suggestion {
    Suggestion {
        puuid: e.puuid.clone(),
        name: e.name.clone(),
        tag: e.tag.clone(),
        card: e.card.clone(),
        tier: e.tier,
        tier_name: e.tier_name.clone(),
        region: e.region.clone(),
        source: if e.favorite { Source::Favorite } else { Source::Recent },
    }
}

/// "Name" matches every name with that prefix (one row per tag); "Name#ta" matches that exact name
/// with tags starting with "ta". Prefix beats substring, then favorite > recent > seen, then newest.
pub fn suggest(raw: &str, recent: &[RecentEntry], seen: &IndexMap<String, SeenPlayer>) -> Vec<Suggestion> {
    let q = raw.trim().to_lowercase();
    if q.is_empty() {
        return recent.iter().take(5).map(from_recent).collect();
    }
    let (q_name, q_tag) = match q.split_once('#') {
        Some((n, t)) => (n, Some(t)),
        None => (q.as_str(), None),
    };
    // 0 = prefix, 1 = contains.
    let rank = |name: &str, tag: &str| -> Option<u8> {
        let n = name.to_lowercase();
        if let Some(q_tag) = q_tag {
            return (n == q_name && tag.to_lowercase().starts_with(q_tag)).then_some(0);
        }
        if n.starts_with(q_name) {
            return Some(0);
        }
        (q_name.encode_utf16().count() >= 3 && n.contains(q_name)).then_some(1)
    };

    let mut pool: IndexMap<&str, (Suggestion, u64)> = IndexMap::new();
    for e in recent {
        pool.insert(&e.puuid, (from_recent(e), e.at));
    }
    for p in seen.values() {
        pool.entry(&p.puuid).or_insert_with(|| {
            let s = Suggestion {
                puuid: p.puuid.clone(),
                name: p.name.clone(),
                tag: p.tag.clone(),
                card: p.card.clone(),
                tier: Some(p.tier),
                tier_name: Some(p.tier_name.clone()),
                region: p.region.clone(),
                source: Source::Seen,
            };
            (s, p.seen.max(0) as u64)
        });
    }

    // A former name finds the player too; the row shows the current one.
    let best = |s: &Suggestion| {
        let former = seen.get(&s.puuid).into_iter().flat_map(|p| &p.former);
        rank(&s.name, &s.tag).into_iter().chain(former.filter_map(|f| rank(&f.name, &f.tag))).min()
    };
    let mut hits: Vec<(u8, Source, u64, Suggestion)> = pool.into_values().filter_map(|(s, at)| best(&s).map(|r| (r, s.source, at, s))).collect();
    hits.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)).then(b.2.cmp(&a.2)));
    hits.into_iter().take(LIMIT).map(|h| h.3).collect()
}
