//! The `players/:mate` page: the loaded matches shared with one player.

use super::data::{Archive, Loaded, Profile, RrMap, VList, history, open_match, skeleton_rows};
use crate::app::Cx;
use crate::i18n::{t, t_args};
use crate::images::img;
use crate::router::Route;
use crate::text::{heading, txt};
use crate::theme::*;
use crate::widgets::match_row::{Extra, GAP, ROW_EXTRA, match_row};
use crate::widgets::paint::link;
use crate::widgets::teammates::load_more;
use crate::widgets::{card, empty, error_state, page, paint_rank_icon};
use clutchboard_core::assets::img as urls;
use clutchboard_core::stats::{self, Mate};
use egui::{Align2, Color32, Rect, Sense, Ui, Vec2, pos2};
use std::sync::Arc;

#[derive(Default)]
pub struct PlayerWithTab {
    archive: Archive,
    rr: RrMap,
    /// (data, player) the rows are for.
    of: (usize, String),
    /// Index in `rows` and what the row says about the player.
    shared: Vec<(usize, Extra)>,
    list: VList,
}

impl PlayerWithTab {
    pub fn release(&mut self) {
        self.archive.release();
        self.rr = Default::default();
        self.of = Default::default();
        self.shared = Vec::new();
        self.list = Default::default();
    }

    fn prepare(&mut self, loaded: &Arc<Loaded>, mate: &Mate) {
        let of = (Arc::as_ptr(loaded) as usize, mate.puuid.clone());
        if of == self.of {
            return;
        }
        self.of = of;
        let by_id: std::collections::HashMap<&str, _> = loaded.matches.iter().map(|m| (m.metadata.match_id.as_str(), m)).collect();
        self.shared = loaded
            .rows
            .iter()
            .enumerate()
            .filter_map(|(i, row)| {
                let relation = *mate.matches.get(&row.id)?;
                let them = by_id.get(row.id.as_str()).and_then(|m| stats::find_player(m, &mate.puuid)).map(|them| {
                    let s = &them.stats;
                    (them.agent.id.clone(), format!("{}: {} · {}/{}/{}", mate.name, them.agent.name, s.kills, s.deaths, s.assists))
                });
                Some((i, Extra { relation, them }))
            })
            .collect();
        let count = self.shared.len();
        self.list = VList::new((0..count).map(|i| ROW_EXTRA + if i + 1 < count { GAP } else { 0.0 }));
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx, p: &Profile, mate_puuid: &str) {
        let matches = self.archive.get(cx, p);
        let history = history(cx, p);
        let rr = self.rr.get(&history.data);
        page(ui, 1216.0, 32.0, 24.0, 24.0, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            if matches.is_pending() {
                return skeleton_rows(ui, 6);
            }
            if let Some(error) = matches.error() {
                if let Some(crate::widgets::ErrorAction::Settings) = error_state(ui, Some(error), None, false) {
                    cx.navigate(Route::Settings);
                }
                return;
            }
            let Some(loaded) = matches.loaded.as_ref() else { return };
            let Some(mate) = loaded.mates.iter().find(|m| m.puuid == mate_puuid) else {
                empty(ui, t("mates.notInLoaded"));
                if load_more(ui, cx, &matches.state) {
                    Archive::load_more(cx, p);
                }
                return;
            };
            self.prepare(loaded, mate);
            summary(ui, cx, p, mate);
            ui.add_space(20.0);
            ui.add(txt(t_args("mates.sharedHint", &[("n", &loaded.matches.len())])).xs().muted());
            ui.add_space(8.0);
            let mut open = None;
            self.list.show(ui, |ui, n, rect| {
                let (i, extra) = &self.shared[n];
                let row = &loaded.rows[*i];
                let rect = Rect::from_min_size(rect.min, Vec2::new(rect.width(), ROW_EXTRA));
                if match_row(ui, rect, row, rr.get(&row.id).copied(), Some(extra)).clicked() {
                    open = Some(*i);
                }
            });
            if load_more(ui, cx, &matches.state) {
                Archive::load_more(cx, p);
            }
            if let Some(i) = open {
                open_match(cx, &loaded.rows[i], &p.account.puuid);
            }
        });
    }
}

