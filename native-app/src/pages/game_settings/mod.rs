//! The Game Settings page: every Valorant account's settings on this PC.

mod account;
mod actions;
mod crosshair_tab;
mod presets;

pub use actions::tick_watcher;

use crate::app::Cx;
use crate::i18n::{self, t, t_args};
use crate::icons::Icon;
use crate::query::{Options, Query};
use crate::text::{heading, rich, txt};
use crate::theme::*;
use crate::widgets::{button, gs_kit, page, skeleton};
use account::AccountPanel;
use actions::{Env, Job};
use clutchboard_core::game_settings::{Account, GsState, names};
use clutchboard_core::riot_local::ClientStatus;
use egui::{Align2, CursorIcon, Rect, Sense, Ui, UiBuilder, Vec2};
use presets::{ApplyState, known};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

/// puuid -> `Name#TAG`.
type Names = HashMap<String, String>;

/// What every part of the page gets.
struct Page<'a> {
    env: Env,
    state: &'a GsState,
    accounts: &'a [Account],
    names: &'a Names,
    client: Option<&'a ClientStatus>,
    /// Window width, for the CSS breakpoints.
    viewport: f32,
}

/// The background name lookup of this visit.
struct Lookup {
    cancel: Arc<AtomicBool>,
    left: Arc<AtomicUsize>,
}

pub struct GameSettingsPage {
    selected: Option<String>,
    /// Write counter the queries were read at.
    seen: u64,
    apply: Option<ApplyState>,
    panel: Option<Box<AccountPanel>>,
    lookup: Option<Lookup>,
    importing: Option<Job>,
    /// Version of the last cloud copy shown.
    cloud: (String, u64),
    orphans: u64,
}

impl Default for GameSettingsPage {
    fn default() -> Self {
        // `u64::MAX`: read everything again on arrival.
        Self { selected: None, seen: u64::MAX, apply: None, panel: None, lookup: None, importing: None, cloud: Default::default(), orphans: 0 }
    }
}

impl Drop for GameSettingsPage {
    fn drop(&mut self) {
        if let Some(lookup) = &self.lookup {
            lookup.cancel.store(true, Ordering::Relaxed);
        }
    }
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tokio::task::spawn_blocking(work).await.map_err(|e| e.to_string())?
}

impl GameSettingsPage {
    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        gs_kit::install_mono(&cx.ctx);
        let env = Env::new(cx.services, &cx.ctx);
        tick_watcher(cx.services, &cx.ctx);

        let dirty = actions::dirty();
        if std::mem::replace(&mut self.seen, dirty) != dirty {
            for key in ["gs/state", "gs/names", "gs/accounts", "gs/view/", "gs/backups/", "gs/catalog", "gs/actions"] {
                cx.q.invalidate(key);
            }
        }

        let core = env.core.clone();
        let state: Query<GsState> = cx.q.get("gs/state", Options::forever(), move || blocking(move || core.game_settings.state()));
        let core = env.core.clone();
        let accounts: Query<Vec<Account>> = cx.q.get("gs/accounts", Options::stale(Duration::from_secs(30)), move || blocking(move || Ok(core.game_settings.accounts())));
        let core = env.core.clone();
        let ctx = cx.ctx.clone();
        let options = Options { stale: Duration::from_secs(3), interval: Some(Duration::from_secs(10)), ..Options::default() }.on_focus();
        let client: Query<Option<ClientStatus>> = cx.q.get("gs/client", options, move || async move {
            let client = core.game_settings.client().await?;
            if let Some(c) = client.clone().filter(|c| c.name.is_some()) {
                // Remember the signed-in account's name for the account list.
                blocking(move || {
                    if let (Some(name), Some(tag)) = (&c.name, &c.tag) {
                        core.stores.observe_live([(c.puuid.as_str(), name.as_str(), tag.as_str())]);
                    }
                    let known = core.game_settings.state()?.names.get(&c.puuid).map(|n| n.name.clone());
                    if known != c.name {
                        core.game_settings.remember_name(&c)?;
                        actions::bump(&ctx);
                    }
                    Ok(())
                })
                .await?;
            }
            Ok::<_, String>(client)
        });
        let core = env.core.clone();
        let names: Query<Names> = cx.q.get("gs/names", Options::stale(Duration::ZERO), move || {
            blocking(move || {
                let state = core.game_settings.state()?;
                let recent = core.stores.recent();
                Ok(core.stores.with_seen(|seen| names::known_names(Some(&state), &recent, seen)))
            })
        });

