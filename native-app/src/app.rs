//! The window: splash, tray, hiding, geometry, navigation shortcuts and one frame of the app.

use crate::i18n::{self, t, t_args};
use crate::overlays::Overlays;
use crate::pages::Page;
use crate::query::Queries;
use crate::router::{Nav, Route};
use crate::services::{Command, Services};
use crate::shell::{self, Shell};
use crate::splash::{self, Splash};
use crate::update::Status;
use crate::widgets::{ErrorAction, error_state, toast};
use crate::{fonts, icons, images, look, theme};
use clutchboard_core::henrik::ApiError;
use clutchboard_platform::autostart::{StartWindow, start_window};
use clutchboard_platform::tray::{Tray, TrayEvent};
use clutchboard_platform::{updater, window};
use egui::{Rect, Ui, ViewportCommand, vec2};
use fastframe_shell::window::{Geometry, recover_offscreen};
use fastframe_ui::{NotificationId, Notifications};
use std::path::PathBuf;
use std::time::{Duration, Instant};

pub const APP_ID: &str = "me.gurkankaradag.clutchboard";
const SIZE: [f32; 2] = [1280.0, 820.0];
const MIN_SIZE: [f32; 2] = [960.0, 640.0];
/// This long in the tray and the loaded data is dropped.
const RELEASE_AFTER: Duration = Duration::from_secs(30);
/// Time for that to be freed before the memory goes back to Windows.
const TRIM_AFTER: Duration = Duration::from_secs(3);

/// What a page gets besides its `Ui`.
pub struct Cx<'a> {
    /// The route being drawn.
    pub route: Route,
    pub nav: &'a mut Nav,
    pub q: &'a Queries,
    pub services: &'a Services,
    /// The visible part of the page area (for sticky headers).
    pub viewport: Rect,
    pub ctx: egui::Context,
}

impl Cx<'_> {
    pub fn navigate(&mut self, route: Route) {
        self.nav.push(route);
        self.ctx.request_repaint();
    }

    /// `ErrorState`, with the settings link handled. True when "retry" was pressed.
    pub fn error(&mut self, ui: &mut Ui, error: Option<&ApiError>, not_found: Option<&str>, retry: bool) -> bool {
        match error_state(ui, error, not_found, retry) {
            Some(ErrorAction::Settings) => {
                self.navigate(Route::Settings);
                false
            }
            Some(ErrorAction::Retry) => true,
            None => false,
        }
    }
}

/// What the screenshot harness asks for; `()` without the `shots` feature.
#[cfg(feature = "shots")]
pub type ShotArg = Option<crate::shots::Shot>;
#[cfg(not(feature = "shots"))]
pub type ShotArg = ();

pub struct App {
    services: Services,
    queries: Queries,
    nav: Nav,
    page: Page,
    shell: Shell,
    overlays: Overlays,
    tray: Option<Tray>,
    tray_lang: i18n::Lang,
    splash: Option<Splash>,
    /// How the main window appears once the app (not the splash) starts.
    start: Option<StartWindow>,
    /// Only the tray icon is there.
    hidden: bool,
    /// While hidden: when to act next, and whether the data is already dropped.
    release: Option<(Instant, bool)>,
    quitting: bool,
    hwnd: Option<isize>,
    scale: f32,
    /// The update toast and the version it announced.
    update_toast: Option<(NotificationId, String)>,
    geometry: Geometry,
    geometry_file: PathBuf,
    geometry_dirty: bool,
    recovery_checked: bool,
    focused: bool,
    collected: Instant,
    #[cfg(feature = "shots")]
    shot: Option<crate::shots::Runner>,
}

