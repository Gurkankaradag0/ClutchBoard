//! Screenshot harness (feature `shots`, development only):
//! `clutchboard --shot /p/name/tag --out x.png [--size 1280x820] [--lang tr] [--wait 1500]
//! [--scroll 600] [--click x,y …] [--hover x,y] [--type text] [--overlay live]
//! [--wheel x,y,notches] [--middle x,y] [--mdown x,y] [--mup x,y]
//! [--fixture closed|pregame|ingame]`
//! Needs `CLUTCHBOARD_HOME`. The window opens off screen without taking the focus.

use crate::i18n::{self, Lang};
use crate::query::Queries;
use crate::router::{Nav, Route};
use egui::{Event, Modifiers, Pos2, Vec2};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub struct Shot {
    /// Parsed at start: a path without `mode` takes the remembered one.
    path: String,
    out: PathBuf,
    size: Vec2,
    lang: Option<Lang>,
    wait: Duration,
    scroll: f32,
    actions: Vec<Action>,
    overlay: Option<String>,
}

enum Action {
    Click(Pos2),
    Hover(Pos2),
    Type(String),
    /// Line wheel at a point; positive notches scroll down.
    Wheel(Pos2, f32),
    Middle(Pos2, bool),
}

fn point(text: &str) -> Option<Pos2> {
    let (x, y) = text.split_once(',')?;
    Some(Pos2::new(x.parse().ok()?, y.parse().ok()?))
}

fn fail(message: &str) -> ! {
    #[allow(clippy::print_stderr)]
    {
        eprintln!("shot: {message}");
    }
    std::process::exit(2)
}

impl Shot {
    pub fn from_args(args: impl Iterator<Item = String>) -> Option<Shot> {
        let args: Vec<String> = args.collect();
        if !args.iter().any(|a| a == "--shot") {
            return None;
        }
        // The harness must never touch the user's data.
        if !clutchboard_platform::dirs::sandboxed() {
            fail("set CLUTCHBOARD_HOME");
        }
        let mut shot =
            Shot { path: "/".into(), out: "shot.png".into(), size: Vec2::new(1280.0, 820.0), lang: None, wait: Duration::from_millis(1500), scroll: 0.0, actions: Vec::new(), overlay: None };
        let mut args = args.into_iter();
        while let Some(flag) = args.next() {
            let Some(value) = args.next() else { fail(&format!("{flag} needs a value")) };
            let bad = || -> ! { fail(&format!("bad {flag} {value}")) };
            match flag.as_str() {
                // Git Bash rewrites "/p/…" into a path: "p/…" works too.
                "--shot" => {
                    Route::parse(&value).unwrap_or_else(|| bad());
                    shot.path.clone_from(&value);
                }
                "--out" => shot.out = value.clone().into(),
                "--size" => shot.size = value.split_once('x').and_then(|(w, h)| Some(Vec2::new(w.parse().ok()?, h.parse().ok()?))).unwrap_or_else(|| bad()),
                "--lang" => shot.lang = Some(Lang::parse(&value).unwrap_or_else(|| bad())),
                "--wait" => shot.wait = Duration::from_millis(value.parse().unwrap_or_else(|_| bad())),
                "--scroll" => shot.scroll = value.parse().unwrap_or_else(|_| bad()),
                "--click" => shot.actions.push(Action::Click(point(&value).unwrap_or_else(|| bad()))),
                "--hover" => shot.actions.push(Action::Hover(point(&value).unwrap_or_else(|| bad()))),
                "--type" => shot.actions.push(Action::Type(value.clone())),
                "--wheel" => {
                    let (at, notches) = value.rsplit_once(',').unwrap_or_else(|| bad());
                    shot.actions.push(Action::Wheel(point(at).unwrap_or_else(|| bad()), notches.parse().unwrap_or_else(|_| bad())));
                }
                "--middle" => {
                    let at = point(&value).unwrap_or_else(|| bad());
                    shot.actions.extend([Action::Middle(at, true), Action::Middle(at, false)]);
                }
                "--mdown" => shot.actions.push(Action::Middle(point(&value).unwrap_or_else(|| bad()), true)),
                "--mup" => shot.actions.push(Action::Middle(point(&value).unwrap_or_else(|| bad()), false)),
                "--overlay" => shot.overlay = Some(value.clone()),
                "--fixture" => {
                    if !crate::fixtures::load(&value) {
                        bad();
                    }
                }
                _ => fail(&format!("unknown flag {flag}")),
            }
        }
        Some(shot)
    }

    pub fn viewport(&self, builder: egui::ViewportBuilder) -> egui::ViewportBuilder {
        builder.with_inner_size(self.size).with_min_inner_size([100.0, 100.0]).with_position([-20000.0, -20000.0]).with_active(false).with_taskbar(false)
    }

