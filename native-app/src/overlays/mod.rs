//! In-game panels: one deferred viewport per panel.
//! Frameless, transparent, topmost, never activating (except chat), moved and resized by hand so
//! the game keeps the focus. A closed panel is destroyed, so it costs nothing.

mod chat;
mod friends;
mod live;
mod player;

use crate::app::Cx;
use crate::i18n::t;
use crate::icons::Icon;
use crate::query::Queries;
use crate::router::{Nav, Route};
use crate::scroll::Tracked;
use crate::services::{Command, Services, lock};
use crate::text::{heading, txt};
use crate::theme::*;
use clutchboard_core::game_settings::ConfigRoot;
use clutchboard_platform::overlay::{self, Bounds, player_window};
use clutchboard_platform::watch::{Action, GameWatch};
use clutchboard_platform::window;
use egui::{Align2, Color32, CornerRadius, CursorIcon, Rect, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2, ViewportBuilder, ViewportId, pos2, vec2};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const HEADER: f32 = 32.0;
/// Width of the resize border.
const EDGE: f32 = 6.0;
/// A new window is shown after its first paint, or after this at the latest.
const SHOW_AFTER: Duration = Duration::from_millis(400);

enum Content {
    Live(live::LivePanel),
    Friends,
    Chat(chat::ChatPanel),
    Career,
    Inventory,
}

#[derive(Clone, Copy)]
struct Drag {
    /// Edges being resized (left, top, right, bottom); all false moves the window.
    edges: [bool; 4],
    cursor: (i32, i32),
    rect: (i32, i32, i32, i32),
}

struct Panel {
    id: String,
    /// The player's name; empty for the two hotkey panels.
    title: String,
    services: Services,
    content: Content,
    queries: Option<Queries>,
    nav: Nav,
    hwnd: Option<isize>,
    painted: bool,
    opened: Instant,
    drag: Option<Drag>,
    /// Refetch local data on the next paint.
    stale: bool,
    /// Which window of its kind this is, for the cascade.
    step: usize,
}

/// (default size, minimum size, first position), logical pixels.
fn geometry(id: &str, step: usize) -> (Vec2, Vec2, (f32, f32)) {
    let off = step as f32 * 28.0;
    match player_window(id) {
        Some("chat-") => (vec2(340.0, 420.0), vec2(260.0, 240.0), (500.0 + off, 220.0 + off)),
        Some("career-") => (vec2(400.0, 560.0), vec2(300.0, 300.0), (880.0 + off, 160.0 + off)),
        Some(_) => (vec2(1000.0, 700.0), vec2(560.0, 360.0), (300.0 + off, 120.0 + off)),
        None if id == "friends" => (vec2(320.0, 520.0), vec2(240.0, 260.0), (24.0, 220.0)),
        None => (vec2(460.0, 560.0), vec2(360.0, 280.0), (24.0, 220.0)),
    }
}

impl Panel {
    fn new(id: &str, title: String, services: &Services, step: usize) -> Option<Panel> {
        let content = match (player_window(id), id) {
            (Some("chat-"), _) => Content::Chat(Default::default()),
            (Some("career-"), _) => Content::Career,
            (Some("inventory-"), _) => Content::Inventory,
            (None, "live") => Content::Live(Default::default()),
            (None, "friends") => Content::Friends,
            _ => return None,
        };
        Some(Panel {
            id: id.to_owned(),
            title,
            services: services.clone(),
            content,
            queries: None,
            nav: Nav::new(Route::Search),
            hwnd: None,
            painted: false,
            opened: Instant::now(),
            drag: None,
            stale: false,
            step,
        })
    }

    fn viewport_id(&self) -> ViewportId {
        ViewportId::from_hash_of(("overlay", &self.id))
    }

    /// Unique, so the native window can be found by it.
    fn window_title(&self) -> String {
        format!("ClutchBoard overlay:{}", self.id)
    }

    fn chat(&self) -> bool {
        matches!(self.content, Content::Chat(_))
    }