fn load_geometry(file: &std::path::Path) -> Geometry {
    let value: serde_json::Value = std::fs::read(file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let pair = |key: &str| {
        let list = value.get(key)?.as_array()?;
        Some([list.first()?.as_f64()? as f32, list.get(1)?.as_f64()? as f32])
    };
    Geometry {
        size: pair("size").map(|[w, h]| [w.max(MIN_SIZE[0]), h.max(MIN_SIZE[1])]),
        position: pair("position"),
        maximized: value.get("maximized").and_then(serde_json::Value::as_bool).unwrap_or(false),
    }
}

impl App {
    fn save_geometry(&mut self) {
        if !std::mem::take(&mut self.geometry_dirty) {
            return;
        }
        let g = &self.geometry;
        let json = serde_json::json!({ "size": g.size, "position": g.position, "maximized": g.maximized }).to_string();
        let file = self.geometry_file.clone();
        let write = move || {
            if let Err(error) = clutchboard_core::fsutil::write_atomic(&file, json.as_bytes()) {
                log::warn!("window position not saved: {error}");
            }
        };
        if self.quitting {
            write();
        } else {
            self.services.runtime.spawn_blocking(write);
        }
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        if crate::widgets::keybinds_editor::capturing() {
            return;
        }
        let (back, forward) = ctx.input_mut(|i| {
            let back = i.pointer.button_pressed(egui::PointerButton::Extra1) | i.consume_key(egui::Modifiers::ALT, egui::Key::ArrowLeft);
            let forward = i.pointer.button_pressed(egui::PointerButton::Extra2) | i.consume_key(egui::Modifiers::ALT, egui::Key::ArrowRight);
            (back, forward)
        });
        if back {
            self.nav.back();
        }
        if forward {
            self.nav.forward();
        }
    }

    /// Turns the splash into the main window.
    fn open_main(&mut self, ctx: &egui::Context) {
        self.splash = None;
        let size = self.geometry.size.map_or(vec2(SIZE[0], SIZE[1]), |[w, h]| vec2(w, h));
        ctx.send_viewport_cmd(ViewportCommand::Decorations(true));
        ctx.send_viewport_cmd(ViewportCommand::Resizable(true));
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(size));
        ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(vec2(MIN_SIZE[0], MIN_SIZE[1])));
        let centred = || ctx.input(|i| i.viewport().monitor_size).map(|m| egui::pos2(((m.x - size.x) / 2.0).max(0.0), ((m.y - size.y) / 2.0 - 24.0).max(0.0)));
        if let Some(at) = self.geometry.position.map(|[x, y]| egui::pos2(x, y)).or_else(centred) {
            ctx.send_viewport_cmd(ViewportCommand::OuterPosition(at));
        }
        if self.geometry.maximized {
            ctx.send_viewport_cmd(ViewportCommand::Maximized(true));
        }
        self.recovery_checked = false;
    }

    /// Applies `--autostart` once the main window is set up.
    fn apply_start(&mut self, ctx: &egui::Context) {
        match self.start.take() {
            Some(StartWindow::Hidden) if self.tray.is_some() => self.hide(ctx),
            Some(StartWindow::Hidden | StartWindow::Minimized) => ctx.send_viewport_cmd(ViewportCommand::Minimized(true)),
            _ => {}
        }
    }

    fn hide(&mut self, ctx: &egui::Context) {
        self.save_geometry();
        self.hidden = true;
        ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        self.release = Some((Instant::now() + RELEASE_AFTER, false));
        self.wake_in(ctx, RELEASE_AFTER);
    }

    /// Runs `logic` again after `delay`, also with the window hidden.
    fn wake_in(&self, ctx: &egui::Context, delay: Duration) {
        let ctx = ctx.clone();
        self.services.runtime.spawn(async move {
            tokio::time::sleep(delay).await;
            ctx.request_repaint();
        });
    }

    /// In the tray for a while: drops what can be loaded again, then, once, gives the memory
    /// back to Windows.
    fn release_hidden(&mut self, ctx: &egui::Context) {
        let Some((at, dropped)) = self.release else { return };
        if Instant::now() < at {
            return;
        }
        if dropped {
            self.release = None;
            // Panels are windows on screen.
            if !self.overlays.any_open() {
                clutchboard_platform::memory::give_back();
            }
            return;
        }
        self.page.release();
        self.shell.restore_scroll();
        self.queries.remove("derived/");
        self.queries.remove("match/");
        images::release(ctx);
        let core = self.services.core.clone();
        self.services.runtime.spawn(async move {
            core.archive.release().await;
            core.lobby.prune();
        });
        // One pass of the hidden window: textures are only freed by a pass.
        ctx.send_viewport_cmd(ViewportCommand::RequestPaintWhileHidden);
        ctx.request_repaint();
        self.release = Some((Instant::now() + TRIM_AFTER, true));
        self.wake_in(ctx, TRIM_AFTER);
    }

    fn show(&mut self, ctx: &egui::Context) {
        if self.splash.is_some() {
            // A second launch during the splash: the app opens anyway, just not hidden.
            self.start = None;
            return;
        }
        self.hidden = false;
        self.release = None;
        ctx.send_viewport_cmd(ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(ViewportCommand::Focus);
        if let Some(hwnd) = self.hwnd {
            clutchboard_platform::overlay::focus_window(hwnd);
        }
        self.queries.focus_gained();
        ctx.request_repaint();
    }

    fn quit(&mut self, ctx: &egui::Context) {
        self.quitting = true;
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }

    fn run_commands(&mut self, ctx: &egui::Context) {
        for event in self.tray.as_ref().map(Tray::events).unwrap_or_default() {
            match event {
                TrayEvent::Show => self.show(ctx),
                TrayEvent::Quit => self.quit(ctx),
            }
        }
        for command in self.services.mail.take() {
            match command {
                Command::Show => self.show(ctx),
                Command::Quit => self.quit(ctx),
                other => self.overlays.command(other, &self.services),
            }
        }
    }

    fn native_window(&mut self, ctx: &egui::Context) {
        if self.hwnd.is_none() {
            self.hwnd = window::find_own(t("app.name"));
        }
        if let Some(hwnd) = self.hwnd {
            window::apply_icons(hwnd);
        }
        let scale = ctx.input(|i| i.viewport().native_pixels_per_point.unwrap_or(1.0));
        if let Some(tray) = &mut self.tray {
            if scale != self.scale {
                tray.refresh_icon();
            }
            if self.tray_lang != i18n::lang() {
                self.tray_lang = i18n::lang();
                tray.set_labels(t("tray.open"), t("tray.quit"));
            }
        }
        self.scale = scale;
    }

    fn update_notice(&mut self, ctx: &egui::Context) {
        if self.services.updates.status() == Status::Available
            && let Some(version) = self.services.updates.version()
            && self.update_toast.as_ref().is_none_or(|(_, told)| *told != version)
        {
            let message = t_args("update.available", &[("v", &version)]);
            let id = toast::sticky(ctx, "update", message, t("update.install"));
            self.update_toast = Some((id, version));
        }
        let response = Notifications::show(ctx);
        if self.update_toast.as_ref().is_some_and(|(id, _)| response.action_clicked(*id)) {
            let (updates, dir, mail) = (self.services.updates.clone(), self.services.dirs.updates(), self.services.mail.clone());
            self.services.runtime.spawn(updates.install(dir, mail));
        }
    }
}

