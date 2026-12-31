//! A small query cache: keyed async queries on the shared tokio runtime. Results are cached as
//! `Arc<T>`, errors keep the old data, and a finished request wakes the windows that read it.
//!
//! Use it from the UI thread, every frame the data is shown: that is what "observed" means.

use egui::ViewportId;
use std::any::Any;
use std::cell::RefCell;
use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Unobserved entries are dropped after this, unless they never go stale.
const GC_AFTER: Duration = Duration::from_secs(5 * 60);

#[derive(Clone, Copy, Debug)]
pub struct Options {
    /// Data older than this is fetched again when the query is shown anew.
    /// `Duration::MAX`: never. Default zero.
    pub stale: Duration,
    /// Refetches this long after the last answer, only while shown.
    pub interval: Option<Duration>,
    /// `false`: keeps what is cached and fetches nothing.
    pub enabled: bool,
    /// Fetches again when the window gets the focus back and the data is stale.
    pub on_focus: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self { stale: Duration::ZERO, interval: None, enabled: true, on_focus: false }
    }
}

impl Options {
    /// Static content: once per run.
    pub fn forever() -> Self {
        Self::stale(Duration::MAX)
    }
    pub fn stale(stale: Duration) -> Self {
        Self { stale, ..Self::default() }
    }
    pub fn every(interval: Duration) -> Self {
        Self { interval: Some(interval), ..Self::default() }
    }
    pub fn on_focus(mut self) -> Self {
        self.on_focus = true;
        self
    }
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
}

/// What a query has right now.
pub struct Query<T, E = String> {
    pub data: Option<Arc<T>>,
    /// The last request failed; `data` still holds the previous answer.
    pub error: Option<Arc<E>>,
    pub fetching: bool,
    /// Grows with every successful answer: compare it to react to new data once.
    pub version: u64,
}

impl<T, E> Query<T, E> {
    /// No answer yet (show a skeleton).
    pub fn is_pending(&self) -> bool {
        self.data.is_none() && self.error.is_none()
    }
    /// Failed with nothing to show.
    pub fn is_error(&self) -> bool {
        self.data.is_none() && self.error.is_some()
    }
}

type Value = Arc<dyn Any + Send + Sync>;
type Outcome = Result<Value, Value>;

#[derive(Default)]
struct Entry {
    data: Option<Value>,
    error: Option<Value>,
    version: u64,
    /// Request in flight; the number discards answers of a replaced request.
    request: Option<u64>,
    finished: Option<Instant>,
    invalidated: bool,
    /// (window, pass) it was last read in.
    observers: Vec<(ViewportId, u64)>,
    seen: Option<Instant>,
    stale: Duration,
    on_focus: bool,
}

#[derive(Default)]
struct Inbox {
    answers: Vec<(String, u64, Outcome)>,
    viewports: HashMap<u64, Vec<ViewportId>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

pub struct Queries {
    runtime: tokio::runtime::Handle,
    ctx: egui::Context,
    entries: RefCell<HashMap<String, Entry>>,
    pages: RefCell<HashMap<String, usize>>,
    inbox: Arc<Mutex<Inbox>>,
    next: RefCell<u64>,
}

impl Queries {
    pub fn new(runtime: tokio::runtime::Handle, ctx: egui::Context) -> Self {
        Self { runtime, ctx, entries: Default::default(), pages: Default::default(), inbox: Default::default(), next: Default::default() }
    }

    fn receive(&self) {
        let answers = std::mem::take(&mut lock(&self.inbox).answers);
        if answers.is_empty() {
            return;
        }
        let mut entries = self.entries.borrow_mut();
        for (key, request, outcome) in answers {
            let Some(entry) = entries.get_mut(&key).filter(|e| e.request == Some(request)) else { continue };
            entry.request = None;
            entry.finished = Some(Instant::now());
            match outcome {
                Ok(data) => {
                    entry.data = Some(data);
                    entry.error = None;
                    entry.version += 1;
                }
                Err(error) => entry.error = Some(error),
            }
        }
    }

