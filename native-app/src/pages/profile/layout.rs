//! The profile page: the header and tabs around the tab pages.

use super::data::{Keep, Profile};
use super::{matches::MatchesTab, overview::OverviewTab, player_with::PlayerWithTab, players::PlayersTab};
use crate::app::Cx;
use crate::i18n::{self, t, t_args};
use crate::icons::Icon;
use crate::images::img;
use crate::query::Options;
use crate::router::{ProfileTab, Route};
use crate::text::{heading, txt};
use crate::theme::*;
use crate::widgets::paint::{To, gradient};
use crate::widgets::sync_note::quota_note;
use crate::widgets::{self, rank, select, shadow_md, skeleton_at, tier_name, underline_tabs};
use clutchboard_core::Profile as Found;
use clutchboard_core::api::{MODES, mode_key};
use clutchboard_core::assets::img as urls;
use clutchboard_core::henrik::ApiError;
use clutchboard_core::models::{Account, Mmr};
use clutchboard_core::stores::RecentEntry;
use egui::{Align2, CursorIcon, Rect, Response, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2, pos2};
use std::sync::Arc;
use std::time::Duration;

const HEADER: f32 = 152.0;
const TABS: f32 = 45.0;

pub struct ProfilePage {
    /// The Riot ID asked for.
    name: String,
    tag: String,
    /// The player, once known.
    puuid: Option<String>,
    /// Query key of the lookup, fixed when the page opens.
    who: String,
    /// The account with the current name, per (lookup, names revision).
    shown: Option<((usize, u64), Arc<Account>)>,
    /// "Refresh" was pressed this many times.
    rev: u32,
    account: Keep<Found>,
    mmr: Keep<Mmr>,
    /// (account, mmr) versions already written to the recent list.
    remembered: (usize, usize),
    overview: Box<OverviewTab>,
    matches: Box<MatchesTab>,
    players: Box<PlayersTab>,
    player_with: Box<PlayerWithTab>,
}

impl ProfilePage {
    pub fn release(&mut self) {
        self.overview.release();
        self.matches.release();
        self.players.release();
        self.player_with.release();
    }

    pub fn new(name: &str, tag: &str, puuid: Option<&str>) -> Self {
        Self {
            name: name.to_owned(),
            tag: tag.to_owned(),
            puuid: puuid.map(str::to_owned),
            who: puuid.map_or_else(|| format!("{}/{}", name.to_lowercase(), tag.to_lowercase()), |p| format!("id/{p}")),
            shown: None,
            rev: 0,
            account: Keep::default(),
            mmr: Keep::default(),
            remembered: (0, 0),
            overview: Default::default(),
            matches: Default::default(),
            players: Default::default(),
            player_with: Default::default(),
        }
    }

