//! Henrik response types. Anything Henrik can leave out or send as `null` defaults.

use crate::json::lenient;
use indexmap::IndexMap;

lenient! { pub struct Ref { pub id: String, pub name: String, } }
lenient! { pub struct Tier { pub id: i64, pub name: String, } }
lenient! { pub struct Season { pub id: String, pub short: String, } }

lenient! {
    pub struct Account {
        pub puuid: String,
        pub region: String,
        pub account_level: i64,
        pub name: String,
        pub tag: String,
        pub card: String,
        pub title: String,
        pub platforms: Vec<String>,
        pub updated_at: String,
    }
}

lenient! { pub struct ActPlacement { pub rank: i64, } }
lenient! { pub struct LeaderboardPlacement { pub rank: i64, pub updated_at: String, } }

lenient! {
    pub struct SeasonalMmr {
        pub season: Season,
        pub wins: i64,
        pub games: i64,
        pub end_tier: Tier,
        pub end_rr: i64,
        pub ranking_schema: String,
        pub leaderboard_placement: Option<ActPlacement>,
        pub act_wins: Vec<Tier>,
    }
}

lenient! { pub struct MmrAccount { pub name: String, pub tag: String, pub puuid: String, } }
lenient! { pub struct Peak { pub season: Season, pub ranking_schema: String, pub tier: Tier, pub rr: i64, } }

lenient! {
    pub struct CurrentRank {
        pub tier: Tier,
        pub rr: i64,
        pub last_change: i64,
        pub elo: i64,
        pub games_needed_for_rating: i64,
        pub rank_protection_shields: Option<i64>,
        pub leaderboard_placement: Option<LeaderboardPlacement>,
    }
}

lenient! {
    pub struct Mmr {
        pub account: MmrAccount,
        pub peak: Option<Peak>,
        pub current: CurrentRank,
        pub seasonal: Vec<SeasonalMmr>,
    }
}

lenient! { pub struct PlayerRef { pub puuid: String, pub name: String, pub tag: String, pub team: String, } }
lenient! { pub struct Damage { pub dealt: i64, pub received: i64, } }

lenient! {
    pub struct PlayerStats {
        pub score: i64,
        pub kills: i64,
        pub deaths: i64,
        pub assists: i64,
        pub headshots: i64,
        pub bodyshots: i64,
        pub legshots: i64,
        pub damage: Damage,
    }
}

lenient! { pub struct AbilityCasts { pub grenade: Option<i64>, pub ability1: Option<i64>, pub ability2: Option<i64>, pub ultimate: Option<i64>, } }

lenient! {
    pub struct Ratings {
        pub grade: String,
        pub combat: IndexMap<String, Option<String>>,
        pub utility: IndexMap<String, Option<String>>,
    }
}

lenient! {
    /// Riot Performance Score (0-500, patch 13.06+).
    pub struct Performance {
        /// Can be `null` for a single player.
        pub score: Option<f64>,
        pub breakdown: IndexMap<String, Option<f64>>,
        pub ratings: Ratings,
    }
}

lenient! { pub struct Customization { pub card: String, pub title: String, pub preferred_level_border: Option<String>, } }
lenient! { pub struct Amounts { pub overall: f64, pub average: f64, } }
lenient! { pub struct Economy { pub spent: Amounts, pub loadout_value: Amounts, } }

lenient! {
    pub struct MatchPlayer {
        pub puuid: String,
        pub name: String,
        pub tag: String,
        pub team_id: String,
        pub platform: String,
        pub party_id: String,
        pub agent: Ref,
        pub stats: PlayerStats,
        pub ability_casts: AbilityCasts,
        /// Missing on older matches.
        pub performance: Option<Performance>,
        pub tier: Tier,
        pub customization: Customization,
        pub account_level: i64,
        pub economy: Economy,
    }
}

lenient! { pub struct TeamRounds { pub won: i64, pub lost: i64, } }
lenient! { pub struct MatchTeam { pub team_id: String, pub rounds: TeamRounds, pub won: bool, } }
lenient! { pub struct Plant { pub round_time_in_ms: i64, pub site: String, pub player: PlayerRef, } }
lenient! { pub struct Defuse { pub round_time_in_ms: i64, pub player: PlayerRef, } }

lenient! {
    /// Per-player round stats are not read by the app (and are dropped from the archive).
    pub struct Round {
        pub id: i64,
        pub result: String,
        pub ceremony: String,
        pub winning_team: String,
        pub plant: Option<Plant>,
        pub defuse: Option<Defuse>,
    }
}

lenient! {
    /// `kind`: Weapon | Ability | Bomb | Fall; only weapons have an image.
    pub struct KillWeapon {
        pub id: String,
        pub name: Option<String>,
        #[serde(rename = "type")]
        pub kind: String,
    }
}

lenient! {
    pub struct Kill {
        pub round: i64,
        pub time_in_round_in_ms: i64,
        pub killer: PlayerRef,
        pub victim: PlayerRef,
        pub assistants: Vec<PlayerRef>,
        pub weapon: Option<KillWeapon>,
    }
}

lenient! { pub struct Queue { pub id: String, pub name: String, pub mode_type: String, } }

lenient! {
    pub struct MatchMeta {
        pub match_id: String,
        pub map: Ref,
        pub game_version: String,
        pub game_length_in_ms: i64,
        pub started_at: String,
        pub is_completed: bool,
        pub queue: Queue,
        pub season: Season,
        pub platform: String,
        pub region: String,
        pub cluster: String,
    }
}

lenient! {
    pub struct Match {
        pub metadata: MatchMeta,
        pub players: Vec<MatchPlayer>,
        pub teams: Vec<MatchTeam>,
        pub rounds: Vec<Round>,
        pub kills: Vec<Kill>,
    }
}

impl Match {
    pub fn id(&self) -> &str {
        &self.metadata.match_id
    }
}

lenient! {
    pub struct StoredMeta {
        pub id: String,
        pub map: Ref,
        pub mode: String,
        pub started_at: String,
        pub season: Season,
        pub region: String,
        pub cluster: String,
    }
}

lenient! { pub struct Shots { pub head: i64, pub body: i64, pub leg: i64, } }
lenient! { pub struct StoredDamage { pub made: i64, pub received: i64, } }

lenient! {
    pub struct StoredStats {
        pub puuid: String,
        pub team: String,
        pub level: i64,
        pub character: Ref,
        pub tier: i64,
        pub score: i64,
        pub kills: i64,
        pub deaths: i64,
        pub assists: i64,
        pub shots: Shots,
        pub damage: StoredDamage,
    }
}

lenient! { pub struct StoredTeams { pub red: Option<i64>, pub blue: Option<i64>, } }
lenient! { pub struct StoredMatch { pub meta: StoredMeta, pub stats: StoredStats, pub teams: StoredTeams, } }

lenient! {
    pub struct MmrHistoryEntry {
        pub match_id: String,
        pub tier: Tier,
        pub map: Ref,
        pub season: Season,
        pub rr: i64,
        pub last_change: i64,
        pub elo: i64,
        pub date: String,
    }
}
