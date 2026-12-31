//! The Settings page, including the in-game panel settings.

use crate::app::Cx;
use crate::i18n::{self, Lang, t, t_args};
use crate::icons::Icon;
use crate::query::Options;
use crate::services::{Command, lock};
use crate::text::{heading, txt};
use crate::theme::*;
use crate::update::Status;
use crate::widgets::{TextField, button, checkbox, page, segmented, select, toast};
use clutchboard_core::ClearRecent;
use clutchboard_core::game_settings::ConfigRoot;
use clutchboard_platform::overlay::PANELS;
use egui::{Align, Color32, CornerRadius, Event, Frame, Key, Layout, Margin, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

type Work = Box<dyn FnOnce(&clutchboard_core::Core) -> Result<(), String> + Send>;

#[derive(Default)]
pub struct SettingsPage {
    tab: usize,
    key: String,
    /// The panel whose hotkey is being recorded.
    capture: Option<&'static str>,
    /// Grows when something was deleted: the sizes are measured again.
    cleared: Arc<AtomicU64>,
    /// The key being written off the UI thread.
    saving: Option<std::sync::mpsc::Receiver<Result<(), String>>>,
}

/// Title and hint on the left, controls on the right.
fn section(ui: &mut Ui, title: &str, hint: Option<&str>, body: impl FnOnce(&mut Ui)) {
    ui.add_space(24.0);
    let width = ui.available_width();
    let top = ui.cursor().min;
    let column = |x: f32, w: f32| egui::Rect::from_min_size(pos2(x, top.y), vec2(w, f32::INFINITY));
    let mut left = ui.new_child(egui::UiBuilder::new().max_rect(column(top.x, 256.0)).id_salt((title, 0)).layout(Layout::top_down(Align::Min)));
    left.spacing_mut().item_spacing.y = 4.0;
    left.add(txt(i18n::upper(title)).sm().semibold().wrap());
    if let Some(hint) = hint {
        left.add(txt(hint).sm().muted().wrap());
    }
    let mut right = ui.new_child(egui::UiBuilder::new().max_rect(column(top.x + 272.0, width - 272.0)).id_salt((title, 1)).layout(Layout::top_down(Align::Min)));
    right.spacing_mut().item_spacing = vec2(8.0, 12.0);
    body(&mut right);
    let height = left.min_rect().height().max(right.min_rect().height()) + 24.0;
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, BORDER));
}

/// `ctrl+shift+KeyL` -> `Ctrl + Shift + L`.
pub fn hotkey_label(hotkey: &str) -> String {
    let part = |k: &str| match k {
        "ctrl" => "Ctrl".to_owned(),
        "alt" => "Alt".to_owned(),
        "shift" => "Shift".to_owned(),
        other => other.strip_prefix("Key").or_else(|| other.strip_prefix("Digit")).unwrap_or(other).to_owned(),
    };
    hotkey.split('+').map(part).collect::<Vec<_>>().join(" + ")
}

/// The `KeyboardEvent.code` of an egui key, as `overlay.json` stores it.
fn key_code(key: Key) -> Option<String> {
    let name = key.name();
    if name.len() == 1 && name.chars().all(|c| c.is_ascii_uppercase()) {
        return Some(format!("Key{name}"));
    }
    if name.len() == 1 && name.chars().all(|c| c.is_ascii_digit()) {
        return Some(format!("Digit{name}"));
    }
    if name.starts_with('F') && name[1..].parse::<u8>().is_ok() {
        return Some(name.to_owned());
    }
    let code = match key {
        Key::Space => "Space",
        Key::Enter => "Enter",
        Key::Tab => "Tab",
        Key::Backspace => "Backspace",
        Key::Delete => "Delete",
        Key::Insert => "Insert",
        Key::Home => "Home",
        Key::End => "End",
        Key::PageUp => "PageUp",
        Key::PageDown => "PageDown",
        Key::ArrowLeft => "ArrowLeft",
        Key::ArrowRight => "ArrowRight",
        Key::ArrowUp => "ArrowUp",
        Key::ArrowDown => "ArrowDown",
        Key::Comma => "Comma",
        Key::Minus => "Minus",
        Key::Period => "Period",
        Key::Equals | Key::Plus => "Equal",
        Key::Semicolon => "Semicolon",
        Key::Slash | Key::Questionmark => "Slash",
        Key::Backtick => "Backquote",
        Key::OpenBracket => "BracketLeft",
        Key::CloseBracket => "BracketRight",
        Key::Backslash | Key::Pipe => "Backslash",
        Key::Quote => "Quote",
        _ => return None,
    };
    Some(code.to_owned())
}

