//! The selected account: header actions, pending work, the six category tabs and their dialogs.

use super::actions::{self, Job};
use super::crosshair_tab::{CrosshairData, CrosshairTab};
use super::presets::{ApplyState, category_picker};
use super::{Page, blocking};
use crate::app::Cx;
use crate::i18n::{self, t, t_args};
use crate::icons::Icon;
use crate::query::{Options, Query};
use crate::text::{heading, txt};
use crate::theme::*;
use crate::widgets::gs_kit::{self, Input};
use crate::widgets::keybinds_editor::{KeybindsData, KeybindsState};
use crate::widgets::settings_editor::{Row, SettingsAction, SettingsData, SettingsState, number};
use crate::widgets::{button, checkbox_box, segmented, skeleton};
use clutchboard_core::assets::AgentInfo;
use clutchboard_core::game_settings::{
    Account, AccountView, ActionRow, Backup, BackupKind, CATEGORIES, CatalogItem, Category, Entry, GsState, Gus, KeyOp, Patch, Preset, PresetData, Source, action_rows, agent_profiles, category_of,
    humanize, list, pick, present_categories, setting_name,
};
use egui::{Align2, CursorIcon, Rect, Sense, Stroke, Ui, UiBuilder, Vec2};
use serde_json::Value;
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

/// A category's rows and the settings that can be added: `(enum, label, sample)`.
type CategoryRows = (Category, Vec<Row>, Vec<(String, String, Value)>);

/// Derived from the view and the state; rebuilt when either is read again.
struct Derived {
    key: (u64, u64, u64, u64, i18n::Lang),
    available: Vec<Category>,
    crosshair: CrosshairData,
    has_keybinds: bool,
    pending_keys: bool,
    profiles: Vec<String>,
    blob: clutchboard_core::game_settings::Blob,
    /// `(profile, rows, addable actions)`.
    rows: (String, Vec<ActionRow>, Vec<String>),
    /// Per category: rows and addable settings.
    settings: Vec<CategoryRows>,
}

struct NameDialog {
    export: bool,
    name: String,
    fallback: String,
    cats: Vec<Category>,
    job: Option<Job>,
    focus: bool,
}

pub struct AccountPanel {
    pub puuid: String,
    tab: usize,
    derived: Option<Derived>,
    name_dialog: Option<NameDialog>,
    copy: Option<ApplyState>,
    delete: Option<Option<Job>>,
    crosshair: CrosshairTab,
    keybinds: KeybindsState,
    settings: SettingsState,
    edit: Option<Job>,
    restore: Option<Job>,
}

/// `true`/`false`, a number, or the text itself.
fn gus_value(raw: &str) -> Value {
    if raw.eq_ignore_ascii_case("true") || raw.eq_ignore_ascii_case("false") {
        return Value::Bool(raw.eq_ignore_ascii_case("true"));
    }
    match raw.trim().parse::<f64>() {
        Ok(n) if n.is_finite() && !raw.is_empty() => number(n),
        _ => Value::String(raw.to_owned()),
    }
}

fn gus_text(v: &Value) -> String {
    match v {
        Value::Bool(b) => if *b { "True" } else { "False" }.into(),
        Value::String(s) => s.clone(),
        Value::Number(n) => n.as_f64().unwrap_or(f64::NAN).to_string(),
        other => other.to_string(),
    }
}

/// `sg.bShadowQuality` -> "Shadow Quality".
fn gus_label(key: &str) -> String {
    let key = key.strip_prefix("sg.").unwrap_or(key);
    let key = match key.strip_prefix('b') {
        Some(rest) if rest.starts_with(|c: char| c.is_ascii_uppercase()) => rest,
        _ => key,
    };
    humanize(key)
}