        let signed: Option<ClientStatus> = client.data.as_deref().cloned().flatten();
        if let Some(c) = &signed {
            // The signed-in account's latest cloud copy.
            let core = env.core.clone();
            let key = format!("gs/cloud/{}", c.puuid);
            let copy: Query<bool> = cx.q.get(&key, Options::stale(Duration::from_secs(60)), move || async move { core.game_settings.capture_cloud().await.map(|c| c.is_some()) });
            if copy.version > 0 && self.cloud != (c.puuid.clone(), copy.version) {
                self.cloud = (c.puuid.clone(), copy.version);
                cx.q.invalidate(&format!("gs/view/{}", c.puuid));
            }
        }

        let list: &[Account] = accounts.data.as_deref().map_or(&[], Vec::as_slice);
        let empty = Names::new();
        let names = names.data.as_deref().unwrap_or(&empty);
        if let Some(state) = state.data.as_deref() {
            self.tidy_names(&env, state, list, names, signed.as_ref(), accounts.version > 0);
        }

        let current = self.selected.as_deref().or(signed.as_ref().map(|c| c.puuid.as_str())).and_then(|p| list.iter().find(|a| a.puuid == p)).or_else(|| list.first()).cloned();
        let viewport = cx.ctx.content_rect().width();
        let dropped = cx.ctx.input(|i| i.raw.dropped_files.clone());
        if self.importing.as_ref().is_some_and(Job::done) {
            self.importing = None;
        }
        for file in dropped {
            actions::import(&env, Some(file.path().to_path_buf()));
        }