impl eframe::App for App {
    /// Transparent for the panels; the main window paints its own background.
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }

    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        #[cfg(feature = "shots")]
        if let Some(shot) = &mut self.shot {
            shot.drive(ctx, &mut self.nav, &self.queries);
            return;
        }
        self.run_commands(ctx);

        if ctx.input(|i| i.viewport().close_requested()) && !self.quitting {
            if self.splash.is_some() {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            } else if self.tray.is_some() && self.services.prefs.close_to_tray() {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                self.hide(ctx);
            } else {
                self.quitting = true;
                self.save_geometry();
            }
        }
        self.native_window(ctx);
        if self.hidden {
            self.release_hidden(ctx);
        }

        if self.splash.as_ref().is_some_and(|s| s.finished(&self.services)) {
            self.open_main(ctx);
        } else if self.splash.is_none() {
            self.apply_start(ctx);
        }

        // A minimized window runs no ui pass, which new panels need.
        if ctx.input(|i| i.viewport().minimized == Some(true)) && self.overlays.opening() {
            ctx.send_viewport_cmd(ViewportCommand::RequestPaintWhileHidden);
        }

        if self.splash.is_some() || self.hidden {
            return;
        }
        // The harness keeps its window off screen.
        #[cfg(feature = "shots")]
        {
            self.recovery_checked |= self.shot.is_some();
        }
        if !std::mem::replace(&mut self.recovery_checked, true) {
            recover_offscreen(ctx, frame);
        }
        if self.geometry.remember(ctx) {
            self.geometry_dirty = true;
        }
        let focused = ctx.input(|i| i.viewport().focused.unwrap_or(true));
        if focused != std::mem::replace(&mut self.focused, focused) {
            if focused {
                self.queries.focus_gained();
                ctx.request_repaint();
            } else {
                self.save_geometry();
            }
        }
        if self.collected.elapsed() > Duration::from_secs(60) {
            self.collected = Instant::now();
            self.queries.collect_garbage();
        }
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        #[cfg(feature = "shots")]
        if let Some(overlay) = self.shot.as_ref().and_then(|s| s.overlay()) {
            let services = self.services.clone();
            self.overlays.preview(ui, &services, &overlay);
            return;
        }
        self.overlays.show(&ctx, &self.services);
        // Nothing to draw while only the tray or the taskbar button is there.
        if self.hidden || ctx.input(|i| i.viewport().minimized == Some(true)) {
            return;
        }
        if let Some(splash) = &self.splash {
            splash.ui(ui, &self.services);
            return;
        }
        self.shortcuts(&ctx);
        ui.painter().rect_filled(ui.max_rect(), 0.0, theme::BACKGROUND);
        shell::show(&mut self.shell, ui, &mut self.page, &mut self.nav, &self.queries, &self.services);
        self.update_notice(&ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.quitting = true;
        self.save_geometry();
        self.services.flush_overlay();
    }

    #[cfg(feature = "shots")]
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        if let Some(shot) = &mut self.shot {
            shot.input(raw_input);
        }
    }
}