    fn builder(&self) -> ViewportBuilder {
        let (size, _, (x, y)) = geometry(&self.id, self.step);
        ViewportBuilder::default()
            .with_title(self.window_title())
            .with_decorations(false)
            .with_transparent(true)
            .with_always_on_top()
            .with_taskbar(false)
            .with_active(false)
            .with_visible(false)
            .with_resizable(false)
            .with_maximize_button(false)
            .with_minimize_button(false)
            .with_inner_size(size)
            .with_position([x, y])
    }

    /// Finds, styles, places and shows the native window. Runs on the main loop.
    fn manage(&mut self, ctx: &egui::Context) {
        let Some(hwnd) = self.hwnd else {
            self.hwnd = window::find_own(&self.window_title());
            if let Some(hwnd) = self.hwnd {
                let (size, min, (x, y)) = geometry(&self.id, self.step);
                overlay::apply_styles(hwnd, self.chat());
                let scale = window::scale(hwnd);
                let saved = lock(&self.services.overlay).bounds(&self.id, (f64::from(min.x) * scale, f64::from(min.y) * scale));
                let px = |v: f32| (f64::from(v) * scale).round() as i32;
                match saved {
                    Some(b) => window::set_rect(hwnd, b.x, b.y, b.w as i32, b.h as i32),
                    None => window::set_rect(hwnd, px(x), px(y), px(size.x), px(size.y)),
                }
                ctx.request_repaint_of(self.viewport_id());
            }
            ctx.request_repaint_after(Duration::from_millis(16));
            return;
        };
        if !overlay::styles_applied(hwnd, self.chat()) {
            overlay::apply_styles(hwnd, self.chat());
        }
        if !overlay::is_visible(hwnd) {
            if self.painted || self.opened.elapsed() >= SHOW_AFTER {
                overlay::show_no_activate(hwnd);
                ctx.request_repaint_of(self.viewport_id());
            } else {
                ctx.request_repaint_after(Duration::from_millis(16));
            }
        }
    }

    fn opacity(&self) -> f32 {
        // Player windows follow the friends panel.
        let id = if player_window(&self.id).is_some() { "friends" } else { &self.id };
        lock(&self.services.overlay).opacity(id) as f32
    }

    fn close(&self) {
        self.services.send(Command::Close(self.id.clone()));
    }

    /// Manual move and resize: the system's loops would activate the window.
    fn drag(&mut self, ui: &mut Ui, rect: Rect, close: Rect) {
        let Some(hwnd) = self.hwnd else { return };
        let (pointer, down, pressed) = ui.input(|i| (i.pointer.latest_pos(), i.pointer.primary_down(), i.pointer.primary_pressed()));
        if let Some(drag) = self.drag {
            if !down {
                self.drag = None;
                if let Some((x, y, w, h)) = window::rect(hwnd) {
                    let changed = lock(&self.services.overlay).set_bounds(&self.id, Bounds { x, y, w: w.max(0) as u32, h: h.max(0) as u32 });
                    if changed {
                        self.services.save_overlay();
                    }
                }
                return;
            }
            let at = window::cursor();
            let (dx, dy) = (at.0 - drag.cursor.0, at.1 - drag.cursor.1);
            let (x, y, w, h) = drag.rect;
            let [left, top, right, bottom] = drag.edges;
            let min = geometry(&self.id, 0).1 * window::scale(hwnd) as f32;
            let (min_w, min_h) = (min.x as i32, min.y as i32);
            let next = if drag.edges == [false; 4] {
                (x + dx, y + dy, w, h)
            } else {
                let width = if left {
                    w - dx
                } else if right {
                    w + dx
                } else {
                    w
                }
                .max(min_w);
                let height = if top {
                    h - dy
                } else if bottom {
                    h + dy
                } else {
                    h
                }
                .max(min_h);
                (if left { x + w - width } else { x }, if top { y + h - height } else { y }, width, height)
            };
            window::set_rect(hwnd, next.0, next.1, next.2, next.3);
            ui.ctx().request_repaint();
            return;
        }
        let Some(at) = pointer.filter(|p| rect.contains(*p)) else { return };
        let edges = [at.x < rect.left() + EDGE, at.y < rect.top() + EDGE, at.x > rect.right() - EDGE, at.y > rect.bottom() - EDGE];
        let header = at.y < rect.top() + HEADER && !close.contains(at);
        let cursor = match edges {
            [true, true, _, _] | [_, _, true, true] => Some(CursorIcon::ResizeNwSe),
            [true, _, _, true] | [_, true, true, _] => Some(CursorIcon::ResizeNeSw),
            [true, ..] | [_, _, true, _] => Some(CursorIcon::ResizeHorizontal),
            [_, true, ..] | [.., true] => Some(CursorIcon::ResizeVertical),
            _ => header.then_some(CursorIcon::Move),
        };
        if let Some(cursor) = cursor {
            ui.ctx().set_cursor_icon(cursor);
            if pressed && let Some(window_rect) = window::rect(hwnd) {
                self.drag = Some(Drag { edges, cursor: window::cursor(), rect: window_rect });
            }
        }
    }