fn settings_rows(view: &AccountView, category: Category, catalog: &[CatalogItem]) -> (Vec<Row>, Vec<(String, String, Value)>) {
    let mut rows = Vec::new();
    for k in ["boolSettings", "intSettings", "floatSettings", "stringSettings"] {
        for e in list(&view.blob, k) {
            let id = e["settingEnum"].as_str().unwrap_or("");
            if category_of(id) == Some(category) {
                rows.push(Row { id: id.to_owned(), label: humanize(setting_name(id)), value: e["value"].clone(), gus: None });
            }
        }
    }
    if category == Category::Video {
        for (section, values) in &view.gus {
            for (key, raw) in values {
                rows.push(Row { id: format!("{section}|{key}"), label: gus_label(key), value: gus_value(raw), gus: Some((section.clone(), key.clone())) });
            }
        }
    }
    rows.sort_by_cached_key(|r| r.label.to_lowercase());
    let present: HashSet<&str> = rows.iter().map(|r| r.id.as_str()).collect();
    let mut addable: Vec<&CatalogItem> = catalog.iter().filter(|c| c.category == category && !present.contains(c.setting_enum.as_str())).collect();
    addable.sort_by_cached_key(|c| setting_name(&c.setting_enum).to_lowercase());
    let addable = addable.into_iter().map(|c| (c.setting_enum.clone(), humanize(setting_name(&c.setting_enum)), c.sample.clone())).collect();
    (rows, addable)
}

fn new_preset(name: &str, cats: &[Category], view: &AccountView, puuid: &str, source: Option<&String>) -> Preset {
    let data: PresetData = pick(&view.blob, Some(&view.gus), cats);
    Preset::new(name, cats.to_vec(), data, Some(Source { puuid: puuid.to_owned(), name: source.cloned() }))
}

impl AccountPanel {
    pub fn new(puuid: &str) -> Self {
        Self {
            puuid: puuid.to_owned(),
            tab: 0,
            derived: None,
            name_dialog: None,
            copy: None,
            delete: None,
            crosshair: Default::default(),
            keybinds: Default::default(),
            settings: Default::default(),
            edit: None,
            restore: None,
        }
    }

    pub fn show(&mut self, ui: &mut Ui, cx: &mut Cx, page: &Page, account: &Account) {
        let core = page.env.core.clone();
        let acc = account.clone();
        let key = format!("gs/view/{}", account.puuid);
        let view: Query<AccountView> = cx.q.get(&key, Options::stale(Duration::ZERO), move || blocking(move || core.game_settings.account_view(&acc)));
        let Some(data) = view.data.clone() else {
            match &view.error {
                Some(e) => {
                    ui.add(txt(e.as_str()).color(LOSS).wrap());
                }
                None => {
                    skeleton(ui, [ui.available_width(), 384.0]);
                }
            }
            return;
        };
        let core = page.env.core.clone();
        let stale = Options::stale(Duration::from_secs(300));
        let catalog: Query<Vec<CatalogItem>> = cx.q.get("gs/catalog", stale, move || blocking(move || Ok(core.game_settings.catalog())));
        let core = page.env.core.clone();
        let actions_seen: Query<Vec<String>> = cx.q.get("gs/actions", stale, move || blocking(move || Ok(core.game_settings.action_catalog())));
        let state_version = actions::dirty();
        let key = (view.version, state_version, catalog.version, actions_seen.version, i18n::lang());
        if self.derived.as_ref().is_none_or(|d| d.key != key) {
            self.derived = Some(derive(key, &data, page.state, account, catalog.data.as_deref().map_or(&[], Vec::as_slice)));
        }
        if let Some(d) = &mut self.derived {
            // Rows of the shown keybind profile.
            let current = self.keybinds.current(&d.profiles);
            if d.rows.0 != current {
                let rows = action_rows(&d.blob, current);
                let mut addable: Vec<String> = actions_seen.data.as_deref().map_or_else(Vec::new, |a| a.iter().filter(|a| !rows.iter().any(|r| &r.action == *a)).cloned().collect());
                addable.sort();
                d.rows = (current.to_owned(), rows, addable);
            }
        }

        let name = page.names.get(&account.puuid);
        self.header(ui, cx, page, account, &data, name);
        if data.cloud_at.is_none() {
            ui.add_space(16.0);
            local_hint(ui);
        }
        self.pending(ui, page, account);
        if page.state.default_id.is_some() {
            ui.add_space(16.0);
            exclude_toggle(ui, page, &account.puuid);
        }
        ui.add_space(16.0);
        let labels: Vec<&str> = CATEGORIES.iter().map(|c| t(c.key())).collect();
        if segmented(ui, &mut self.tab, &labels) {
            self.settings.clear();
        }
        ui.add_space(20.0);
        ui.scope(|ui| {
            ui.set_width(ui.available_width());
            match CATEGORIES[self.tab] {
                Category::Crosshair => {
                    if let Some(d) = &self.derived {
                        self.crosshair.show(ui, page, account, &d.crosshair);
                    }
                }
                Category::Keybinds => self.keybinds_tab(ui, cx, page, account),
                category => self.settings_tab(ui, page, account, category),
            }
        });
        self.dialogs(page, account, &data, name);
    }