        page(ui, 1280.0, 32.0, 32.0, 32.0, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            if header(ui, signed.as_ref()) {
                cx.q.invalidate("gs/");
            }
            ui.add_space(24.0);
            if let Some(state) = state.data.as_deref() {
                let page = Page { env: env.clone(), state, accounts: list, names, client: signed.as_ref(), viewport };
                presets::section(ui, &page, &mut self.apply, &mut self.importing);
            } else if let Some(error) = &state.error {
                ui.add(txt(error.as_str()).color(LOSS).wrap());
            }
            ui.add_space(24.0);

            let width = ui.available_width();
            let wide = viewport >= 1024.0;
            let origin = ui.cursor().min;
            let aside_width = if wide { 272.0 } else { width };
            let mut aside = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(origin, Vec2::new(aside_width, f32::INFINITY))).id_salt("aside"));
            aside.set_width(aside_width);
            aside.spacing_mut().item_spacing = Vec2::new(0.0, 8.0);
            let left = self.lookup.as_ref().map_or(0, |l| l.left.load(Ordering::Relaxed));
            if let Some(puuid) = account_list(&mut aside, list, current.as_ref(), names, state.data.as_deref(), signed.as_ref(), left, accounts.is_pending()) {
                self.selected = Some(puuid);
            }
            let mut bottom = aside.min_rect().bottom();

            let at = if wide { origin + Vec2::new(272.0 + 24.0, 0.0) } else { egui::pos2(origin.x, bottom + 24.0) };
            if let (Some(account), Some(state)) = (current.as_ref(), state.data.as_deref()) {
                let detail_width = if wide { width - 296.0 } else { width };
                let mut detail = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(at, Vec2::new(detail_width, f32::INFINITY))).id_salt(("detail", &account.puuid)));
                detail.set_width(detail_width);
                detail.spacing_mut().item_spacing = Vec2::ZERO;
                if self.panel.as_ref().is_none_or(|p| p.puuid != account.puuid) {
                    self.panel = Some(Box::new(AccountPanel::new(&account.puuid)));
                }
                if let Some(panel) = &mut self.panel {
                    let page = Page { env: env.clone(), state, accounts: list, names, client: signed.as_ref(), viewport };
                    panel.show(&mut detail, cx, &page, account);
                }
                bottom = bottom.max(detail.min_rect().bottom());
            }
            ui.allocate_exact_size(Vec2::new(width, bottom - origin.y), Sense::hover());
        });

        if let (Some(state), Some(apply)) = (state.data.as_deref(), &mut self.apply) {
            let page = Page { env: env.clone(), state, accounts: list, names, client: signed.as_ref(), viewport };
            if !apply.show(&page) {
                self.apply = None;
            }
        }
    }

    /// Looks unknown accounts up once per visit and forgets the names of deleted folders.
    fn tidy_names(&mut self, env: &Env, state: &GsState, accounts: &[Account], names: &Names, client: Option<&ClientStatus>, loaded: bool) {
        if !loaded || accounts.is_empty() {
            return;
        }
        if self.lookup.is_none() {
            let todo = names::unnamed(accounts, names, state, i18n::now_ms() as u64);
            // Not before the local names are in: they would all look unknown.
            if !todo.is_empty() && (!names.is_empty() || state.names.is_empty()) {
                let lookup = Lookup { cancel: Arc::default(), left: Arc::default() };
                let (cancel, left, core, ctx) = (lookup.cancel.clone(), lookup.left.clone(), env.core.clone(), env.ctx.clone());
                env.runtime.spawn(async move {
                    // Re-read: the list may have been built before the stores' names were.
                    let todo: Vec<String> = {
                        let recent = core.stores.recent();
                        let known = core.stores.with_seen(|seen| names::known_names(None, &recent, seen));
                        todo.into_iter().filter(|p| !known.contains_key(p)).collect()
                    };
                    core.game_settings
                        .lookup_names(&core.api, &todo, &cancel, |n| {
                            left.store(n, Ordering::Relaxed);
                            actions::bump(&ctx);
                        })
                        .await;
                });
                self.lookup = Some(lookup);
            }
        }
        let live = |puuid: &String| accounts.iter().any(|a| &a.puuid == puuid) || client.is_some_and(|c| &c.puuid == puuid);
        if self.orphans != self.seen && state.names.keys().chain(state.name_misses.keys()).any(|p| !live(p)) {
            self.orphans = self.seen;
            let signed = client.map(|c| c.puuid.clone());
            actions::state_change(env, move |core| core.game_settings.forget_orphan_names(signed.as_deref()));
        }
    }
}

/// Title, intro, client status and refresh. True when refresh was pressed.
fn header(ui: &mut Ui, client: Option<&ClientStatus>) -> bool {
    let width = ui.available_width();
    let mut parts = vec![match client {
        Some(c) => {
            let name = c.name.as_ref().map_or_else(|| c.puuid.chars().take(8).collect::<String>(), |n| format!("{n}#{}", c.tag.as_deref().unwrap_or_default()));
            txt(t_args("gs.client.signedIn", &[("name", &name)])).color(WIN)
        }
        None => txt(t("gs.client.closed")).muted(),
    }];
    if client.is_some_and(|c| c.game_running) {
        parts.push(txt(format!("  · {}", t("gs.client.gameRunning"))).color(GOLD));
    }
    let status = ui.painter().layout_job(rich(&parts, width * 0.6));
    let refresh = t("gs.actions.refresh");
    let button_width = txt(refresh).medium().width(ui) + 48.0;
    let title_width = (width - status.size().x - button_width - 32.0).max(120.0);

    let top = ui.cursor().top();
    let mut title = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(ui.cursor().min, Vec2::new(title_width, f32::INFINITY))).id_salt("title"));
    title.spacing_mut().item_spacing = Vec2::ZERO;
    title.add(heading(t("gs.title")).xl3().uppercase().wrap());
    title.add_space(4.0);
    title.scope(|ui| {
        ui.set_max_width(title_width.min(768.0));
        ui.add(txt(t("gs.intro")).muted().wrap());
    });
    let height = title.min_rect().bottom() - top;

    let row = Rect::from_min_size(egui::pos2(ui.cursor().left(), top + height - 32.0), Vec2::new(width, 32.0));
    let mut right = ui.new_child(UiBuilder::new().max_rect(row).layout(egui::Layout::right_to_left(egui::Align::Center)).id_salt("status"));
    right.spacing_mut().item_spacing.x = 16.0;
    let clicked = right.add(button::outline(refresh).small().icon(Icon::RefreshCw.plain(16.0))).clicked();
    // `items-end`: the status line sits on the row's bottom edge.
    let (rect, _) = right.allocate_exact_size(Vec2::new(status.size().x, 32.0), Sense::hover());
    right.painter().galley(egui::pos2(rect.left(), rect.bottom() - status.size().y), status, MUTED_FOREGROUND);
    ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    clicked
}