    /// The query `key`, starting a request when it is new, shown anew and stale, invalidated, or
    /// due by its interval. `fetch` runs on the runtime.
    pub fn get<T, E, F, Fut>(&self, key: &str, options: Options, fetch: F) -> Query<T, E>
    where
        T: Send + Sync + 'static,
        E: Send + Sync + 'static,
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<T, E>> + Send + 'static,
    {
        self.receive();
        let viewport = self.ctx.viewport_id();
        let pass = self.ctx.cumulative_pass_nr();
        let now = Instant::now();
        let mut entries = self.entries.borrow_mut();
        let entry = entries.entry(key.to_owned()).or_default();
        let mounted = !entry.observers.iter().any(|(v, n)| *v == viewport && pass.saturating_sub(*n) <= 1);
        entry.observers.retain(|(v, _)| *v != viewport);
        entry.observers.push((viewport, pass));
        entry.seen = Some(now);
        entry.stale = options.stale;
        entry.on_focus = options.on_focus;

        if options.enabled && entry.request.is_none() {
            let age = entry.finished.map(|at| now.duration_since(at));
            let due = match age {
                None => true,
                Some(age) => entry.invalidated || (mounted && (entry.data.is_none() || age >= options.stale)) || options.interval.is_some_and(|every| age >= every),
            };
            if due {
                entry.invalidated = false;
                let request = {
                    let mut next = self.next.borrow_mut();
                    *next += 1;
                    *next
                };
                entry.request = Some(request);
                let future = fetch();
                let inbox = self.inbox.clone();
                let ctx = self.ctx.clone();
                let key = key.to_owned();
                lock(&self.inbox).viewports.insert(request, vec![viewport]);
                self.runtime.spawn(async move {
                    let outcome: Outcome = match future.await {
                        Ok(data) => Ok(Arc::new(data)),
                        Err(error) => Err(Arc::new(error)),
                    };
                    let viewports = {
                        let mut inbox = lock(&inbox);
                        inbox.answers.push((key, request, outcome));
                        inbox.viewports.remove(&request).unwrap_or_default()
                    };
                    for viewport in viewports {
                        ctx.request_repaint_of(viewport);
                    }
                });
            } else if let (Some(every), Some(age)) = (options.interval, age) {
                self.ctx.request_repaint_after(every.saturating_sub(age));
            }
        }
        if let Some(request) = entry.request
            && let Some(list) = lock(&self.inbox).viewports.get_mut(&request)
            && !list.contains(&viewport)
        {
            list.push(viewport);
        }
        Query {
            data: entry.data.clone().and_then(|d| d.downcast::<T>().ok()),
            error: entry.error.clone().and_then(|e| e.downcast::<E>().ok()),
            fetching: entry.request.is_some(),
            version: entry.version,
        }
    }

    /// The cached data of `key`, without observing it.
    pub fn peek<T: Send + Sync + 'static>(&self, key: &str) -> Option<Arc<T>> {
        self.receive();
        self.entries.borrow().get(key).and_then(|e| e.data.clone()).and_then(|d| d.downcast::<T>().ok())
    }

