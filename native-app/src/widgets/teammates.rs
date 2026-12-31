//! Teammates: the card on the Matches tab, the table on the Players tab
//! and the "Load more" button of the pages that use the archive.

use crate::app::Cx;
use crate::i18n::{self, t, t_args};
use crate::icons::Icon;
use crate::images::img;
use crate::scroll::Tracked;
use crate::text::{Txt, heading, rich, txt};
use crate::theme::*;
use crate::widgets::paint::auto_columns;
use crate::widgets::{Side, card, error_state, paint_rank_icon, tooltip};
use clutchboard_core::assets::img as urls;
use clutchboard_core::stats::{self, Mate};
use clutchboard_core::sync::ArchiveState;
use clutchboard_core::time::parse_ms;
use egui::{Align2, Color32, CursorIcon, Id, Rect, Sense, Stroke, Ui, Vec2, pos2};

/// What was clicked.
pub enum MateAction {
    /// puuid, name, tag.
    Profile(String, String, String),
    /// The matches shared with this puuid.
    Shared(String),
    /// The players tab.
    All,
}

fn win_tone(win: f64) -> Color32 {
    if win.is_nan() {
        MUTED_FOREGROUND
    } else if win >= 50.0 {
        WIN
    } else {
        LOSS
    }
}

fn win_text(win: f64) -> String {
    if win.is_nan() { "\u{2014}".to_owned() } else { format!("{}%", stats::fmt(win, 1)) }
}

/// "Load more", or the end of history; `true` = fetch (also the retry of a failed page).
pub fn load_more(ui: &mut Ui, cx: &mut Cx, state: &ArchiveState) -> bool {
    let mut pressed = false;
    ui.add_space(24.0);
    if let Some(error) = state.error.as_ref().filter(|_| !state.matches.is_empty()) {
        match error_state(ui, Some(error), None, true) {
            Some(crate::widgets::ErrorAction::Retry) => pressed = true,
            Some(crate::widgets::ErrorAction::Settings) => cx.navigate(crate::router::Route::Settings),
            None => {}
        }
        ui.add_space(12.0);
    }
    if state.has_more {
        let busy = state.loading_more || state.syncing;
        let text = if state.loading_more {
            t("match.loading")
        } else if state.syncing {
            t("archive.syncing")
        } else {
            t("match.loadMore")
        };
        let label = txt(text).display().medium().tracking(0.05).uppercase();
        let text_width = label.width(ui);
        let width = (text_width + 32.0 + if busy { 24.0 } else { 0.0 }).max(224.0);
        let (row, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 36.0), Sense::hover());
        let rect = Rect::from_center_size(row.center(), Vec2::new(width, 36.0));
        let response = ui.interact(rect, ui.scope_id().with("load-more"), if busy { Sense::hover() } else { Sense::click() });
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, !busy, text));
        let opacity = if busy { 0.5 } else { 1.0 };
        let fill = if response.hovered() && !busy { alpha(SECONDARY, 0.8) } else { alpha(SECONDARY, opacity) };
        ui.painter().rect_filled(rect, RADIUS, fill);
        let color = alpha(SECONDARY_FOREGROUND, opacity);
        let mut center = rect.center();
        if busy {
            Icon::Loader.paint_spinning(ui, pos2(center.x - text_width / 2.0 - 4.0, center.y), 16.0, color);
            center.x += 12.0;
        }
        label.color(color).paint(ui, center, Align2::CENTER_CENTER);
        pressed |= response.clicked();
    } else {
        let (row, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 20.0), Sense::hover());
        txt(t("match.end")).muted().paint(ui, row.center(), Align2::CENTER_CENTER);
    }
    pressed
}

