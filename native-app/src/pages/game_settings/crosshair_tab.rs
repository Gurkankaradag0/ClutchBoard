//! `CrosshairTab`: add from a code, the account's profiles, editor, rename and delete.

use super::Page;
use super::actions::{self, Job};
use crate::i18n::{t, t_args};
use crate::icons::Icon;
use crate::text::txt;
use crate::theme::*;
use crate::widgets::crosshair_editor::{CrosshairEditor, EditorResult};
use crate::widgets::gs_kit::{self, Input};
use crate::widgets::{button, crosshair_preview, feedback::dashed_rect, toast};
use clutchboard_core::crosshair::{Profile, decode, default_profile, encode};
use clutchboard_core::game_settings::{Account, Blob, CrosshairOp, profile_match, profile_value, read_profiles};
use egui::{Align2, CursorIcon, Rect, Sense, Ui, UiBuilder, Vec2};

/// The account's profiles with their share codes.
pub struct CrosshairData {
    current: usize,
    /// `None`: no profile list saved.
    profiles: Option<Vec<(Profile, String)>>,
}

impl CrosshairData {
    pub fn new(blob: &Blob) -> Self {
        match read_profiles(blob) {
            Some(d) => Self { current: d.current, profiles: Some(d.profiles().into_iter().map(|p| (encode(&p), p)).map(|(c, p)| (p, c)).collect()) },
            None => Self { current: 0, profiles: None },
        }
    }
}

#[derive(Default)]
pub struct CrosshairTab {
    code: String,
    adding: Option<Job>,
    editor: Option<CrosshairEditor>,
    renaming: Option<(Profile, String, bool)>,
    deleting: Option<Profile>,
}

enum Menu {
    Use,
    Edit,
    Rename,
    Delete,
}

impl CrosshairTab {
    pub fn show(&mut self, ui: &mut Ui, page: &Page, account: &Account, data: &CrosshairData) {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        self.add_form(ui, page, account);
        ui.add_space(16.0);
        match &data.profiles {
            None => {
                ui.add(txt(t("gs.crosshair.none")).muted().wrap());
            }
            Some(profiles) => self.grid(ui, page, account, profiles, data.current),
        }
        self.dialogs(page, account);
    }

