//! The keybind editor: agent profiles, the action table with key
//! capture, adding actions.

use crate::i18n::{t, t_args};
use crate::icons::Icon;
use crate::images::img;
use crate::scroll::Tracked;
use crate::text::txt;
use crate::theme::*;
use crate::widgets::gs_kit::{self, Input};
use crate::widgets::{button, virtual_rows};
use clutchboard_core::assets::AgentInfo;
use clutchboard_core::game_settings::{ActionRow, Bind, GENERAL, KeyOp, humanize, ue_key};
use egui::{Align2, Color32, CursorIcon, Id, PointerButton, Rect, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2};
use std::sync::atomic::{AtomicBool, Ordering};

static CAPTURING: AtomicBool = AtomicBool::new(false);

/// True while a key button waits for input: window shortcuts (mouse back, Alt+arrows) must not act.
pub fn capturing() -> bool {
    CAPTURING.load(Ordering::Relaxed)
}

/// What the editor shows, computed by the page when the data changes.
pub struct KeybindsData<'a> {
    pub has_keybinds: bool,
    pub signed_in: bool,
    /// Agent profiles of the account.
    pub profiles: &'a [String],
    /// Rows of the profile in [`KeybindsState::current`].
    pub rows: &'a [ActionRow],
    /// Catalog actions the profile doesn't have, sorted.
    pub addable: &'a [String],
    pub agents: &'a [AgentInfo],
}

#[derive(Default)]
pub struct KeybindsState {
    profile: Option<String>,
    adding: bool,
    removing: Option<String>,
    custom: String,
    capture: Option<Capture>,
}

struct Capture {
    action: String,
    index: u64,
    /// The pass the button was clicked in: that click isn't the binding.
    since: u64,
    _keys: KeyHook,
}

impl Drop for Capture {
    fn drop(&mut self) {
        CAPTURING.store(false, Ordering::Relaxed);
    }
}

impl KeybindsState {
    /// The shown profile: the chosen one while it exists, else the general one.
    pub fn current<'a>(&'a self, profiles: &[String]) -> &'a str {
        match &self.profile {
            Some(p) if profiles.contains(p) => p,
            _ => GENERAL,
        }
    }
}

/// `KeyboardEvent.code` of a physical key: PC scan code (set 1) and its extended flag.
fn code_of(scan: u8, extended: bool) -> Option<String> {
    const ROWS: [(u8, &str); 4] = [(0x10, "QWERTYUIOP"), (0x1e, "ASDFGHJKL"), (0x2c, "ZXCVBNM"), (0x02, "1234567890")];
    if !extended {
        for (start, keys) in ROWS {
            if let Some(c) = scan.checked_sub(start).and_then(|i| keys.chars().nth(usize::from(i))) {
                return Some(if c.is_ascii_digit() { format!("Digit{c}") } else { format!("Key{c}") });
            }
        }
    }
    if (0x3b..=0x44).contains(&scan) {
        return Some(format!("F{}", scan - 0x3a));
    }
    if (0x64..=0x6e).contains(&scan) {
        return Some(format!("F{}", scan - 0x64 + 13));
    }
    let pick = |plain: &'static str, ext: &'static str| if extended { ext } else { plain };
    let code = match scan {
        0x01 => "Escape",
        0x0c => "Minus",
        0x0d => "Equal",
        0x0e => "Backspace",
        0x0f => "Tab",
        0x1a => "BracketLeft",
        0x1b => "BracketRight",
        0x1c => pick("Enter", "NumpadEnter"),
        0x1d => pick("ControlLeft", "ControlRight"),
        0x27 => "Semicolon",
        0x28 => "Quote",
        0x29 => "Backquote",
        0x2a => "ShiftLeft",
        0x2b => "Backslash",
        0x33 => "Comma",
        0x34 => "Period",
        0x35 => pick("Slash", "NumpadDivide"),
        0x36 => "ShiftRight",
        0x37 => pick("NumpadMultiply", "PrintScreen"),
        0x38 => pick("AltLeft", "AltRight"),
        0x39 => "Space",
        0x3a => "CapsLock",
        0x47 => pick("Numpad7", "Home"),
        0x48 => pick("Numpad8", "ArrowUp"),
        0x49 => pick("Numpad9", "PageUp"),
        0x4a => "NumpadSubtract",
        0x4b => pick("Numpad4", "ArrowLeft"),
        0x4c => "Numpad5",
        0x4d => pick("Numpad6", "ArrowRight"),
        0x4e => "NumpadAdd",
        0x4f => pick("Numpad1", "End"),
        0x50 => pick("Numpad2", "ArrowDown"),
        0x51 => pick("Numpad3", "PageDown"),
        0x52 => pick("Numpad0", "Insert"),
        0x53 => pick("NumpadDecimal", "Delete"),
        0x56 => "IntlBackslash",
        0x57 => "F11",
        0x58 => "F12",
        0x76 => "F24",
        _ => return None,
    };
    Some(code.to_owned())
}

