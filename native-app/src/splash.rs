//! The launch window: a rotating mark while checking for updates.

use crate::i18n::t;
use crate::icons::Icon;
use crate::services::Services;
use crate::text::txt;
use crate::update::Status;
use egui::{Align2, Color32, CornerRadius, Rect, Stroke, StrokeKind, Ui, Vec2, pos2};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub const SIZE: [f32; 2] = [300.0, 300.0];
const CHECK_TIMEOUT: Duration = Duration::from_secs(8);
const MIN_SHOWN: Duration = Duration::from_millis(900);
/// The app opens anyway if the splash ever gets stuck without downloading.
const FALLBACK: Duration = Duration::from_secs(60);

const BACKGROUND: Color32 = Color32::from_rgb(0x0f, 0x12, 0x18);
const BORDER: Color32 = Color32::from_rgb(0x23, 0x29, 0x36);
const STATUS: Color32 = Color32::from_rgb(0x8b, 0x93, 0xa3);
const TRACK: Color32 = Color32::from_rgb(0x1d, 0x22, 0x2c);
const MARK: Color32 = Color32::from_rgb(0xef, 0x44, 0x58);

pub struct Splash {
    started: Instant,
    done: Arc<AtomicBool>,
}

impl Splash {
    pub fn start(services: &Services) -> Self {
        let done = Arc::new(AtomicBool::new(false));
        let (updates, mail, dir, finished) = (services.updates.clone(), services.mail.clone(), services.dirs.updates(), done.clone());
        services.runtime.spawn(async move {
            if updates.check(&mail, CHECK_TIMEOUT).await {
                updates.clone().install(dir, mail.clone()).await;
            }
            finished.store(true, Ordering::Relaxed);
            mail.wake();
        });
        Self { started: Instant::now(), done }
    }

    /// Time to open the app.
    pub fn finished(&self, services: &Services) -> bool {
        let downloading = matches!(services.updates.status(), Status::Downloading(_));
        let done = self.done.load(Ordering::Relaxed);
        // A successful install sends `Quit`; a failed one ends in `Status::Error` and opens the app.
        (done && !downloading && self.started.elapsed() >= MIN_SHOWN) || (!downloading && self.started.elapsed() >= FALLBACK)
    }

    pub fn ui(&self, ui: &mut Ui, services: &Services) {
        let rect = ui.max_rect();
        ui.painter().rect(rect, CornerRadius::ZERO, BACKGROUND, Stroke::new(1.0, BORDER), StrokeKind::Inside);

        // rotateY 0 -> 360 during 70% of 1.8 s, then rest.
        let phase = (self.started.elapsed().as_secs_f32() / 1.8).fract();
        let turn = ease((phase / 0.7).min(1.0)) * std::f32::consts::TAU;
        let mark = Rect::from_center_size(pos2(rect.center().x, rect.center().y - 28.0), Vec2::new(84.0 * turn.cos().abs().max(0.02), 84.0));
        Icon::Mark.image(MARK, 84.0).maintain_aspect_ratio(false).fit_to_exact_size(mark.size()).paint_at(ui, mark);

        let status = services.updates.status();
        let version = services.updates.version().unwrap_or_default();
        let (text, progress) = match status {
            Status::Downloading(Some(fraction)) if fraction >= 1.0 => (t("splash.installing").to_owned(), Some(1.0)),
            Status::Downloading(fraction) => (format!("{} {version}", t("splash.downloading")), Some(fraction.unwrap_or(0.0))),
            Status::Latest | Status::Error(_) => (t("splash.starting").to_owned(), None),
            _ => (t("splash.checking").to_owned(), None),
        };
        let below = mark.bottom() + 22.0;
        txt(text).px(13.0).color(STATUS).tracking(0.02).paint(ui, pos2(rect.center().x, below), Align2::CENTER_TOP);
        if let Some(fraction) = progress {
            let track = Rect::from_center_size(pos2(rect.center().x, below + 40.0), Vec2::new(160.0, 3.0));
            ui.painter().rect_filled(track, 2.0, TRACK);
            ui.painter().rect_filled(Rect::from_min_size(track.min, Vec2::new(160.0 * fraction, 3.0)), 2.0, MARK);
        }
        ui.ctx().request_repaint_after(Duration::from_millis(16));
    }
}

/// `cubic-bezier(0.65, 0, 0.35, 1)`, close enough as a smootherstep.
fn ease(x: f32) -> f32 {
    x * x * x * (x * (x * 6.0 - 15.0) + 10.0)
}