    /// Puts data in the cache, as if just fetched.
    pub fn set<T: Send + Sync + 'static>(&self, key: &str, data: T) {
        let mut entries = self.entries.borrow_mut();
        let entry = entries.entry(key.to_owned()).or_default();
        entry.data = Some(Arc::new(data));
        entry.error = None;
        entry.request = None;
        entry.finished = Some(Instant::now());
        entry.seen = Some(Instant::now());
        entry.version += 1;
        self.ctx.request_repaint();
    }

    /// Every query whose key starts with `prefix` fetches again when next shown.
    pub fn invalidate(&self, prefix: &str) {
        for (_, entry) in self.entries.borrow_mut().iter_mut().filter(|(k, _)| k.starts_with(prefix)) {
            entry.invalidated = true;
            entry.request = None;
        }
        self.ctx.request_repaint();
    }

    /// Forgets data, errors and page counts under `prefix`.
    pub fn remove(&self, prefix: &str) {
        self.entries.borrow_mut().retain(|k, _| !k.starts_with(prefix));
        self.pages.borrow_mut().retain(|k, _| !k.starts_with(prefix));
        self.ctx.request_repaint();
    }

    /// Forgets everything under `prefix` except `key`.
    pub fn keep_only(&self, prefix: &str, key: &str) {
        self.entries.borrow_mut().retain(|k, _| k == key || !k.starts_with(prefix));
    }

    /// An infinite query: page `i` is `fetch(i)`, cached as its own entry under `key#i`.
    /// [`Queries::fetch_next`] shows one more page.
    pub fn pages<T, E, F, Fut>(&self, key: &str, options: Options, fetch: F) -> Vec<Query<T, E>>
    where
        T: Send + Sync + 'static,
        E: Send + Sync + 'static,
        F: Fn(usize) -> Fut,
        Fut: Future<Output = Result<T, E>> + Send + 'static,
    {
        let count = self.pages.borrow().get(key).copied().unwrap_or(1);
        (0..count).map(|i| self.get(&format!("{key}#{i}"), options, || fetch(i))).collect()
    }

    pub fn fetch_next(&self, key: &str) {
        *self.pages.borrow_mut().entry(key.to_owned()).or_insert(1) += 1;
        self.ctx.request_repaint();
    }

    /// The window got the focus back.
    pub fn focus_gained(&self) {
        for entry in self.entries.borrow_mut().values_mut() {
            if entry.on_focus && entry.finished.is_some_and(|at| at.elapsed() >= entry.stale) {
                entry.invalidated = true;
            }
        }
    }

    /// Drops entries nothing has read for a while.
    pub fn collect_garbage(&self) {
        self.entries.borrow_mut().retain(|_, e| e.stale == Duration::MAX || e.request.is_some() || e.seen.is_some_and(|at| at.elapsed() < GC_AFTER));
    }

    /// Requests in flight (the screenshot harness waits for zero).
    pub fn in_flight(&self) -> usize {
        self.receive();
        self.entries.borrow().values().filter(|e| e.request.is_some()).count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(ctx: &egui::Context, run: impl FnMut(&mut egui::Ui)) {
        ctx.run_ui(Default::default(), run).textures_delta.clear();
    }

    fn wait(queries: &Queries) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while queries.in_flight() > 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn fetches_once_keeps_data_on_error_and_pages() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let ctx = egui::Context::default();
        let q = Queries::new(runtime.handle().clone(), ctx.clone());
        let options = Options::stale(Duration::from_secs(60));
        let mut last = None;
        let mut read = |q: &Queries, value: Result<u32, String>| {
            frame(&ctx, |_| {
                let value = value.clone();
                last = Some(q.get::<u32, String, _, _>("k", options, move || async move { value }))
            });
            last.take().unwrap()
        };
        assert!(read(&q, Ok(1)).is_pending());
        wait(&q);
        assert_eq!(read(&q, Ok(2)).data.as_deref(), Some(&1), "fresh data is not fetched again");
        q.invalidate("k");
        read(&q, Err("boom".into()));
        wait(&q);
        let after = read(&q, Ok(3));
        assert_eq!(after.data.as_deref(), Some(&1));
        assert_eq!(after.error.as_deref().map(String::as_str), Some("boom"));
        assert!(!after.is_error());

        frame(&ctx, |_| {
            let pages = q.pages::<usize, String, _, _>("p", Options::forever(), |i| async move { Ok(i) });
            assert_eq!(pages.len(), 1);
        });
        q.fetch_next("p");
        frame(&ctx, |_| assert_eq!(q.pages::<usize, String, _, _>("p", Options::forever(), |i| async move { Ok(i) }).len(), 2));
    }
}