/// Key presses of this thread while a capture runs. egui can't tell the number pad from the digit
/// row, so the scan code is read from the message itself. A thread hook, not a global one.
#[cfg(windows)]
mod hook {
    use std::sync::atomic::{AtomicU32, Ordering};
    use windows_sys::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::WindowsAndMessaging::{CallNextHookEx, HHOOK, MSG, PM_REMOVE, SetWindowsHookExW, UnhookWindowsHookEx, WH_GETMESSAGE, WM_KEYDOWN, WM_SYSKEYDOWN};

    const PRESSED: u32 = 1 << 31;
    static LAST: AtomicU32 = AtomicU32::new(0);

    unsafe extern "system" fn proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if code >= 0 && wparam == PM_REMOVE as WPARAM {
            // SAFETY: for WH_GETMESSAGE `lparam` points at the retrieved message.
            let msg = unsafe { &*(lparam as *const MSG) };
            let bits = msg.lParam as u32;
            // A new press (bit 30 clear), Alt and F10 included.
            if matches!(msg.message, WM_KEYDOWN | WM_SYSKEYDOWN) && bits & 0x4000_0000 == 0 {
                LAST.store(PRESSED | ((bits >> 16) & 0x1ff), Ordering::Relaxed);
            }
        }
        // SAFETY: forwarding the arguments we were given.
        unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) }
    }

    pub struct KeyHook(HHOOK);

    impl KeyHook {
        pub fn install() -> Self {
            LAST.store(0, Ordering::Relaxed);
            // SAFETY: a hook on the calling thread with a procedure of this module.
            Self(unsafe { SetWindowsHookExW(WH_GETMESSAGE, Some(proc), std::ptr::null_mut(), GetCurrentThreadId()) })
        }

        /// `(scan code, extended)` of the last new key press.
        pub fn take(&self) -> Option<(u8, bool)> {
            let v = LAST.swap(0, Ordering::Relaxed);
            (v & PRESSED != 0).then_some(((v & 0xff) as u8, v & 0x100 != 0))
        }
    }

    impl Drop for KeyHook {
        fn drop(&mut self) {
            // SAFETY: the handle came from SetWindowsHookExW on this thread.
            unsafe { UnhookWindowsHookEx(self.0) };
        }
    }
}

#[cfg(not(windows))]
mod hook {
    pub struct KeyHook;
    impl KeyHook {
        pub fn install() -> Self {
            Self
        }
        pub fn take(&self) -> Option<(u8, bool)> {
            None
        }
    }
}

use hook::KeyHook;

/// `None` while waiting; `Some(None)` = cancelled, `Some(Some(key))` = bound.
fn poll_capture(ui: &Ui, keys: &KeyHook) -> Option<Option<String>> {
    if let Some((scan, extended)) = keys.take()
        && let Some(code) = code_of(scan, extended)
    {
        if code == "Escape" {
            return Some(None);
        }
        if let Some(key) = ue_key(&code) {
            return Some(Some(key));
        }
    }
    ui.input(|i| {
        i.events.iter().find_map(|e| match e {
            egui::Event::PointerButton { button, pressed: true, .. } => Some(Some(
                match button {
                    PointerButton::Primary => "LeftMouseButton",
                    PointerButton::Middle => "MiddleMouseButton",
                    PointerButton::Secondary => "RightMouseButton",
                    PointerButton::Extra1 => "ThumbMouseButton",
                    PointerButton::Extra2 => "ThumbMouseButton2",
                }
                .to_owned(),
            )),
            egui::Event::MouseWheel { delta, .. } if delta.y != 0.0 => Some(Some(if delta.y > 0.0 { "MouseScrollUp" } else { "MouseScrollDown" }.to_owned())),
            _ => None,
        })
    })
}

fn agent<'a>(agents: &'a [AgentInfo], name: &str) -> Option<&'a AgentInfo> {
    agents.iter().find(|a| a.developer_name == name || a.display_name == name)
}

