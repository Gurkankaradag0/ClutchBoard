//! What the profile tabs share: the Henrik queries and the match archive, with everything
//! derived from the match list computed off the UI thread, once per data change.

use crate::app::Cx;
use crate::query::{Options, Query};
use crate::widgets::match_row::RowData;
use clutchboard_core::henrik::ApiError;
use clutchboard_core::listmatch::ListMatch;
use clutchboard_core::models::{Account, Mmr, MmrHistoryEntry, StoredMatch};
use clutchboard_core::stats::{self, AvgPerf, DaySummary, KnownOutcomes, Mate, WeaponKills};
use clutchboard_core::sync::{ArchiveState, SYNC_EVERY};
use clutchboard_core::time::{full_date, parse_ms};
use indexmap::IndexMap;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// The profile being shown (`ProfileCtx`).
#[derive(Clone)]
pub struct Profile {
    pub account: Arc<Account>,
    pub mmr: Option<Arc<Mmr>>,
    pub mmr_loading: bool,
    pub rev: u32,
    pub mode: &'static str,
}

fn minutes(n: u64) -> Options {
    Options::stale(Duration::from_secs(n * 60))
}

pub fn stored(cx: &Cx, p: &Profile) -> (String, Query<Vec<StoredMatch>, ApiError>) {
    let (api, region, puuid, mode, fresh) = (cx.services.core.api.clone(), p.account.region.clone(), p.account.puuid.clone(), p.mode, p.rev > 0);
    let key = format!("stored/{puuid}/{mode}/{}", p.rev);
    let query = cx.q.get(&key, minutes(5), move || async move { api.stored_matches(&region, &puuid, mode, fresh).await });
    (key, query)
}

pub fn history(cx: &Cx, p: &Profile) -> Query<Vec<MmrHistoryEntry>, ApiError> {
    let (api, region, puuid, fresh) = (cx.services.core.api.clone(), p.account.region.clone(), p.account.puuid.clone(), p.rev > 0);
    cx.q.get(&format!("mmr-history/{puuid}/{}", p.rev), minutes(5), move || async move { api.mmr_history(&region, &puuid, fresh).await })
}

/// Remembers the last answer while a new key (refresh) is loading.
pub struct Keep<T> {
    of: String,
    data: Option<Arc<T>>,
}

impl<T> Default for Keep<T> {
    fn default() -> Self {
        Self { of: String::new(), data: None }
    }
}

impl<T> Keep<T> {
    pub fn get(&mut self, of: &str, data: &Option<Arc<T>>) -> Option<Arc<T>> {
        if self.of != of {
            of.clone_into(&mut self.of);
            self.data = None;
        }
        if let Some(data) = data {
            self.data = Some(data.clone());
        }
        self.data.clone()
    }
}

/// match id -> RR change.
#[derive(Default)]
pub struct RrMap {
    of: usize,
    map: Arc<HashMap<String, i64>>,
}

impl RrMap {
    pub fn get(&mut self, history: &Option<Arc<Vec<MmrHistoryEntry>>>) -> Arc<HashMap<String, i64>> {
        let of = history.as_ref().map_or(0, |h| Arc::as_ptr(h) as usize);
        if of != self.of {
            self.of = of;
            self.map = Arc::new(history.iter().flat_map(|h| h.iter()).map(|h| (h.match_id.clone(), h.last_change)).collect());
        }
        self.map.clone()
    }
}

/// One day of the match list.
pub struct Day {
    /// `rows[start..end]`.
    pub start: usize,
    pub end: usize,
    pub at: i64,
    pub summary: DaySummary,
}

/// The loaded matches and what the tabs derive from them.
pub struct Loaded {
    pub matches: Arc<Vec<Arc<ListMatch>>>,
    /// Newest first, grouped by day.
    pub rows: Vec<RowData>,
    pub days: Vec<Day>,
    pub known: KnownOutcomes,
    pub perf: Option<AvgPerf>,
    pub weapons: Vec<WeaponKills>,
    pub mates: Vec<Mate>,
}

impl Loaded {
    pub fn new(matches: Arc<Vec<Arc<ListMatch>>>, puuid: &str) -> Loaded {
        // Grouped by local calendar day: the date part of the full date.
        let mut groups: IndexMap<String, Vec<Arc<ListMatch>>> = IndexMap::new();
        for m in matches.iter() {
            let full = parse_ms(&m.metadata.started_at).map_or_else(String::new, |ms| full_date(ms, "tr"));
            let day = full.rsplit_once(' ').map_or("", |d| d.0).to_owned();
            groups.entry(day).or_default().push(m.clone());
        }
        let mut rows = Vec::with_capacity(matches.len());
        let mut days = Vec::with_capacity(groups.len());
        for group in groups.values() {
            let start = rows.len();
            rows.extend(group.iter().filter_map(|m| RowData::new(m, puuid)));
            let at = group.first().and_then(|m| parse_ms(&m.metadata.started_at)).unwrap_or(0);
            days.push(Day { start, end: rows.len(), at, summary: stats::day_summary(group, puuid) });
        }
        Loaded {
            known: stats::known_outcomes(&matches, puuid),
            perf: stats::avg_performance(&matches, puuid),
            weapons: stats::weapon_kills(&matches, puuid),
            mates: stats::teammates(&matches, puuid),
            rows,
            days,
            matches,
        }
    }
}

/// `useArchive`: the list, its sync and the derived data.
#[derive(Default)]
pub struct Archive {
    of: String,
    loaded: Option<Arc<Loaded>>,
}

/// What a tab gets from [`Archive::get`].
pub struct Matches {
    pub state: ArchiveState,
    /// `None` until the first computation is done.
    pub loaded: Option<Arc<Loaded>>,
}