    fn header(&mut self, ui: &mut Ui, cx: &mut Cx, page: &Page, account: &Account, view: &AccountView, name: Option<&String>) {
        let width = ui.available_width();
        let top = ui.cursor().top();
        let any = self.derived.as_ref().is_some_and(|d| !d.available.is_empty());

        // The buttons, right aligned; they drop below the name when there is no room beside it.
        let button_width = |ui: &Ui, key: &str| txt(t(key)).medium().width(ui) + 48.0;
        let buttons = ["gs.actions.copyTo", "gs.actions.savePreset", "gs.actions.export", "gs.actions.backups"].iter().map(|k| button_width(ui, k) + 4.0).sum::<f32>() + 32.0;
        // The name is `flex-1` (basis 0): the buttons only wrap when they don't fit at all.
        let beside = width - buttons - 12.0;
        let stacked = beside < 0.0;
        let text_width = if stacked { width } else { beside };

        let mut left = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(egui::pos2(ui.cursor().left(), top), Vec2::new(text_width, f32::INFINITY))).id_salt("who"));
        left.spacing_mut().item_spacing = Vec2::ZERO;
        let title = name.map_or_else(|| t("gs.unknown").to_owned(), Clone::clone);
        let (rect, _) = left.allocate_exact_size(Vec2::new(text_width, 32.0), Sense::hover());
        heading(title).xl2().truncate().paint_max(&left, rect.left_center(), Align2::LEFT_CENTER, text_width);
        meta(&mut left, account, view);
        let left_height = left.min_rect().bottom() - top;

        let row_top = if stacked { top + left_height + 12.0 } else { top };
        let row = Rect::from_min_size(egui::pos2(ui.cursor().left(), row_top), Vec2::new(width, 32.0));
        // Wrapped, the buttons start at the left.
        let row = if stacked { Rect::from_min_size(row.min, Vec2::new(buttons.min(width), 32.0)) } else { row };
        let mut right = ui.new_child(UiBuilder::new().max_rect(row).layout(egui::Layout::right_to_left(egui::Align::Center)).id_salt("actions"));
        right.spacing_mut().item_spacing.x = 4.0;
        if gs_kit::icon_button(&mut right, Icon::Trash, t("gs.delete.action"), 32.0, MUTED_FOREGROUND, LOSS).clicked() {
            self.delete = Some(None);
        }
        self.backups(&mut right, cx, page, account);
        let fallback = name.map_or_else(|| account.puuid.chars().take(8).collect(), |n| n.replacen('#', "-", 1));
        if right.add(button::ghost(t("gs.actions.export")).small().icon(Icon::Download.plain(16.0)).disabled(!any)).clicked() {
            self.open_name(true, fallback);
        }
        if right.add(button::outline(t("gs.actions.savePreset")).small().icon(Icon::Save.plain(16.0)).disabled(!any)).clicked() {
            self.open_name(false, name.cloned().unwrap_or_else(|| t("gs.unknown").to_owned()));
        }
        if right.add(button::outline(t("gs.actions.copyTo")).small().icon(Icon::Send.plain(16.0)).disabled(!any)).clicked()
            && let Some(d) = &self.derived
        {
            let label = name.cloned().unwrap_or_else(|| t("gs.unknown").to_owned());
            self.copy = Some(ApplyState::new(label, pick(&view.blob, Some(&view.gus), &d.available), d.available.clone(), Some(account.puuid.clone())));
        }
        let height = if stacked { left_height + 12.0 + 32.0 } else { left_height.max(32.0) };
        ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    }

    fn open_name(&mut self, export: bool, fallback: String) {
        let cats = self.derived.as_ref().map_or_else(Vec::new, |d| d.available.clone());
        self.name_dialog = Some(NameDialog { export, name: fallback.clone(), fallback, cats, job: None, focus: true });
    }

    fn backups(&mut self, ui: &mut Ui, cx: &mut Cx, page: &Page, account: &Account) {
        let response = ui.add(button::ghost(t("gs.actions.backups")).small().icon(Icon::History.plain(16.0)));
        if self.restore.as_ref().is_some_and(Job::done) {
            self.restore = None;
        }
        let restoring = self.restore.is_some();
        egui::Popup::menu(&response).frame(gs_kit::menu_frame()).gap(4.0).align(egui::RectAlign::BOTTOM_END).width(278.0).show(|ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            ui.set_width(278.0);
            let core = page.env.core.clone();
            let puuid = account.puuid.clone();
            let key = format!("gs/backups/{puuid}");
            let backups: Query<Vec<Backup>> = cx.q.get(&key, Options::stale(Duration::ZERO), move || blocking(move || Ok(core.game_settings.backups(&puuid))));
            egui::Frame::new().inner_margin(egui::Margin::symmetric(8, 6)).show(ui, |ui| {
                ui.add(txt(t("gs.backups.hint")).xs().muted().wrap());
            });
            gs_kit::menu_separator(ui, 278.0);
            let list = backups.data.as_deref().map_or(&[][..], Vec::as_slice);
            if list.is_empty() {
                egui::Frame::new().inner_margin(egui::Margin::symmetric(8, 6)).show(ui, |ui| ui.add(txt(t("gs.backups.none")).muted()));
            }
            for backup in list {
                let needs_sign_in = backup.kind == BackupKind::Cloud && page.client.is_none_or(|c| c.puuid != account.puuid);
                let kind = t(match backup.kind {
                    BackupKind::Cloud => "gs.backups.cloud",
                    BackupKind::Local => "gs.backups.local",
                });
                let item = gs_kit::menu_item(ui, 278.0, kind, &i18n::time_ago(backup.at as i64), false, !needs_sign_in && !restoring);
                if item.clicked() && !needs_sign_in && !restoring {
                    self.restore = Some(actions::restore(&page.env, account.clone(), backup.clone()));
                }
                if needs_sign_in {
                    item.on_hover_text(t("gs.backups.needSignIn"));
                }
            }
        });
    }

    fn pending(&self, ui: &mut Ui, page: &Page, account: &Account) {
        let Some(jobs) = page.state.pending.get(&account.puuid).filter(|j| !j.is_empty()) else { return };
        ui.add_space(16.0);
        egui::Frame::new().fill(alpha(GOLD, 0.05)).stroke(Stroke::new(1.0, alpha(GOLD, 0.4))).corner_radius(RADIUS).inner_margin(12).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            ui.add(txt(t("gs.pending.title")).medium());
            ui.add(txt(t("gs.pending.hint")).xs().muted().wrap());
            ui.add_space(8.0);
            for (i, job) in jobs.iter().enumerate() {
                if i > 0 {
                    ui.add_space(4.0);
                }
                let what = if let Some(p) = &job.patch {
                    t_args("gs.settings.count", &[("count", &(p.set.len() + p.remove.len()))])
                } else if let Some(k) = &job.key_ops {
                    t_args("gs.settings.count", &[("count", &k.len())])
                } else {
                    job.categories.iter().map(|c| t(c.key())).collect::<Vec<_>>().join(", ")
                };
                let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 32.0), Sense::hover());
                txt(format!("{} · {what}", job.label)).truncate().paint_max(ui, rect.left_center(), Align2::LEFT_CENTER, rect.width() - 40.0);
                let at = Rect::from_min_size(egui::pos2(rect.right() - 32.0, rect.top()), Vec2::splat(32.0));
                let mut child = ui.new_child(UiBuilder::new().max_rect(at).id_salt(("pending", i)));
                if gs_kit::icon_button(&mut child, Icon::X, t("gs.pending.remove"), 32.0, FOREGROUND, FOREGROUND).clicked() {
                    let puuid = account.puuid.clone();
                    actions::state_change(&page.env, move |core| core.game_settings.remove_pending(&puuid, i));
                }
            }
        });
    }

    fn keybinds_tab(&mut self, ui: &mut Ui, cx: &mut Cx, page: &Page, account: &Account) {
        let lang = i18n::lang().code();
        let assets = page.env.core.assets.clone();
        let agents: Query<Arc<Vec<AgentInfo>>> = cx.q.get(&format!("gs/agents/{lang}"), Options::forever(), move || async move { assets.agents(lang).await });
        let Some(d) = &self.derived else { return };
        let data = KeybindsData {
            has_keybinds: d.has_keybinds || d.pending_keys,
            signed_in: page.client.is_some_and(|c| c.puuid == account.puuid),
            profiles: &d.profiles,
            rows: &d.rows.1,
            addable: &d.rows.2,
            agents: agents.data.as_deref().map_or(&[], |a| a.as_slice()),
        };
        let ops: Vec<KeyOp> = self.keybinds.show(ui, &data);
        if !ops.is_empty() {
            actions::key_ops(&page.env, account.clone(), page.client.cloned(), ops);
        }
    }

    fn settings_tab(&mut self, ui: &mut Ui, page: &Page, account: &Account, category: Category) {
        if self.edit.as_ref().is_some_and(Job::done) {
            self.edit = None;
        }
        let Some(d) = &self.derived else { return };
        let Some((_, rows, addable)) = d.settings.iter().find(|s| s.0 == category) else { return };
        let data = SettingsData { signed_in: page.client.is_some_and(|c| c.puuid == account.puuid), rows, addable, pending: self.edit.is_some() };
        let found = self.settings.show(ui, &data);
        for action in found {
            let (patch, gus) = match action {
                SettingsAction::Commit(i, value) => match &rows[i].gus {
                    Some((section, key)) => {
                        let mut gus = Gus::new();
                        gus.entry(section.clone()).or_default().insert(key.clone(), gus_text(&value));
                        (Patch::default(), Some(gus))
                    }
                    None => (Patch { set: vec![Entry { setting_enum: rows[i].id.clone(), value }], remove: Vec::new() }, None),
                },
                SettingsAction::Reset(id) => (Patch { set: Vec::new(), remove: vec![id] }, None),
                SettingsAction::Add(id, value) => (Patch { set: vec![Entry { setting_enum: id, value }], remove: Vec::new() }, None),
            };
            self.edit = Some(actions::edit_settings(&page.env, account.clone(), page.client.cloned(), patch, gus));
        }
    }

    fn dialogs(&mut self, page: &Page, account: &Account, view: &AccountView, name: Option<&String>) {
        let ctx = &page.env.ctx;
        if let Some(copy) = &mut self.copy
            && !copy.show(page)
        {
            self.copy = None;
        }
        if let Some(d) = &mut self.name_dialog {
            let available = self.derived.as_ref().map_or_else(Vec::new, |d| d.available.clone());
            let action = t(if d.export { "gs.actions.export" } else { "gs.actions.savePreset" });
            let mut open = !d.job.as_ref().is_some_and(Job::done);
            gs_kit::modal(ctx, "name", &mut open, 512.0, action, None, |ui| {
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 16.0);
                let edit = Input::new(&mut d.name).hint(t("gs.presets.name")).label(t("gs.presets.name")).max(60).focus(std::mem::take(&mut d.focus)).show(ui);
                let mut submit = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if let Some(v) = category_picker(ui, &available, &d.cats) {
                    d.cats = v;
                }
                let ready = d.job.is_none() && !d.cats.is_empty();
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    submit |= ui.add(button::primary(action).disabled(!ready)).clicked();
                });
                if submit && ready {
                    let trimmed = d.name.trim();
                    let named = if trimmed.is_empty() { d.fallback.clone() } else { trimmed.to_owned() };
                    let preset = new_preset(&named, &d.cats, view, &account.puuid, name);
                    d.job = Some(if d.export {
                        actions::export(&page.env, preset)
                    } else {
                        page.env.run(|core, ctx| async move {
                            match tokio::task::spawn_blocking(move || core.game_settings.save_preset(preset)).await {
                                Ok(Ok(())) => {
                                    actions::success(&ctx, t("gs.presets.saved").to_owned(), None, None);
                                    true
                                }
                                Ok(Err(e)) => {
                                    actions::error(&ctx, e);
                                    false
                                }
                                Err(e) => {
                                    actions::error(&ctx, e.to_string());
                                    false
                                }
                            }
                        })
                    });
                }
            });
            if !open {
                self.name_dialog = None;
            }
        }
        if let Some(job) = &mut self.delete {
            let mut open = !job.as_ref().is_some_and(|j| j.done() && j.ok());
            if job.as_ref().is_some_and(Job::done) && open {
                *job = None;
            }
            let running = page.client.is_some_and(|c| c.game_running && c.puuid == account.puuid);
            let title = t_args("gs.delete.title", &[("name", &name.cloned().unwrap_or_else(|| account.puuid.chars().take(8).collect()))]);
            gs_kit::modal(ctx, "delete-account", &mut open, 512.0, &title, Some(t("gs.delete.body")), |ui| {
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 16.0);
                if running {
                    ui.add(txt(t("gs.delete.gameRunning")).color(LOSS).wrap());
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let ready = !running && job.is_none();
                    if ui.add(button::destructive(t("gs.delete.action")).icon(Icon::Trash.plain(16.0)).disabled(!ready)).clicked() {
                        *job = Some(actions::delete_account(&page.env, account.clone()));
                    }
                    if ui.add(button::outline(t("gs.delete.cancel"))).clicked() {
                        ui.close();
                    }
                });
            });
            if !open {
                self.delete = None;
            }
        }
    }
}