impl KeybindsState {
    /// Returns the edits the user asked for.
    pub fn show(&mut self, ui: &mut Ui, data: &KeybindsData) -> Vec<KeyOp> {
        let mut ops = Vec::new();
        if !data.has_keybinds {
            self.capture = None;
            ui.add_space(24.0);
            ui.add(txt(t("gs.keybinds.none")).muted().wrap());
            ui.add_space(24.0);
            return ops;
        }
        let current = self.current(data.profiles).to_owned();
        self.run_capture(ui, &current, &mut ops);
        ui.spacing_mut().item_spacing = Vec2::new(8.0, 12.0);
        if !data.signed_in {
            ui.add(txt(t("gs.keybinds.offlineHint")).xs().muted().wrap());
        }
        self.profile_chips(ui, data, &current);
        self.table(ui, data, &current, &mut ops);
        self.add_row(ui, data, &current, &mut ops);
        ui.add(txt(t("gs.keybinds.catalogHint")).xs().muted().wrap());
        self.dialogs(ui, data, &mut ops);
        ops
    }

    fn run_capture(&mut self, ui: &mut Ui, current: &str, ops: &mut Vec<KeyOp>) {
        let Some(capture) = &self.capture else { return };
        // Nothing else reacts while waiting: keys don't move the focus, clicks land on a shield.
        ui.memory_mut(|m| {
            if let Some(id) = m.focused() {
                m.surrender_focus(id);
            }
        });
        let screen = ui.ctx().content_rect();
        egui::Area::new(Id::unique("gs-capture-shield")).order(egui::Order::Foreground).fixed_pos(screen.min).show(ui.ctx(), |ui| {
            ui.allocate_exact_size(screen.size(), Sense::click_and_drag());
        });
        let fresh = ui.ctx().cumulative_pass_nr() <= capture.since;
        let result = if fresh { None } else { poll_capture(ui, &capture._keys) };
        ui.input_mut(|i| {
            i.events.retain(|e| !matches!(e, egui::Event::Key { .. } | egui::Event::Text(_) | egui::Event::MouseWheel { .. }));
            i.smooth_scroll_delta = Vec2::ZERO;
        });
        if let Some(result) = result {
            if let Some(key) = result {
                ops.push(set(current, &capture.action, capture.index, key));
            }
            self.capture = None;
        }
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
    }

