//! Match and aggregate statistics. Pure functions: compute once per data
//! change (`ArchiveState::version`), not per frame.

use crate::json::js_round;
use crate::listmatch::MatchView;
use crate::models::{Match, MatchPlayer, StoredMatch};
use indexmap::{IndexMap, IndexSet};
use serde::Serialize;
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    Win,
    Loss,
    Draw,
}

impl Outcome {
    /// Label key `match.<outcome>`.
    pub fn key(self) -> &'static str {
        match self {
            Self::Win => "match.win",
            Self::Loss => "match.loss",
            Self::Draw => "match.draw",
        }
    }
}

pub fn ratio(a: f64, b: f64) -> f64 {
    if b > 0.0 { a / b } else { 0.0 }
}

pub fn pct(a: f64, b: f64) -> f64 {
    ratio(a, b) * 100.0
}

/// Kills per death; the kill count with no deaths (scoreboard and match rows).
pub fn kd(kills: i64, deaths: i64) -> f64 {
    if deaths != 0 { kills as f64 / deaths as f64 } else { kills as f64 }
}

pub fn round_count<M: MatchView + ?Sized>(m: &M) -> usize {
    if m.listed_rounds() > 0 {
        return m.listed_rounds();
    }
    m.teams().iter().map(|t| t.rounds.won + t.rounds.lost).max().unwrap_or(1).max(1) as usize
}

pub fn find_player<'a, M: MatchView + ?Sized>(m: &'a M, puuid: &str) -> Option<&'a MatchPlayer> {
    m.players().iter().find(|p| p.puuid == puuid)
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct MatchResult {
    pub outcome: Outcome,
    /// Rounds; kills / deaths in deathmatch.
    pub us: i64,
    pub them: i64,
    /// Deathmatch only.
    pub placement: Option<usize>,
}

/// Deathmatch: Henrik v4 gives every player a team of their own, so there are no two sides.
pub fn is_free_for_all<M: MatchView + ?Sized>(m: &M) -> bool {
    m.players().len() > 2 && m.teams().len() == m.players().len()
}

/// Player's team score first. Deathmatch has no teams, so placement 1 counts as a win.
pub fn match_result<M: MatchView + ?Sized>(m: &M, puuid: &str) -> MatchResult {
    let me = find_player(m, puuid);
    let mine = me.and_then(|me| m.teams().iter().find(|t| t.team_id == me.team_id));
    match mine {
        Some(mine) if m.teams().len() >= 2 && !is_free_for_all(m) => {
            // Use `won`: a surrendered match can end level (3-3). A draw means neither team won.
            let outcome = if mine.won {
                Outcome::Win
            } else if m.teams().iter().any(|t| t.won) {
                Outcome::Loss
            } else {
                Outcome::Draw
            };
            MatchResult { outcome, us: mine.rounds.won, them: mine.rounds.lost, placement: None }
        }
        _ => {
            let mut sorted: Vec<&MatchPlayer> = m.players().iter().collect();
            sorted.sort_by_key(|p| std::cmp::Reverse(p.stats.score));
            let placement = sorted.iter().position(|p| p.puuid == puuid).map_or(0, |i| i + 1);
            MatchResult { outcome: if placement == 1 { Outcome::Win } else { Outcome::Loss }, us: me.map_or(0, |p| p.stats.kills), them: me.map_or(0, |p| p.stats.deaths), placement: Some(placement) }
        }
    }
}

#[derive(Debug, Clone)]
pub struct Line<'a> {
    pub player: &'a MatchPlayer,
    /// Riot Performance Score (0-500); `None` before patch 13.06.
    pub perf: Option<f64>,
    pub grade: Option<&'a str>,
    pub acs: f64,
    pub adr: f64,
    pub hs: f64,
    pub kast: f64,
    pub fk: u32,
    pub fd: u32,
    pub plus_minus: i64,
    pub multi_kills: u32,
}

