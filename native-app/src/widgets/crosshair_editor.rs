//! The full editor with a live preview.

use crate::i18n::t;
use crate::icons::Icon;
use crate::scroll::Tracked;
use crate::text::txt;
use crate::theme::*;
use crate::widgets::gs_kit::{self, Input, fieldset, range};
use crate::widgets::{button, checkbox, crosshair_preview, segmented, toast};
use clutchboard_core::crosshair::{Layer, Lines, Profile, Rgba, encode, from_css, is_preset, preset_colors, to_css};
use egui::{Color32, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2};
use std::collections::HashMap;

pub struct CrosshairEditor {
    initial: Profile,
    title: String,
    /// The profile being replaced; `None` adds a new one.
    pub original: Option<Profile>,
    p: Profile,
    tab: usize,
    /// Hex boxes, filled when first shown (as each field's local state).
    hex: HashMap<&'static str, String>,
}

pub enum EditorResult {
    Open,
    Closed,
    Save(Box<Profile>),
}

impl CrosshairEditor {
    pub fn new(initial: Profile, original: Option<Profile>) -> Self {
        let title = match &original {
            Some(o) => crate::i18n::t_args("gs.editor.editTitle", &[("name", &o.profile_name)]),
            None => t("gs.editor.newTitle").to_owned(),
        };
        Self { p: initial.clone(), initial, title, original, tab: 0, hex: HashMap::new() }
    }

    pub fn show(&mut self, ctx: &egui::Context) -> EditorResult {
        let mut open = true;
        let mut result = EditorResult::Open;
        let title = self.title.clone();
        let height = ctx.content_rect().height();
        gs_kit::modal(ctx, "crosshair-editor", &mut open, 896.0, &title, None, |ui| {
            // `max-h-[90vh]`: header 48, gap, footer 52, paddings 50.
            let body = (height * 0.9 - 150.0).min(height * 0.6 + 44.0);
            let width = ui.available_width();
            let (area, _) = ui.allocate_exact_size(Vec2::new(width, body), Sense::hover());
            let left = egui::Rect::from_min_size(area.min, Vec2::new(224.0, body));
            let right = egui::Rect::from_min_max(egui::pos2(left.right() + 20.0, area.top()), area.max);
            let mut l = ui.new_child(UiBuilder::new().max_rect(left).id_salt("left"));
            self.left(&mut l);
            let mut r = ui.new_child(UiBuilder::new().max_rect(right).id_salt("right"));
            self.right(&mut r, body - 48.0);
            ui.add_space(8.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.add(button::primary(t("gs.editor.save"))).clicked() {
                    let mut p = self.p.clone();
                    let name = p.profile_name.trim();
                    p.profile_name = if name.is_empty() { self.initial.profile_name.clone() } else { name.to_owned() };
                    result = EditorResult::Save(Box::new(p));
                }
                if ui.add(button::outline(t("gs.delete.cancel"))).clicked() {
                    result = EditorResult::Closed;
                }
            });
        });
        if !open && matches!(result, EditorResult::Open) {
            return EditorResult::Closed;
        }
        result
    }

    fn left(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing = Vec2::new(8.0, 12.0);
        crosshair_preview::show(ui, &self.p.primary, 224.0);
        if !self.p.use_primary_for_ads {
            ui.horizontal(|ui| {
                crosshair_preview::show(ui, &self.p.ads, 56.0);
                ui.add(txt(t("gs.editor.ads")).xs().muted());
            });
        }
        Input::new(&mut self.p.profile_name).hint(t("gs.presets.name")).label(t("gs.presets.name")).max(40).show(ui);
        let code = encode(&self.p);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let (rect, response) = ui.allocate_exact_size(Vec2::new(224.0 - 36.0, 29.0), Sense::hover());
            ui.painter().rect_filled(rect, RADIUS, MUTED);
            gs_kit::mono_line(ui, rect.left_center() + Vec2::new(8.0, 0.0), &code, 11.0, FOREGROUND, rect.width() - 16.0);
            response.on_hover_text(&code);
            if gs_kit::icon_button(ui, Icon::Copy, t("gs.crosshair.copy"), 32.0, FOREGROUND, FOREGROUND).clicked() {
                ui.ctx().copy_text(code.clone());
                toast::success(ui.ctx(), t("gs.crosshair.copied"));
            }
        });
    }

    fn right(&mut self, ui: &mut Ui, height: f32) {
        ui.spacing_mut().item_spacing = Vec2::new(8.0, 12.0);
        if segmented(ui, &mut self.tab, &[t("gs.editor.primary"), t("gs.editor.ads"), t("gs.editor.sniper")]) {
            self.hex.clear();
        }
        egui::ScrollArea::vertical()
            .id_salt(("editor", self.tab))
            .max_height(height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_width(ui.available_width() - 8.0);
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 12.0);
                match self.tab {
                    0 => {
                        layer_editor(ui, &mut self.p.primary, true, &mut self.hex);
                        if self.p.use_primary_for_ads {
                            self.p.ads = self.p.primary.clone();
                        }
                    }
                    1 => {
                        let mut copy = self.p.use_primary_for_ads;
                        if checkbox(ui, &mut copy, t("gs.editor.copyPrimary"), None) {
                            self.p.use_primary_for_ads = copy;
                            if copy {
                                self.p.ads = self.p.primary.clone();
                            }
                        }
                        if !self.p.use_primary_for_ads {
                            layer_editor(ui, &mut self.p.ads, false, &mut self.hex);
                        }
                    }
                    _ => self.sniper(ui),
                }
            })
            .tracked(ui);
    }

    fn sniper(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.y = 8.0;
        let s = &mut self.p.sniper;
        checkbox(ui, &mut s.display_center_dot, t("gs.editor.showDot"), None);
        let color = if s.use_custom_color { s.center_dot_color_custom } else { s.center_dot_color };
        if let Some(c) = color_field(ui, "sniper", t("gs.editor.crosshairColor"), color, true, &mut self.hex) {
            s.use_custom_color = !is_preset(c);
            if s.use_custom_color {
                s.center_dot_color_custom = c;
            } else {
                s.center_dot_color = c;
            }
        }
        if let Some(v) = range(ui, t("gs.editor.opacity"), s.center_dot_opacity, 0.0, 1.0, 0.01, true) {
            s.center_dot_opacity = v;
        }
        if let Some(v) = range(ui, t("gs.editor.thickness"), s.center_dot_size, 0.0, 4.0, 0.1, true) {
            s.center_dot_size = v;
        }
    }
}

