use crate::crosshair;
use crate::riot_local::RiotLocal;
use eframe::egui::{self, Color32, RichText};
use fastframe_ui::Button;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::runtime::Runtime;

const MUTED: Color32 = Color32::from_rgb(149, 158, 174);

enum CloudMessage {
    Loaded(Result<Option<Value>, String>),
    Saved(Result<String, String>),
}

/// Signed-in account's complete cloud settings. Only the current account blob is held in memory.
pub struct CloudSettingsScreen {
    tx: mpsc::Sender<CloudMessage>,
    rx: mpsc::Receiver<CloudMessage>,
    loaded: bool,
    loading: bool,
    saving: bool,
    confirm_save: bool,
    puuid: Option<String>,
    original: Option<Value>,
    editor: String,
    import_code: String,
    import_name: String,
    key_character: String,
    key_action: String,
    key_index: usize,
    key_value: String,
    key_shift: bool,
    key_ctrl: bool,
    key_alt: bool,
    key_cmd: bool,
    key_loaded_slot: Option<(String, String, usize)>,
    key_profile_name: String,
    crosshair_layer: usize,
    preset_name: String,
    error: Option<String>,
    message: Option<String>,
}

impl Default for CloudSettingsScreen {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            tx,
            rx,
            loaded: false,
            loading: false,
            saving: false,
            confirm_save: false,
            puuid: None,
            original: None,
            editor: String::new(),
            import_code: String::new(),
            import_name: "Imported crosshair".into(),
            key_character: "None".into(),
            key_action: String::new(),
            key_index: 0,
            key_value: String::new(),
            key_shift: false,
            key_ctrl: false,
            key_alt: false,
            key_cmd: false,
            key_loaded_slot: None,
            key_profile_name: String::new(),
            crosshair_layer: 0,
            preset_name: String::new(),
            error: None,
            message: None,
        }
    }
}