    fn paint(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        if ui.input(|i| i.viewport().close_requested()) {
            self.close();
        }
        let services = self.services.clone();
        let queries = self.queries.get_or_insert_with(|| Queries::new(services.runtime.clone(), ctx.clone()));
        if std::mem::take(&mut self.stale) {
            queries.invalidate("local/");
        }

        let rect = ui.max_rect();
        let fill = Color32::from_rgba_unmultiplied(15, 18, 24, (self.opacity() * 255.0).round() as u8);
        ui.painter().rect(rect, CornerRadius::same(8), fill, Stroke::new(1.0, alpha(Color32::WHITE, 0.08)), StrokeKind::Inside);

        // Header: title and close.
        let close = Rect::from_min_size(pos2(rect.right() - 28.0, rect.top() + 4.0), Vec2::splat(24.0));
        let response = ui.interact(close, ui.scope_id().with("close"), Sense::click());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, t("overlay.close")));
        if response.hovered() {
            ui.painter().rect_filled(close, RADIUS_SM, LOSS);
        }
        Icon::X.paint(ui, close.center(), 14.0, if response.hovered() { Color32::WHITE } else { MUTED_FOREGROUND });
        // Player names stay as typed: uppercase breaks Turkish i / İ.
        // A player window is titled with whatever the player is called now.
        if let Some(kind) = player_window(&self.id)
            && let Some((name, tag)) = services.core.stores.current_name(&self.id[kind.len()..])
        {
            self.title = format!("{name}#{tag}");
        }
        let title = if self.title.is_empty() {
            let key = match &self.content {
                Content::Live(_) => "nav.live",
                Content::Career => "chat.career",
                Content::Inventory => "local.allSkins",
                _ => "chat.friends",
            };
            heading(t(key)).xs().semibold().tracking(0.05).uppercase()
        } else {
            heading(self.title.as_str()).xs().semibold()
        };
        title.truncate().paint_max(ui, pos2(rect.left() + 12.0, rect.top() + HEADER / 2.0), Align2::LEFT_CENTER, rect.width() - 52.0);
        ui.painter().hline(rect.x_range(), rect.top() + HEADER, Stroke::new(1.0, alpha(Color32::WHITE, 0.08)));
        if response.clicked() {
            self.close();
        }

        let body = Rect::from_min_max(pos2(rect.left() + 8.0, rect.top() + HEADER + 8.0), rect.max - Vec2::splat(8.0));
        let mut child = ui.new_child(UiBuilder::new().max_rect(body).layout(egui::Layout::top_down(egui::Align::Min)));
        child.set_clip_rect(body.expand(2.0));
        let Panel { id, title, content, queries, nav, hwnd, .. } = self;
        let Some(queries) = queries.as_ref() else { return };
        let mut cx = Cx { route: Route::Search, nav, q: queries, services: &services, viewport: body, ctx: ctx.clone() };
        if let Content::Chat(panel) = content {
            panel.ui(&mut child, &mut cx, id, *hwnd);
        } else {
            egui::ScrollArea::vertical()
                .auto_shrink(false)
                .show(&mut child, |ui| match content {
                    Content::Live(panel) => panel.ui(ui, &mut cx),
                    Content::Friends => friends::ui(ui, &mut cx),
                    Content::Career => player::career(ui, &mut cx, id),
                    Content::Inventory => player::inventory(ui, &mut cx, id, title),
                    Content::Chat(_) => {}
                })
                .tracked(&child);
        }

        self.drag(ui, rect, close);
        self.painted = true;
        // The main loop shows the window (again).
        if self.hwnd.is_some_and(|h| !overlay::is_visible(h)) {
            ctx.request_repaint_of(ViewportId::ROOT);
        }
    }
}

