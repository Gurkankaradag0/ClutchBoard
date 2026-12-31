//! Riot friends with presence and unread counts.

use crate::app::Cx;
use crate::i18n::{self, t};
use crate::local_data;
use crate::services::Command;
use crate::text::{rich, txt};
use crate::theme::*;
use clutchboard_core::chat::{FriendRow, StatusIcon, friend_groups, unread_counts};
use egui::{Align2, Color32, CursorIcon, Sense, Stroke, Ui, Vec2, pos2, vec2};

/// Green = online, blue = in game or queue, crescent = away, ring = offline.
fn status_dot(ui: &Ui, center: egui::Pos2, icon: StatusIcon, behind: Color32) {
    let painter = ui.painter();
    match icon {
        StatusIcon::Online => painter.circle_filled(center, 5.0, WIN),
        StatusIcon::Playing => painter.circle_filled(center, 5.0, Color32::from_rgb(0x38, 0xbd, 0xf8)),
        StatusIcon::Away => {
            painter.circle_filled(center, 5.0, GOLD);
            // The bite of the crescent.
            painter.circle_filled(center - Vec2::splat(2.5), 4.2, behind)
        }
        StatusIcon::Offline => painter.circle_stroke(center, 4.0, Stroke::new(2.0, alpha(MUTED_FOREGROUND, 0.5))),
    };
}

fn row(ui: &mut Ui, cx: &mut Cx, r: &FriendRow) {
    let friend = &r.friend;
    let online = friend.state.is_some();
    let status: Vec<String> = r.status.iter().map(i18n::label).filter(|s| !s.is_empty()).collect();
    let status = status.join(" · ");
    let height = if online && !status.is_empty() { 40.0 } else { 28.0 };
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    let response = response.on_hover_cursor(CursorIcon::Default);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{}#{}", friend.game_name, friend.game_tag)));
    if ui.is_rect_visible(rect) {
        if response.hovered() {
            ui.painter().rect_filled(rect, RADIUS, alpha(Color32::WHITE, 0.06));
        }
        status_dot(ui, pos2(rect.left() + 11.0, rect.center().y), r.icon, Color32::from_rgb(15, 18, 24));
        let mut right = rect.right() - 6.0;
        if r.unread > 0 {
            let count = txt(r.unread.to_string()).px(11.0).line(16.0).semibold().color(Color32::WHITE);
            let width = (count.width(ui) + 12.0).max(16.0);
            let pill = egui::Rect::from_center_size(pos2(right - width / 2.0, rect.center().y), vec2(width, 16.0));
            ui.painter().rect_filled(pill, 8.0, PRIMARY);
            count.paint(ui, pill.center(), Align2::CENTER_CENTER);
            right = pill.left() - 8.0;
        }
        let left = rect.left() + 24.0;
        let name = txt(friend.game_name.as_str()).sm();
        let mut job = rich(&[if online { name } else { name.muted() }, txt(format!(" #{}", friend.game_tag)).xs().muted()], f32::INFINITY);
        job.wrap = egui::text::TextWrapping { max_width: right - left, max_rows: 1, break_anywhere: true, ..Default::default() };
        let galley = ui.painter().layout_job(job);
        let two = height > 28.0;
        let top = if two { rect.top() + 3.0 } else { rect.center().y - galley.size().y / 2.0 };
        ui.painter().galley(pos2(left, top), galley, FOREGROUND);
        if two {
            txt(status).px(11.0).line(15.0).muted().truncate().paint_max(ui, pos2(left, rect.bottom() - 3.0), Align2::LEFT_BOTTOM, right - left);
        }
    }
    let title = format!("{}#{}", friend.game_name, friend.game_tag);
    if response.double_clicked() {
        cx.services.send(Command::Open { id: format!("chat-{}", friend.puuid), title });
    } else if response.secondary_clicked() {
        cx.services.send(Command::Open { id: format!("career-{}", friend.puuid), title });
    }
}

pub fn ui(ui: &mut Ui, cx: &mut Cx) {
    let friends = local_data::friends(cx, true);
    // A failed refresh would otherwise keep showing the previous account's list.
    let list = friends.data.as_ref().and_then(|d| d.as_ref().as_ref()).filter(|_| friends.error.is_none());
    let Some(list) = list else {
        if !friends.is_pending() {
            super::note(ui, t("chat.notRunning"));
        }
        return;
    };
    if list.friends.is_empty() {
        super::note(ui, t("chat.noFriends"));
        return;
    }
    let messages = local_data::messages(cx, None);
    let seen = cx.services.core.stores.chat_seen();
    let unread = messages.data.as_ref().and_then(|d| d.as_ref().as_ref()).map(|m| unread_counts(m, &list.me, &seen)).unwrap_or_default();

    ui.spacing_mut().item_spacing.y = 8.0;
    ui.add(txt(format!(" {}", t("chat.hint"))).px(11.0).line(16.0).muted().wrap());
    for group in friend_groups(&list.friends, &unread) {
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let title = i18n::upper(&i18n::label(&group.title));
            ui.add(txt(format!(" {title} ({})", group.rows.len())).px(11.0).line(16.0).semibold().muted());
            ui.add_space(2.0);
            for r in &group.rows {
                ui.push_id(&r.friend.puuid, |ui| row(ui, cx, r));
            }
        });
    }
}
