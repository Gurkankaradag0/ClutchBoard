//! What comes from the local client (and the ranks around it), shared by the Me and Live pages and
//! the panels. Under feature `shots`, `--fixture` answers instead of Riot and Henrik.

use crate::app::Cx;
use crate::i18n;
use crate::query::{Options, Query};
use clutchboard_core::assets::SkinIndex;
use clutchboard_core::chat::{ChatMessage, FriendList};
use clutchboard_core::henrik::ApiError;
use clutchboard_core::local::{LiveMatch, LobbyView, MyLoadout, PlayerLoadout, match_loadouts};
use clutchboard_core::models::{Account, Match, Mmr};
use clutchboard_core::riot_local::LocalStatus;
use indexmap::IndexMap;
use std::sync::Arc;
use std::time::Duration;

pub const STATUS_POLL: Duration = Duration::from_secs(5);
const LIVE_POLL: Duration = Duration::from_secs(10);
const FRIENDS_POLL: Duration = Duration::from_secs(10);
const MESSAGES_POLL: Duration = Duration::from_secs(3);
const RANK_STALE: Duration = Duration::from_secs(300);

/// The fixture's answer, when one is loaded.
macro_rules! fixture {
    ($pick:expr) => {
        #[cfg(feature = "shots")]
        if let Some(fixture) = crate::fixtures::get() {
            #[allow(clippy::redundant_closure_call)]
            return Ok($pick(fixture));
        }
    };
}

/// Is Valorant running and signed in? `poll` keeps asking while it is not.
pub fn status(cx: &Cx, poll: bool) -> Query<Option<LocalStatus>, String> {
    let riot = cx.services.core.riot.clone();
    let mut options = Options::stale(STATUS_POLL).on_focus();
    let known = cx.q.peek::<Option<LocalStatus>>("local/status");
    if poll && !known.is_some_and(|s| s.is_some()) {
        options.interval = Some(STATUS_POLL);
    }
    cx.q.get("local/status", options, move || async move {
        fixture!(|f: &crate::fixtures::Fixture| f.status.clone());
        riot.status().await
    })
}

pub fn my_loadout(cx: &Cx) -> Query<Option<MyLoadout>, String> {
    let riot = cx.services.core.riot.clone();
    cx.q.get("local/loadout", Options::stale(Duration::from_secs(60)).on_focus(), move || async move {
        fixture!(|f: &crate::fixtures::Fixture| f.loadout.clone());
        riot.equipped().await
    })
}

pub fn live_key(of: Option<&str>) -> String {
    format!("local/live/{}", of.unwrap_or("me"))
}

/// The live match, polled every 10 s while shown (`poll`).
pub fn live(cx: &Cx, of: Option<&str>, poll: bool) -> Query<Option<LiveMatch>, String> {
    let riot = cx.services.core.riot.clone();
    let target = of.map(str::to_owned);
    let stores = cx.services.core.stores.clone();
    let mut options = Options::stale(if poll { LIVE_POLL } else { Duration::MAX }).on_focus();
    options.interval = poll.then_some(LIVE_POLL);
    cx.q.get(&live_key(of), options, move || async move {
        fixture!(|f: &crate::fixtures::Fixture| f.live.clone());
        let live = riot.live(target.as_deref()).await;
        if let Ok(Some(game)) = &live {
            stores.observe_live(game.names.iter().flatten().filter(|n| !n.game_name.is_empty()).map(|n| (n.subject.as_str(), n.game_name.as_str(), n.tag_line.as_str())));
        }
        live
    })
}

/// Friends with presence; `poll` while a friends panel is shown.
pub fn friends(cx: &Cx, poll: bool) -> Query<Option<FriendList>, String> {
    let riot = cx.services.core.riot.clone();
    let stores = cx.services.core.stores.clone();
    let mut options = Options::stale(FRIENDS_POLL);
    options.interval = poll.then_some(FRIENDS_POLL);
    cx.q.get("local/friends", options, move || async move {
        fixture!(|f: &crate::fixtures::Fixture| f.friends.clone());
        let list = riot.friend_list().await;
        if let Ok(Some(list)) = &list {
            stores.observe_live(list.friends.iter().map(|f| (f.puuid.as_str(), f.game_name.as_str(), f.game_tag.as_str())));
        }
        list
    })
}

