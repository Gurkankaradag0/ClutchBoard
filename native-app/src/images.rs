//! Remote images: fetched once, cached on disk, decoded and downscaled off the UI thread to the
//! drawn physical size, mipmapped, with bounded memory and disk use.

use crate::theme;
use egui::{Color32, ColorImage, CornerRadius, Id, Rect, Response, Sense, TextureHandle, TextureOptions, Ui, Vec2, ViewportId};
use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

const MEMORY_BUDGET: usize = 48 * 1024 * 1024;
/// An image off screen for this long is dropped; the disk cache brings it back.
const UNSEEN: Duration = Duration::from_secs(60);
const SWEEP_EVERY: Duration = Duration::from_secs(15);
const DISK_TTL: Duration = Duration::from_secs(30 * 24 * 60 * 60);
const RETRY_AFTER: Duration = Duration::from_secs(60);
const PARALLEL: usize = 8;
/// Texture bytes handed to the GPU per frame; the first picture of a frame always goes.
const UPLOAD_BUDGET: usize = 512 * 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Fit {
    /// Fills the rect, cropping (`object-cover`).
    #[default]
    Cover,
    /// Fits inside the rect (`object-contain`).
    Contain,
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct Key {
    url: String,
    size: (u32, u32),
    fit: Fit,
    gray: bool,
}

enum Slot {
    Loading(HashSet<ViewportId>),
    /// Decoded, waiting for a frame that draws it and has upload budget left.
    Decoded {
        image: ColorImage,
        used: Instant,
    },
    Ready {
        texture: TextureHandle,
        bytes: usize,
        used: Instant,
        drawn: Drawn,
    },
    Failed(Instant),
}

/// Per window, the last egui pass that drew the image.
type Drawn = Vec<(ViewportId, u64)>;

/// Was it drawn in the last pass of a window (or in the running one)? An idle window runs no
/// passes, so this holds however long it stays; a closed one counts no passes.
fn on_screen(ctx: &egui::Context, drawn: &[(ViewportId, u64)]) -> bool {
    drawn.iter().any(|(viewport, pass)| {
        let now = ctx.cumulative_pass_nr_for(*viewport);
        now != 0 && (now == *pass || now == pass + 1)
    })
}

fn mark(drawn: &mut Drawn, viewport: ViewportId, pass: u64) {
    match drawn.iter_mut().find(|d| d.0 == viewport) {
        Some(d) => d.1 = pass,
        None => drawn.push((viewport, pass)),
    }
}

pub struct Images {
    runtime: tokio::runtime::Handle,
    http: reqwest::Client,
    dir: PathBuf,
    slots: Mutex<HashMap<Key, Slot>>,
    downloads: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    permits: tokio::sync::Semaphore,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

fn id() -> Id {
    Id::unique("clutchboard-images")
}

/// Makes the store available to every window of `ctx` and prunes old files.
pub fn install(ctx: &egui::Context, runtime: tokio::runtime::Handle, http: reqwest::Client, dir: PathBuf) {
    let old = dir.clone();
    runtime.spawn_blocking(move || prune(&old, DISK_TTL));
    let images = Arc::new(Images { runtime: runtime.clone(), http, dir, slots: Mutex::default(), downloads: Mutex::default(), permits: tokio::sync::Semaphore::new(PARALLEL) });
    ctx.data_mut(|d| d.insert_temp(id(), images.clone()));
    let ctx = ctx.clone();
    runtime.spawn(async move {
        let mut tick = tokio::time::interval(SWEEP_EVERY);
        loop {
            tick.tick().await;
            let freed = evict(&mut lock(&images.slots), MEMORY_BUDGET, Instant::now(), |drawn| on_screen(&ctx, drawn));
            // Textures are freed by the next pass. Nothing to free: stay idle.
            if freed {
                ctx.request_repaint();
            }
        }
    });
}

fn store(ctx: &egui::Context) -> Option<Arc<Images>> {
    ctx.data(|d| d.get_temp::<Arc<Images>>(id()))
}

/// Drops every image no other window shows: the main window is in the tray.
pub fn release(ctx: &egui::Context) {
    let Some(store) = store(ctx) else { return };
    lock(&store.slots).retain(|_, slot| match slot {
        Slot::Loading(_) => true,
        Slot::Ready { drawn, .. } => {
            drawn.retain(|d| d.0 != ViewportId::ROOT);
            on_screen(ctx, drawn)
        }
        Slot::Decoded { .. } | Slot::Failed(_) => false,
    });
}

/// Images still loading (the screenshot harness waits for zero).
pub fn pending(ctx: &egui::Context) -> usize {
    let waiting = |v: &&Slot| match v {
        Slot::Loading(_) => true,
        Slot::Decoded { used, .. } => used.elapsed() < Duration::from_millis(500),
        _ => false,
    };
    store(ctx).map_or(0, |s| lock(&s.slots).values().filter(waiting).count())
}

fn prune(dir: &Path, ttl: Duration) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let now = SystemTime::now();
    for entry in entries.flatten() {
        let old = entry.metadata().and_then(|m| m.modified()).is_ok_and(|t| now.duration_since(t).is_ok_and(|age| age > ttl));
        if old {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Rounds a physical size up so resizing does not decode a new texture for every pixel.
fn bucket(v: f32) -> u32 {
    let v = v.ceil().max(1.0) as u32;
    if v <= 96 { v } else { v.div_ceil(32) * 32 }
}

/// The part of an image of size `image` to draw so it covers `target`, positioned like
/// `object-position` (0..1 per axis).
fn cover_uv(image: Vec2, target: Vec2, position: Vec2) -> Rect {
    let scale = (target.x / image.x).max(target.y / image.y);
    let shown = (target / scale) / image;
    let min = (Vec2::splat(1.0) - shown) * position;
    Rect::from_min_size(min.to_pos2(), shown)
}

/// The rect an image of size `image` takes inside `target` (`object-contain`).
fn contain_rect(image: Vec2, target: Rect, position: Vec2) -> Rect {
    let scale = (target.width() / image.x).min(target.height() / image.y);
    let size = image * scale;
    Rect::from_min_size(target.min + (target.size() - size) * position, size)
}

fn decode(bytes: &[u8], size: (u32, u32), fit: Fit, gray: bool) -> Option<ColorImage> {
    let image = image::load_from_memory(bytes).ok()?;
    let (w, h) = (image.width() as f32, image.height() as f32);
    let (sx, sy) = (size.0 as f32 / w, size.1 as f32 / h);
    let scale = match fit {
        Fit::Cover => sx.max(sy),
        Fit::Contain => sx.min(sy),
    };
    let image = if scale < 1.0 {
        let to = |v: f32| (v * scale).round().max(1.0) as u32;
        image.resize_exact(to(w), to(h), image::imageops::FilterType::CatmullRom)
    } else {
        image
    };
    let mut rgba = image.into_rgba8();
    if gray {
        for p in rgba.pixels_mut() {
            let y = (0.2126 * f32::from(p[0]) + 0.7152 * f32::from(p[1]) + 0.0722 * f32::from(p[2])).round() as u8;
            p.0 = [y, y, y, p[3]];
        }
    }
    let dims = [rgba.width() as usize, rgba.height() as usize];
    Some(ColorImage::from_rgba_unmultiplied(dims, rgba.as_raw()))
}

impl Images {
    fn file(&self, url: &str) -> PathBuf {
        let mut hasher = DefaultHasher::new();
        url.hash(&mut hasher);
        self.dir.join(format!("{:016x}.img", hasher.finish()))
    }

    /// The file's bytes, from disk or the network.
    async fn bytes(&self, url: &str) -> Option<Vec<u8>> {
        let gate = lock(&self.downloads).entry(url.to_owned()).or_default().clone();
        let bytes = {
            let _once = gate.lock().await;
            self.read_or_fetch(url).await
        };
        drop(gate);
        // Only the ones somebody is waiting on stay.
        lock(&self.downloads).retain(|_, g| Arc::strong_count(g) > 1);
        bytes
    }

    async fn read_or_fetch(&self, url: &str) -> Option<Vec<u8>> {
        let path = self.file(url);
        if let Ok(bytes) = std::fs::read(&path) {
            // Keeps files that are still shown from being pruned.
            if let Ok(file) = std::fs::File::options().append(true).open(&path) {
                let _ = file.set_modified(SystemTime::now());
            }
            return Some(bytes);
        }
        let response = self.http.get(url).timeout(Duration::from_secs(30)).send().await.ok()?;
        let bytes = response.error_for_status().ok()?.bytes().await.ok()?.to_vec();
        let partial = path.with_extension("part");
        let _ = std::fs::create_dir_all(&self.dir);
        if std::fs::write(&partial, &bytes).is_ok() {
            let _ = std::fs::rename(&partial, &path);
        }
        Some(bytes)
    }

    fn load(self: Arc<Self>, ctx: egui::Context, key: Key) {
        let runtime = self.runtime.clone();
        runtime.spawn(async move {
            let Ok(_permit) = self.permits.acquire().await else { return };
            let bytes = self.bytes(&key.url).await;
            let task = key.clone();
            let image = match bytes {
                Some(bytes) => tokio::task::spawn_blocking(move || decode(&bytes, task.size, task.fit, task.gray)).await.ok().flatten(),
                None => None,
            };
            let slot = match image {
                Some(image) => Slot::Decoded { image, used: Instant::now() },
                None => {
                    let _ = std::fs::remove_file(self.file(&key.url));
                    Slot::Failed(Instant::now())
                }
            };
            let mut slots = lock(&self.slots);
            if let Some(Slot::Loading(viewports)) = slots.insert(key, slot) {
                for viewport in viewports {
                    ctx.request_repaint_of(viewport);
                }
            }
            evict(&mut slots, MEMORY_BUDGET, Instant::now(), |drawn| on_screen(&ctx, drawn));
        });
    }

    fn get(self: &Arc<Self>, ctx: &egui::Context, key: Key) -> Option<TextureHandle> {
        let viewport = ctx.viewport_id();
        let pass = ctx.cumulative_pass_nr();
        let mut slots = lock(&self.slots);
        match slots.get_mut(&key) {
            Some(Slot::Ready { texture, used, drawn, .. }) => {
                *used = Instant::now();
                mark(drawn, viewport, pass);
                return Some(texture.clone());
            }
            Some(Slot::Loading(viewports)) => {
                viewports.insert(viewport);
                return None;
            }
            Some(Slot::Failed(at)) if at.elapsed() < RETRY_AFTER => return None,
            Some(Slot::Decoded { image, used }) => {
                *used = Instant::now();
                let bytes = gpu_bytes(image);
                if !take_budget(ctx, bytes) {
                    ctx.request_repaint();
                    return None;
                }
                let options = TextureOptions { mipmap_mode: Some(egui::TextureFilter::Linear), ..TextureOptions::LINEAR };
                let texture = ctx.load_texture(key.url.clone(), std::mem::take(image), options);
                slots.insert(key, Slot::Ready { texture: texture.clone(), bytes, used: Instant::now(), drawn: vec![(viewport, pass)] });
                return Some(texture);
            }
            _ => {}
        }
        slots.insert(key.clone(), Slot::Loading(HashSet::from([viewport])));
        drop(slots);
        self.clone().load(ctx.clone(), key);
        None
    }
}

/// With mipmaps.
fn gpu_bytes(image: &ColorImage) -> usize {
    image.pixels().len() * 4 * 4 / 3
}

/// Whether this frame may still upload `bytes`.
fn take_budget(ctx: &egui::Context, bytes: usize) -> bool {
    let frame = ctx.cumulative_frame_nr();
    let id = Id::unique(("clutchboard-uploads", ctx.viewport_id()));
    ctx.data_mut(|d| {
        let (last, used) = d.get_temp_mut_or_default::<(u64, usize)>(id);
        if *last != frame {
            (*last, *used) = (frame, 0);
        }
        let fits = *used == 0 || *used + bytes <= UPLOAD_BUDGET;
        if fits {
            *used += bytes;
        }
        fits
    })
}

/// Drops what has been off screen for [`UNSEEN`], then the least recently drawn of the rest
/// while over `budget`. What is on screen stays, also when it alone is over the budget. True if
/// something was freed.
fn evict(slots: &mut HashMap<Key, Slot>, budget: usize, now: Instant, shown: impl Fn(&[(ViewportId, u64)]) -> bool) -> bool {
    let before = slots.len();
    slots.retain(|_, slot| match slot {
        Slot::Loading(_) => true,
        Slot::Ready { used, drawn, .. } => {
            if shown(drawn.as_slice()) {
                *used = now;
            }
            now.saturating_duration_since(*used) < UNSEEN
        }
        Slot::Decoded { used, .. } | Slot::Failed(used) => now.saturating_duration_since(*used) < UNSEEN,
    });
    let mut total = 0;
    let mut spare: Vec<(Instant, usize, Key)> = Vec::new();
    for (key, slot) in slots.iter() {
        let (used, bytes, visible) = match slot {
            Slot::Ready { bytes, used, drawn, .. } => (*used, *bytes, shown(drawn.as_slice())),
            Slot::Decoded { image, used } => (*used, gpu_bytes(image), false),
            _ => continue,
        };
        total += bytes;
        // Just decoded or drawn: a pass may be about to show it.
        if !visible && now.saturating_duration_since(used) >= Duration::from_secs(2) {
            spare.push((used, bytes, key.clone()));
        }
    }
    spare.sort_by_key(|r| r.0);
    for (_, bytes, key) in spare {
        if total <= budget {
            break;
        }
        slots.remove(&key);
        total -= bytes;
    }
    slots.len() != before
}

/// A remote picture. `img(url).size(..).ui(ui)` or `.paint_at(ui, rect)`.
#[must_use]
#[derive(Clone, Debug)]
pub struct Img {
    url: String,
    size: Vec2,
    rounding: CornerRadius,
    fit: Fit,
    opacity: f32,
    gray: bool,
    position: Vec2,
    tint: Color32,
    placeholder: bool,
}

pub fn img(url: impl Into<String>) -> Img {
    Img { url: url.into(), size: Vec2::splat(32.0), rounding: CornerRadius::ZERO, fit: Fit::Cover, opacity: 1.0, gray: false, position: Vec2::splat(0.5), tint: Color32::WHITE, placeholder: true }
}

impl Img {
    pub fn size(mut self, size: impl Into<Vec2>) -> Self {
        self.size = size.into();
        self
    }
    pub fn square(self, side: f32) -> Self {
        self.size(Vec2::splat(side))
    }
    pub fn rounding(mut self, radius: impl Into<CornerRadius>) -> Self {
        self.rounding = radius.into();
        self
    }
    pub fn fit(mut self, fit: Fit) -> Self {
        self.fit = fit;
        self
    }
    pub fn contain(self) -> Self {
        self.fit(Fit::Contain)
    }
    pub fn opacity(mut self, opacity: f32) -> Self {
        self.opacity = opacity;
        self
    }
    pub fn grayscale(mut self, gray: bool) -> Self {
        self.gray = gray;
        self
    }
    /// `object-position`, 0..1 per axis (`(0.5, 0.0)` is `object-top`).
    pub fn position(mut self, x: f32, y: f32) -> Self {
        self.position = Vec2::new(x, y);
        self
    }
    pub fn tint(mut self, tint: Color32) -> Self {
        self.tint = tint;
        self
    }
    /// No grey box while loading (for icons over pictures).
    pub fn bare(mut self) -> Self {
        self.placeholder = false;
        self
    }

    pub fn ui(self, ui: &mut Ui) -> Response {
        let (rect, response) = ui.allocate_exact_size(self.size, Sense::hover());
        self.paint_at(ui, rect);
        response
    }

    pub fn paint_at(&self, ui: &Ui, rect: Rect) {
        if !ui.is_rect_visible(rect) || self.url.is_empty() {
            return;
        }
        let Some(store) = store(ui.ctx()) else { return };
        let ppp = ui.pixels_per_point();
        let key = Key { url: self.url.clone(), size: (bucket(rect.width() * ppp), bucket(rect.height() * ppp)), fit: self.fit, gray: self.gray };
        let Some(texture) = store.get(ui.ctx(), key) else {
            if self.placeholder {
                ui.painter().rect_filled(rect, self.rounding, theme::alpha(theme::ACCENT, 0.5 * self.opacity));
            }
            return;
        };
        let size = texture.resolution_vec2();
        let (rect, uv) = match self.fit {
            Fit::Cover => (rect, cover_uv(size, rect.size(), self.position)),
            Fit::Contain => (contain_rect(size, rect, self.position), Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0))),
        };
        let shape = egui::epaint::RectShape::filled(rect, self.rounding, theme::alpha(self.tint, self.opacity)).with_texture(texture.id(), uv);
        ui.painter().add(shape);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cover_and_contain() {
        let uv = cover_uv(Vec2::new(200.0, 100.0), Vec2::new(50.0, 50.0), Vec2::splat(0.5));
        assert_eq!(uv, Rect::from_min_max(egui::pos2(0.25, 0.0), egui::pos2(0.75, 1.0)));
        let target = Rect::from_min_size(egui::Pos2::ZERO, Vec2::splat(100.0));
        let rect = contain_rect(Vec2::new(200.0, 100.0), target, Vec2::splat(0.5));
        assert_eq!(rect, Rect::from_min_max(egui::pos2(0.0, 25.0), egui::pos2(100.0, 75.0)));
        assert_eq!((bucket(40.2), bucket(97.0)), (41, 128));
    }

    #[test]
    fn eviction_by_age_and_budget_spares_what_is_on_screen() {
        let ctx = egui::Context::default();
        let texture = ctx.load_texture("t", ColorImage::filled([1, 1], Color32::WHITE), TextureOptions::LINEAR);
        let key = |url: &str| Key { url: url.into(), size: (1, 1), fit: Fit::Cover, gray: false };
        let start = Instant::now();
        let ready = |used: Instant, visible: bool| Slot::Ready { texture: texture.clone(), bytes: 10, used, drawn: if visible { vec![(ViewportId::ROOT, 0)] } else { Vec::new() } };
        let now = start + UNSEEN * 2;
        let mut slots = HashMap::from([
            (key("visible"), ready(start, true)),
            (key("old"), ready(start, false)),
            (key("older"), ready(now - Duration::from_secs(30), false)),
            (key("newer"), ready(now - Duration::from_secs(20), false)),
        ]);
        let shown = |drawn: &[(ViewportId, u64)]| !drawn.is_empty();
        assert!(evict(&mut slots, 100, now, shown));
        assert_eq!(slots.len(), 3, "only the one unseen for a minute");
        assert!(evict(&mut slots, 20, now, shown));
        assert!(slots.contains_key(&key("visible")) && slots.contains_key(&key("newer")));
        assert_eq!(slots.len(), 2, "the oldest goes first");
        assert!(evict(&mut slots, 0, now, shown));
        assert_eq!(slots.keys().map(|k| k.url.as_str()).collect::<Vec<_>>(), ["visible"]);
        assert!(!evict(&mut slots, 0, now + UNSEEN * 10, shown), "on screen stays however long");
        // A window that is gone counts no passes, whatever it drew last.
        assert!(!on_screen(&ctx, &[(ViewportId::from_hash_of("closed"), 0), (ViewportId::ROOT, 5)]));
    }

    #[test]
    fn prune_removes_only_old_files() {
        let dir = std::env::temp_dir().join(format!("cb-images-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("new"), b"x").unwrap();
        std::fs::write(dir.join("old"), b"x").unwrap();
        let file = std::fs::File::options().append(true).open(dir.join("old")).unwrap();
        file.set_modified(SystemTime::now() - DISK_TTL - Duration::from_secs(60)).unwrap();
        drop(file);
        prune(&dir, DISK_TTL);
        assert!(dir.join("new").exists() && !dir.join("old").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