enum Capture {
    Waiting,
    Cancel,
    NeedsModifier,
    Done(String),
}

/// The next key combination typed into the window.
fn captured(ui: &Ui) -> Capture {
    ui.input_mut(|input| {
        let mut result = Capture::Waiting;
        let modifiers = input.modifiers;
        input.events.retain(|event| {
            let key = match event {
                Event::Key { key, physical_key, pressed: true, .. } => physical_key.unwrap_or(*key),
                // egui turns Ctrl+C / X / V into clipboard events.
                Event::Copy => Key::C,
                Event::Cut => Key::X,
                Event::Paste(_) => Key::V,
                Event::Text(_) => return false,
                _ => return true,
            };
            if key == Key::Escape {
                result = Capture::Cancel;
            } else if let Some(code) = key_code(key) {
                result = if modifiers.ctrl || modifiers.alt {
                    let parts = [modifiers.ctrl.then_some("ctrl"), modifiers.alt.then_some("alt"), modifiers.shift.then_some("shift"), Some(code.as_str())];
                    Capture::Done(parts.into_iter().flatten().collect::<Vec<_>>().join("+"))
                } else {
                    Capture::NeedsModifier
                };
            }
            false
        });
        result
    })
}

/// `<input type=range>` from 0.2 to 1 in steps of 0.05. True when changed.
fn slider(ui: &mut Ui, value: &mut f64) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(112.0, 16.0), Sense::click_and_drag());
    let mut changed = false;
    if let Some(at) = response.interact_pointer_pos() {
        let fraction = f64::from((at.x - rect.left() - 8.0) / (rect.width() - 16.0)).clamp(0.0, 1.0);
        let next = ((0.2 + fraction * 0.8) * 20.0).round() / 20.0;
        changed = (next - *value).abs() > 1e-6;
        *value = next;
    }
    response.widget_info(|| egui::WidgetInfo::slider(ui.is_enabled(), *value, t("overlay.opacity")));
    let x = rect.left() + 8.0 + (rect.width() - 16.0) * ((*value - 0.2) / 0.8) as f32;
    let track = egui::Rect::from_min_max(pos2(rect.left(), rect.center().y - 2.0), pos2(rect.right(), rect.center().y + 2.0));
    ui.painter().rect_filled(track, 2.0, Color32::from_gray(200));
    ui.painter().rect_filled(egui::Rect::from_min_max(track.min, pos2(x, track.max.y)), 2.0, PRIMARY);
    ui.painter().circle_filled(pos2(x, rect.center().y), 8.0, PRIMARY);
    changed
}