/// A death counts as traded (the T in KAST) if a teammate kills the killer within 3s.
const TRADE_MS: i64 = 3000;

/// One line per player, in match order.
pub fn match_lines(m: &Match) -> Vec<Line<'_>> {
    let rounds = round_count(m) as f64;
    let mut kast: HashMap<&str, HashSet<i64>> = HashMap::new();
    let mut fk: HashMap<&str, u32> = HashMap::new();
    let mut fd: HashMap<&str, u32> = HashMap::new();
    let mut multi: HashMap<&str, u32> = HashMap::new();

    let mut by_round: IndexMap<i64, Vec<&crate::models::Kill>> = IndexMap::new();
    for k in &m.kills {
        by_round.entry(k.round).or_default().push(k);
    }
    for (round, mut kills) in by_round {
        kills.sort_by_key(|k| k.time_in_round_in_ms);
        if let Some(first) = kills.first() {
            *fk.entry(&first.killer.puuid).or_default() += 1;
            *fd.entry(&first.victim.puuid).or_default() += 1;
        }
        let mut dead: HashSet<&str> = HashSet::new();
        let mut per_killer: HashMap<&str, u32> = HashMap::new();
        for k in &kills {
            dead.insert(&k.victim.puuid);
            if k.killer.puuid != k.victim.puuid {
                kast.entry(&k.killer.puuid).or_default().insert(round);
                *per_killer.entry(&k.killer.puuid).or_default() += 1;
            }
            for a in &k.assistants {
                kast.entry(&a.puuid).or_default().insert(round);
            }
            let traded = kills.iter().any(|t| {
                t.victim.puuid == k.killer.puuid && t.killer.team == k.victim.team && t.time_in_round_in_ms - k.time_in_round_in_ms <= TRADE_MS && t.time_in_round_in_ms >= k.time_in_round_in_ms
            });
            if traded {
                kast.entry(&k.victim.puuid).or_default().insert(round);
            }
        }
        for (p, n) in per_killer {
            if n >= 3 {
                *multi.entry(p).or_default() += 1;
            }
        }
        for p in &m.players {
            if !dead.contains(p.puuid.as_str()) {
                kast.entry(&p.puuid).or_default().insert(round);
            }
        }
    }

    m.players
        .iter()
        .map(|p| {
            let s = &p.stats;
            let id = p.puuid.as_str();
            Line {
                player: p,
                perf: p.performance.as_ref().and_then(|x| x.score),
                grade: p.performance.as_ref().map(|x| x.ratings.grade.as_str()),
                acs: ratio(s.score as f64, rounds),
                adr: ratio(s.damage.dealt as f64, rounds),
                hs: pct(s.headshots as f64, (s.headshots + s.bodyshots + s.legshots) as f64),
                kast: if m.kills.is_empty() { 0.0 } else { pct(kast.get(id).map_or(0, HashSet::len) as f64, rounds) },
                fk: fk.get(id).copied().unwrap_or(0),
                fd: fd.get(id).copied().unwrap_or(0),
                plus_minus: s.kills - s.deaths,
                multi_kills: multi.get(id).copied().unwrap_or(0),
            }
        })
        .collect()
}