    pub fn start(self, nav: &mut Nav) -> Runner {
        if let Some(lang) = self.lang {
            i18n::set_lang(lang);
        }
        *nav = Nav::new(Route::parse(&self.path).unwrap_or(Route::Search));
        let mut steps = VecDeque::new();
        if self.scroll > 0.0 {
            let at = Pos2::new(self.size.x - 200.0, self.size.y / 2.0);
            steps.push_back(vec![Event::PointerMoved(at)]);
            steps.push_back(vec![Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                source: egui::MouseWheelSource::Wheel,
                delta: Vec2::new(0.0, -self.scroll),
                phase: egui::TouchPhase::Move,
                modifiers: Modifiers::NONE,
            }]);
            steps.push_back(vec![Event::PointerGone]);
        }
        for action in &self.actions {
            match action {
                Action::Click(at) => {
                    let button = |pressed| Event::PointerButton { pos: *at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
                    steps.push_back(vec![Event::PointerMoved(*at)]);
                    steps.push_back(vec![button(true)]);
                    steps.push_back(vec![button(false)]);
                }
                Action::Hover(at) => steps.push_back(vec![Event::PointerMoved(*at)]),
                Action::Type(text) => steps.push_back(vec![Event::Text(text.clone())]),
                Action::Wheel(at, notches) => {
                    steps.push_back(vec![Event::PointerMoved(*at)]);
                    steps.push_back(vec![Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Line,
                        source: egui::MouseWheelSource::Wheel,
                        delta: Vec2::new(0.0, -notches),
                        phase: egui::TouchPhase::Move,
                        modifiers: Modifiers::NONE,
                    }]);
                }
                Action::Middle(at, pressed) => {
                    steps.push_back(vec![Event::PointerMoved(*at)]);
                    steps.push_back(vec![Event::PointerButton { pos: *at, button: egui::PointerButton::Middle, pressed: *pressed, modifiers: Modifiers::NONE }]);
                }
            }
        }
        Runner { shot: self, steps, pending: Vec::new(), started: Instant::now(), stepped: Instant::now(), requested: false, done: Arc::default() }
    }
}

pub struct Runner {
    shot: Shot,
    steps: VecDeque<Vec<Event>>,
    pending: Vec<Event>,
    started: Instant,
    stepped: Instant,
    requested: bool,
    done: Arc<AtomicBool>,
}

impl Runner {
    pub fn overlay(&self) -> Option<String> {
        self.shot.overlay.clone()
    }

    /// Replaces real pointer input with the script.
    pub fn input(&mut self, raw: &mut egui::RawInput) {
        raw.events
            .retain(|e| !matches!(e, Event::PointerMoved(_) | Event::PointerButton { .. } | Event::PointerGone | Event::MouseWheel { .. } | Event::Key { .. } | Event::Text(_) | Event::MouseMoved(_)));
        raw.events.append(&mut self.pending);
    }

    pub fn drive(&mut self, ctx: &egui::Context, nav: &mut Nav, queries: &Queries) {
        ctx.request_repaint_after(Duration::from_millis(30));
        if (ctx.pixels_per_point() - 1.0).abs() > 0.001 {
            ctx.set_pixels_per_point(1.0);
            return;
        }
        let size = ctx.content_rect().size();
        if (size - self.shot.size).length() > 2.0 && self.started.elapsed() < Duration::from_secs(3) {
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(self.shot.size));
        }
        if self.done.load(Ordering::Relaxed) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        let _ = nav;
        let quiet = queries.in_flight() == 0 && crate::images::pending(ctx) == 0;
        let loaded = self.started.elapsed() >= self.shot.wait && (quiet || self.started.elapsed() >= self.shot.wait + Duration::from_secs(20));
        if !loaded || self.requested || self.stepped.elapsed() < Duration::from_millis(120) {
            return;
        }
        if let Some(events) = self.steps.pop_front() {
            self.pending = events;
            self.stepped = Instant::now();
        } else if self.stepped.elapsed() >= Duration::from_millis(700) {
            self.requested = true;
            let (out, done, repaint) = (self.shot.out.clone(), self.done.clone(), ctx.clone());
            let callback = egui::ScreenshotCallback::new(move |image: Arc<egui::ColorImage>| {
                let [w, h] = image.resolution();
                let rgba: Vec<u8> = image.pixels().iter().flat_map(|p| [p.r(), p.g(), p.b(), 255]).collect();
                if let Err(error) = image::save_buffer(&out, &rgba, w as u32, h as u32, image::ExtendedColorType::Rgba8) {
                    fail(&format!("cannot save {}: {error}", out.display()));
                }
                done.store(true, Ordering::Relaxed);
                repaint.request_repaint();
            });
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(callback));
        }
    }
}
