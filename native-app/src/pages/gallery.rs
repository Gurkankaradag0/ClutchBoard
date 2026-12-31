//! Widget gallery (feature `shots`), to compare the shared components.

use crate::app::Cx;
use crate::icons::Icon;
use crate::text::{heading, txt};
use crate::theme::*;
use crate::widgets::button::{self, Variant};
use crate::widgets::{self, BadgeKind, Col, Panel, TextField};

pub struct GalleryPage {
    tab: usize,
    under: usize,
    mode: String,
    text: String,
    key: String,
    on: bool,
    off: bool,
    dialog: bool,
}

impl Default for GalleryPage {
    fn default() -> Self {
        Self { tab: 0, under: 0, mode: "competitive".into(), text: String::new(), key: "secret".into(), on: true, off: false, dialog: false }
    }
}

impl GalleryPage {
    pub fn ui(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        widgets::page(ui, 1024.0, 32.0, 24.0, 32.0, |ui| {
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 12.0);
            ui.add(heading("Widgets ğışİĞŞçöü 0123456789").xl3().uppercase());
            ui.add(txt("Barlow 400 · İstanbul ığdır şç · Ünlü 1111 8888 → Кириллица 中文 العربية"));
            ui.add(txt("Barlow 500 medium").medium());
            ui.add(txt("Barlow 600 semibold · Chakra 500").semibold());
            ui.add(txt("Chakra Petch display İzmir").lg().display().semibold());
            ui.horizontal_wrapped(|ui| {
                ui.add(button::primary("Kaydet"));
                ui.add(button::secondary("Secondary"));
                if ui.add(button::outline("Yenile").icon(Icon::RefreshCw.plain(16.0))).clicked() {
                    widgets::toast::success(&cx.ctx, "Önbellek temizlendi");
                }
                ui.add(button::ghost("Ghost"));
                ui.add(button::destructive("Sil").icon(Icon::Trash.plain(16.0)));
                ui.add(button::link("Link"));
                ui.add(button::outline("Küçük").small());
                ui.add(button::outline("xs").xsmall());
                ui.add(button::primary("Büyük").large());
                ui.add_enabled(false, button::primary("Kapalı"));
                let back = button::icon(ui, Variant::Ghost, Icon::ArrowLeft, "Geri", 32.0);
                widgets::tooltip(ui, &back, "Geri", widgets::Side::Bottom);
                button::icon(ui, Variant::Outline, Icon::MoreVertical, "Menu", 36.0);
                if ui.add(button::outline("Dialog")).clicked() {
                    self.dialog = true;
                }
            });
            widgets::segmented(ui, &mut self.tab, &["Genel", "Oyun içi paneller"]);
            let (rect, _) = ui.allocate_exact_size(egui::vec2(400.0, 44.0), egui::Sense::hover());
            if let Some(i) = widgets::underline_tabs(ui, rect, &["Genel Bakış", "Maçlar", "Oyuncular"], self.under) {
                self.under = i;
            }
            ui.horizontal(|ui| {
                let modes: Vec<(String, String)> = ["all", "competitive", "unrated"].iter().map(|m| (m.to_string(), crate::i18n::t(&format!("modes.{m}")).to_owned())).collect();
                widgets::select(ui, "mode", &mut self.mode, &modes, 176.0, 36.0);
                widgets::select(ui, "mode-sm", &mut self.mode, &modes, 144.0, 32.0);
                TextField::new("g-text", &mut self.text).hint("İsim#TAG").icon(Icon::Search, 16.0).width(320.0).show(ui);
                TextField::new("g-key", &mut self.key).password().width(200.0).show(ui);
            });
            widgets::checkbox(ui, &mut self.on, "Windows açılınca ClutchBoard'u başlat", Some("Windows'a giriş yapınca arka planda başlar."));
            widgets::checkbox(ui, &mut self.off, "Kapat düğmesi sistem tepsisine küçültsün", None);
            ui.horizontal(|ui| {
                widgets::badge(ui, "Default", BadgeKind::Default);
                widgets::badge(ui, "Secondary", BadgeKind::Secondary);
                widgets::badge(ui, "Outline", BadgeKind::Outline);
                widgets::spinner(ui, 16.0, MUTED_FOREGROUND);
                widgets::skeleton(ui, [120.0, 20.0]);
                Icon::Star.show(ui, 16.0, MUTED_FOREGROUND);
                Icon::StarFilled.show(ui, 16.0, GOLD);
                widgets::rank_icon(ui, 8, 40.0);
                widgets::rank_badge(ui, cx, 9, "GOLD 1", 24.0);
                widgets::riot_id(ui, "cvp yk cnk htsnı", "bliyo", TEXT_SM, true);
            });
            Panel::new("Ajanlar")
                .aside(|ui| {
                    widgets::badge(ui, "E11 A6", BadgeKind::Outline);
                })
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        widgets::stat_big(ui, "K/D", "0.75", Some(LOSS));
                        ui.add_space(48.0);
                        widgets::stat_big(ui, "Kazanma %", "64.5%", None);
                        ui.add_space(48.0);
                        widgets::stat_small(ui, 120.0, "Maç", "200");
                        widgets::stat_small(ui, 120.0, "G / B / M", "129 / 1 / 70");
                    });
                    let cols = [Col::fill(), Col::num(80.0), Col::num(80.0)];
                    let (row, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 36.0), egui::Sense::hover());
                    for (i, cell) in widgets::cells(row, &cols).into_iter().enumerate() {
                        widgets::cell_text(ui, cell, cols[i], txt(["Clove", "57", "60%"][i]));
                    }
                });
            widgets::empty(ui, crate::i18n::t("search.emptyRecent"));
            cx.error(ui, Some(&clutchboard_core::henrik::ApiError::RateLimited { retry_after: 12 }), None, true);
        });
        widgets::dialog(&cx.ctx, "gallery-dialog", &mut self.dialog, 512.0, "Ön ayarı kaydet", Some("Ayarlar bu bilgisayarda saklanır."), |ui| {
            TextField::new("g-dialog", &mut self.text).show(ui);
            ui.add_space(16.0);
            ui.add(button::primary("Kaydet"));
        });
    }
}