    pub fn is_for(&self, name: &str, tag: &str, puuid: Option<&str>) -> bool {
        match (self.puuid.as_deref(), puuid) {
            (Some(mine), Some(theirs)) => mine == theirs,
            _ => self.name == name && self.tag == tag,
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let Route::Profile { tab, mode, .. } = cx.route.clone() else { return };
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        let who = self.who.clone();
        let key = format!("account/{who}/{}", self.rev);
        let (core, name, tag, puuid, fresh) = (cx.services.core.clone(), self.name.clone(), self.tag.clone(), self.puuid.clone(), self.rev > 0);
        // A page opened by name keeps looking up by name; its puuid is only learnt from the answer.
        let by = puuid.filter(|_| who.starts_with("id/"));
        let query = cx.q.get::<Found, ApiError, _, _>(&key, Options::stale(Duration::from_secs(600)), move || async move { core.open_profile(&name, &tag, by.as_deref(), fresh).await });
        let failed = query.error.clone();
        let Some(found) = self.account.get(&who, &query.data) else {
            match failed {
                None => {
                    header_skeleton(ui);
                    quota_note(ui, cx);
                }
                Some(error) => {
                    widgets::page(ui, 4000.0, 32.0, 32.0, 32.0, |ui| {
                        if cx.error(ui, Some(&error), None, true) {
                            cx.q.invalidate(&key);
                        }
                    });
                }
            }
            return;
        };
        let account = self.current(cx, &found);

        let (api, region, puuid) = (cx.services.core.api.clone(), account.region.clone(), account.puuid.clone());
        let mmr = cx.q.get::<Mmr, ApiError, _, _>(&format!("mmr/{puuid}/{}", self.rev), Options::stale(Duration::from_secs(300)), move || async move { api.mmr(&region, &puuid, fresh).await });
        let data = self.mmr.get(&account.puuid, &mmr.data);
        let profile = Profile { mmr_loading: data.is_none() && mmr.error.is_none(), mmr: data, account, rev: self.rev, mode };
        self.remember(cx, &profile);

        let refreshing = query.fetching || mmr.fetching;
        if header(ui, cx, &profile, refreshing) {
            self.rev += 1;
            cx.ctx.request_repaint();
        }

        let top = ui.cursor().top();
        ui.allocate_exact_size(Vec2::new(ui.available_width(), TABS), Sense::hover());
        quota_note(ui, cx);
        if let Some((name, tag)) = &found.renamed_from {
            let (old, new) = (format!("{name}#{tag}"), format!("{}#{}", profile.account.name, profile.account.tag));
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                ui.add_space(32.0);
                ui.add(txt(t_args("profile.renamed", &[("old", &old), ("new", &new)])).sm().muted().wrap());
            });
        }
        match &tab {
            ProfileTab::Overview => self.overview.ui(ui, cx, &profile),
            ProfileTab::Matches => self.matches.ui(ui, cx, &profile),
            ProfileTab::Players => self.players.ui(ui, cx, &profile),
            ProfileTab::PlayerWith(mate) => self.player_with.ui(ui, cx, &profile, mate),
        }
        // Painted last: it stays at the top over the content (`sticky top-0`).
        let bar = Rect::from_min_size(pos2(ui.max_rect().left(), top.max(cx.viewport.top())), Vec2::new(ui.max_rect().width(), TABS));
        self.tabs(ui, cx, bar, &tab, mode);
    }

    /// The looked up account under the name the player has now (a newer match or the running
    /// client may know better than the lookup), which the history then carries too.
    fn current(&mut self, cx: &mut Cx, found: &Arc<Found>) -> Arc<Account> {
        let stores = &cx.services.core.stores;
        let of = (Arc::as_ptr(found) as usize, stores.names_rev());
        if let Some((key, account)) = &self.shown
            && *key == of
        {
            return account.clone();
        }
        let mut account = found.account.clone();
        if let Some((name, tag)) = stores.current_name(&account.puuid) {
            (account.name, account.tag) = (name, tag);
        }
        cx.nav.name_player((&self.name, &self.tag), &account.puuid, &account.name, &account.tag);
        if !self.who.starts_with("id/") {
            // Back and forward now open it by puuid: without asking again.
            cx.q.set(&format!("account/id/{}/0", account.puuid), Found { account: account.clone(), renamed_from: found.renamed_from.clone() });
        }
        self.puuid = Some(account.puuid.clone());
        let account = Arc::new(account);
        self.shown = Some((of, account.clone()));
        account
    }

    /// The recent list follows the profiles that were opened.
    fn remember(&mut self, cx: &Cx, p: &Profile) {
        let version = (Arc::as_ptr(&p.account) as usize, p.mmr.as_ref().map_or(0, |m| Arc::as_ptr(m) as usize));
        if version == self.remembered {
            return;
        }
        self.remembered = version;
        let a = &p.account;
        let entry = RecentEntry { name: a.name.clone(), tag: a.tag.clone(), puuid: a.puuid.clone(), region: a.region.clone(), card: a.card.clone(), level: a.account_level, ..Default::default() };
        let rank = p.mmr.as_ref().map(|m| (m.current.tier.id, m.current.tier.name.clone()));
        let (core, ctx) = (cx.services.core.clone(), cx.ctx.clone());
        cx.services.runtime.spawn_blocking(move || {
            let puuid = entry.puuid.clone();
            core.remember_player(entry);
            if let Some((tier, name)) = rank {
                core.stores.patch(&puuid, |e| {
                    e.tier = Some(tier);
                    e.tier_name = Some(name);
                });
            }
            ctx.request_repaint();
        });
    }

    fn tabs(&mut self, ui: &mut Ui, cx: &mut Cx, bar: Rect, tab: &ProfileTab, mode: &'static str) {
        // Blocks what scrolls below.
        ui.interact(bar, ui.scope_id().with("tabs-bar"), Sense::click_and_drag());
        ui.painter().rect_filled(bar, 0.0, alpha(BACKGROUND, 0.95));
        ui.painter().rect_filled(Rect::from_min_max(pos2(bar.left(), bar.bottom() - 1.0), bar.max), 0.0, BORDER);

        let labels = [t("profile.overview"), t("profile.matches"), t("mates.tab")];
        let active = match tab {
            ProfileTab::Overview => 0,
            ProfileTab::Matches => 1,
            ProfileTab::Players | ProfileTab::PlayerWith(_) => 2,
        };
        let row = Rect::from_min_size(bar.min + Vec2::new(32.0, 0.0), Vec2::new(bar.width() - 64.0, 44.0));
        let to = underline_tabs(ui, row, &labels, active).map(|i| match i {
            0 => ProfileTab::Overview,
            1 => ProfileTab::Matches,
            _ => ProfileTab::Players,
        });

        let area = Rect::from_min_size(pos2(row.right() - 176.0, row.top() + 6.0), Vec2::new(176.0, 32.0));
        let mut child = ui.new_child(UiBuilder::new().max_rect(area).id_salt("mode"));
        let options: Vec<(&'static str, String)> = MODES.iter().map(|m| (*m, t(&mode_key(m)).to_owned())).collect();
        let mut chosen = mode;
        let changed = select(&mut child, "profile-mode", &mut chosen, &options, 176.0, 32.0);

        if to.as_ref().is_some_and(|to| to != tab) || changed {
            if changed {
                cx.services.set_match_mode(chosen);
            }
            let next = to.unwrap_or_else(|| tab.clone());
            let Route::Profile { name, tag, puuid, .. } = cx.route.clone() else { return };
            cx.navigate(Route::Profile { name, tag, tab: next, mode: chosen, puuid });
        }
    }
}