impl CloudSettingsScreen {
    pub fn clear(&mut self) {
        self.loaded = false;
        self.loading = false;
        self.saving = false;
        self.confirm_save = false;
        self.puuid = None;
        self.original = None;
        self.editor.clear();
        self.import_code.clear();
        self.import_name = "Imported crosshair".into();
        self.key_character = "None".into();
        self.key_action.clear();
        self.key_value.clear();
        self.key_loaded_slot = None;
        self.error = None;
        self.message = None;
    }

    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        riot: Arc<RiotLocal>,
        runtime: Arc<Runtime>,
        app_data_dir: &Path,
    ) {
        self.poll();
        if !self.loaded && !self.loading {
            self.fetch(riot.clone(), runtime.clone());
        }
        ui.add_space(28.0);
        ui.separator();
        ui.add_space(14.0);
        ui.heading("Cloud settings · Crosshair & keybinds");
        ui.label(
            RichText::new("Edits apply to the Riot Client account currently signed in.")
                .color(MUTED),
        );
        if ui
            .add_enabled(
                !self.loading && !self.saving,
                Button::new("Refresh cloud settings"),
            )
            .clicked()
        {
            self.loaded = false;
            self.error = None;
            self.fetch(riot.clone(), runtime.clone());
        }
        if self.loading {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Reading Riot cloud settings…");
            });
        }
        if let Some(error) = &self.error {
            ui.colored_label(Color32::from_rgb(243, 102, 117), error);
        }
        if let Some(message) = &self.message {
            ui.colored_label(Color32::from_rgb(111, 206, 151), message);
        }
        if self.puuid.is_none() {
            ui.label("Sign in to the Riot Client to view cloud settings.");
            return;
        }

        ui.label(
            RichText::new(format!(
                "Account {}",
                self.puuid.as_deref().unwrap_or_default()
            ))
            .small()
            .color(MUTED),
        );
        ui.add(
            egui::TextEdit::multiline(&mut self.editor)
                .font(egui::TextStyle::Monospace)
                .desired_rows(16)
                .desired_width(f32::INFINITY)
                .interactive(!self.saving),
        );
        let current_code = serde_json::from_str::<Value>(&self.editor)
            .ok()
            .and_then(|settings| crosshair::encode_current(&settings));
        ui.horizontal(|ui| {
            ui.label(RichText::new("Current crosshair share code").strong());
            if let Some(code) = &current_code {
                if ui.small_button("Copy code").clicked() {
                    ui.ctx().copy_text(code.clone());
                    self.message = Some("Crosshair code copied.".into());
                }
            }
        });
        if let Some(code) = current_code {
            let mut code_text = code;
            ui.add(
                egui::TextEdit::singleline(&mut code_text)
                    .desired_width(f32::INFINITY)
                    .interactive(false),
            );
        } else {
            ui.label(
                RichText::new(
                    "No readable crosshair profile is present in this cloud settings blob.",
                )
                .small()
                .color(MUTED),
            );
        }
        self.show_crosshair_editor(ui);
        ui.horizontal(|ui| {
            ui.add_sized([190.0, 30.0], egui::TextEdit::singleline(&mut self.import_name).hint_text("Imported profile name"));
            ui.add_sized([ui.available_width() - 112.0, 30.0], egui::TextEdit::singleline(&mut self.import_code).hint_text("Paste a Valorant crosshair share code"));
            if ui.add_enabled(!self.import_code.trim().is_empty() && !self.saving, Button::new("Import code")).clicked() {
                match serde_json::from_str::<Value>(&self.editor) {
                    Ok(mut settings) => match crosshair::import_profile(&mut settings, &self.import_name, &self.import_code) {
                        Ok(()) => {
                            self.editor = serde_json::to_string_pretty(&settings).unwrap_or_default();
                            self.import_code.clear();
                            self.error = None;
                            self.message = Some("Crosshair imported into the current cloud JSON. Review it, then confirm Apply cloud JSON to save.".into());
                        }
                        Err(error) => self.error = Some(error),
                    },
                    Err(error) => self.error = Some(format!("Invalid cloud JSON: {error}")),
                }
            }
        });
        self.show_keybind_editor(ui);
        ui.horizontal(|ui| {
            if ui
                .add_enabled(!self.saving, Button::primary("Apply cloud JSON"))
                .clicked()
            {
                self.confirm_save = true;
            }
            ui.label(
                RichText::new("The current cloud blob is backed up before writing.")
                    .small()
                    .color(MUTED),
            );
        });
        if self.confirm_save {
            ui.horizontal(|ui| {
                ui.colored_label(
                    Color32::from_rgb(255, 196, 90),
                    "This replaces the signed-in account's full cloud settings.",
                );
                if ui
                    .add_enabled(!self.saving, Button::primary("Confirm write"))
                    .clicked()
                {
                    self.save(riot.clone(), runtime.clone(), app_data_dir.to_path_buf());
                }
                if ui
                    .add_enabled(!self.saving, Button::new("Cancel"))
                    .clicked()
                {
                    self.confirm_save = false;
                }
            });
        }
        if self.saving {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Saving cloud settings…");
            });
        }

        ui.add_space(14.0);
        ui.label(RichText::new("Presets").strong());
        ui.horizontal(|ui| {
            ui.add_sized(
                [210.0, 30.0],
                egui::TextEdit::singleline(&mut self.preset_name).hint_text("Preset name"),
            );
            if ui
                .add_enabled(
                    !self.preset_name.trim().is_empty(),
                    Button::new("Save current JSON"),
                )
                .clicked()
            {
                match save_preset(app_data_dir, &self.preset_name, &self.editor) {
                    Ok(path) => self.message = Some(format!("Preset saved: {}", path.display())),
                    Err(error) => self.error = Some(error),
                }
            }
        });
        let presets = list_presets(app_data_dir);
        for (name, path) in presets {
            ui.horizontal(|ui| {
                ui.label(name);
                if ui.small_button("Load into editor").clicked() {
                    match std::fs::read_to_string(&path) {
                        Ok(contents) => {
                            self.editor = contents;
                            self.message = Some("Preset loaded into editor. Review and apply to Riot Cloud when ready.".into());
                            self.error = None;
                        }
                        Err(error) => self.error = Some(error.to_string()),
                    }
                }
            });
        }
    }

    fn show_keybind_editor(&mut self, ui: &mut egui::Ui) {
        let parsed = serde_json::from_str::<Value>(&self.editor).unwrap_or(Value::Null);
        let mut characters = vec!["None".to_owned()];
        if let Some(profiles) = parsed["settingsProfiles"].as_array() {
            for profile in profiles.iter().filter_map(Value::as_str) {
                if !characters.iter().any(|existing| existing == profile) {
                    characters.push(profile.to_owned());
                }
            }
        }
        let mut actions = parsed["actionMappings"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|bind| bind["characterName"].as_str().unwrap_or("None") == self.key_character)
            .filter_map(|bind| bind["name"].as_str().map(str::to_owned))
            .collect::<Vec<_>>();
        actions.sort();
        actions.dedup();
        ui.separator();
        ui.label(RichText::new("Keybind editor").strong());
        let previous_character = self.key_character.clone();
        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt("native-keybind-character")
                .selected_text(if self.key_character == "None" {
                    "General"
                } else {
                    &self.key_character
                })
                .show_ui(ui, |ui| {
                    for character in &characters {
                        ui.selectable_value(
                            &mut self.key_character,
                            character.clone(),
                            if character == "None" {
                                "General"
                            } else {
                                character
                            },
                        );
                    }
                });
            egui::ComboBox::from_id_salt("native-keybind-action")
                .selected_text(if self.key_action.is_empty() {
                    "Choose action"
                } else {
                    &self.key_action
                })
                .show_ui(ui, |ui| {
                    for action in &actions {
                        ui.selectable_value(&mut self.key_action, action.clone(), action);
                    }
                });
            ui.selectable_value(&mut self.key_index, 0, "Bind 1");
            ui.selectable_value(&mut self.key_index, 1, "Bind 2");
        });
        if previous_character != self.key_character {
            self.key_action.clear();
        }
        ui.horizontal(|ui| {
            ui.add_sized(
                [210.0, 28.0],
                egui::TextEdit::singleline(&mut self.key_profile_name)
                    .hint_text("Agent profile name"),
            );
            if ui
                .add_enabled(
                    !self.key_profile_name.trim().is_empty() && !self.saving,
                    Button::new("Add profile"),
                )
                .clicked()
            {
                match Self::add_keybind_profile(&self.editor, self.key_profile_name.trim()) {
                    Ok(next) => {
                        self.editor = serde_json::to_string_pretty(&next).unwrap_or_default();
                        self.key_profile_name.clear();
                        self.key_loaded_slot = None;
                        self.message = Some("Agent profile created from general binds. Review and confirm the cloud write to save.".into());
                    }
                    Err(error) => self.error = Some(error),
                }
            }
            if self.key_character != "None"
                && ui
                    .add_enabled(!self.saving, Button::new("Remove selected profile"))
                    .clicked()
            {
                match Self::remove_keybind_profile(&self.editor, &self.key_character) {
                    Ok(next) => {
                        self.editor = serde_json::to_string_pretty(&next).unwrap_or_default();
                        self.key_character = "None".into();
                        self.key_action.clear();
                        self.key_loaded_slot = None;
                        self.message = Some("Agent profile removed from the editor. Review and confirm the cloud write to save.".into());
                    }
                    Err(error) => self.error = Some(error),
                }
            }
        });
        let slot = (
            self.key_character.clone(),
            self.key_action.clone(),
            self.key_index,
        );
        let slot_changed = self.key_loaded_slot.as_ref() != Some(&slot);
        if slot_changed {
            self.key_value.clear();
            self.key_shift = false;
            self.key_ctrl = false;
            self.key_alt = false;
            self.key_cmd = false;
            self.key_loaded_slot = Some(slot);
        }
        if slot_changed {
            if let Some(bind) = parsed["actionMappings"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|bind| {
                    bind["characterName"].as_str().unwrap_or("None") == self.key_character
                        && bind["name"].as_str() == Some(self.key_action.as_str())
                        && bind["bindIndex"].as_u64().unwrap_or(0) as usize == self.key_index
                })
            {
                self.key_value = bind["key"].as_str().unwrap_or_default().to_owned();
                self.key_shift = bind["shift"].as_bool().unwrap_or(false);
                self.key_ctrl = bind["ctrl"].as_bool().unwrap_or(false);
                self.key_alt = bind["alt"].as_bool().unwrap_or(false);
                self.key_cmd = bind["cmd"].as_bool().unwrap_or(false);
            }
        }
        ui.horizontal(|ui| {
            ui.add_sized([220.0, 30.0], egui::TextEdit::singleline(&mut self.key_value).hint_text("Unreal key name, e.g. E or LeftShift"));
            ui.checkbox(&mut self.key_shift, "Shift");
            ui.checkbox(&mut self.key_ctrl, "Ctrl");
            ui.checkbox(&mut self.key_alt, "Alt");
            ui.checkbox(&mut self.key_cmd, "Cmd");
            if ui.add_enabled(!self.key_action.is_empty() && !self.saving, Button::new("Set bind")).clicked() {
                let editor = serde_json::from_str::<Value>(&self.editor).unwrap_or_else(|_| json!({}));
                let mut maps = editor["actionMappings"].as_array().cloned().unwrap_or_default();
                maps.retain(|bind| !(bind["characterName"].as_str().unwrap_or("None") == self.key_character
                    && bind["name"].as_str() == Some(self.key_action.as_str())
                    && bind["bindIndex"].as_u64().unwrap_or(0) as usize == self.key_index));
                maps.push(json!({
                    "name": self.key_action,
                    "characterName": self.key_character,
                    "bindIndex": self.key_index,
                    "key": if self.key_value.trim().is_empty() { "None" } else { self.key_value.trim() },
                    "shift": self.key_shift, "ctrl": self.key_ctrl, "alt": self.key_alt, "cmd": self.key_cmd,
                    "tapHoldType": "None"
                }));
                let mut next = editor;
                next["actionMappings"] = Value::Array(maps);
                self.editor = serde_json::to_string_pretty(&next).unwrap_or_default();
                self.message = Some("Keybind updated in the editor. Review and confirm the cloud write to save.".into());
            }
        });
    }

    fn add_keybind_profile(editor: &str, character: &str) -> Result<Value, String> {
        let mut settings = serde_json::from_str::<Value>(editor)
            .map_err(|error| format!("Invalid cloud JSON: {error}"))?;
        let character = character.trim();
        if character.is_empty() || character == "None" {
            return Err("Enter a valid agent profile name.".into());
        }
        let profiles = settings["settingsProfiles"].as_array_mut();
        if profiles
            .as_ref()
            .is_some_and(|items| items.iter().any(|item| item.as_str() == Some(character)))
        {
            return Err("That agent profile already exists.".into());
        }
        let profiles = settings
            .as_object_mut()
            .ok_or_else(|| "Cloud settings must be a JSON object.".to_owned())?
            .entry("settingsProfiles")
            .or_insert_with(|| json!([]))
            .as_array_mut()
            .ok_or_else(|| "settingsProfiles must be an array.".to_owned())?;
        profiles.push(json!(character));
        let maps = settings
            .as_object_mut()
            .ok_or_else(|| "Cloud settings must be a JSON object.".to_owned())?
            .entry("actionMappings")
            .or_insert_with(|| json!([]))
            .as_array_mut()
            .ok_or_else(|| "actionMappings must be an array.".to_owned())?;
        let general = maps
            .iter()
            .filter(|bind| bind["characterName"].as_str().unwrap_or("None") == "None")
            .cloned()
            .collect::<Vec<_>>();
        for mut bind in general {
            bind["characterName"] = json!(character);
            maps.push(bind);
        }
        let profile_data = settings
            .as_object_mut()
            .ok_or_else(|| "Cloud settings must be a JSON object.".to_owned())?
            .entry("settingsProfileData")
            .or_insert_with(|| json!([]))
            .as_array_mut()
            .ok_or_else(|| "settingsProfileData must be an array.".to_owned())?;
        if !profile_data
            .iter()
            .any(|entry| entry["profileName"].as_str() == Some("None"))
        {
            profile_data.insert(0, json!({"presetIndex": 0, "profileName": "None"}));
        }
        profile_data.push(json!({"presetIndex": -1, "profileName": character}));
        Ok(settings)
    }

    fn remove_keybind_profile(editor: &str, character: &str) -> Result<Value, String> {
        let mut settings = serde_json::from_str::<Value>(editor)
            .map_err(|error| format!("Invalid cloud JSON: {error}"))?;
        if character == "None" || character.is_empty() {
            return Err("The general keybind profile cannot be removed.".into());
        }
        if let Some(profiles) = settings["settingsProfiles"].as_array_mut() {
            profiles.retain(|item| item.as_str() != Some(character));
        }
        if let Some(profile_data) = settings["settingsProfileData"].as_array_mut() {
            profile_data.retain(|entry| entry["profileName"].as_str() != Some(character));
        }
        if let Some(maps) = settings["actionMappings"].as_array_mut() {
            maps.retain(|bind| bind["characterName"].as_str().unwrap_or("None") != character);
        }
        Ok(settings)
    }

    fn show_crosshair_editor(&mut self, ui: &mut egui::Ui) {
        let Ok(mut settings) = serde_json::from_str::<Value>(&self.editor) else {
            return;
        };
        let Some(mut profile) = crosshair::current_profile(&settings) else {
            return;
        };
        ui.separator();
        ui.label(RichText::new("Crosshair editor").strong());
        let mut changed = false;
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.crosshair_layer, 0, "Primary");
            ui.selectable_value(&mut self.crosshair_layer, 1, "ADS");
            ui.selectable_value(&mut self.crosshair_layer, 2, "Sniper");
            if self.crosshair_layer == 1 {
                let mut linked = profile["bUsePrimaryCrosshairForADS"] == true;
                if ui
                    .checkbox(&mut linked, "Use primary settings for ADS")
                    .changed()
                {
                    profile["bUsePrimaryCrosshairForADS"] = json!(linked);
                    if linked {
                        profile["aDS"] = profile["primary"].clone();
                    }
                    changed = true;
                }
            }
        });
        if self.crosshair_layer == 1 && profile["bUsePrimaryCrosshairForADS"] == true {
            ui.label("ADS is linked to primary. Turn off the link to edit it separately.");
        }
        let layer_name = match self.crosshair_layer {
            1 => "aDS",
            2 => "sniper",
            _ => "primary",
        };
        if self.crosshair_layer == 2 {
            let colors = [
                ("White", [255, 255, 255]),
                ("Green", [0, 255, 0]),
                ("Yellow", [255, 255, 0]),
                ("Cyan", [0, 255, 255]),
                ("Magenta", [255, 0, 255]),
                ("Red", [255, 0, 0]),
            ];
            let mut dot = profile["sniper"]["bDisplayCenterDot"]
                .as_bool()
                .unwrap_or(false);
            let mut size = profile["sniper"]["centerDotSize"].as_f64().unwrap_or(1.0) as f32;
            let mut opacity = profile["sniper"]["centerDotOpacity"]
                .as_f64()
                .unwrap_or(0.75) as f32;
            let mut color_index = colors
                .iter()
                .position(|(_, rgb)| {
                    *rgb == [
                        profile["sniper"]["centerDotColor"]["r"]
                            .as_u64()
                            .unwrap_or(255) as u8,
                        profile["sniper"]["centerDotColor"]["g"]
                            .as_u64()
                            .unwrap_or(255) as u8,
                        profile["sniper"]["centerDotColor"]["b"]
                            .as_u64()
                            .unwrap_or(255) as u8,
                    ]
                })
                .unwrap_or(0);
            let initial_rgb = [
                profile["sniper"]["centerDotColor"]["r"]
                    .as_u64()
                    .unwrap_or(255) as u8,
                profile["sniper"]["centerDotColor"]["g"]
                    .as_u64()
                    .unwrap_or(255) as u8,
                profile["sniper"]["centerDotColor"]["b"]
                    .as_u64()
                    .unwrap_or(255) as u8,
            ];
            changed |= colors[color_index].1 != initial_rgb;
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt("native-sniper-crosshair-color")
                    .selected_text(colors[color_index].0)
                    .show_ui(ui, |ui| {
                        for (index, (name, _)) in colors.iter().enumerate() {
                            ui.selectable_value(&mut color_index, index, *name);
                        }
                    });
                if ui.checkbox(&mut dot, "Sniper dot").changed() {
                    profile["sniper"]["bDisplayCenterDot"] = json!(dot);
                    changed = true;
                }
            });
            ui.horizontal(|ui| {
                ui.label("Dot size");
                changed |= ui.add(egui::Slider::new(&mut size, 1.0..=10.0)).changed();
                ui.label("Opacity");
                changed |= ui.add(egui::Slider::new(&mut opacity, 0.0..=1.0)).changed();
            });
            if changed {
                let rgb = colors[color_index].1;
                profile["sniper"]["bUseCustomCenterDotColor"] = json!(false);
                profile["sniper"]["centerDotColor"] =
                    json!({"r": rgb[0], "g": rgb[1], "b": rgb[2], "a": 255});
                profile["sniper"]["centerDotSize"] = json!(size);
                profile["sniper"]["centerDotOpacity"] = json!(opacity);
                let (rect, _) =
                    ui.allocate_exact_size(egui::vec2(190.0, 100.0), egui::Sense::hover());
                ui.painter()
                    .rect_filled(rect, 4.0, Color32::from_rgb(16, 19, 25));
                if dot {
                    ui.painter().circle_filled(
                        rect.center(),
                        size.clamp(1.0, 10.0),
                        Color32::from_rgb(rgb[0], rgb[1], rgb[2]).gamma_multiply(opacity),
                    );
                }
                if crosshair::set_current_profile(&mut settings, profile).is_ok() {
                    self.editor = serde_json::to_string_pretty(&settings).unwrap_or_default();
                    self.message = Some(
                        "Crosshair draft updated. Review and confirm the cloud write to save."
                            .into(),
                    );
                }
            } else {
                let (rect, _) =
                    ui.allocate_exact_size(egui::vec2(190.0, 100.0), egui::Sense::hover());
                ui.painter()
                    .rect_filled(rect, 4.0, Color32::from_rgb(16, 19, 25));
                if dot {
                    let color = profile["sniper"]["centerDotColor"].clone();
                    ui.painter().circle_filled(
                        rect.center(),
                        size.clamp(1.0, 10.0),
                        Color32::from_rgb(
                            color["r"].as_u64().unwrap_or(255) as u8,
                            color["g"].as_u64().unwrap_or(255) as u8,
                            color["b"].as_u64().unwrap_or(255) as u8,
                        )
                        .gamma_multiply(opacity),
                    );
                }
            }
            return;
        }
        let colors = [
            ("White", [255, 255, 255]),
            ("Green", [0, 255, 0]),
            ("Yellow green", [127, 255, 0]),
            ("Yellow", [255, 255, 0]),
            ("Cyan", [0, 255, 255]),
            ("Magenta", [255, 0, 255]),
            ("Red", [255, 0, 0]),
        ];
        let mut center_dot = profile[layer_name]["bDisplayCenterDot"]
            .as_bool()
            .unwrap_or(false);
        let mut outline = profile[layer_name]["bHasOutline"]
            .as_bool()
            .unwrap_or(false);
        let mut color_index = profile[layer_name]["color"]["r"]
            .as_u64()
            .zip(profile[layer_name]["color"]["g"].as_u64())
            .zip(profile[layer_name]["color"]["b"].as_u64())
            .and_then(|((r, g), b)| {
                colors
                    .iter()
                    .position(|(_, rgb)| *rgb == [r as u8, g as u8, b as u8])
            })
            .unwrap_or(0);
        let layer_editable = layer_name != "aDS" || profile["bUsePrimaryCrosshairForADS"] != true;
        ui.horizontal(|ui| {
            ui.add_enabled_ui(layer_editable, |ui| {
                egui::ComboBox::from_id_salt("native-crosshair-color")
                    .selected_text(colors[color_index].0)
                    .show_ui(ui, |ui| {
                        for (index, (name, _)) in colors.iter().enumerate() {
                            ui.selectable_value(&mut color_index, index, *name);
                        }
                    });
            });
            if ui
                .add_enabled(
                    layer_editable,
                    egui::Checkbox::new(&mut center_dot, "Center dot"),
                )
                .changed()
            {
                profile[layer_name]["bDisplayCenterDot"] = json!(center_dot);
                changed = true;
            }
            if ui
                .add_enabled(layer_editable, egui::Checkbox::new(&mut outline, "Outline"))
                .changed()
            {
                profile[layer_name]["bHasOutline"] = json!(outline);
                changed = true;
            }
        });
        if layer_editable
            && colors[color_index].1
                != [
                    profile[layer_name]["color"]["r"].as_u64().unwrap_or(255) as u8,
                    profile[layer_name]["color"]["g"].as_u64().unwrap_or(255) as u8,
                    profile[layer_name]["color"]["b"].as_u64().unwrap_or(255) as u8,
                ]
        {
            profile[layer_name]["bUseCustomColor"] = json!(false);
            profile[layer_name]["color"] = json!({"r": colors[color_index].1[0], "g": colors[color_index].1[1], "b": colors[color_index].1[2], "a": 255});
            changed = true;
        }
        for (label, path, min, max) in [
            (
                "Inner length",
                format!("/{layer_name}/innerLines/lineLength"),
                0.0,
                20.0,
            ),
            (
                "Thickness",
                format!("/{layer_name}/innerLines/lineThickness"),
                1.0,
                10.0,
            ),
            (
                "Gap",
                format!("/{layer_name}/innerLines/lineOffset"),
                0.0,
                20.0,
            ),
            (
                "Opacity",
                format!("/{layer_name}/innerLines/opacity"),
                0.0,
                1.0,
            ),
        ] {
            let Some(value) = profile.pointer(&path).and_then(Value::as_f64) else {
                continue;
            };
            let mut next = value as f32;
            ui.horizontal(|ui| {
                ui.label(label);
                if ui
                    .add_enabled(
                        layer_editable,
                        egui::Slider::new(&mut next, min as f32..=max as f32),
                    )
                    .changed()
                {
                    let mut pointer = &mut profile;
                    let parts = path.trim_start_matches('/').split('/').collect::<Vec<_>>();
                    for key in &parts[..parts.len() - 1] {
                        pointer = &mut pointer[*key];
                    }
                    pointer[parts[parts.len() - 1]] = json!(next);
                    if path.ends_with("lineLength") {
                        profile[layer_name]["innerLines"]["lineLengthVertical"] = json!(next);
                    }
                    changed = true;
                }
            });
        }
        ui.horizontal(|ui| {
            ui.label("Live preview");
            let (rect, _) = ui.allocate_exact_size(egui::vec2(190.0, 100.0), egui::Sense::hover());
            let painter = ui.painter_at(rect);
            let rgb = &profile[layer_name]["colorCustom"];
            let preset = &profile[layer_name]["color"];
            let color_value = if profile[layer_name]["bUseCustomColor"] == true {
                &rgb
            } else {
                &preset
            };
            let tint = egui::Color32::from_rgb(
                color_value["r"].as_u64().unwrap_or(255) as u8,
                color_value["g"].as_u64().unwrap_or(255) as u8,
                color_value["b"].as_u64().unwrap_or(255) as u8,
            );
            painter.rect_filled(rect, 4.0, Color32::from_rgb(16, 19, 25));
            let center = rect.center();
            let half = (profile[layer_name]["innerLines"]["lineLength"]
                .as_f64()
                .unwrap_or(6.0) as f32
                * 2.0)
                .clamp(2.0, 30.0);
            let gap = (profile[layer_name]["innerLines"]["lineOffset"]
                .as_f64()
                .unwrap_or(3.0) as f32
                * 1.5)
                .clamp(0.0, 30.0);
            let width = profile[layer_name]["innerLines"]["lineThickness"]
                .as_f64()
                .unwrap_or(2.0) as f32;
            let opacity = profile[layer_name]["innerLines"]["opacity"]
                .as_f64()
                .unwrap_or(1.0)
                .clamp(0.0, 1.0);
            let tint = tint.gamma_multiply(opacity as f32);
            let stroke = egui::Stroke::new(width.max(1.0), tint);
            painter.line_segment(
                [
                    egui::pos2(center.x - gap - half, center.y),
                    egui::pos2(center.x - gap, center.y),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    egui::pos2(center.x + gap, center.y),
                    egui::pos2(center.x + gap + half, center.y),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    egui::pos2(center.x, center.y - gap - half),
                    egui::pos2(center.x, center.y - gap),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    egui::pos2(center.x, center.y + gap),
                    egui::pos2(center.x, center.y + gap + half),
                ],
                stroke,
            );
            if profile[layer_name]["bDisplayCenterDot"] == true {
                painter.circle_filled(center, 2.0, tint);
            }
        });
        if changed {
            if crosshair::set_current_profile(&mut settings, profile).is_ok() {
                self.editor = serde_json::to_string_pretty(&settings).unwrap_or_default();
                self.message = Some(
                    "Crosshair draft updated. Review and confirm the cloud write to save.".into(),
                );
            }
        }
    }

    fn fetch(&mut self, riot: Arc<RiotLocal>, runtime: Arc<Runtime>) {
        self.loading = true;
        let tx = self.tx.clone();
        thread::spawn(move || {
            let result = runtime
                .block_on(riot.settings_get())
                .map_err(|error| error.to_string());
            let _ = tx.send(CloudMessage::Loaded(result));
        });
    }

    fn save(&mut self, riot: Arc<RiotLocal>, runtime: Arc<Runtime>, root: PathBuf) {
        let Some(puuid) = self.puuid.clone() else {
            return;
        };
        let parsed = match serde_json::from_str::<Value>(&self.editor) {
            Ok(value) if value.is_object() => value,
            Ok(_) => {
                self.error = Some("Cloud settings must be a JSON object.".into());
                return;
            }
            Err(error) => {
                self.error = Some(format!("Invalid JSON: {error}"));
                return;
            }
        };
        let original = self.original.clone().unwrap_or(Value::Null);
        self.confirm_save = false;
        self.saving = true;
        self.error = None;
        let tx = self.tx.clone();
        thread::spawn(move || {
            let result = (|| {
                save_backup(&root, &puuid, &original)?;
                runtime
                    .block_on(riot.settings_put(&puuid, &parsed))
                    .map_err(|error| error.to_string())?;
                Ok(format!(
                    "Cloud settings saved. Backup created under {}.",
                    root.join("game-settings/cloud-backups").display()
                ))
            })();
            let _ = tx.send(CloudMessage::Saved(result));
        });
    }

    fn poll(&mut self) {
        while let Ok(message) = self.rx.try_recv() {
            match message {
                CloudMessage::Loaded(result) => {
                    self.loading = false;
                    self.loaded = true;
                    match result {
                        Ok(Some(value)) => {
                            self.puuid = value["puuid"].as_str().map(str::to_owned);
                            self.original = Some(value["settings"].clone());
                            self.editor = serde_json::to_string_pretty(&value["settings"])
                                .unwrap_or_default();
                            self.error = None;
                        }
                        Ok(None) => {
                            self.puuid = None;
                            self.error = None;
                        }
                        Err(error) => self.error = Some(error),
                    }
                }
                CloudMessage::Saved(result) => {
                    self.saving = false;
                    match result {
                        Ok(message) => self.message = Some(message),
                        Err(error) => self.error = Some(error),
                    }
                }
            }
        }
    }
}