fn number(ui: &mut Ui, key: &str, value: &mut f64, min: f64, max: f64, step: f64, enabled: bool) -> bool {
    match range(ui, t(key), *value, min, max, step, enabled) {
        Some(v) => {
            *value = v;
            true
        }
        None => false,
    }
}

fn lines_editor(ui: &mut Ui, title: &str, l: &mut Lines) {
    fieldset(ui, title, |ui| {
        checkbox(ui, &mut l.show_lines, t("gs.editor.showLines"), None);
        let on = l.show_lines;
        number(ui, "gs.editor.opacity", &mut l.opacity, 0.0, 1.0, 0.01, on);
        if number(ui, "gs.editor.length", &mut l.line_length, 0.0, 20.0, 1.0, on) && !l.allow_vert_scaling {
            l.line_length_vertical = l.line_length;
        }
        if checkbox(ui, &mut l.allow_vert_scaling, t("gs.editor.vertical"), None) && !l.allow_vert_scaling {
            l.line_length_vertical = l.line_length;
        }
        if l.allow_vert_scaling {
            number(ui, "gs.editor.verticalLength", &mut l.line_length_vertical, 0.0, 20.0, 1.0, on);
        }
        number(ui, "gs.editor.thickness", &mut l.line_thickness, 0.0, 10.0, 1.0, on);
        number(ui, "gs.editor.offset", &mut l.line_offset, 0.0, 40.0, 1.0, on);
        checkbox(ui, &mut l.show_movement_error, t("gs.editor.movementError"), None);
        if l.show_movement_error {
            ui.push_id("movement", |ui| number(ui, "gs.editor.multiplier", &mut l.movement_error_scale, 0.0, 3.0, 0.01, true));
        }
        checkbox(ui, &mut l.show_shooting_error, t("gs.editor.firingError"), None);
        if l.show_shooting_error {
            ui.push_id("firing", |ui| number(ui, "gs.editor.multiplier", &mut l.firing_error_scale, 0.0, 3.0, 0.01, true));
        }
    });
}