/// The open panels, owned by the main loop.
#[derive(Default)]
pub struct Overlays {
    panels: Vec<(String, Arc<Mutex<Panel>>)>,
}

impl Overlays {
    pub fn any_open(&self) -> bool {
        !self.panels.is_empty()
    }

    fn open(&mut self, id: &str, title: String, services: &Services) {
        if self.panels.iter().any(|(open, _)| open == id) {
            return;
        }
        let step = player_window(id).map_or(0, |kind| self.panels.iter().filter(|(open, _)| open.starts_with(kind)).count());
        if let Some(panel) = Panel::new(id, title, services, step) {
            self.panels.push((id.to_owned(), Arc::new(Mutex::new(panel))));
        }
    }

    fn close(&mut self, matches: impl Fn(&str) -> bool) {
        self.panels.retain(|(id, _)| !matches(id));
    }

    pub fn command(&mut self, command: Command, services: &Services) {
        match command {
            Command::Toggle(id) => {
                if self.panels.iter().any(|(open, _)| open == id) {
                    self.close(|open| open == id);
                } else {
                    self.open(id, String::new(), services);
                }
            }
            Command::ShowPanel(id) => self.open(id, String::new(), services),
            Command::HidePanel(id) => self.close(|open| open == id),
            Command::Open { id, title } => {
                if player_window(&id).is_some() {
                    self.open(&id, title, services);
                }
            }
            Command::Close(id) => self.close(|open| open == id),
            Command::CloseChats => self.close(|open| open.starts_with("chat-")),
            Command::SessionChanged => {
                for (_, panel) in &self.panels {
                    lock(panel).stale = true;
                }
            }
            Command::Show | Command::Quit => {}
        }
    }

    /// A panel still waits for its window.
    pub fn opening(&self) -> bool {
        self.panels.iter().any(|(_, p)| lock(p).hwnd.is_none())
    }

    /// Declares the viewports; call on every ui pass of the main window.
    pub fn show(&mut self, ctx: &egui::Context, _services: &Services) {
        for (_, panel) in &self.panels {
            let (id, builder) = {
                let mut p = lock(panel);
                p.manage(ctx);
                (p.viewport_id(), p.builder())
            };
            let panel = panel.clone();
            ctx.show_viewport_deferred(id, builder, move |ui, _class| lock(&panel).paint(ui));
        }
    }

    /// The screenshot harness draws one panel into its own window.
    #[cfg(feature = "shots")]
    pub fn preview(&mut self, ui: &mut Ui, services: &Services, id: &str) {
        let title = match player_window(id) {
            Some("chat-" | "career-" | "inventory-") => "Mavi Kartal#TR1".to_owned(),
            _ => String::new(),
        };
        self.open(id, title, services);
        if let Some((_, panel)) = self.panels.first() {
            lock(panel).paint(ui);
        }
    }
}

/// Opens and closes panels as the local game session changes.
pub fn watch_game(services: &Services) {
    let core = services.core.clone();
    let mail = services.mail.clone();
    services.runtime.spawn(async move {
        let config = ConfigRoot::under(core.paths.local_app_data.as_deref());
        let mut watch = GameWatch::default();
        loop {
            let session = core.riot.chat_session().await;
            let (actions, wait) = watch.poll(session, |puuid| matches!(config.window_mode(puuid), Some(1 | 2)));
            for action in actions {
                match action {
                    Action::CloseChats => mail.send(Command::CloseChats),
                    Action::SessionChanged => mail.send(Command::SessionChanged),
                    Action::ShowLive => mail.send(Command::ShowPanel("live")),
                    Action::HidePanels => {
                        mail.send(Command::HidePanel("live"));
                        mail.send(Command::HidePanel("friends"));
                    }
                }
            }
            tokio::time::sleep(wait).await;
        }
    });
}

/// A small grey line: the panels' empty and error states.
fn note(ui: &mut Ui, text: &str) {
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.add_space(8.0);
        ui.add(txt(text).xs().muted().wrap());
    });
}