/// "5/7": queued together / shared matches, right edge at `right`.
fn together_link(ui: &Ui, id: Id, mate: &Mate, right: f32, mid: f32) -> (Rect, bool) {
    let part = |s: String, color: Color32| txt(s).display().semibold().color(color);
    let hovered_id = id.with("together");
    let together = part(mate.together.to_string(), if mate.together > 0 { GOLD } else { MUTED_FOREGROUND });
    let parts = [together, part("/".into(), MUTED_FOREGROUND), part(mate.met.to_string(), FOREGROUND)];
    let galley = ui.painter().layout_job(rich(&parts, f32::INFINITY));
    let rect = Rect::from_min_size(pos2(right - galley.size().x - 12.0, mid - 12.0), Vec2::new(galley.size().x + 12.0, 24.0));
    let response = ui.interact(rect, hovered_id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    if response.hovered() {
        ui.painter().rect_filled(rect, RADIUS_SM, ACCENT);
    }
    ui.painter().galley(pos2(rect.left() + 6.0, mid - galley.size().y / 2.0), galley, FOREGROUND);
    if response.hovered() {
        let tip = t_args("mates.togetherTitle", &[("together", &mate.together), ("met", &mate.met)]);
        tooltip(ui, &response, &tip, Side::Top);
    }
    (rect, response.clicked())
}

fn name_link(ui: &Ui, id: Id, mate: &Mate, pos: egui::Pos2, max: f32, medium: bool) -> bool {
    let mut name = txt(mate.name.as_str());
    let tag = format!(" #{}", mate.tag);
    if medium {
        name = name.medium();
    }
    // One galley for the name and its muted tag.
    let job = rich(&[name, txt(tag).muted()], max);
    let galley = ui.painter().layout_job(job);
    let rect = Rect::from_min_size(pos2(pos.x, pos.y - galley.size().y / 2.0), galley.size());
    let response = ui.interact(rect, id.with("name"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    ui.painter().galley(rect.min, galley, FOREGROUND);
    if response.hovered() {
        ui.painter().hline(rect.x_range(), rect.center().y + 7.0, Stroke::new(1.0, FOREGROUND));
    }
    response.clicked()
}

/// Summary card on the Matches tab.
pub fn teammates_card(ui: &mut Ui, mates: &[Mate], sample: usize) -> Option<MateAction> {
    let mut action = None;
    card::frame(0).show(ui, |ui| {
        let width = ui.available_width();
        ui.set_width(width);
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        let (head, _) = ui.allocate_exact_size(Vec2::new(width, 60.0), Sense::hover());
        heading(t("mates.title")).semibold().uppercase().paint(ui, head.min + Vec2::new(16.0, 12.0), Align2::LEFT_TOP);
        txt(t_args("mates.sample", &[("n", &sample)])).xs().muted().paint_max(ui, head.min + Vec2::new(16.0, 32.0), Align2::LEFT_TOP, width - 32.0);
        rule(ui, head.bottom(), head.x_range(), BORDER);

        if mates.is_empty() {
            let galley = txt(t("mates.empty")).muted().wrap().galley(ui, width - 32.0);
            let (rect, _) = ui.allocate_exact_size(Vec2::new(width, galley.size().y + 40.0), Sense::hover());
            ui.painter().galley(rect.min + Vec2::new(16.0, 20.0), galley, MUTED_FOREGROUND);
        }
        for (i, m) in mates.iter().take(5).enumerate() {
            if i > 0 {
                let (line, _) = ui.allocate_exact_size(Vec2::new(width, 1.0), Sense::hover());
                ui.painter().rect_filled(line, 0.0, alpha(BORDER, 0.6));
            }
            let s = stats::mate_stats(m);
            let half = (width - 32.0 - 38.0) / 2.0;
            let captions = [txt(t("stats.kd")).xs().muted().wrap().galley(ui, half), txt(t("mates.winTogether")).xs().muted().wrap().right().galley(ui, half)];
            let caption = captions.iter().map(|g| g.size().y).fold(0.0, f32::max);
            let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 10.0 + 28.0 + 6.0 + caption + 24.0 + 10.0), Sense::hover());
            let id = ui.scope_id().with(("mate", m.puuid.as_str()));
            let mid = rect.top() + 24.0;
            img(urls::card_small(&m.card)).rounding(RADIUS_SM as u8).paint_at(ui, Rect::from_min_size(pos2(rect.left() + 16.0, mid - 14.0), Vec2::splat(28.0)));
            let (together, clicked) = together_link(ui, id, m, rect.right() - 16.0, mid);
            if clicked {
                action = Some(MateAction::Shared(m.puuid.clone()));
            }
            let x = rect.left() + 16.0 + 28.0 + 10.0;
            if name_link(ui, id, m, pos2(x, mid), together.left() - 10.0 - x, true) {
                action = Some(MateAction::Profile(m.puuid.clone(), m.name.clone(), m.tag.clone()));
            }
            let top = rect.top() + 10.0 + 28.0 + 6.0;
            let left = rect.left() + 16.0 + 38.0;
            let right = rect.right() - 16.0;
            let [kd, win] = captions;
            // Each value sits under its own caption.
            let (kd_height, win_height) = (kd.size().y, win.size().y);
            ui.painter().galley(pos2(left, top), kd, MUTED_FOREGROUND);
            ui.painter().galley(pos2(right, top), win, MUTED_FOREGROUND);
            let value = |s: String| txt(s).base().display().semibold();
            value(stats::fmt(s.kd, 2)).paint(ui, pos2(left, top + kd_height), Align2::LEFT_TOP);
            value(win_text(s.win)).color(win_tone(s.win)).paint(ui, pos2(right, top + win_height), Align2::RIGHT_TOP);
        }

        let (foot, _) = ui.allocate_exact_size(Vec2::new(width, 61.0), Sense::hover());
        rule(ui, foot.top(), foot.x_range(), BORDER);
        let button = Rect::from_min_size(foot.min + Vec2::new(12.0, 13.0), Vec2::new(width - 24.0, 36.0));
        let response = ui.interact(button, ui.scope_id().with("details"), Sense::click());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Link, true, t("mates.details")));
        ui.painter().rect_filled(button, RADIUS, if response.hovered() { alpha(SECONDARY, 0.8) } else { SECONDARY });
        txt(t("mates.details")).medium().color(SECONDARY_FOREGROUND).paint(ui, button.center(), Align2::CENTER_CENTER);
        if response.clicked() {
            action = Some(MateAction::All);
        }
    });
    action
}

