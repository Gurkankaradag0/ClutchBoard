//! `TierName` and `RankBadge`.

use crate::app::Cx;
use crate::i18n;
use crate::images::img;
use crate::query::Options;
use crate::text::{Txt, txt};
use clutchboard_core::assets::{TierRow, img as urls, tier_color};
use egui::{Response, Sense, Ui, Vec2};
use indexmap::IndexMap;
use std::sync::Arc;

/// The current tier table in the app's language.
pub fn tiers(cx: &Cx) -> Option<Arc<IndexMap<i64, TierRow>>> {
    let lang = i18n::lang().code();
    let assets = cx.services.core.assets.clone();
    cx.q.get(&format!("va/tiers/{lang}"), Options::forever(), move || async move { assets.tiers(lang).await }).data.map(|d| (*d).clone())
}

/// Localized rank name in its tier colour. Tiers 0-2 are unranked.
pub fn tier_name(cx: &Cx, tier: i64, fallback: &str) -> Txt {
    let table = tiers(cx);
    let row = table.as_ref().and_then(|t| t.get(&tier));
    // Names come in upper case; casing follows the language (Turkish I/İ).
    let name = i18n::capitalize(&i18n::lower(row.map_or(fallback, |r| r.tier_name.as_str())));
    let text = txt(name).base().display().semibold().tracking(0.025);
    match row.filter(|_| tier >= 3).and_then(tier_color).and_then(|c| crate::theme::parse_hex(&c)) {
        Some(color) => text.color(color),
        None => text,
    }
}

/// Rank icon of `size`: 20 (xs), 24 (sm), 40 (md) or 80 (lg).
pub fn rank_icon(ui: &mut Ui, tier: i64, size: f32) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    paint_rank_icon(ui, tier, rect);
    response
}

pub fn paint_rank_icon(ui: &Ui, tier: i64, rect: egui::Rect) {
    img(urls::tier(if tier < 3 { 0 } else { tier })).contain().bare().paint_at(ui, rect);
}

/// Icon with the name beside it.
pub fn rank_badge(ui: &mut Ui, cx: &Cx, tier: i64, fallback: &str, size: f32) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        rank_icon(ui, tier, size);
        ui.add(tier_name(cx, tier, fallback));
    });
}