fn layer_editor(ui: &mut Ui, l: &mut Layer, primary: bool, hex: &mut HashMap<&'static str, String>) {
    fieldset(ui, t("gs.editor.color"), |ui| {
        let color = if l.use_custom_color { l.color_custom } else { l.color };
        if let Some(c) = color_field(ui, "color", t("gs.editor.crosshairColor"), color, true, hex) {
            l.use_custom_color = !is_preset(c);
            if l.use_custom_color {
                l.color_custom = c;
            } else {
                l.color = c;
            }
        }
        checkbox(ui, &mut l.has_outline, t("gs.editor.outline"), None);
        let on = l.has_outline;
        number(ui, "gs.editor.outlineOpacity", &mut l.outline_opacity, 0.0, 1.0, 0.01, on);
        number(ui, "gs.editor.outlineThickness", &mut l.outline_thickness, 1.0, 6.0, 1.0, on);
        if let Some(c) = color_field(ui, "glow", t("gs.editor.glow"), l.outline_color, true, hex) {
            l.outline_color = c;
            l.has_outline = true;
        }
        ui.add(txt(t("gs.editor.glowHint")).xs().muted().wrap());
    });
    fieldset(ui, t("gs.editor.centerDot"), |ui| {
        checkbox(ui, &mut l.display_center_dot, t("gs.editor.showDot"), None);
        let on = l.display_center_dot;
        number(ui, "gs.editor.opacity", &mut l.center_dot_opacity, 0.0, 1.0, 0.01, on);
        number(ui, "gs.editor.thickness", &mut l.center_dot_size, 1.0, 6.0, 1.0, on);
    });
    if primary {
        fieldset(ui, t("gs.editor.general"), |ui| {
            checkbox(ui, &mut l.fade_with_firing_error, t("gs.editor.fade"), None);
            checkbox(ui, &mut l.show_spectated, t("gs.editor.spectated"), None);
        });
    }
    checkbox(ui, &mut l.fix_min_error, t("gs.editor.fixError"), None);
    lines_editor(ui, t("gs.editor.inner"), &mut l.inner_lines);
    lines_editor(ui, t("gs.editor.outer"), &mut l.outer_lines);
}

fn swatch_color(c: Rgba) -> Color32 {
    let byte = |v: f64| v.round().clamp(0.0, 255.0) as u8;
    Color32::from_rgb(byte(c.r), byte(c.g), byte(c.b))
}

/// Colour swatch with a picker, hex box and the game's presets.
fn color_field(ui: &mut Ui, id: &'static str, label: &str, value: Rgba, presets: bool, hex: &mut HashMap<&'static str, String>) -> Option<Rgba> {
    let mut changed = None;
    ui.push_id(id, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
            let (name, _) = ui.allocate_exact_size(Vec2::new(144.0, 32.0), Sense::hover());
            txt(label).muted().truncate().paint_max(ui, name.left_center(), egui::Align2::LEFT_CENTER, 144.0);

            let (well, response) = ui.allocate_exact_size(Vec2::new(40.0, 32.0), Sense::click());
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
            ui.painter().rect_stroke(well, RADIUS_SM, Stroke::new(1.0, BORDER), StrokeKind::Inside);
            ui.painter().rect_filled(well.shrink2(Vec2::new(5.0, 5.0)), 2.0, swatch_color(value));
            egui::Popup::menu(&response).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).frame(gs_kit::menu_frame().inner_margin(8)).show(|ui| {
                ui.spacing_mut().slider_width = 200.0;
                let mut c = swatch_color(value);
                if egui::color_picker::color_picker_color32(ui, &mut c, egui::color_picker::Alpha::Opaque) {
                    changed = Some(Rgba { r: f64::from(c.r()), g: f64::from(c.g()), b: f64::from(c.b()), a: value.a });
                }
            });

            let text = hex.entry(id).or_insert_with(|| to_css(value));
            let edit = Input::new(text).width(112.0).height(32.0).mono(12.0).label(label).show(ui);
            if edit.changed()
                && let Some(c) = from_css(text, value.a)
            {
                changed = Some(c);
            }
            let typed = edit.changed();
            if presets {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for c in preset_colors() {
                        let (rect, r) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::click());
                        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, to_css(c)));
                        ui.painter().rect(rect, RADIUS_SM, swatch_color(c), Stroke::new(1.0, Color32::from_black_alpha(102)), StrokeKind::Inside);
                        if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            changed = Some(c);
                        }
                    }
                });
            }
            if !typed && let Some(c) = changed {
                hex.insert(id, to_css(c));
            }
        });
    });
    changed
}