fn derive(key: (u64, u64, u64, u64, i18n::Lang), view: &AccountView, state: &GsState, account: &Account, catalog: &[CatalogItem]) -> Derived {
    let all = pick(&view.blob, Some(&view.gus), &CATEGORIES);
    // Queued keybind changes show as if applied.
    let ops: Vec<KeyOp> = state.pending.get(&account.puuid).into_iter().flatten().flat_map(|j| j.key_ops.iter().flatten().cloned()).collect();
    let mut blob = view.blob.clone();
    if !ops.is_empty() {
        clutchboard_core::game_settings::apply_key_ops(&mut blob, &ops);
    }
    let settings = [Category::Mouse, Category::Audio, Category::Video, Category::Other]
        .into_iter()
        .map(|c| {
            let (rows, addable) = settings_rows(view, c, catalog);
            (c, rows, addable)
        })
        .collect();
    Derived {
        key,
        available: present_categories(&all),
        crosshair: CrosshairData::new(&view.blob),
        has_keybinds: view.has_keybinds,
        pending_keys: !ops.is_empty(),
        profiles: agent_profiles(&blob),
        blob,
        // Never a real profile name, so the first frame computes the rows.
        rows: (String::new(), Vec::new(), Vec::new()),
        settings,
    }
}

/// Region, short puuid and where the shown values come from (`flex-wrap gap-x-3`).
fn meta(ui: &mut Ui, account: &Account, view: &AccountView) {
    let source = view.cloud_at.map_or_else(|| t("gs.source.local").to_owned(), |at| t_args("gs.source.cloud", &[("when", &i18n::time_ago(at as i64))]));
    let width = ui.available_width();
    let region = txt(account.region.to_uppercase()).xs().muted();
    let short: String = account.puuid.chars().take(8).collect();
    let id = ui.painter().layout_no_wrap(short, gs_kit::mono(12.0), MUTED_FOREGROUND);
    let source = txt(source).xs().muted();
    let widths = [region.width(ui), id.size().x, source.width(ui)];
    let mut x = 0.0;
    let mut line = 0.0;
    let origin = ui.cursor().min;
    let mut at = |w: f32| {
        if x > 0.0 && x + w > width {
            x = 0.0;
            line += 16.0;
        }
        let pos = origin + Vec2::new(x, line + 8.0);
        x += w + 12.0;
        pos
    };
    let places = widths.map(&mut at);
    region.paint(ui, places[0], Align2::LEFT_CENTER);
    ui.painter().galley(places[1] - Vec2::new(0.0, id.size().y / 2.0), id, MUTED_FOREGROUND);
    source.paint(ui, places[2], Align2::LEFT_CENTER);
    ui.allocate_exact_size(Vec2::new(width, places[2].y - origin.y + 8.0), Sense::hover());
}