/// Replaced at once by the exe's own icon; without it eframe would show the egui logo.
fn window_icon() -> egui::IconData {
    let png = include_bytes!("../assets/icons/128x128@2x.png");
    let image = image::load_from_memory(png).map(|i| i.into_rgba8()).unwrap_or_default();
    egui::IconData { width: image.width(), height: image.height(), rgba: image.into_raw() }
}

/// Fonts, theme, icons, pictures and toasts of a new egui context.
pub fn setup(ctx: &egui::Context, services: &Services) {
    fonts::install(ctx);
    look::apply(ctx);
    crate::scroll::install(ctx);
    icons::install(ctx);
    images::install(ctx, services.runtime.clone(), services.http.clone(), services.dirs.cache().join("images"));
    toast::configure(ctx);
    ctx.send_viewport_cmd(ViewportCommand::SetTheme(egui::SystemTheme::Dark));
}

/// Threads that live as long as the window: hotkeys, the game watch and the update check.
fn start_background(services: &Services) {
    clutchboard_platform::overlay::watch_foreground();
    let mail = services.mail.clone();
    let hotkeys = clutchboard_platform::hotkeys::Hotkeys::spawn(move |id| {
        if let Some((panel, _)) = clutchboard_platform::overlay::PANELS.iter().find(|p| p.0 == id) {
            mail.send(Command::Toggle(panel));
        }
    });
    *crate::services::lock(&services.hotkeys) = hotkeys;
    services.register_hotkeys();
    crate::overlays::watch_game(services);
    if updater::enabled() {
        services.runtime.spawn(services.updates.clone().watch(services.mail.clone()));
    }
}

pub fn run(services: Services, shot: ShotArg, at_login: bool) -> eframe::Result {
    #[cfg(feature = "shots")]
    let harness = shot.is_some();
    #[cfg(not(feature = "shots"))]
    let harness = {
        let () = shot;
        false
    };
    let geometry_file = services.dirs.roaming.join("window.json");
    let geometry = load_geometry(&geometry_file);
    // Installed copies check for updates first; `CLUTCHBOARD_TEST_SPLASH` shows it in a sandbox.
    let splash = !harness && (updater::enabled() || (services.dirs.sandboxed && std::env::var_os("CLUTCHBOARD_TEST_SPLASH").is_some()));
    let viewport = egui::ViewportBuilder::default().with_title(t("app.name")).with_app_id(APP_ID).with_icon(window_icon());
    let viewport =
        if splash { viewport.with_inner_size(splash::SIZE).with_decorations(false).with_resizable(false) } else { geometry.apply(viewport.with_inner_size(SIZE).with_min_inner_size(MIN_SIZE)) };
    #[cfg(feature = "shots")]
    let viewport = match &shot {
        Some(shot) => shot.viewport(viewport),
        None => viewport,
    };
    let options = eframe::NativeOptions { viewport, centered: !harness && (splash || geometry.position.is_none()), persist_window: false, ..Default::default() };
    eframe::run_native(
        "ClutchBoard",
        options,
        Box::new(move |cc| {
            let ctx = cc.egui_ctx.clone();
            setup(&ctx, &services);
            crate::pages::game_settings::tick_watcher(&services, &ctx);
            let _ = services.mail.ctx.set(ctx.clone());
            let queries = Queries::new(services.runtime.clone(), ctx.clone());
            #[allow(unused_mut)]
            let mut nav = Nav::new(Route::Search);
            #[cfg(feature = "shots")]
            let shot = shot.map(|shot| shot.start(&mut nav));
            let mut tray = None;
            let mut start = None;
            if !harness {
                let mail = services.mail.clone();
                tray = Tray::spawn(t("tray.open"), t("tray.quit"), move || mail.wake());
                if tray.is_none() {
                    log::warn!("no tray icon; closing the window exits");
                }
                start_background(&services);
                start = Some(start_window(at_login, services.prefs.close_to_tray()));
            }
            let splash = splash.then(|| Splash::start(&services));
            Ok(Box::new(App {
                page: Page::new(&nav.current().route),
                services,
                queries,
                nav,
                shell: Shell::default(),
                overlays: Overlays::default(),
                tray,
                tray_lang: i18n::lang(),
                splash,
                start,
                hidden: false,
                release: None,
                quitting: false,
                hwnd: None,
                scale: 0.0,
                update_toast: None,
                geometry,
                geometry_file,
                geometry_dirty: false,
                recovery_checked: false,
                focused: true,
                collected: Instant::now(),
                #[cfg(feature = "shots")]
                shot,
            }))
        }),
    )
}