/// Scoreboard order: Performance Score, ACS before 13.06.
pub fn sort_lines(lines: &mut [Line]) {
    lines.sort_by(|a, b| b.perf.unwrap_or(b.acs).total_cmp(&a.perf.unwrap_or(a.acs)));
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Party {
    /// Index into the `--party-N` palette.
    pub color: usize,
    pub size: usize,
}

/// Parties of 2+ (same `party_id`) -> group color per puuid, unique across the match. A party split
/// over two teams counts per team; a free-for-all has no teams to split over.
pub fn party_groups(m: &Match) -> HashMap<String, Party> {
    let mut groups: IndexMap<(&str, &str), Vec<&MatchPlayer>> = IndexMap::new();
    let free_for_all = is_free_for_all(m);
    for p in m.players.iter().filter(|p| !p.party_id.is_empty()) {
        let team = if free_for_all { "" } else { p.team_id.as_str() };
        groups.entry((team, p.party_id.as_str())).or_default().push(p);
    }
    let mut out = HashMap::new();
    for (next, members) in groups.values().filter(|g| g.len() >= 2).enumerate() {
        let party = Party { color: next % 5, size: members.len() };
        for p in members {
            out.insert(p.puuid.clone(), party);
        }
    }
    out
}

/// Ranking/MVP value: Performance Score since 13.06, combat score before.
pub fn rank_value(p: &MatchPlayer) -> f64 {
    p.performance.as_ref().and_then(|x| x.score).unwrap_or(p.stats.score as f64)
}

#[derive(Debug, Clone, Default)]
pub struct Mvps {
    pub match_mvp: Option<String>,
    pub team: IndexSet<String>,
}

/// Match MVP and team MVPs.
pub fn mvps<M: MatchView + ?Sized>(m: &M) -> Mvps {
    let top = |team: Option<&str>| {
        m.players()
            .iter()
            .filter(|p| team.is_none_or(|t| p.team_id == t))
            .fold(None::<&MatchPlayer>, |a, b| match a {
                Some(a) if rank_value(b) <= rank_value(a) => Some(a),
                _ => Some(b),
            })
            .map(|p| p.puuid.clone())
    };
    Mvps { match_mvp: top(None), team: m.teams().iter().filter_map(|t| top(Some(&t.team_id))).collect() }
}

// ---- Many matches (stored-matches) ----

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct Agg {
    pub games: i64,
    pub wins: i64,
    pub losses: i64,
    pub draws: i64,
    pub kills: i64,
    pub deaths: i64,
    pub assists: i64,
    pub rounds: i64,
    pub score: i64,
    pub damage: i64,
    pub head: i64,
    pub body: i64,
    pub leg: i64,
}

/// Real results from loaded full matches; they beat the score-based guess.
pub type KnownOutcomes = HashMap<String, Outcome>;

pub fn known_outcomes<M: MatchView>(ms: &[M], puuid: &str) -> KnownOutcomes {
    ms.iter().filter(|m| find_player(*m, puuid).is_some()).map(|m| (m.metadata().match_id.clone(), match_result(m, puuid).outcome)).collect()
}

/// stored-matches has no result field, so it's derived from the score unless `known` has it.
pub fn stored_outcome(m: &StoredMatch, known: &KnownOutcomes) -> Option<Outcome> {
    if let Some(real) = known.get(&m.meta.id) {
        return Some(*real);
    }
    let (red, blue) = (m.teams.red?, m.teams.blue?);
    let (us, them) = if m.stats.team.eq_ignore_ascii_case("red") { (red, blue) } else { (blue, red) };
    Some(if us > them {
        Outcome::Win
    } else if us < them {
        Outcome::Loss
    } else {
        Outcome::Draw
    })
}

fn add(a: &mut Agg, m: &StoredMatch, known: &KnownOutcomes) {
    let s = &m.stats;
    a.games += 1;
    match stored_outcome(m, known) {
        Some(Outcome::Win) => a.wins += 1,
        Some(Outcome::Loss) => a.losses += 1,
        Some(Outcome::Draw) => a.draws += 1,
        None => {}
    }
    a.kills += s.kills;
    a.deaths += s.deaths;
    a.assists += s.assists;
    a.rounds += m.teams.red.unwrap_or(0) + m.teams.blue.unwrap_or(0);
    a.score += s.score;
    a.damage += s.damage.made;
    a.head += s.shots.head;
    a.body += s.shots.body;
    a.leg += s.shots.leg;
}

pub fn aggregate<'a>(ms: impl IntoIterator<Item = &'a StoredMatch>, known: &KnownOutcomes) -> Agg {
    let mut a = Agg::default();
    for m in ms {
        add(&mut a, m, known);
    }
    a
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Derived {
    pub kd: f64,
    pub kda: f64,
    pub hs: f64,
    pub win: f64,
    pub acs: f64,
    pub adr: f64,
    pub kpr: f64,
}

pub fn derived(a: &Agg) -> Derived {
    let f = |v: i64| v as f64;
    Derived {
        kd: ratio(f(a.kills), f(a.deaths)),
        kda: ratio(f(a.kills + a.assists), f(a.deaths)),
        hs: pct(f(a.head), f(a.head + a.body + a.leg)),
        win: pct(f(a.wins), f(a.wins + a.losses + a.draws)),
        acs: ratio(f(a.score), f(a.rounds)),
        adr: ratio(f(a.damage), f(a.rounds)),
        kpr: ratio(f(a.kills), f(a.rounds)),
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Group {
    pub id: String,
    pub name: String,
    pub agg: Agg,
}

/// Aggregates per agent / map, most played first.
pub fn group_by<'a>(ms: impl IntoIterator<Item = &'a StoredMatch>, key: impl Fn(&StoredMatch) -> &crate::models::Ref, known: &KnownOutcomes) -> Vec<Group> {
    let mut out: IndexMap<String, Group> = IndexMap::new();
    for m in ms {
        let k = key(m);
        let row = out.entry(k.id.clone()).or_insert_with(|| Group { id: k.id.clone(), name: k.name.clone(), agg: Agg::default() });
        add(&mut row.agg, m, known);
    }
    let mut list: Vec<Group> = out.into_values().collect();
    list.sort_by_key(|g| std::cmp::Reverse(g.agg.games));
    list
}

/// Seasons present, in the order they appear: (id, short).
pub fn seasons(ms: &[StoredMatch]) -> Vec<(String, String)> {
    let mut out: IndexMap<String, String> = IndexMap::new();
    for m in ms {
        out.insert(m.meta.season.id.clone(), m.meta.season.short.clone());
    }
    out.into_iter().collect()
}

/// `e11a5` -> `E11 A5`.
pub fn act_label(short: &str) -> String {
    short.to_uppercase().replacen('A', " A", 1)
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct AvgPerf {
    pub avg: f64,
    pub n: usize,
}

/// Average Performance Score over loaded matches (13.06+ only).
pub fn avg_performance<M: MatchView>(ms: &[M], puuid: &str) -> Option<AvgPerf> {
    let scores: Vec<f64> = ms.iter().filter_map(|m| find_player(m, puuid)?.performance.as_ref()?.score).collect();
    (!scores.is_empty()).then(|| AvgPerf { avg: scores.iter().sum::<f64>() / scores.len() as f64, n: scores.len() })
}

// ---- Weapons (loaded matches) ----

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WeaponKills {
    pub id: String,
    pub name: String,
    pub kills: u32,
}

pub fn weapon_kills<M: MatchView>(ms: &[M], puuid: &str) -> Vec<WeaponKills> {
    let mut out: IndexMap<String, WeaponKills> = IndexMap::new();
    for m in ms {
        m.weapons_of(puuid, &mut |id, name, kills| {
            out.entry(id.to_owned()).or_insert_with(|| WeaponKills { id: id.to_owned(), name: name.to_owned(), kills: 0 }).kills += kills;
        });
    }
    let mut list: Vec<WeaponKills> = out.into_values().collect();
    list.sort_by_key(|w| std::cmp::Reverse(w.kills));
    list
}

// ---- Players met (loaded matches) ----

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Relation {
    Together,
    Team,
    Enemy,
}

impl Relation {
    pub fn key(self) -> &'static str {
        match self {
            Self::Together => "mates.rel.together",
            Self::Team => "mates.rel.team",
            Self::Enemy => "mates.rel.enemy",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Mate {
    pub puuid: String,
    pub name: String,
    pub tag: String,
    pub card: String,
    pub tier: i64,
    pub tier_name: String,
    /// Matches shared.
    pub met: u32,
    /// Matches queued together.
    pub together: u32,
    pub same_team: u32,
    pub enemy: u32,
    /// Results on the same team only (a free-for-all has none).
    pub wins: u32,
    pub losses: u32,
    pub kills: i64,
    pub deaths: i64,
    pub assists: i64,
    pub score: i64,
    pub rounds: usize,
    pub head: i64,
    pub shots: i64,
    pub my_kills: i64,
    pub my_deaths: i64,
    pub last: String,
    /// match_id -> relation.
    pub matches: IndexMap<String, Relation>,
}

/// In a free-for-all every player has a team of their own: only the party tells who queued together.
pub fn relation_of(me: &MatchPlayer, p: &MatchPlayer, free_for_all: bool) -> Relation {
    let same_party = !me.party_id.is_empty() && p.party_id == me.party_id;
    if free_for_all {
        if same_party { Relation::Together } else { Relation::Enemy }
    } else if p.team_id != me.team_id {
        Relation::Enemy
    } else if same_party {
        Relation::Together
    } else {
        Relation::Team
    }
}

/// Everyone in the loaded matches, one row per puuid under the name of the newest of them (the
/// input order doesn't matter). Order: shared matches, then matches together, then most recent.
pub fn teammates<M: MatchView>(ms: &[M], puuid: &str) -> Vec<Mate> {
    let mut out: IndexMap<String, Mate> = IndexMap::new();
    for m in ms {
        let Some(me) = find_player(m, puuid) else { continue };
        let outcome = match_result(m, puuid).outcome;
        let rounds = round_count(m);
        let free_for_all = is_free_for_all(m);
        for p in m.players() {
            // Without a puuid there is no telling who is who.
            if p.puuid == puuid || p.puuid.is_empty() {
                continue;
            }
            let rel = relation_of(me, p, free_for_all);
            let row = out.entry(p.puuid.clone()).or_insert_with(|| Mate {
                puuid: p.puuid.clone(),
                name: p.name.clone(),
                tag: p.tag.clone(),
                card: p.customization.card.clone(),
                tier: p.tier.id,
                tier_name: p.tier.name.clone(),
                met: 0,
                together: 0,
                same_team: 0,
                enemy: 0,
                wins: 0,
                losses: 0,
                kills: 0,
                deaths: 0,
                assists: 0,
                score: 0,
                rounds: 0,
                head: 0,
                shots: 0,
                my_kills: 0,
                my_deaths: 0,
                last: m.metadata().started_at.clone(),
                matches: IndexMap::new(),
            });
            // ISO times compare as text.
            if m.metadata().started_at > row.last {
                row.name.clone_from(&p.name);
                row.tag.clone_from(&p.tag);
                row.card.clone_from(&p.customization.card);
                row.tier = p.tier.id;
                row.tier_name.clone_from(&p.tier.name);
                row.last.clone_from(&m.metadata().started_at);
            }
            let s = &p.stats;
            row.met += 1;
            row.matches.insert(m.metadata().match_id.clone(), rel);
            if rel == Relation::Enemy {
                row.enemy += 1;
            } else {
                if rel == Relation::Together {
                    row.together += 1;
                }
                // Queued together in a free-for-all: no team, and the placement is not a shared result.
                if !free_for_all {
                    row.same_team += 1;
                    match outcome {
                        Outcome::Win => row.wins += 1,
                        Outcome::Loss => row.losses += 1,
                        Outcome::Draw => {}
                    }
                }
            }
            row.kills += s.kills;
            row.deaths += s.deaths;
            row.assists += s.assists;
            row.score += s.score;
            row.rounds += rounds;
            row.head += s.headshots;
            row.shots += s.headshots + s.bodyshots + s.legshots;
            row.my_kills += me.stats.kills;
            row.my_deaths += me.stats.deaths;
        }
    }
    let mut list: Vec<Mate> = out.into_values().collect();
    list.sort_by(|a, b| b.met.cmp(&a.met).then(b.together.cmp(&a.together)).then_with(|| b.last.cmp(&a.last)));
    list
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MateStats {
    pub kd: f64,
    /// NaN without a same-team result.
    pub win: f64,
    pub acs: f64,
    pub hs: f64,
    pub my_kd: f64,
}

pub fn mate_stats(r: &Mate) -> MateStats {
    MateStats {
        kd: ratio(r.kills as f64, r.deaths as f64),
        win: if r.wins + r.losses > 0 { pct(f64::from(r.wins), f64::from(r.wins + r.losses)) } else { f64::NAN },
        acs: ratio(r.score as f64, r.rounds as f64),
        hs: pct(r.head as f64, r.shots as f64),
        my_kd: ratio(r.my_kills as f64, r.my_deaths as f64),
    }
}

// ---- Day headers on the match list ----

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DaySummary {
    pub wins: u32,
    pub draws: u32,
    pub losses: u32,
    pub kd: f64,
}

pub fn day_summary<M: MatchView>(ms: &[M], puuid: &str) -> DaySummary {
    let mut out = DaySummary { wins: 0, draws: 0, losses: 0, kd: 0.0 };
    let (mut kills, mut deaths) = (0, 0);
    for m in ms {
        match match_result(m, puuid).outcome {
            Outcome::Win => out.wins += 1,
            Outcome::Loss => out.losses += 1,
            Outcome::Draw => out.draws += 1,
        }
        if let Some(p) = find_player(m, puuid) {
            kills += p.stats.kills;
            deaths += p.stats.deaths;
        }
    }
    out.kd = kd(kills, deaths);
    out
}

// ---- Formatting ----

/// JavaScript `toFixed`: exact decimal value, ties away from zero; a dash when not finite.
pub fn fmt(n: f64, digits: usize) -> String {
    if !n.is_finite() {
        return "\u{2014}".into();
    }
    // Enough decimals that rounding the last one never reaches the digits used here (the exact
    // expansion has over a thousand, and formatting it cost milliseconds per table).
    let exact = format!("{:.*}", digits + 40, n.abs());
    let dot = exact.find('.').unwrap_or(exact.len());
    let keep = if digits == 0 { dot } else { dot + 1 + digits };
    let mut out: Vec<u8> = exact.as_bytes()[..keep].to_vec();
    let next = exact.as_bytes()[keep..].iter().find(|c| **c != b'.').copied().unwrap_or(b'0');
    if next >= b'5' {
        let mut i = out.len();
        loop {
            if i == 0 {
                out.insert(0, b'1');
                break;
            }
            i -= 1;
            match out[i] {
                b'.' => {}
                b'9' => out[i] = b'0',
                _ => {
                    out[i] += 1;
                    break;
                }
            }
        }
    }
    let body = String::from_utf8(out).unwrap_or_default();
    // toFixed keeps the sign of a negative value even when it rounds to zero.
    if n < 0.0 { format!("-{body}") } else { body }
}

/// Grouped integer as `toLocaleString` writes it (`tr`: 12.345, `en`: 12,345).
pub fn fmt_int(n: f64, lang: &str) -> String {
    let n = js_round(n);
    let digits = format!("{:.0}", n.abs());
    let sep = if lang.starts_with("tr") { '.' } else { ',' };
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(sep);
        }
        out.push(c);
    }
    if n < 0.0 { format!("-{out}") } else { out }
}

/// `+3`, `0`, `-2`.
pub fn signed(n: i64) -> String {
    if n > 0 { format!("+{n}") } else { n.to_string() }
}

/// Kill feed time `m:ss`.
pub fn mmss(ms: i64) -> String {
    format!("{}:{:02}", ms / 60000, (ms % 60000) / 1000)
}
