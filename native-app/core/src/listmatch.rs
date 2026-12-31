//! The match as lists keep it in memory: no kill feed and no rounds, only what the list views
//! derive from them. The match page reads the full [`Match`] from its archive file instead; a
//! [`ListMatch`] can't be serialized or passed off as one.

use crate::json::lenient;
use crate::models::{KillWeapon, Match, MatchMeta, MatchPlayer, MatchTeam};
use serde::Deserialize;
use std::sync::{Arc, Mutex};

lenient! { pub struct Who { pub puuid: String, } }
lenient! { pub struct Frag { pub killer: Who, pub victim: Who, pub weapon: Option<KillWeapon>, } }
// A round that is only counted.
lenient! { pub struct Skipped {} }

lenient! {
    /// What is read of a match file or a Henrik page; everything else is never allocated.
    pub struct Source {
        pub metadata: MatchMeta,
        pub players: Vec<MatchPlayer>,
        pub teams: Vec<MatchTeam>,
        pub rounds: Vec<Skipped>,
        pub kills: Vec<Frag>,
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(from = "Source")]
pub struct ListMatch {
    pub metadata: MatchMeta,
    pub players: Vec<MatchPlayer>,
    pub teams: Vec<MatchTeam>,
    rounds: usize,
    weapons: Vec<PlayerWeapon>,
}

/// One player's kills with one weapon.
#[derive(Debug, Clone)]
struct PlayerWeapon {
    player: u16,
    kills: u32,
    /// (id, name), shared by every match.
    weapon: Arc<(String, String)>,
}

fn intern(id: &str, name: &str) -> Arc<(String, String)> {
    static WEAPONS: Mutex<Vec<Arc<(String, String)>>> = Mutex::new(Vec::new());
    let mut all = WEAPONS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(known) = all.iter().find(|w| w.0 == id && w.1 == name) {
        return known.clone();
    }
    let new = Arc::new((id.to_owned(), name.to_owned()));
    all.push(new.clone());
    new
}

impl ListMatch {
    pub fn id(&self) -> &str {
        &self.metadata.match_id
    }

    /// `kills`: (killer, victim, weapon).
    fn new<'a>(metadata: MatchMeta, mut players: Vec<MatchPlayer>, teams: Vec<MatchTeam>, rounds: usize, kills: impl Iterator<Item = (&'a str, &'a str, Option<&'a KillWeapon>)>) -> Self {
        let mut weapons: Vec<PlayerWeapon> = Vec::new();
        for (killer, victim, weapon) in kills {
            let Some(w) = weapon.filter(|w| !w.id.is_empty() && w.kind == "Weapon") else { continue };
            let Some(name) = w.name.as_deref().filter(|n| !n.is_empty()) else { continue };
            if killer == victim {
                continue;
            }
            let Some(player) = players.iter().position(|p| p.puuid == killer).and_then(|i| u16::try_from(i).ok()) else { continue };
            match weapons.iter_mut().find(|x| x.player == player && x.weapon.0 == w.id) {
                Some(x) => x.kills += 1,
                None => weapons.push(PlayerWeapon { player, kills: 1, weapon: intern(&w.id, name) }),
            }
        }
        for p in &mut players {
            if let Some(performance) = &mut p.performance {
                performance.breakdown = Default::default();
            }
        }
        weapons.shrink_to_fit();
        players.shrink_to_fit();
        Self { metadata, players, teams, rounds, weapons }
    }
}

impl From<Source> for ListMatch {
    fn from(s: Source) -> Self {
        let kills = s.kills.iter().map(|k| (k.killer.puuid.as_str(), k.victim.puuid.as_str(), k.weapon.as_ref()));
        Self::new(s.metadata, s.players, s.teams, s.rounds.len(), kills)
    }
}

impl From<&Match> for ListMatch {
    fn from(m: &Match) -> Self {
        let kills = m.kills.iter().map(|k| (k.killer.puuid.as_str(), k.victim.puuid.as_str(), k.weapon.as_ref()));
        Self::new(m.metadata.clone(), m.players.clone(), m.teams.clone(), m.rounds.len(), kills)
    }
}

/// What the statistics read of a match, full or light.
pub trait MatchView {
    fn metadata(&self) -> &MatchMeta;
    fn players(&self) -> &[MatchPlayer];
    fn teams(&self) -> &[MatchTeam];
    /// 0 when the match lists no rounds.
    fn listed_rounds(&self) -> usize;
    /// Calls `add(weapon id, name, kills)` for the player's weapon kills, in kill order.
    fn weapons_of(&self, puuid: &str, add: &mut dyn FnMut(&str, &str, u32));
}

impl MatchView for Match {
    fn metadata(&self) -> &MatchMeta {
        &self.metadata
    }
    fn players(&self) -> &[MatchPlayer] {
        &self.players
    }
    fn teams(&self) -> &[MatchTeam] {
        &self.teams
    }
    fn listed_rounds(&self) -> usize {
        self.rounds.len()
    }
    fn weapons_of(&self, puuid: &str, add: &mut dyn FnMut(&str, &str, u32)) {
        for k in &self.kills {
            if k.killer.puuid != puuid || k.victim.puuid == puuid {
                continue;
            }
            let Some(w) = &k.weapon else { continue };
            let Some(name) = w.name.as_deref().filter(|n| !n.is_empty()) else { continue };
            if w.id.is_empty() || w.kind != "Weapon" {
                continue;
            }
            add(&w.id, name, 1);
        }
    }
}

impl MatchView for ListMatch {
    fn metadata(&self) -> &MatchMeta {
        &self.metadata
    }
    fn players(&self) -> &[MatchPlayer] {
        &self.players
    }
    fn teams(&self) -> &[MatchTeam] {
        &self.teams
    }
    fn listed_rounds(&self) -> usize {
        self.rounds
    }
    fn weapons_of(&self, puuid: &str, add: &mut dyn FnMut(&str, &str, u32)) {
        for w in &self.weapons {
            if self.players.get(usize::from(w.player)).is_some_and(|p| p.puuid == puuid) {
                add(&w.weapon.0, &w.weapon.1, w.kills);
            }
        }
    }
}

macro_rules! forward {
    ($($pointer:ty),*) => {$(
        impl<T: MatchView + ?Sized> MatchView for $pointer {
            fn metadata(&self) -> &MatchMeta {
                (**self).metadata()
            }
            fn players(&self) -> &[MatchPlayer] {
                (**self).players()
            }
            fn teams(&self) -> &[MatchTeam] {
                (**self).teams()
            }
            fn listed_rounds(&self) -> usize {
                (**self).listed_rounds()
            }
            fn weapons_of(&self, puuid: &str, add: &mut dyn FnMut(&str, &str, u32)) {
                (**self).weapons_of(puuid, add)
            }
        }
    )*};
}
forward!(&T, Arc<T>);