fn local_hint(ui: &mut Ui) {
    let width = ui.available_width();
    let galley = txt(t("gs.source.localHint")).xs().muted().wrap().galley(ui, width - 26.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, galley.size().y + 18.0), Sense::hover());
    crate::widgets::feedback::dashed_rect(ui, rect.shrink(0.5), BORDER);
    ui.painter().galley(rect.min + Vec2::new(13.0, 9.0), galley, MUTED_FOREGROUND);
}

fn exclude_toggle(ui: &mut Ui, page: &Page, puuid: &str) {
    let excluded = page.state.excluded.iter().any(|x| x == puuid);
    let label = txt(t("gs.auto.exclude")).muted();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(24.0 + label.width(ui), 20.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, excluded, t("gs.auto.exclude")));
    checkbox_box(ui, Rect::from_center_size(rect.left_center() + Vec2::new(8.0, 0.0), Vec2::splat(16.0)), excluded, response.hovered());
    label.paint(ui, rect.left_center() + Vec2::new(24.0, 0.0), Align2::LEFT_CENTER);
    if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
        let puuid = puuid.to_owned();
        actions::state_change(&page.env, move |core| core.game_settings.set_excluded(&puuid, !excluded));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn video_file_values_and_labels() {
        assert_eq!(gus_value("True"), Value::Bool(true));
        assert_eq!(gus_value("1920"), Value::from(1920));
        assert_eq!(gus_value("144.000000"), Value::from(144));
        assert_eq!(gus_value(""), Value::String(String::new()));
        assert_eq!(gus_text(&gus_value("false")), "False");
        assert_eq!(gus_text(&gus_value("0.5")), "0.5");
        assert_eq!(gus_label("sg.ShadowQuality"), "Shadow Quality");
        assert_eq!(gus_label("bUseVSync"), "Use V Sync");
    }
}