fn rule(ui: &Ui, y: f32, x: egui::Rangef, color: Color32) {
    ui.painter().rect_filled(Rect::from_x_y_ranges(x, egui::Rangef::new(y, y + 1.0)), 0.0, color);
}

const COLS: [&str; 11] = ["mates.player", "stats.rank", "mates.togetherMet", "mates.sameTeam", "mates.enemy", "mates.winTogether", "stats.kd", "stats.acs", "stats.hs", "mates.yourKd", "mates.last"];
const HEADER: f32 = 36.0;
const ROW: f32 = 49.0;
const MIN_WIDTH: f32 = 960.0;

fn cells(m: &Mate) -> [String; 11] {
    let s = stats::mate_stats(m);
    [
        String::new(),
        String::new(),
        format!("{}/{}", m.together, m.met),
        m.same_team.to_string(),
        m.enemy.to_string(),
        win_text(s.win),
        stats::fmt(s.kd, 2),
        stats::fmt(s.acs, 0),
        format!("{}%", stats::fmt(s.hs, 0)),
        stats::fmt(s.my_kd, 2),
        i18n::time_ago(parse_ms(&m.last).unwrap_or(0)),
    ]
}

fn header_text(i: usize) -> Txt {
    txt(t(COLS[i])).xs().medium().uppercase()
}

fn padding(i: usize) -> (f32, f32) {
    match i {
        0 => (16.0, 12.0),
        10 => (12.0, 16.0),
        _ => (12.0, 12.0),
    }
}

/// The widest content of every column (measured once per data change).
pub fn table_columns(ui: &Ui, mates: &[Mate]) -> Vec<f32> {
    let mut widths: [f32; 11] = std::array::from_fn(|i| header_text(i).width(ui));
    // Only the longest names can set the first column.
    let mut names: Vec<&Mate> = mates.iter().collect();
    names.sort_by_key(|m| std::cmp::Reverse(m.name.chars().count() * 2 + m.tag.chars().count() + 1));
    for m in names.iter().take(12) {
        let width = txt(m.name.as_str()).medium().width(ui) + 4.0 + txt(format!("#{}", m.tag)).width(ui);
        widths[0] = widths[0].max(32.0 + 10.0 + width);
    }
    widths[1] = widths[1].max(24.0);
    // Digits are tabular, so the largest value of a column is its widest. Only the maxima are
    // formatted: formatting every row of a few thousand took longer than a frame.
    let (mut together, mut met, mut same, mut enemy) = (0, 0, 0, 0);
    let mut max = [0.0f64; 4];
    for m in mates {
        (together, met, same, enemy) = (m.together.max(together), m.met.max(met), m.same_team.max(same), m.enemy.max(enemy));
        let s = stats::mate_stats(m);
        max = [max[0].max(s.kd), max[1].max(s.acs), max[2].max(s.hs), max[3].max(s.my_kd)];
    }
    let numbers =
        [format!("{together}/{met}"), same.to_string(), enemy.to_string(), win_text(100.0), stats::fmt(max[0], 2), stats::fmt(max[1], 0), format!("{}%", stats::fmt(max[2], 0)), stats::fmt(max[3], 2)];
    for (i, text) in (2..).zip(numbers) {
        let extra = if i == 2 { 12.0 } else { 0.0 };
        widths[i] = widths[i].max(txt(text).width(ui) + extra);
    }
    // The longest wording of each unit of "time ago".
    const DAY: i64 = 86_400;
    for seconds in [59, 59 * 60, 23 * 3600, 6 * DAY, 29 * DAY, 334 * DAY, 3650 * DAY] {
        widths[10] = widths[10].max(txt(i18n::time_ago(i18n::now_ms() - seconds * 1000)).width(ui));
    }
    widths.iter().enumerate().map(|(i, w)| w + padding(i).0 + padding(i).1).collect()
}