    fn add_form(&mut self, ui: &mut Ui, page: &Page, account: &Account) {
        if let Some(job) = &self.adding
            && job.done()
        {
            self.code.clear();
            self.adding = None;
        }
        let parsed = (!self.code.trim().is_empty()).then(|| decode(&self.code, t("gs.crosshair.importedName"))).flatten();
        let invalid = !self.code.trim().is_empty() && parsed.is_none();
        let mut submit = false;
        crate::widgets::card(ui, 12, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            let width = ui.available_width();
            let (head, _) = ui.allocate_exact_size(Vec2::new(width, 32.0), Sense::hover());
            txt(t("gs.crosshair.addCode")).medium().paint(ui, head.left_center(), Align2::LEFT_CENTER);
            let mut right = ui.new_child(UiBuilder::new().max_rect(head).layout(egui::Layout::right_to_left(egui::Align::Center)).id_salt("create"));
            if right.add(button::outline(t("gs.crosshair.create")).small().icon(Icon::Plus.plain(16.0))).clicked() {
                self.editor = Some(CrosshairEditor::new(default_profile(t("gs.crosshair.importedName")), None));
            }
            ui.add_space(8.0);
            let (row, _) = ui.allocate_exact_size(Vec2::new(width, 44.0), Sense::hover());
            let preview = Rect::from_min_size(row.min, Vec2::splat(44.0));
            match &parsed {
                Some(p) => crosshair_preview::paint(ui, preview, &p.primary),
                None => dashed_rect(ui, preview.shrink(0.5), BORDER),
            }
            let button_width = |ui: &Ui, key: &str| txt(t(key)).medium().width(ui) + 56.0;
            let (edit_width, add_width) = (button_width(ui, "gs.crosshair.edit"), button_width(ui, "gs.crosshair.add"));
            let buttons = Rect::from_min_max(egui::pos2(row.right() - edit_width - add_width - 12.0, row.top() + 4.0), egui::pos2(row.right(), row.top() + 40.0));
            let mut right = ui.new_child(UiBuilder::new().max_rect(buttons).layout(egui::Layout::right_to_left(egui::Align::Center)).id_salt("buttons"));
            right.spacing_mut().item_spacing.x = 12.0;
            let off = parsed.is_none();
            submit = right.add(button::primary(t("gs.crosshair.add")).icon(Icon::Plus.plain(16.0)).disabled(off)).clicked();
            if right.add(button::outline(t("gs.crosshair.edit")).icon(Icon::SlidersHorizontal.plain(16.0)).disabled(off)).clicked()
                && let Some(p) = &parsed
            {
                self.editor = Some(CrosshairEditor::new(p.clone(), None));
            }
            let left = preview.right() + 12.0;
            let field = Rect::from_min_max(egui::pos2(left, row.top() + 4.0), egui::pos2(right.min_rect().left() - 12.0, row.top() + 40.0));
            let mut field_ui = ui.new_child(UiBuilder::new().max_rect(field).id_salt("code"));
            let edit = Input::new(&mut self.code).hint("0;P;c;5;h;0;0l;4;0o;2;0a;1;0f;0;1b;0").label(t("gs.crosshair.addCode")).mono(14.0).invalid(invalid).width(field.width()).show(&mut field_ui);
            submit |= edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            ui.add_space(8.0);
            let hint = txt(t(if invalid { "gs.crosshair.invalid" } else { "gs.crosshair.addHint" })).xs().wrap();
            ui.add(if invalid { hint.color(LOSS) } else { hint.muted() });
        });
        if submit
            && self.adding.is_none()
            && let Some(p) = parsed
        {
            self.adding = Some(actions::add_profile(&page.env, account.clone(), page.client.cloned(), p));
        }
    }

    fn grid(&mut self, ui: &mut Ui, page: &Page, account: &Account, profiles: &[(Profile, String)], current: usize) {
        let cols = if page.viewport >= 1280.0 {
            3
        } else if page.viewport >= 640.0 {
            2
        } else {
            1
        };
        let width = ui.available_width();
        let cell = (width - 8.0 * (cols - 1) as f32) / cols as f32;
        for (row, chunk) in profiles.chunks(cols).enumerate() {
            if row > 0 {
                ui.add_space(8.0);
            }
            let (area, _) = ui.allocate_exact_size(Vec2::new(width, 82.0), Sense::hover());
            if !ui.is_rect_visible(area) {
                continue;
            }
            for (i, (p, code)) in chunk.iter().enumerate() {
                let rect = Rect::from_min_size(area.min + Vec2::new(i as f32 * (cell + 8.0), 0.0), Vec2::new(cell, 82.0));
                let index = row * cols + i;
                let mut child = ui.new_child(UiBuilder::new().max_rect(rect).id_salt(("profile", index)));
                match profile_card(&mut child, rect, p, code, index == current, profiles.len() > 1) {
                    Some(Menu::Use) => {
                        let ops = vec![CrosshairOp::Select { target: profile_match(p) }];
                        actions::crosshair_ops(&page.env, account.clone(), page.client.cloned(), ops, p.profile_name.clone(), "gs.crosshair.selected");
                    }
                    Some(Menu::Edit) => self.editor = Some(CrosshairEditor::new(p.clone(), Some(p.clone()))),
                    Some(Menu::Rename) => self.renaming = Some((p.clone(), p.profile_name.clone(), true)),
                    Some(Menu::Delete) => self.deleting = Some(p.clone()),
                    None => {}
                }
            }
        }
    }

    fn update(page: &Page, account: &Account, original: &Profile, profile: &Profile) {
        let ops = vec![CrosshairOp::Update { target: profile_match(original), profile: Some(profile_value(profile)) }];
        actions::crosshair_ops(&page.env, account.clone(), page.client.cloned(), ops, profile.profile_name.clone(), "gs.crosshair.saved");
    }

    fn dialogs(&mut self, page: &Page, account: &Account) {
        let ctx = page.env.ctx.clone();
        if let Some(editor) = &mut self.editor {
            match editor.show(&ctx) {
                EditorResult::Open => {}
                EditorResult::Closed => self.editor = None,
                EditorResult::Save(p) => {
                    match &editor.original {
                        Some(original) => Self::update(page, account, original, &p),
                        None => {
                            actions::add_profile(&page.env, account.clone(), page.client.cloned(), *p);
                        }
                    }
                    self.editor = None;
                }
            }
        }
        if let Some((profile, name, focus)) = &mut self.renaming {
            let mut open = true;
            let mut save = false;
            gs_kit::modal(&ctx, "rename", &mut open, 512.0, t("gs.crosshair.rename"), None, |ui| {
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 16.0);
                let edit = Input::new(name).label(t("gs.presets.name")).max(40).focus(std::mem::take(focus)).show(ui);
                save = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                let ready = !name.trim().is_empty();
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    save |= ui.add(button::primary(t("gs.editor.save")).disabled(!ready)).clicked();
                });
                save &= ready;
            });
            if save {
                let mut next = profile.clone();
                next.profile_name = name.trim().to_owned();
                Self::update(page, account, profile, &next);
            }
            if save || !open {
                self.renaming = None;
            }
        }
        if let Some(profile) = &self.deleting {
            let mut open = true;
            let mut confirmed = false;
            let title = t_args("gs.crosshair.deleteTitle", &[("name", &profile.profile_name)]);
            gs_kit::modal(&ctx, "delete-crosshair", &mut open, 512.0, &title, Some(t("gs.crosshair.deleteBody")), |ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    confirmed = ui.add(button::destructive(t("gs.crosshair.delete")).icon(Icon::Trash.plain(16.0))).clicked();
                    if ui.add(button::outline(t("gs.delete.cancel"))).clicked() {
                        ui.close();
                    }
                });
            });
            if confirmed {
                let ops = vec![CrosshairOp::Delete { target: profile_match(profile) }];
                actions::crosshair_ops(&page.env, account.clone(), page.client.cloned(), ops, profile.profile_name.clone(), "gs.crosshair.deleted");
            }
            if confirmed || !open {
                self.deleting = None;
            }
        }
    }
}