/// `cid` `None`: every conversation (for unread counts).
pub fn messages(cx: &Cx, cid: Option<&str>) -> Query<Option<Vec<ChatMessage>>, String> {
    let riot = cx.services.core.riot.clone();
    let key = format!("local/messages/{}", cid.unwrap_or("all"));
    let cid = cid.map(str::to_owned);
    cx.q.get(&key, Options::every(MESSAGES_POLL), move || async move {
        fixture!(|f: &crate::fixtures::Fixture| f.messages.clone().map(|m| m.into_iter().filter(|m| cid.as_ref().is_none_or(|c| *c == m.cid)).collect()));
        riot.chat_messages(cid.as_deref()).await
    })
}

pub fn mmr(cx: &Cx, region: &str, puuid: &str) -> Query<Mmr, ApiError> {
    let core = cx.services.core.clone();
    let (region, puuid) = (region.to_owned(), puuid.to_owned());
    cx.q.get(&format!("mmr/{puuid}/0"), Options::stale(RANK_STALE), move || async move {
        fixture!(|f: &crate::fixtures::Fixture| f.mmr(&puuid));
        core.api.mmr(&region, &puuid, false).await
    })
}

pub fn account(cx: &Cx, puuid: &str) -> Query<Account, ApiError> {
    let core = cx.services.core.clone();
    let puuid = puuid.to_owned();
    cx.q.get(&format!("career/account/{puuid}"), Options::forever(), move || async move {
        fixture!(|f: &crate::fixtures::Fixture| f.account.clone());
        core.api.account_by_puuid(&puuid).await
    })
}

pub fn career_matches(cx: &Cx, region: &str, puuid: &str) -> Query<Vec<Arc<Match>>, ApiError> {
    let core = cx.services.core.clone();
    let (region, puuid) = (region.to_owned(), puuid.to_owned());
    cx.q.get(&format!("career/matches/{puuid}"), Options::forever(), move || async move {
        fixture!(|f: &crate::fixtures::Fixture| f.matches.clone());
        core.api.matches(&region, &puuid, "", 0, false).await
    })
}

pub fn skins(cx: &Cx) -> Query<Arc<SkinIndex>, String> {
    let core = cx.services.core.clone();
    let lang = i18n::lang().code();
    cx.q.get(&format!("assets/skins/{lang}"), Options::forever(), move || async move { core.assets.skins(lang).await })
}

pub fn title(cx: &Cx, id: &str) -> Option<String> {
    if id.is_empty() {
        return None;
    }
    let core = cx.services.core.clone();
    let lang = i18n::lang().code();
    let owned = id.to_owned();
    let query = cx.q.get::<Arc<Option<String>>, String, _, _>(&format!("assets/title/{id}/{lang}"), Options::forever(), move || async move { core.assets.title(&owned, lang).await });
    query.data.and_then(|t| (**t).clone())
}

/// Hidden names and premades of a live match, looked up while it is shown.
#[derive(Default)]
pub struct Lobby {
    seen: u64,
}

impl Lobby {
    pub fn view(&mut self, cx: &Cx, live: &Query<Option<LiveMatch>, String>) -> Option<LobbyView> {
        let game = live.data.as_ref()?.as_ref().as_ref()?;
        if live.version != self.seen {
            self.seen = live.version;
            let core = cx.services.core.clone();
            let game = game.clone();
            let ctx = cx.ctx.clone();
            let viewport = ctx.viewport_id();
            cx.services.runtime.spawn(async move {
                #[cfg(feature = "shots")]
                if crate::fixtures::get().is_some() {
                    return;
                }
                core.lobby.refresh(&core.api, Some(&core.riot), &game, &|| ctx.request_repaint_of(viewport)).await;
            });
        }
        #[cfg(feature = "shots")]
        if let Some(fixture) = crate::fixtures::get() {
            return Some(fixture.lobby(game));
        }
        Some(cx.services.core.lobby.view(game))
    }
}

/// The "find the name" button (manual retry).
pub fn reveal(cx: &Cx, game: &LiveMatch, puuid: &str) {
    let core = cx.services.core.clone();
    let game = game.clone();
    let puuid = puuid.to_owned();
    let ctx = cx.ctx.clone();
    let viewport = ctx.viewport_id();
    cx.services.runtime.spawn(async move {
        core.lobby.reveal(&core.api, Some(&core.riot), &game, &puuid, &|| ctx.request_repaint_of(viewport)).await;
    });
}

pub fn loadouts(game: &LiveMatch) -> IndexMap<String, PlayerLoadout> {
    match_loadouts(game)
}