/// Full table on the Players tab; only the rows in view are laid out.
pub fn teammates_table(ui: &mut Ui, mates: &[Mate], content: &[f32]) -> Option<MateAction> {
    let mut action = None;
    card::frame(0).show(ui, |ui| {
        let outer = ui.available_width();
        ui.set_width(outer);
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        if outer < MIN_WIDTH {
            egui::ScrollArea::horizontal().id_salt("mates-scroll").show(ui, |ui| table(ui, mates, content, MIN_WIDTH, &mut action)).tracked(ui);
        } else {
            table(ui, mates, content, outer, &mut action);
        }
    });
    action
}

fn table(ui: &mut Ui, mates: &[Mate], content: &[f32], width: f32, action: &mut Option<MateAction>) {
    let columns = auto_columns(content, width);
    let mut edges = [0.0_f32; 12];
    for (i, w) in columns.iter().enumerate() {
        edges[i + 1] = edges[i] + w;
    }
    let (area, _) = ui.allocate_exact_size(Vec2::new(width, HEADER + ROW * mates.len() as f32), Sense::hover());
    let x = |i: usize| area.left() + edges[i] + padding(i).0;
    let right = |i: usize| area.left() + edges[i + 1] - padding(i).1;
    let center = |i: usize| area.left() + (edges[i] + edges[i + 1]) / 2.0;
    for i in 0..11 {
        let text = header_text(i).muted();
        let y = area.top() + HEADER / 2.0;
        match i {
            0 => text.paint(ui, pos2(x(i), y), Align2::LEFT_CENTER),
            1 => text.paint(ui, pos2(center(i), y), Align2::CENTER_CENTER),
            _ => text.paint(ui, pos2(right(i), y), Align2::RIGHT_CENTER),
        };
    }
    let visible = ui.clip_rect();
    let first = (((visible.top() - area.top() - HEADER) / ROW).floor().max(0.0)) as usize;
    for (n, m) in mates.iter().enumerate().skip(first) {
        let top = area.top() + HEADER + ROW * n as f32;
        if top > visible.bottom() {
            break;
        }
        rule(ui, top, area.x_range(), alpha(BORDER, 0.6));
        let mid = top + 1.0 + (ROW - 1.0) / 2.0;
        let id = ui.scope_id().with(("mate-row", m.puuid.as_str()));
        img(urls::card_small(&m.card)).rounding(RADIUS_SM as u8).paint_at(ui, Rect::from_min_size(pos2(x(0), mid - 16.0), Vec2::splat(32.0)));
        let name_x = x(0) + 42.0;
        if name_link(ui, id, m, pos2(name_x, mid), right(0) - name_x, true) {
            *action = Some(MateAction::Profile(m.puuid.clone(), m.name.clone(), m.tag.clone()));
        }
        if m.tier > 2 {
            paint_rank_icon(ui, m.tier, Rect::from_center_size(pos2(center(1), mid), Vec2::splat(24.0)));
        }
        let (_, clicked) = together_link(ui, id, m, right(2), mid);
        if clicked {
            *action = Some(MateAction::Shared(m.puuid.clone()));
        }
        let s = stats::mate_stats(m);
        for (i, text) in cells(m).into_iter().enumerate().skip(3) {
            let color = match i {
                5 => win_tone(s.win),
                9 if s.my_kd >= 1.0 => WIN,
                9 => LOSS,
                10 => MUTED_FOREGROUND,
                _ => FOREGROUND,
            };
            txt(text).color(color).paint(ui, pos2(right(i), mid), Align2::RIGHT_CENTER);
        }
    }
}