impl Matches {
    pub fn is_pending(&self) -> bool {
        self.state.is_pending || self.loaded.is_none()
    }

    /// Failed with nothing to show.
    pub fn error(&self) -> Option<&ApiError> {
        self.state.error.as_ref().filter(|_| self.state.matches.is_empty())
    }
}

impl Archive {
    pub fn get(&mut self, cx: &Cx, p: &Profile) -> Matches {
        repaint_on_change(cx);
        let puuid = p.account.puuid.clone();
        let (core, region, mode) = (cx.services.core.clone(), p.account.region.clone(), p.mode);
        // Runs when shown, on refresh and, when shown again, two minutes after the last time.
        let key = format!("sync/{puuid}/{mode}/{}", p.rev);
        let (id, rev) = (puuid.clone(), i64::from(p.rev));
        let sync = cx.q.get::<(), (), _, _>(&key, Options::stale(SYNC_EVERY), move || async move {
            core.archive.ensure(&region, &id, mode, rev).await;
            Ok(())
        });
        let state = cx.services.core.archive.state(&puuid, p.mode);
        if state.version == 0 && !sync.fetching && sync.version > 0 {
            match state.released {
                // Dropped from memory since: read it from disk, without asking Henrik.
                Some(released) => {
                    let (core, id) = (cx.services.core.clone(), puuid.clone());
                    let once = Options::stale(Duration::from_secs(u64::from(u32::MAX)));
                    cx.q.get::<(), (), _, _>(&format!("reload/{puuid}/{mode}/{released}"), once, move || async move {
                        core.archive.reload(&id, mode).await;
                        Ok(())
                    });
                }
                // Forgotten: sync it again.
                None => cx.q.remove(&key),
            }
        }

        let of = format!("{puuid}/{}", p.mode);
        if self.of != of {
            self.of.clone_from(&of);
            self.loaded = None;
        }
        if state.version > 0 {
            let matches = state.matches.clone();
            let id = puuid.clone();
            // Never stale; dropped a while after nothing shows it.
            let forever = Options::stale(Duration::from_secs(u64::from(u32::MAX)));
            let stores = cx.services.core.stores.clone();
            let key = format!("derived/{of}/{}/{}", state.version, stores.names_rev());
            let derived = cx.q.get::<Loaded, (), _, _>(&key, forever, move || async move {
                tokio::task::spawn_blocking(move || {
                    let mut loaded = Loaded::new(matches, &id);
                    stores.rename_mates(&loaded.matches, &mut loaded.mates);
                    loaded
                })
                .await
                .map_err(|_| ())
            });
            if derived.data.is_some() {
                self.loaded = derived.data;
                // Older ones would keep their matches in memory.
                cx.q.keep_only("derived/", &key);
            }
        }
        Matches { state, loaded: self.loaded.clone() }
    }

    /// Forgets what was computed; the next [`Archive::get`] does it again.
    pub fn release(&mut self) {
        self.of.clear();
        self.loaded = None;
    }

    /// One more page of older matches.
    pub fn load_more(cx: &Cx, p: &Profile) {
        let core = cx.services.core.clone();
        let (region, puuid, mode) = (p.account.region.clone(), p.account.puuid.clone(), p.mode);
        cx.services.runtime.spawn(async move { core.archive.load_more(&region, &puuid, mode).await });
    }
}

/// The archive service reports progress from its own threads.
fn repaint_on_change(cx: &Cx) {
    static SET: AtomicBool = AtomicBool::new(false);
    if !SET.swap(true, Ordering::Relaxed) {
        let ctx = cx.ctx.clone();
        cx.services.core.archive.set_on_change(move || ctx.request_repaint_of(egui::ViewportId::ROOT));
    }
}

/// Offsets of a variable height list, so only the items in view are laid out.
#[derive(Default)]
pub struct VList {
    /// Top of every item, then the total height.
    tops: Vec<f32>,
}

impl VList {
    pub fn new(heights: impl Iterator<Item = f32>) -> Self {
        let mut tops = vec![0.0];
        let mut y = 0.0;
        for h in heights {
            y += h;
            tops.push(y);
        }
        Self { tops }
    }

    pub fn height(&self) -> f32 {
        self.tops.last().copied().unwrap_or(0.0)
    }

    /// Takes the whole height and calls `row` for the items in view.
    pub fn show(&self, ui: &mut egui::Ui, mut row: impl FnMut(&egui::Ui, usize, egui::Rect)) {
        let width = ui.available_width();
        let (area, _) = ui.allocate_exact_size(egui::vec2(width, self.height()), egui::Sense::hover());
        let visible = ui.clip_rect();
        let first = self.tops.partition_point(|t| area.top() + t <= visible.top()).saturating_sub(1);
        for i in first..self.tops.len().saturating_sub(1) {
            let top = area.top() + self.tops[i];
            if top > visible.bottom() {
                break;
            }
            row(ui, i, egui::Rect::from_min_size(egui::pos2(area.left(), top), egui::vec2(width, self.tops[i + 1] - self.tops[i])));
        }
    }
}

/// `MatchListSkeleton`.
pub fn skeleton_rows(ui: &mut egui::Ui, rows: usize) {
    for i in 0..rows {
        if i > 0 {
            ui.add_space(crate::widgets::match_row::GAP);
        }
        let width = ui.available_width();
        crate::widgets::skeleton(ui, egui::vec2(width, crate::widgets::match_row::ROW));
    }
}

/// Opens a match with the player highlighted on its scoreboard.
pub fn open_match(cx: &mut Cx, row: &RowData, puuid: &str) {
    cx.nav.push_with(crate::router::Route::Match { region: row.region.clone(), id: row.id.clone() }, Some(puuid.to_owned()));
    cx.ctx.request_repaint();
}