    fn profile_chips(&mut self, ui: &mut Ui, data: &KeybindsData, current: &str) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
            for p in std::iter::once(GENERAL).chain(data.profiles.iter().map(String::as_str)) {
                let info = agent(data.agents, p);
                let label = if p == GENERAL { t("gs.keybinds.general").to_owned() } else { info.map_or_else(|| p.to_owned(), |a| a.display_name.clone()) };
                let text = txt(&label);
                let icon = if info.is_some() { 26.0 } else { 0.0 };
                let main = text.width(ui) + 20.0 + icon;
                let extra = if p == GENERAL { 0.0 } else { 26.0 };
                let (rect, _) = ui.allocate_exact_size(Vec2::new(main + extra + 2.0, 30.0), Sense::hover());
                let chip = Rect::from_min_size(rect.min + Vec2::splat(1.0), Vec2::new(main, 28.0));
                let response = ui.interact(chip, ui.scope_id().with(("chip", p)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, p == current, &label));
                let active = p == current;
                let fill = if active {
                    alpha(PRIMARY, 0.08)
                } else if ui.rect_contains_pointer(rect) {
                    ACCENT
                } else {
                    Color32::TRANSPARENT
                };
                gs_kit::box_at(ui, rect, fill, if active { alpha(PRIMARY, 0.6) } else { BORDER });
                let mut x = chip.left() + 10.0;
                if let Some(a) = info {
                    img(&a.display_icon).square(20.0).rounding(4.0).bare().paint_at(ui, Rect::from_min_size(egui::pos2(x, chip.center().y - 10.0), Vec2::splat(20.0)));
                    x += 26.0;
                }
                text.paint(ui, egui::pos2(x, chip.center().y), Align2::LEFT_CENTER);
                if response.clicked() {
                    self.profile = Some(p.to_owned());
                }
                if p != GENERAL {
                    let close = Rect::from_min_size(egui::pos2(chip.right(), chip.top()), Vec2::new(26.0, 28.0));
                    let r = ui.interact(close, ui.scope_id().with(("remove", p)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, t("gs.keybinds.removeProfile")));
                    Icon::X.paint(ui, close.center(), 14.0, if r.hovered() { LOSS } else { MUTED_FOREGROUND });
                    crate::widgets::tooltip(ui, &r, t("gs.keybinds.removeProfile"), crate::widgets::Side::Top);
                    if r.clicked() {
                        self.removing = Some(p.to_owned());
                    }
                }
            }
            if ui.add(button::ghost(t("gs.keybinds.addProfile")).small().icon(Icon::Plus.plain(16.0))).clicked() {
                self.adding = true;
            }
        });
    }

    fn table(&mut self, ui: &mut Ui, data: &KeybindsData, current: &str, ops: &mut Vec<KeyOp>) {
        let width = ui.available_width();
        let labels: Vec<String> = data.rows.iter().map(|r| humanize(&r.action)).collect();
        let heads = [t("gs.keybinds.action"), t("gs.keybinds.primary"), t("gs.keybinds.secondary")].map(|s| txt(s).xs().medium().muted().uppercase());
        // Browser auto table layout: spare width is shared by each column's widest content.
        let action = labels.iter().map(|l| txt(l.as_str()).width(ui)).fold(heads[0].width(ui), f32::max) + 16.0;
        let key = heads[1].width(ui).max(heads[2].width(ui)).max(112.0 + 18.0) + 8.0;
        let natural = [action, key, key, 32.0];
        let scale = width / natural.iter().sum::<f32>();
        let cols = natural.map(|w| w * scale);
        let x = [0.0, cols[0], cols[0] + cols[1], cols[0] + cols[1] + cols[2]];

        ui.spacing_mut().item_spacing.y = 0.0;
        let (head, _) = ui.allocate_exact_size(Vec2::new(width, 32.0), Sense::hover());
        for (i, text) in heads.into_iter().enumerate() {
            text.paint(ui, head.left_center() + Vec2::new(x[i], 0.0), Align2::LEFT_CENTER);
        }
        let capture = self.capture.as_ref().map(|c| (c.action.clone(), c.index));
        let mut start = None;
        virtual_rows(
            ui,
            data.rows.len(),
            |_| 45.0,
            |ui, i, rect| {
                let row = &data.rows[i];
                if i > 0 {
                    ui.painter().hline(rect.x_range(), rect.top() + 0.5, Stroke::new(1.0, BORDER));
                }
                let center = rect.top() + 23.0;
                let name = Rect::from_min_size(egui::pos2(rect.left(), rect.top()), Vec2::new(cols[0] - 16.0, 45.0));
                txt(labels[i].as_str()).muted().truncate().paint_max(ui, egui::pos2(name.left(), center), Align2::LEFT_CENTER, name.width());
                ui.interact(name, ui.scope_id().with("name"), Sense::hover()).on_hover_text(&row.action);
                for index in 0..2u64 {
                    let bind = &row.binds[index as usize];
                    let waiting = capture.as_ref().is_some_and(|(a, n)| *a == row.action && *n == index);
                    let key = bind.as_ref().map(|b| b.key.as_str()).filter(|k| !k.is_empty() && *k != "None");
                    let left = rect.left() + x[1 + index as usize];
                    let response = key_button(ui, egui::pos2(left, center - 14.0), index, key, waiting);
                    if response.clicked() {
                        start = Some((row.action.clone(), index));
                    }
                    if bind.as_ref().is_some_and(|b| b.key != "None") {
                        let at = Rect::from_min_size(egui::pos2(response.rect.right() + 4.0, center - 7.0), Vec2::splat(14.0));
                        let r = ui.interact(at, ui.scope_id().with(("unbind", index)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, t("gs.keybinds.unbind")));
                        Icon::X.paint(ui, at.center(), 14.0, if r.hovered() { LOSS } else { MUTED_FOREGROUND });
                        crate::widgets::tooltip(ui, &r, t("gs.keybinds.unbind"), crate::widgets::Side::Top);
                        if r.clicked() {
                            ops.push(set(current, &row.action, index, "None".to_owned()));
                        }
                    }
                }
                let at = Rect::from_min_size(egui::pos2(rect.right() - 32.0, center - 16.0), Vec2::splat(32.0));
                let mut child = ui.new_child(UiBuilder::new().max_rect(at).id_salt("reset"));
                if gs_kit::icon_button(&mut child, Icon::RotateCcw, t("gs.settings.reset"), 32.0, MUTED_FOREGROUND, FOREGROUND).clicked() {
                    ops.push(KeyOp::Reset { character: current.to_owned(), action: row.action.clone() });
                }
            },
        );
        ui.spacing_mut().item_spacing.y = 12.0;
        ui.add_space(12.0);
        if let Some((action, index)) = start {
            CAPTURING.store(true, Ordering::Relaxed);
            self.capture = Some(Capture { action, index, since: ui.ctx().cumulative_pass_nr(), _keys: KeyHook::install() });
            ui.ctx().request_repaint();
        }
    }

    fn add_row(&mut self, ui: &mut Ui, data: &KeybindsData, current: &str, ops: &mut Vec<KeyOp>) {
        let row = Vec2::new(ui.available_width(), 32.0);
        ui.allocate_ui_with_layout(row, egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
            if !data.addable.is_empty() {
                let labels: Vec<String> = data.addable.iter().map(|a| humanize(a)).collect();
                let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
                let placeholder = t_args("gs.keybinds.addAction", &[("count", &data.addable.len())]);
                if let Some(i) = gs_kit::add_picker(ui, "action", &placeholder, 256.0, &labels) {
                    ops.push(set(current, &data.addable[i], 0, "None".to_owned()));
                }
            }
            ui.allocate_ui_with_layout(Vec2::new(264.0, 32.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let edit = Input::new(&mut self.custom).hint(t("gs.keybinds.customAction")).label(t("gs.keybinds.customAction")).width(224.0).height(32.0).mono(12.0).show(ui);
                let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                let ready = !self.custom.trim().is_empty();
                let add = ui.add(button::ghost("").small().icon(Icon::Plus.plain(16.0)).disabled(!ready));
                if (add.clicked() || enter) && ready {
                    ops.push(set(current, self.custom.trim(), 0, "None".to_owned()));
                    self.custom.clear();
                }
            });
        });
    }

    fn dialogs(&mut self, ui: &mut Ui, data: &KeybindsData, ops: &mut Vec<KeyOp>) {
        let ctx = ui.ctx().clone();
        if self.adding {
            let mut open = true;
            let mut free: Vec<&AgentInfo> = data.agents.iter().filter(|a| !data.profiles.contains(&a.developer_name) && !data.profiles.contains(&a.display_name)).collect();
            free.sort_by_key(|a| a.display_name.to_lowercase());
            let mut picked = None;
            gs_kit::modal(&ctx, "add-agent", &mut open, 672.0, t("gs.keybinds.addProfile"), Some(t("gs.keybinds.addProfileHint")), |ui| {
                egui::ScrollArea::vertical()
                    .max_height(384.0)
                    .show(ui, |ui| {
                        let width = ui.available_width();
                        let cell = ((width - 3.0 * 6.0) / 4.0).floor();
                        ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                        for row in free.chunks(4) {
                            ui.horizontal(|ui| {
                                for a in row {
                                    let (rect, response) = ui.allocate_exact_size(Vec2::new(cell, 38.0), Sense::click());
                                    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &a.display_name));
                                    gs_kit::box_at(ui, rect, if response.hovered() { ACCENT } else { Color32::TRANSPARENT }, BORDER);
                                    img(&a.display_icon).square(24.0).rounding(4.0).bare().paint_at(ui, Rect::from_min_size(rect.min + Vec2::new(9.0, 7.0), Vec2::splat(24.0)));
                                    txt(&a.display_name).truncate().paint_max(ui, rect.left_center() + Vec2::new(41.0, 0.0), Align2::LEFT_CENTER, cell - 49.0);
                                    if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                                        picked = Some(a.developer_name.clone());
                                    }
                                }
                            });
                        }
                    })
                    .tracked(ui);
            });
            if let Some(name) = picked {
                open = false;
                self.profile = Some(name.clone());
                ops.push(KeyOp::AddProfile { character: name });
            }
            self.adding = open;
        }
        if let Some(removing) = self.removing.clone() {
            let mut open = true;
            let name = agent(data.agents, &removing).map_or(removing.clone(), |a| a.display_name.clone());
            let title = t_args("gs.keybinds.removeTitle", &[("name", &name)]);
            let mut confirmed = false;
            gs_kit::modal(&ctx, "remove-agent", &mut open, 512.0, &title, Some(t("gs.keybinds.removeBody")), |ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.add(button::destructive(t("gs.keybinds.removeProfile"))).clicked() {
                        confirmed = true;
                    }
                    if ui.add(button::outline(t("gs.delete.cancel"))).clicked() {
                        ui.close();
                    }
                });
            });
            if confirmed {
                ops.push(KeyOp::RemoveProfile { character: removing });
                self.profile = None;
            }
            if confirmed || !open {
                self.removing = None;
            }
        }
    }
}