fn header_skeleton(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), HEADER + 1.0), Sense::hover());
    skeleton_at(ui, Rect::from_min_size(rect.min + Vec2::new(32.0, 32.0), Vec2::splat(96.0)));
    // `items-end` with a `gap-2` column.
    skeleton_at(ui, Rect::from_min_size(rect.min + Vec2::new(152.0, 64.0), Vec2::new(288.0, 40.0)));
    skeleton_at(ui, Rect::from_min_size(rect.min + Vec2::new(152.0, 112.0), Vec2::new(128.0, 16.0)));
    ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, BORDER));
}

/// Is the player in a match? `None` also when Riot refuses the lookup.
fn live_badge(cx: &Cx, account: &Account) -> Option<Route> {
    let local = crate::local_data::status(cx, false).data.and_then(|s| (*s).clone())?;
    let riot = cx.services.core.riot.clone();
    let puuid = account.puuid.clone();
    let options = Options::stale(Duration::from_secs(30)).on_focus();
    let live = cx.q.get::<bool, String, _, _>(&format!("profile/live/{puuid}"), options, move || async move {
        #[cfg(feature = "shots")]
        if let Some(fixture) = crate::fixtures::get() {
            return Ok(fixture.live.is_some());
        }
        riot.live_match(Some(puuid)).await.map(|m| m.is_some())
    });
    if live.data.as_deref() != Some(&true) {
        return None;
    }
    let of = (local.puuid != account.puuid).then(|| (account.puuid.clone(), format!("{}#{}", account.name, account.tag)));
    Some(Route::Live { of })
}

fn button(ui: &Ui, rect: Rect, key: &str, label: &str, enabled: bool) -> Response {
    let response = ui.interact(rect, ui.scope_id().with(key), if enabled { Sense::click() } else { Sense::hover() });
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    response
}

