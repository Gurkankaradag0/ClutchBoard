//! Direct messages with one friend. Sending or Esc gives the
//! focus back to the game.

use crate::app::Cx;
use crate::i18n::{self, t, t_args};
use crate::icons::Icon;
use crate::local_data;
use crate::scroll::Tracked;
use crate::services::lock;
use crate::text::{rich, txt};
use crate::theme::*;
use crate::widgets::TextField;
use clutchboard_platform::overlay::release_focus;
use egui::{Align, Color32, CornerRadius, Key, Layout, Rect, Sense, Ui, UiBuilder, Vec2, pos2, vec2};
use std::sync::{Arc, Mutex};

#[derive(Default)]
pub struct ChatPanel {
    text: String,
    sending: bool,
    sent: Arc<Mutex<Option<Result<(), String>>>>,
    error: Option<String>,
    /// Time of the newest message already marked as read.
    seen: i64,
}

fn bubble(ui: &mut Ui, body: &str, time: &str, mine: bool) {
    let width = ui.available_width();
    let mut job = rich(&[txt(body).sm(), txt(format!("  {time}")).px(10.0).line(20.0).muted()], f32::INFINITY);
    job.wrap = egui::text::TextWrapping { max_width: width * 0.85 - 20.0, ..Default::default() };
    let galley = ui.painter().layout_job(job);
    let size = galley.size() + vec2(20.0, 12.0);
    let (row, _) = ui.allocate_exact_size(vec2(width, size.y), Sense::hover());
    let x = if mine { row.right() - size.x } else { row.left() };
    let rect = Rect::from_min_size(pos2(x, row.top()), size);
    ui.painter().rect_filled(rect, CornerRadius::same(8), if mine { alpha(PRIMARY, 0.3) } else { alpha(Color32::WHITE, 0.08) });
    ui.painter().galley(rect.min + vec2(10.0, 6.0), galley, FOREGROUND);
}

impl ChatPanel {
    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx, id: &str, hwnd: Option<isize>) {
        let puuid = id.strip_prefix("chat-").unwrap_or_default();
        let release = || release_focus(&hwnd.into_iter().collect::<Vec<_>>());
        if let Some(result) = lock(&self.sent).take() {
            self.sending = false;
            match result {
                Ok(()) => {
                    self.text.clear();
                    self.error = None;
                    cx.q.invalidate("local/messages");
                    release();
                }
                Err(error) => self.error = Some(error),
            }
        }
        if ui.input(|i| i.key_pressed(Key::Escape)) {
            release();
        }
        let friends = local_data::friends(cx, false);
        if friends.is_pending() {
            return;
        }
        let Some(list) = friends.data.as_ref().and_then(|d| d.as_ref().as_ref()) else {
            super::note(ui, t("chat.notRunning"));
            return;
        };
        let Some(friend) = list.friends.iter().find(|f| f.puuid == puuid) else {
            super::note(ui, t("chat.notFriend"));
            return;
        };
        let query = local_data::messages(cx, Some(&friend.pid));
        let mut messages: Vec<_> = query.data.as_ref().and_then(|d| d.as_ref().clone()).unwrap_or_default();
        messages.sort_by_key(|m| m.time_ms());
        if let Some(last) = messages.last().map(|m| m.time_ms()).filter(|t| *t != self.seen) {
            self.seen = last;
            let (core, pid) = (cx.services.core.clone(), friend.pid.clone());
            cx.services.runtime.spawn_blocking(move || core.stores.mark_seen(&pid, last));
        }

        let area = ui.max_rect();
        let footer = if self.error.is_some() { 60.0 } else { 40.0 };
        let log = Rect::from_min_max(area.min, pos2(area.right(), area.bottom() - footer));
        let mut list_ui = ui.new_child(UiBuilder::new().max_rect(log).layout(Layout::top_down(Align::Min)));
        list_ui.set_clip_rect(log);
        if messages.is_empty() {
            list_ui.put(log, txt(t("chat.empty")).xs().muted().center());
        } else {
            egui::ScrollArea::vertical()
                .auto_shrink(false)
                .stick_to_bottom(true)
                .show(&mut list_ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    for message in &messages {
                        bubble(ui, &message.body, &i18n::clock(message.time_ms()), message.puuid == list.me);
                    }
                })
                .tracked(&list_ui);
        }

        let mut bar = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_max(pos2(area.left(), log.bottom() + 8.0), area.max)).layout(Layout::top_down(Align::Min)));
        bar.spacing_mut().item_spacing = Vec2::splat(4.0);
        let mut send = false;
        bar.horizontal(|ui| {
            let width = ui.available_width() - 36.0;
            let field = TextField::new(("chat", id), &mut self.text).hint(t("chat.placeholder")).height(32.0).width(width).fill(Color32::from_black_alpha(77)).show(ui);
            send = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            if send {
                field.request_focus();
            }
            let enabled = !self.text.trim().is_empty() && !self.sending;
            let (rect, response) = ui.allocate_exact_size(Vec2::splat(32.0), if enabled { Sense::click() } else { Sense::hover() });
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, t("chat.send")));
            ui.painter().rect_filled(rect, RADIUS, alpha(PRIMARY, if enabled { 1.0 } else { 0.4 }));
            Icon::SendHorizontal.paint(ui, rect.center(), 16.0, Color32::WHITE);
            send |= response.clicked();
        });
        if let Some(error) = &self.error {
            bar.add(txt(t_args("chat.sendFailed", &[("message", error)])).xs().color(LOSS).truncate());
        }
        if send && !self.sending && !self.text.trim().is_empty() {
            self.sending = true;
            let (core, pid, message, sent) = (cx.services.core.clone(), friend.pid.clone(), self.text.clone(), self.sent.clone());
            let ctx = cx.ctx.clone();
            let viewport = ctx.viewport_id();
            cx.services.runtime.spawn(async move {
                let result = core.riot.send_message(&pid, &message).await;
                *lock(&sent) = Some(result);
                ctx.request_repaint_of(viewport);
            });
        }
    }
}