fn set(character: &str, action: &str, index: u64, key: String) -> KeyOp {
    KeyOp::Set { character: character.to_owned(), action: action.to_owned(), index, bind: Bind { key, ..Bind::default() } }
}

/// `h-7 min-w-28 rounded-md border px-2 text-xs font-medium`.
fn key_button(ui: &mut Ui, at: egui::Pos2, index: u64, key: Option<&str>, waiting: bool) -> egui::Response {
    let label = if waiting { t("gs.keybinds.press").to_owned() } else { key.map_or_else(|| "—".to_owned(), humanize) };
    let text = txt(&label).xs().medium();
    let rect = Rect::from_min_size(at, Vec2::new((text.width(ui) + 18.0).max(112.0), 28.0));
    let response = ui.interact(rect, ui.scope_id().with(("key", index)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
    let (mut fill, mut border, mut color) = (Color32::TRANSPARENT, BORDER, if key.is_some() { FOREGROUND } else { MUTED_FOREGROUND });
    if response.hovered() {
        fill = ACCENT;
    }
    if waiting {
        // `animate-pulse`: 2s, down to half.
        let phase = (ui.input(|i| i.time) / 2.0).fract() as f32;
        let pulse = 0.75 + 0.25 * (phase * std::f32::consts::TAU).cos();
        (fill, border, color) = (alpha(PRIMARY, 0.1 * pulse), alpha(PRIMARY, pulse), alpha(PRIMARY, pulse));
    }
    ui.painter().rect(rect, RADIUS, fill, Stroke::new(1.0, border), StrokeKind::Inside);
    text.color(color).paint(ui, rect.center(), Align2::CENTER_CENTER);
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(scan: u8, extended: bool) -> Option<String> {
        ue_key(&code_of(scan, extended)?)
    }

    #[test]
    fn scan_codes_name_the_physical_key() {
        for (scan, extended, want) in [
            (0x11, false, "W"),
            (0x02, false, "One"),
            (0x0b, false, "Zero"),
            (0x2a, false, "LeftShift"),
            (0x36, false, "RightShift"),
            (0x1d, false, "LeftControl"),
            (0x1d, true, "RightControl"),
            (0x38, true, "RightAlt"),
            (0x3a, false, "CapsLock"),
            (0x48, false, "NumPadEight"),
            (0x48, true, "Up"),
            (0x1c, true, "Enter"),
            (0x35, true, "Divide"),
            // Turkish Q: the key right of Ğ/Ü row and the one left of Z keep their position names.
            (0x28, false, "Apostrophe"),
            (0x56, false, "Backslash"),
            (0x3b, false, "F1"),
            (0x58, false, "F12"),
        ] {
            assert_eq!(key(scan, extended).as_deref(), Some(want), "{scan:#x} {extended}");
        }
        assert_eq!(code_of(0x01, false).as_deref(), Some("Escape"));
        assert_eq!(key(0x5b, true), None);
    }

    /// Frame cost of a long, virtualised action list (printed with `--nocapture`).
    #[test]
    fn long_lists_stay_cheap() {
        let ctx = egui::Context::default();
        crate::fonts::install(&ctx);
        let rows: Vec<ActionRow> = (0..2000).map(|i| ActionRow { action: format!("ActivateAbility{i}"), binds: [Some(Bind { key: "Q".into(), ..Bind::default() }), None] }).collect();
        let data = KeybindsData { has_keybinds: true, signed_in: true, profiles: &[], rows: &rows, addable: &[], agents: &[] };
        let mut state = KeybindsState::default();
        let input = || egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(900.0, 800.0))), ..Default::default() };
        let mut frame = || {
            let mut output = ctx.run_ui(input(), |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| state.show(ui, &data));
            });
            let shapes = output.shapes.len();
            let primitives = ctx.tessellate(std::mem::take(&mut output.shapes), 1.0);
            output.textures_delta.clear();
            (shapes, primitives.len())
        };
        frame();
        let started = std::time::Instant::now();
        let mut shapes = 0;
        for _ in 0..60 {
            shapes = frame().0;
        }
        let each = started.elapsed() / 60;
        println!("2000 rows: {each:?} per frame, {shapes} shapes");
        assert!(shapes < 600, "only the visible rows are drawn: {shapes}");
    }
}