/// The banner; `true` = "Refresh" was pressed.
fn header(ui: &mut Ui, cx: &mut Cx, p: &Profile, refreshing: bool) -> bool {
    let account = &p.account;
    let width = ui.available_width();
    let (outer, _) = ui.allocate_exact_size(Vec2::new(width, HEADER + 1.0), Sense::hover());
    let rect = Rect::from_min_size(outer.min, Vec2::new(width, HEADER));
    img(urls::card_wide(&account.card)).size(rect.size()).opacity(0.25).bare().paint_at(ui, rect);
    gradient(ui, rect, To::Right, &[(0.0, BACKGROUND), (0.5, alpha(BACKGROUND, 0.85)), (1.0, alpha(BACKGROUND, 0.4))]);
    ui.painter().rect_filled(Rect::from_min_max(rect.left_bottom(), outer.max), 0.0, BORDER);

    let card = Rect::from_min_size(rect.min + Vec2::new(32.0, 32.0), Vec2::splat(96.0));
    ui.painter().add(shadow_md().as_shape(card, RADIUS));
    img(urls::card_small(&account.card)).rounding(RADIUS_SM as u8).paint_at(ui, card.shrink(2.0));
    ui.painter().rect_stroke(card, RADIUS, Stroke::new(2.0, BORDER), StrokeKind::Inside);

    let center = rect.top() + 32.0 + 96.0 - 40.0;
    let mut right = rect.right() - 32.0;

    // Refresh (`outline`, `sm`).
    let label = txt(t("profile.refresh")).medium();
    let w = label.width(ui) + 42.0;
    let area = Rect::from_min_size(pos2(right - w, center - 16.0), Vec2::new(w, 32.0));
    let response = button(ui, area, "refresh", t("profile.refresh"), !refreshing);
    let opacity = if refreshing { 0.5 } else { 1.0 };
    let fill = alpha(INPUT, if response.hovered() && !refreshing { 0.5 } else { 0.3 } * opacity);
    ui.painter().rect(area, RADIUS, fill, Stroke::new(1.0, alpha(INPUT, opacity)), StrokeKind::Inside);
    let ink = alpha(FOREGROUND, opacity);
    let at = pos2(area.left() + 18.0, center);
    if refreshing {
        Icon::RefreshCw.paint_spinning(ui, at, 16.0, ink);
    } else {
        Icon::RefreshCw.paint(ui, at, 16.0, ink);
    }
    label.color(ink).paint(ui, pos2(area.left() + 32.0, center), Align2::LEFT_CENTER);
    let refresh = response.clicked();
    right = area.left() - 4.0;

    // Favourite.
    let recent = cx.services.core.stores.recent();
    let favorite = recent.iter().any(|e| e.puuid == account.puuid && e.favorite);
    let area = Rect::from_min_size(pos2(right - 36.0, center - 18.0), Vec2::splat(36.0));
    let response = button(ui, area, "favorite", t(if favorite { "search.unfavorite" } else { "search.favorite" }), true);
    if response.hovered() {
        ui.painter().rect_filled(area, RADIUS, alpha(ACCENT, 0.5));
    }
    if favorite {
        Icon::StarFilled.paint(ui, area.center(), 20.0, GOLD);
    } else {
        Icon::Star.paint(ui, area.center(), 20.0, FOREGROUND);
    }
    if response.clicked() {
        let (core, ctx, puuid) = (cx.services.core.clone(), cx.ctx.clone(), account.puuid.clone());
        cx.services.runtime.spawn_blocking(move || {
            core.stores.toggle_favorite(&puuid);
            ctx.request_repaint();
        });
    }
    right = area.left();

    // LIVE.
    if let Some(route) = live_badge(cx, account) {
        right -= 4.0;
        let text = txt(t("local.liveBadge")).display().medium().tracking(0.05).uppercase().color(PRIMARY_FOREGROUND);
        let w = 10.0 + 8.0 + 6.0 + 16.0 + 6.0 + text.width(ui) + 10.0;
        let area = Rect::from_min_size(pos2(right - w, center - 16.0), Vec2::new(w, 32.0));
        let response = button(ui, area, "live", t("local.liveBadge"), true).on_hover_cursor(CursorIcon::PointingHand);
        ui.painter().rect_filled(area, RADIUS, if response.hovered() { alpha(PRIMARY, 0.9) } else { PRIMARY });
        let dot = pos2(area.left() + 14.0, center);
        // `animate-ping`: grows to twice the size and fades, once a second.
        let phase = ui.input(|i| i.time).fract() as f32;
        let grow = (phase / 0.75).min(1.0);
        ui.painter().circle_filled(dot, 4.0 + 4.0 * grow, alpha(PRIMARY_FOREGROUND, 0.75 * (1.0 - grow)));
        ui.painter().circle_filled(dot, 4.0, PRIMARY_FOREGROUND);
        // Only while looked at: nothing repaints behind a game.
        if ui.input(|i| i.focused) {
            ui.ctx().request_repaint_after(Duration::from_millis(33));
        }
        Icon::Radio.paint(ui, pos2(area.left() + 32.0, center), 16.0, PRIMARY_FOREGROUND);
        text.paint(ui, pos2(area.left() + 46.0, center), Align2::LEFT_CENTER);
        if response.clicked() {
            cx.navigate(route);
        }
        right = area.left();
    }
    right -= 20.0;

    // The current rank.
    if p.mmr_loading {
        skeleton_at(ui, Rect::from_min_size(pos2(right - 224.0, center - 40.0), Vec2::new(224.0, 80.0)));
        right -= 224.0 + 24.0;
    } else if let Some(mmr) = &p.mmr {
        let cur = &mmr.current;
        let line = if cur.tier.id >= 3 {
            t_args("profile.rr", &[("n", &cur.rr)])
        } else if cur.games_needed_for_rating > 0 {
            t_args("profile.needGames", &[("n", &cur.games_needed_for_rating)])
        } else {
            t("profile.unrated").to_owned()
        };
        let caption = txt(t("profile.current")).xs().muted().uppercase();
        let name = tier_name(cx, cur.tier.id, &cur.tier.name).lg();
        let line = txt(line);
        let place = cur.leaderboard_placement.as_ref().map(|l| txt(t_args("profile.leaderboard", &[("n", &l.rank)])).color(GOLD));
        let line_width = line.width(ui) + place.as_ref().map_or(0.0, |p| p.width(ui) + 8.0);
        let w = caption.width(ui).max(name.width(ui)).max(line_width);
        let x = right - w;
        caption.paint(ui, pos2(x, center - 32.0), Align2::LEFT_TOP);
        name.paint(ui, pos2(x, center - 16.0), Align2::LEFT_TOP);
        let drawn = line.paint(ui, pos2(x, center + 12.0), Align2::LEFT_TOP);
        if let Some(place) = place {
            place.paint(ui, pos2(drawn.right() + 8.0, center + 12.0), Align2::LEFT_TOP);
        }
        rank::paint_rank_icon(ui, cur.tier.id, Rect::from_min_size(pos2(x - 92.0, center - 40.0), Vec2::splat(80.0)));
        right = x - 92.0 - 24.0;
    }

    // Title, name and level, bottom aligned.
    let x = card.right() + 24.0;
    let max = (right - x).max(60.0);
    let title =
        {
            let lang = i18n::lang().code();
            let (assets, id) = (cx.services.core.assets.clone(), account.title.clone());
            cx.q.get::<Option<String>, String, _, _>(&format!("va/title/{lang}/{id}"), Options::forever().enabled(!id.is_empty()), move || async move {
                assets.title(&id, lang).await.map(|t| (*t).clone())
            })
            .data
            .and_then(|t| (*t).clone())
            .filter(|t| !t.is_empty())
        };
    let bottom = card.bottom();
    let level = txt(t_args("profile.level", &[("n", &account.account_level)])).muted().paint(ui, pos2(x, bottom), Align2::LEFT_BOTTOM);
    txt(account.region.as_str()).muted().uppercase().paint(ui, pos2(level.right() + 12.0, bottom), Align2::LEFT_BOTTOM);
    let name_top = bottom - 20.0 - 4.0 - 40.0;
    let tag = heading(format!("#{}", account.tag)).xl2().muted();
    let tag_width = tag.width(ui) + 8.0;
    let name = heading(account.name.as_str()).xl4().truncate().paint_max(ui, pos2(x, name_top), Align2::LEFT_TOP, max - tag_width);
    tag.paint(ui, pos2(name.right() + 8.0, name.bottom() - 3.0), Align2::LEFT_BOTTOM);
    if let Some(title) = title {
        txt(title).xs().semibold().tracking(0.1).uppercase().color(GOLD).paint_max(ui, pos2(x, name_top - 20.0), Align2::LEFT_TOP, max);
    }
    refresh
}