impl SettingsPage {
    fn api_key(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let henrik = cx.services.core.henrik().clone();
        let stored = cx.q.get::<bool, String, _, _>("settings/key", Options::default(), move || async move { Ok(henrik.has_key()) });
        section(ui, t("settings.apiKey"), Some(t("settings.apiKeyHint")), |ui| {
            if let Some(set) = stored.data.as_deref() {
                let (text, color) = if *set { ("settings.apiKeySet", WIN) } else { ("settings.apiKeyMissing", LOSS) };
                ui.add(txt(t(text)).sm().medium().color(color));
            }
            let mut save = false;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let width = ui.available_width().min(448.0) - 80.0;
                let field = TextField::new("api-key", &mut self.key).hint("HDEV-xxxxxxxx-…").password().width(width).show(ui);
                save = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                save |= ui.add_enabled(!self.key.trim().is_empty(), button::primary(t("settings.save"))).clicked();
            });
            if save && !self.key.trim().is_empty() && self.saving.is_none() {
                let (done, result) = std::sync::mpsc::channel();
                let (core, key, ctx) = (cx.services.core.clone(), self.key.clone(), cx.ctx.clone());
                cx.services.runtime.spawn_blocking(move || {
                    let _ = done.send(core.henrik().set_key(&key));
                    ctx.request_repaint();
                });
                self.saving = Some(result);
            }
            if let Some(Ok(result)) = self.saving.as_ref().map(|r| r.try_recv()) {
                self.saving = None;
                match result {
                    Ok(()) => {
                        self.key.clear();
                        toast::success(&cx.ctx, t("settings.saved"));
                        // Requests that failed without a key run again.
                        cx.q.invalidate("");
                    }
                    Err(error) => toast::error(&cx.ctx, error),
                }
            }
        });
    }

    fn update(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let hint = t_args("update.current", &[("v", &env!("CARGO_PKG_VERSION"))]);
        let updates = cx.services.updates.clone();
        let status = updates.status();
        section(ui, t("update.title"), Some(&hint), |ui| {
            let line = match &status {
                Status::Idle => None,
                Status::Checking => Some((t("update.checking").to_owned(), MUTED_FOREGROUND)),
                Status::Latest => Some((t("update.latest").to_owned(), MUTED_FOREGROUND)),
                Status::Available => Some((t_args("update.available", &[("v", &updates.version().unwrap_or_default())]), GOLD)),
                Status::Downloading(fraction) => {
                    let percent = fraction.map_or_else(|| "…".to_owned(), |f| format!("{:.0}%", f * 100.0));
                    Some((t_args("update.downloading", &[("p", &percent)]), MUTED_FOREGROUND))
                }
                Status::Error(message) => Some((t_args("update.error", &[("message", message)]), LOSS)),
            };
            if let Some((text, color)) = line {
                ui.add(txt(text).sm().color(color).wrap());
            }
            if status == Status::Available {
                if ui.add(button::primary(t("update.install"))).clicked() {
                    let (dir, mail) = (cx.services.dirs.updates(), cx.services.mail.clone());
                    cx.services.runtime.spawn(updates.clone().install(dir, mail));
                }
            } else {
                let idle = !matches!(status, Status::Checking | Status::Downloading(_));
                if ui.add_enabled(idle, button::outline(t("update.check"))).clicked() {
                    let mail = cx.services.mail.clone();
                    let updates = updates.clone();
                    cx.services.runtime.spawn(async move { updates.check(&mail, crate::update::CHECK_TIMEOUT).await });
                }
            }
        });
    }

    fn startup(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let prefs = &cx.services.prefs;
        let (mut autostart, mut close_to_tray) = (prefs.autostart(), prefs.close_to_tray());
        let before = (autostart, close_to_tray);
        section(ui, t("settings.startup"), None, |ui| {
            let mut changed = false;
            if checkbox(ui, &mut autostart, t("settings.autostart"), Some(t("settings.autostartHint"))) {
                prefs.put_autostart(autostart);
                changed = true;
            }
            if checkbox(ui, &mut close_to_tray, t("settings.closeToTray"), Some(t("settings.closeToTrayHint"))) {
                prefs.put_close_to_tray(close_to_tray);
                changed = true;
            }
            if changed {
                let (prefs, ctx) = (prefs.clone(), cx.ctx.clone());
                cx.services.runtime.spawn_blocking(move || {
                    if let Err(error) = prefs.save().and_then(|()| prefs.sync_run_entry()) {
                        // The boxes show what is stored, not what was asked for.
                        prefs.put_autostart(before.0);
                        prefs.put_close_to_tray(before.1);
                        toast::error(&ctx, error);
                    }
                });
            }
        });
    }

    fn language(&mut self, ui: &mut Ui, cx: &mut Cx) {
        section(ui, t("settings.language"), None, |ui| {
            let mut lang = i18n::lang();
            let options = [(Lang::Tr, "Türkçe".to_owned()), (Lang::En, "English".to_owned())];
            if select(ui, "language", &mut lang, &options, 192.0, 36.0) {
                cx.services.set_lang(&cx.ctx, lang);
            }
        });
    }

    fn storage(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let core = cx.services.core.clone();
        let recent = core.stores.recent();
        let others = recent.iter().filter(|e| !e.favorite).count();
        let favorites = recent.len() - others;
        let generation = self.cleared.load(Ordering::Relaxed);
        let measured = core.clone();
        let usage = cx.q.get(&format!("settings/storage/{generation}/{others}/{favorites}"), Options::default(), move || async move {
            tokio::task::spawn_blocking(move || measured.storage_usage()).await.map_err(|e| e.to_string())
        });
        let size = |pick: &dyn Fn(&clutchboard_core::StorageUsage) -> u64| usage.data.as_deref().map_or_else(|| "…".to_owned(), |u| i18n::fmt_bytes(pick(u)));

        // Deleting is file work: off the UI thread, then measure again.
        let run = |cx: &Cx, done: Option<&'static str>, work: Work| {
            let (core, cleared, ctx) = (cx.services.core.clone(), self.cleared.clone(), cx.ctx.clone());
            cx.services.runtime.spawn_blocking(move || {
                match work(&core) {
                    Ok(()) => {
                        if let Some(done) = done {
                            toast::success(&ctx, t(done));
                        }
                    }
                    Err(error) => toast::error(&ctx, error),
                }
                cleared.fetch_add(1, Ordering::Relaxed);
                ctx.request_repaint();
            });
        };

        section(ui, t("settings.cache"), Some(t("settings.cacheHint")), |ui| {
            let line = t_args("settings.cacheSize", &[("cache", &size(&|u| u.cache)), ("archive", &size(&|u| u.archive))]);
            ui.add(txt(line).sm().muted().wrap());
            if ui.add(button::outline(format!("{} ({})", t("settings.clearCache"), size(&|u| u.cache)))).clicked() {
                run(cx, Some("settings.cacheCleared"), Box::new(|core| core.henrik().clear_cache()));
            }
        });

        section(ui, t("settings.history"), Some(t("settings.historyHint")), |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::splat(8.0);
                let label = t_args("settings.clearOthers", &[("n", &others), ("size", &size(&|u| u.groups[0]))]);
                if ui.add_enabled(others > 0, button::outline(label)).clicked() {
                    run(
                        cx,
                        None,
                        Box::new(|core| {
                            core.clear_recent(ClearRecent::Others);
                            Ok(())
                        }),
                    );
                }
                let label = t_args("settings.clearFavorites", &[("n", &favorites), ("size", &size(&|u| u.groups[1]))]);
                if ui.add_enabled(favorites > 0, button::outline(label)).clicked() {
                    run(
                        cx,
                        None,
                        Box::new(|core| {
                            core.clear_recent(ClearRecent::Favorites);
                            Ok(())
                        }),
                    );
                }
                let label = t_args("settings.clearAll", &[("size", &size(&|u| u.groups[2]))]);
                if ui.add_enabled(!recent.is_empty(), button::destructive(label)).clicked() {
                    run(
                        cx,
                        None,
                        Box::new(|core| {
                            core.clear_recent(ClearRecent::All);
                            Ok(())
                        }),
                    );
                }
            });
            let seen = core.stores.seen_count();
            if ui.add_enabled(seen > 0, button::outline(t_args("settings.clearSeen", &[("n", &seen)]))).clicked() {
                run(
                    cx,
                    None,
                    Box::new(|core| {
                        core.stores.clear_seen();
                        Ok(())
                    }),
                );
            }
        });
    }

    fn overlay(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let core = cx.services.core.clone();
        // Exclusive fullscreen (UE window mode 0) can't be drawn over.
        let fullscreen = cx.q.get::<bool, String, _, _>("settings/window-mode", Options::stale(std::time::Duration::from_secs(30)), move || async move {
            let Some(client) = core.game_settings.client().await? else { return Ok(false) };
            Ok(ConfigRoot::under(core.paths.local_app_data.as_deref()).window_mode(&client.puuid) == Some(0))
        });
        ui.add_space(24.0);
        ui.spacing_mut().item_spacing.y = 24.0;
        let prose = ui.available_width().min(672.0);
        ui.scope(|ui| {
            ui.set_max_width(prose);
            ui.add(txt(t("overlay.intro")).sm().muted().wrap());
        });
        if fullscreen.data.as_deref() == Some(&true) {
            Frame::new().fill(alpha(GOLD, 0.05)).stroke(Stroke::new(1.0, alpha(GOLD, 0.4))).corner_radius(RADIUS).inner_margin(Margin::same(12)).show(ui, |ui| {
                ui.set_width(prose - 26.0);
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    Icon::TriangleAlert.show(ui, 16.0, GOLD);
                    ui.add(txt(t("overlay.fullscreen")).sm().wrap());
                });
            });
        }
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.add(txt(i18n::upper(t("overlay.panels"))).sm().semibold());
            Frame::new().stroke(Stroke::new(1.0, BORDER)).corner_radius(CornerRadius::same(RADIUS as u8)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 0.0;
                for (i, (id, _)) in PANELS.iter().enumerate() {
                    if i > 0 {
                        let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
                        ui.painter().rect_filled(line, 0.0, BORDER);
                    }
                    self.panel_row(ui, cx, id);
                }
            });
        });
        ui.scope(|ui| {
            ui.set_max_width(prose);
            ui.add(txt(t("overlay.safety")).xs().muted().wrap());
        });
    }

    fn panel_row(&mut self, ui: &mut Ui, cx: &mut Cx, id: &'static str) {
        let (hotkey, mut opacity) = {
            let config = lock(&cx.services.overlay);
            (config.hotkey(id).map(str::to_owned), config.opacity(id))
        };
        let capturing = self.capture == Some(id);
        let mut change: Option<Option<String>> = None;
        if capturing {
            match captured(ui) {
                Capture::Waiting => {}
                Capture::Cancel => self.capture = None,
                Capture::NeedsModifier => toast::error(&cx.ctx, t("overlay.needsModifier")),
                Capture::Done(next) => {
                    self.capture = None;
                    change = Some(Some(next));
                }
            }
        }
        Frame::new().inner_margin(Margin::symmetric(16, 12)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.set_height(32.0);
                ui.spacing_mut().item_spacing.x = 16.0;
                let title = t(if id == "live" { "nav.live" } else { "chat.friends" });
                let (name, _) = ui.allocate_exact_size(vec2(128.0, 32.0), Sense::hover());
                txt(title).medium().paint(ui, name.left_center(), egui::Align2::LEFT_CENTER);

                ui.scope(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let label = if capturing { t("overlay.press").to_owned() } else { hotkey.as_deref().map_or_else(|| t("overlay.none").to_owned(), hotkey_label) };
                    let color = if capturing {
                        PRIMARY
                    } else if hotkey.is_none() {
                        MUTED_FOREGROUND
                    } else {
                        FOREGROUND
                    };
                    let text = txt(label).sm().medium().color(color);
                    let width = (text.width(ui) + 24.0).max(160.0);
                    let (rect, response) = ui.allocate_exact_size(vec2(width, 32.0), Sense::click());
                    let fill = if capturing {
                        alpha(PRIMARY, 0.1)
                    } else if response.hovered() {
                        ACCENT
                    } else {
                        Color32::TRANSPARENT
                    };
                    ui.painter().rect(rect, RADIUS, fill, Stroke::new(1.0, if capturing { PRIMARY } else { BORDER }), StrokeKind::Inside);
                    text.paint(ui, rect.center(), egui::Align2::CENTER_CENTER);
                    if response.clicked() {
                        self.capture = Some(id);
                    }
                    if hotkey.is_some() && button::icon(ui, button::Variant::Ghost, Icon::X, t("overlay.clear"), 32.0).on_hover_text(t("overlay.clear")).clicked() {
                        change = Some(None);
                    }
                });

                ui.scope(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    ui.add(txt(t("overlay.opacity")).sm().muted());
                    if slider(ui, &mut opacity) {
                        lock(&cx.services.overlay).set_opacity(id, opacity);
                        cx.services.save_overlay();
                    }
                    ui.add(txt(format!("{:.0}%", opacity * 100.0)).sm().muted());
                });

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let toggle = button::outline(t("overlay.toggle")).small().icon(Icon::Eye.plain(16.0));
                    if ui.add(toggle).clicked() {
                        cx.services.send(Command::Toggle(id));
                    }
                });
            });
        });
        if let Some(next) = change {
            let result = lock(&cx.services.overlay).set_hotkey(id, next.as_deref());
            match result {
                Err(error) => toast::error(&cx.ctx, error),
                Ok(()) => {
                    cx.services.save_overlay();
                    let failed = cx.services.register_hotkeys();
                    if next.is_some_and(|n| failed.contains(&n)) {
                        toast::error(&cx.ctx, t("overlay.inUse"));
                    }
                }
            }
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        page(ui, 896.0, 32.0, 40.0, 40.0, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.add(heading(t("settings.title")).xl3().uppercase());
            ui.add_space(16.0);
            segmented(ui, &mut self.tab, &[t("settings.tabs.general"), t("settings.tabs.overlay")]);
            if self.tab == 1 {
                self.overlay(ui, cx);
                return;
            }
            self.capture = None;
            self.api_key(ui, cx);
            self.update(ui, cx);
            self.startup(ui, cx);
            self.language(ui, cx);
            self.storage(ui, cx);
        });
    }
}
