//! The Matches tab: the teammates card beside the match list, grouped by day.

use super::data::{Archive, Loaded, Profile, RrMap, VList, history, open_match, skeleton_rows};
use crate::app::Cx;
use crate::i18n::{self, t};
use crate::router::{ProfileTab, Route};
use crate::text::{heading, rich, txt};
use crate::theme::*;
use crate::widgets::match_row::{GAP, ROW, match_row};
use crate::widgets::sync_note::sync_note;
use crate::widgets::teammates::{MateAction, load_more, teammates_card};
use crate::widgets::{error_state, page};
use clutchboard_core::stats::{self, DaySummary};
use egui::{Align2, Rect, Sense, Ui, UiBuilder, Vec2, pos2};
use std::sync::Arc;

#[derive(Clone, Copy)]
enum Item {
    Day(usize),
    /// A row and the gap below it.
    Row(usize, bool),
}

#[derive(Default)]
pub struct MatchesTab {
    archive: Archive,
    rr: RrMap,
    /// The list's items for `of`.
    of: usize,
    items: Vec<Item>,
    list: VList,
    aside_height: f32,
}

const DAY: f32 = 26.0;

fn day_header(ui: &Ui, rect: Rect, at: i64, s: &DaySummary) {
    heading(i18n::day_label(at)).semibold().uppercase().paint(ui, rect.min + Vec2::new(4.0, 0.0), Align2::LEFT_TOP);
    let part = |text: String, color| txt(text).xs().color(color);
    let mut parts = vec![part(format!("{}{}", s.wins, t("profile.winShort")), WIN), part(" ".into(), FOREGROUND)];
    if s.draws > 0 {
        parts.push(part(format!("{}{} ", s.draws, t("profile.drawShort")), DRAW));
    }
    parts.push(part(format!("{}{}", s.losses, t("profile.lossShort")), LOSS));
    parts.push(part(format!(" · {} {}", t("stats.kd"), stats::fmt(s.kd, 2)), MUTED_FOREGROUND));
    let galley = ui.painter().layout_job(rich(&parts, f32::INFINITY));
    ui.painter().galley(pos2(rect.right() - 4.0 - galley.size().x, rect.top() + 20.0 - galley.size().y), galley, FOREGROUND);
}

impl MatchesTab {
    pub fn release(&mut self) {
        self.archive.release();
        self.rr = Default::default();
        self.of = 0;
        self.items = Vec::new();
        self.list = Default::default();
    }

    fn prepare(&mut self, loaded: &Arc<Loaded>) {
        let of = Arc::as_ptr(loaded) as usize;
        if of == self.of {
            return;
        }
        self.of = of;
        self.items.clear();
        for (d, day) in loaded.days.iter().enumerate() {
            self.items.push(Item::Day(d));
            self.items.extend((day.start..day.end).map(|i| Item::Row(i, i + 1 < day.end)));
        }
        self.list = VList::new(self.items.iter().map(|item| match item {
            Item::Day(_) => DAY,
            Item::Row(_, gap) => ROW + if *gap { GAP } else { 0.0 },
        }));
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx, p: &Profile) {
        let matches = self.archive.get(cx, p);
        let history = history(cx, p);
        let rr = self.rr.get(&history.data);
        page(ui, 1216.0, 32.0, 24.0, 24.0, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            if matches.is_pending() {
                return skeleton_rows(ui, 8);
            }
            if let Some(error) = matches.error() {
                if let Some(crate::widgets::ErrorAction::Settings) = error_state(ui, Some(error), None, false) {
                    cx.navigate(Route::Settings);
                }
                return;
            }
            let Some(loaded) = matches.loaded.as_ref() else { return };
            if loaded.days.is_empty() {
                ui.add(txt(t("profile.noMatches")).base().muted());
                return;
            }
            self.prepare(loaded);

            // `lg:grid-cols-[17rem_1fr] gap-5`.
            let two = ui.ctx().content_rect().width() >= 1024.0;
            let width = ui.available_width();
            let origin = ui.cursor().min;
            let (x, w) = if two { (origin.x + 292.0, width - 292.0) } else { (origin.x, width) };
            let mut action = None;
            let mut top = origin.y;
            if !two {
                action = teammates_card(ui, &loaded.mates, loaded.matches.len());
                top = ui.cursor().top() + 20.0;
            }

            let mut column = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(pos2(x, top), Vec2::new(w, f32::INFINITY))).id_salt("list"));
            column.spacing_mut().item_spacing = Vec2::ZERO;
            sync_note(&mut column, &matches.state);
            let mut open = None;
            self.list.show(&mut column, |ui, i, rect| match self.items[i] {
                Item::Day(d) => {
                    let day = &loaded.days[d];
                    day_header(ui, rect, day.at, &day.summary);
                }
                Item::Row(i, _) => {
                    let row = &loaded.rows[i];
                    let rect = Rect::from_min_size(rect.min, Vec2::new(rect.width(), ROW));
                    if match_row(ui, rect, row, rr.get(&row.id).copied(), None).clicked() {
                        open = Some(i);
                    }
                }
            });
            if load_more(&mut column, cx, &matches.state) {
                Archive::load_more(cx, p);
            }
            let bottom = column.min_rect().bottom();

            if two {
                // `lg:sticky lg:top-16`, within the grid row.
                let y = origin.y.max(cx.viewport.top() + 64.0).min((bottom - self.aside_height).max(origin.y));
                let area = Rect::from_min_size(pos2(origin.x, y), Vec2::new(272.0, f32::INFINITY));
                let mut aside = ui.new_child(UiBuilder::new().max_rect(area).id_salt("aside"));
                action = teammates_card(&mut aside, &loaded.mates, loaded.matches.len());
                self.aside_height = aside.min_rect().height();
            }
            ui.allocate_exact_size(Vec2::new(width, bottom.max(origin.y + self.aside_height) - ui.cursor().top()), Sense::hover());

            let go = |tab: ProfileTab, cx: &mut Cx| {
                let Route::Profile { name, tag, mode, puuid, .. } = cx.route.clone() else { return };
                cx.navigate(Route::Profile { name, tag, tab, mode, puuid });
            };
            match action {
                Some(MateAction::Profile(puuid, name, tag)) => cx.navigate(Route::player(puuid, name, tag)),
                Some(MateAction::Shared(puuid)) => go(ProfileTab::PlayerWith(puuid), cx),
                Some(MateAction::All) => go(ProfileTab::Players, cx),
                None => {}
            }
            if let Some(i) = open {
                open_match(cx, &loaded.rows[i], &p.account.puuid);
            }
        });
    }
}