/// The player and the numbers over the shared matches.
fn summary(ui: &mut Ui, cx: &mut Cx, p: &Profile, mate: &Mate) {
    let s = stats::mate_stats(mate);
    let dash = |v: f64| if v.is_nan() { "\u{2014}".to_owned() } else { format!("{}%", stats::fmt(v, 1)) };
    let tone = if s.win.is_nan() {
        FOREGROUND
    } else if s.win >= 50.0 {
        WIN
    } else {
        LOSS
    };
    let cells: [(&str, String, Color32); 6] = [
        ("mates.togetherMet", format!("{}/{}", mate.together, mate.met), GOLD),
        ("mates.sameTeam", format!("{}{} {}{}", mate.wins, t("profile.winShort"), mate.losses, t("profile.lossShort")), FOREGROUND),
        ("mates.enemy", mate.enemy.to_string(), FOREGROUND),
        ("stats.win", dash(s.win), tone),
        ("mates.theirKd", stats::fmt(s.kd, 2), FOREGROUND),
        ("mates.yourKd", stats::fmt(s.my_kd, 2), if s.my_kd >= 1.0 { WIN } else { LOSS }),
    ];
    let values_width = cells.iter().map(|c| heading(c.1.as_str()).xl().tracking(0.0).width(ui)).fold(0.0, f32::max);
    card::card(ui, 16, |ui| {
        let width = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 56.0), Sense::hover());
        let mid = rect.center().y;
        img(urls::card_small(&mate.card)).rounding(RADIUS_SM as u8).paint_at(ui, Rect::from_min_size(rect.min, Vec2::splat(56.0)));

        let x = rect.left() + 56.0 + 12.0;
        let caption = txt(t_args("mates.with", &[("name", &p.account.name)])).xs().muted();
        let tag = heading(format!("#{}", mate.tag)).lg().tracking(0.025).muted();
        let name = heading(mate.name.as_str()).xl2().truncate();
        // The player block takes what it needs, at most half; the numbers share the rest.
        let wanted = (name.width(ui) + 6.0 + tag.width(ui)).max(caption.width(ui)).min(width / 2.0);
        caption.paint_max(ui, pos2(x, mid - 24.0), Align2::LEFT_TOP, wanted);
        let drawn = link(ui, ui.scope_id().with("mate"), name, pos2(x, mid - 8.0), Align2::LEFT_TOP, wanted - tag.width(ui) - 6.0);
        tag.paint(ui, pos2(drawn.rect.right() + 6.0, drawn.rect.bottom() - 2.0), Align2::LEFT_BOTTOM);
        if drawn.clicked() {
            cx.navigate(Route::player(mate.puuid.clone(), mate.name.clone(), mate.tag.clone()));
        }
        let mut x = x + wanted;
        if mate.tier > 2 {
            paint_rank_icon(ui, mate.tier, Rect::from_min_size(pos2(x + 12.0, mid - 20.0), Vec2::splat(40.0)));
            x += 52.0;
        }

        // `gap-x-8`, then a six column grid with `gap-4`; on its own line when the numbers would overlap.
        let mut left = x + 32.0;
        let mut top = mid - 22.25;
        if (rect.right() - left - 5.0 * 16.0) / 6.0 < values_width {
            let (second, _) = ui.allocate_exact_size(Vec2::new(width, 16.0 + 44.5), Sense::hover());
            (left, top) = (second.left(), second.top() + 16.0);
        }
        let w = (rect.right() - left - 5.0 * 16.0) / 6.0;
        for (i, (key, value, color)) in cells.into_iter().enumerate() {
            let at = pos2(left + (w + 16.0) * i as f32, top);
            txt(t(key)).px(11.0).muted().uppercase().truncate().paint_max(ui, at, Align2::LEFT_TOP, w);
            heading(value).xl().tracking(0.0).color(color).paint(ui, at + Vec2::new(0.0, 16.5), Align2::LEFT_TOP);
        }
    });
}