fn preset_dir(root: &Path) -> PathBuf {
    root.join("game-settings").join("cloud-presets")
}

fn save_preset(root: &Path, name: &str, value: &str) -> Result<PathBuf, String> {
    let parsed =
        serde_json::from_str::<Value>(value).map_err(|error| format!("Invalid JSON: {error}"))?;
    if !parsed.is_object() {
        return Err("Cloud preset must be a JSON object.".into());
    }
    let safe: String = name
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || " -_".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect();
    let safe = safe.trim().replace(' ', "_");
    if safe.is_empty() {
        return Err("Enter a preset name.".into());
    }
    let dir = preset_dir(root);
    std::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    let path = dir.join(format!("{safe}.json"));
    atomic_write(&path, value.as_bytes())?;
    Ok(path)
}

fn list_presets(root: &Path) -> Vec<(String, PathBuf)> {
    let mut presets = std::fs::read_dir(preset_dir(root))
        .ok()
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .path()
                .extension()
                .is_some_and(|extension| extension == "json")
        })
        .map(|entry| {
            (
                entry
                    .file_name()
                    .to_string_lossy()
                    .trim_end_matches(".json")
                    .replace('_', " "),
                entry.path(),
            )
        })
        .collect::<Vec<_>>();
    presets.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
    presets
}

fn save_backup(root: &Path, puuid: &str, value: &Value) -> Result<(), String> {
    let dir = root.join("game-settings").join("cloud-backups");
    std::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| error.to_string())?
        .as_secs();
    let path = dir.join(format!("{puuid}-{stamp}.json"));
    let contents = serde_json::to_vec_pretty(value).map_err(|error| error.to_string())?;
    atomic_write(&path, &contents)?;
    let mut backups = std::fs::read_dir(&dir)
        .map_err(|error| error.to_string())?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|candidate| {
            candidate
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| {
                    name.starts_with(&format!("{puuid}-")) && name.ends_with(".json")
                })
        })
        .collect::<Vec<_>>();
    backups.sort();
    let excess = backups.len().saturating_sub(10);
    for old in backups.into_iter().take(excess) {
        let _ = std::fs::remove_file(old);
    }
    Ok(())
}

fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let temp = path.with_extension("json.tmp");
    std::fs::write(&temp, bytes).map_err(|error| error.to_string())?;
    std::fs::rename(temp, path).map_err(|error| error.to_string())
}