/// The account column. Returns the clicked puuid.
#[allow(clippy::too_many_arguments)]
fn account_list(ui: &mut Ui, list: &[Account], current: Option<&Account>, names: &Names, state: Option<&GsState>, client: Option<&ClientStatus>, finding: usize, loading: bool) -> Option<String> {
    let mut clicked = None;
    let width = ui.available_width();
    let (head, _) = ui.allocate_exact_size(Vec2::new(width, 16.0), Sense::hover());
    txt(format!("{} ({})", t("gs.accounts"), list.len())).xs().semibold().muted().uppercase().paint(ui, head.left_center(), Align2::LEFT_CENTER);
    if finding > 0 {
        let label = txt(t_args("gs.findingNames", &[("n", &finding)])).xs().muted();
        let rect = label.paint(ui, head.right_center(), Align2::RIGHT_CENTER);
        Icon::Loader.paint_spinning(ui, egui::pos2(rect.left() - 13.0, head.center().y), 14.0, MUTED_FOREGROUND);
        let area = rect.expand2(Vec2::new(20.0, 0.0));
        let response = ui.interact(area, ui.scope_id().with("finding"), Sense::hover());
        response.on_hover_text(t("gs.findNamesHint"));
    }
    if loading {
        skeleton(ui, [width, 256.0]);
        return None;
    }
    if list.is_empty() {
        ui.add(txt(t("gs.noAccounts")).muted().wrap());
        return None;
    }
    ui.spacing_mut().item_spacing.y = 4.0;
    for a in list {
        let active = current.is_some_and(|c| c.puuid == a.puuid);
        let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 54.0), Sense::click());
        let name = names.get(&a.puuid);
        let label = known(names, &a.puuid);
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, active, &label));
        if !ui.is_rect_visible(rect) {
            continue;
        }
        let fill = if response.hovered() {
            ACCENT
        } else if active {
            alpha(PRIMARY, 0.05)
        } else {
            egui::Color32::TRANSPARENT
        };
        gs_kit::box_at(ui, rect, fill, if active { alpha(PRIMARY, 0.6) } else { egui::Color32::TRANSPARENT });
        let signed = client.is_some_and(|c| c.puuid == a.puuid);
        let title = txt(&label).medium().truncate();
        let title = if name.is_none() { title.muted() } else { title };
        title.paint_max(ui, rect.min + Vec2::new(13.0, 19.0), Align2::LEFT_CENTER, width - 26.0 - if signed { 16.0 } else { 0.0 });
        if signed {
            let dot = egui::pos2(rect.right() - 17.0, rect.top() + 19.0);
            ui.painter().circle_filled(dot, 4.0, WIN);
            ui.interact(Rect::from_center_size(dot, Vec2::splat(8.0)), response.id.with("dot"), Sense::hover()).on_hover_text(t("gs.badge.signedIn"));
        }
        let when = if a.modified > 0 { i18n::time_ago(a.modified as i64) } else { "—".to_owned() };
        let at = txt(when).xs().muted().paint(ui, rect.min + Vec2::new(13.0, 37.0), Align2::LEFT_CENTER);
        let pending = state.and_then(|s| s.pending.get(&a.puuid)).map_or(0, Vec::len);
        if pending > 0 {
            txt(t_args("gs.badge.pending", &[("n", &pending)])).xs().color(GOLD).paint(ui, egui::pos2(at.right() + 8.0, at.center().y), Align2::LEFT_CENTER);
        }
        if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            clicked = Some(a.puuid.clone());
        }
    }
    clicked
}