fn profile_card(ui: &mut Ui, rect: Rect, p: &Profile, code: &str, current: bool, can_delete: bool) -> Option<Menu> {
    let mut chosen = None;
    let (fill, border) = if current { (alpha(PRIMARY, 0.05), alpha(PRIMARY, 0.6)) } else { (egui::Color32::TRANSPARENT, BORDER) };
    gs_kit::box_at(ui, rect, fill, border);

    let preview = Rect::from_min_size(rect.min + Vec2::splat(9.0), Vec2::splat(64.0));
    let response = ui.interact(preview, ui.scope_id().with("preview"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, t("gs.crosshair.edit")));
    crosshair_preview::paint(ui, preview, &p.primary);
    if response.hovered() {
        // `hover:opacity-80`
        ui.painter().rect_filled(preview, RADIUS, alpha(BACKGROUND, 0.2));
    }
    if response.clicked() {
        chosen = Some(Menu::Edit);
    }

    let left = preview.right() + 12.0;
    let width = rect.right() - 9.0 - 64.0 - 24.0 - left;
    let lines = if current { 3.0 } else { 2.0 };
    // `text-sm` 20 + optional 16.5 + 16.5, centred.
    let mut y = rect.center().y - (20.0 + (lines - 1.0) * 16.5) / 2.0;
    let name = if p.profile_name.is_empty() { "—" } else { &p.profile_name };
    txt(name).medium().truncate().paint_max(ui, egui::pos2(left, y + 10.0), Align2::LEFT_CENTER, width);
    y += 20.0;
    if current {
        txt(t("gs.crosshair.current")).px(11.0).semibold().color(PRIMARY).uppercase().truncate().paint_max(ui, egui::pos2(left, y + 8.0), Align2::LEFT_CENTER, width);
        y += 16.5;
    }
    gs_kit::mono_line(ui, egui::pos2(left, y + 8.0), code, 11.0, MUTED_FOREGROUND, width);
    ui.interact(Rect::from_min_size(egui::pos2(left, y), Vec2::new(width, 16.0)), ui.scope_id().with("code"), Sense::hover()).on_hover_text(code);

    let buttons = Rect::from_min_size(egui::pos2(rect.right() - 9.0 - 64.0 - 12.0, rect.center().y - 16.0), Vec2::new(32.0 + 12.0 + 32.0, 32.0));
    let mut row = ui.new_child(UiBuilder::new().max_rect(buttons).layout(egui::Layout::left_to_right(egui::Align::Center)).id_salt("card-buttons"));
    row.spacing_mut().item_spacing.x = 12.0;
    if gs_kit::icon_button(&mut row, Icon::Copy, t("gs.crosshair.copy"), 32.0, FOREGROUND, FOREGROUND).clicked() {
        row.ctx().copy_text(code.to_owned());
        toast::success(row.ctx(), t("gs.crosshair.copied"));
    }
    let more = gs_kit::icon_button(&mut row, Icon::MoreVertical, t("gs.crosshair.more"), 32.0, FOREGROUND, FOREGROUND);
    egui::Popup::menu(&more).frame(gs_kit::menu_frame()).gap(4.0).align(egui::RectAlign::BOTTOM_END).show(|ui| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        let labels = ["gs.crosshair.use", "gs.crosshair.edit", "gs.crosshair.rename", "gs.crosshair.delete"].map(t);
        let width = labels.iter().map(|l| txt(*l).width(ui) + 16.0).fold(118.0, f32::max);
        ui.set_width(width);
        if !current && gs_kit::menu_item(ui, width, labels[0], "", false, true).clicked() {
            chosen = Some(Menu::Use);
        }
        if gs_kit::menu_item(ui, width, labels[1], "", false, true).clicked() {
            chosen = Some(Menu::Edit);
        }
        if gs_kit::menu_item(ui, width, labels[2], "", false, true).clicked() {
            chosen = Some(Menu::Rename);
        }
        gs_kit::menu_separator(ui, width);
        if gs_kit::menu_item(ui, width, labels[3], "", true, can_delete).clicked() && can_delete {
            chosen = Some(Menu::Delete);
        }
    });
    chosen
}
