use crate::henrik::Henrik;
use crate::updater::{UpdateRelease, UpdateService, VerifiedInstaller};
use eframe::egui::{self, RichText};
use fastframe_ui::Button;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc};
use std::thread;
use tokio::runtime::Runtime;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Language {
    English,
    Turkish,
}

impl Language {
    fn from_value(value: Option<&str>) -> Self {
        match value {
            Some("tr") => Self::Turkish,
            _ => Self::English,
        }
    }

    fn value(self) -> &'static str {
        match self {
            Self::English => "en",
            Self::Turkish => "tr",
        }
    }
}

enum ResultMessage {
    KeyStatus(bool),
    KeySaved,
    CacheCleared,
    UpdateChecked(Result<Option<UpdateRelease>, String>),
    UpdateDownloaded(Result<VerifiedInstaller, String>),
    UpdateInstalled(Result<(), String>),
    Error(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsAction {
    None,
    ExitForUpdate,
}

/// Native settings state. Henrik work and cache deletion run off the egui UI thread.
pub struct SettingsScreen {
    language: Language,
    loaded_path: Option<PathBuf>,
    key_input: String,
    key_present: Option<bool>,
    checking_key: bool,
    busy: bool,
    message: Option<(bool, String)>,
    update_release: Option<UpdateRelease>,
    verified_installer: Option<VerifiedInstaller>,
    update_busy: bool,
    startup_check_started: bool,
    update_notice_dismissed: bool,
    update_message: Option<(bool, String)>,
    autostart: bool,
    close_to_tray: bool,
    startup_message: Option<(bool, String)>,
    tx: mpsc::Sender<ResultMessage>,
    rx: mpsc::Receiver<ResultMessage>,
}

impl Default for SettingsScreen {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            language: Language::English,
            loaded_path: None,
            key_input: String::new(),
            key_present: None,
            checking_key: false,
            busy: false,
            message: None,
            update_release: None,
            verified_installer: None,
            update_busy: false,
            startup_check_started: false,
            update_notice_dismissed: false,
            update_message: None,
            autostart: true,
            close_to_tray: true,
            startup_message: None,
            tx,
            rx,
        }
    }
}

impl SettingsScreen {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_turkish(&self) -> bool {
        self.language == Language::Turkish
    }

    /// Starts the signed-feed update check once for this app session. The check runs on a worker
    /// thread and uses the same `UpdateService::check` path as the Settings button.
    pub fn check_updates_on_startup(&mut self, update_cache_dir: &Path) {
        if self.startup_check_started {
            return;
        }
        self.startup_check_started = true;
        self.check_for_update(update_cache_dir.to_path_buf());
    }

    /// Repeats the feed check for a long-running or tray-resident app.
    pub fn refresh_updates(&mut self, update_cache_dir: &Path) {
        self.check_for_update(update_cache_dir.to_path_buf());
    }

    /// Loads the app-wide language before background update notices can appear.
    pub fn initialize(&mut self, app_data_dir: &Path) {
        self.load_preferences(app_data_dir);
    }

    /// Drain background settings/update results even when the Settings page is not open.
    pub fn poll_background(&mut self, ctx: &egui::Context) -> SettingsAction {
        self.poll_results(ctx)
    }

    /// A short status suitable for a shell toast. Call `dismiss_update_notice` after the user
    /// closes it. Full release notes and errors remain in the Settings page.
    pub fn update_notice(&self) -> Option<String> {
        if self.update_notice_dismissed {
            return None;
        }
        let release = self.update_release.as_ref()?;
        let tr = self.language == Language::Turkish;
        Some(if tr {
            format!("ClutchBoard {} sürümü kullanılabilir.", release.version())
        } else {
            format!("ClutchBoard {} is available.", release.version())
        })
    }

    pub fn dismiss_update_notice(&mut self) {
        self.update_notice_dismissed = true;
        self.update_message = None;
    }

    /// Draws settings with the updater cache path chosen by the app shell.
    pub fn show_with_update_cache(
        &mut self,
        ui: &mut egui::Ui,
        henrik: Arc<Henrik>,
        app_data_dir: &Path,
        update_cache_dir: &Path,
    ) -> SettingsAction {
        self.load_preferences(app_data_dir);
        let action = self.poll_results(ui.ctx());
        if self.key_present.is_none() && !self.checking_key {
            self.check_key(henrik.clone());
        }

        let tr = self.language == Language::Turkish;
        ui.heading(if tr { "Ayarlar" } else { "Settings" });
        ui.add_space(8.0);

        ui.label(RichText::new(if tr { "Dil" } else { "Language" }).strong());
        ui.horizontal(|ui| {
            let english =
                ui.add(Button::new("English").selected(self.language == Language::English));
            let turkish =
                ui.add(Button::new("Türkçe").selected(self.language == Language::Turkish));
            if english.clicked() {
                self.set_language(Language::English, app_data_dir);
            }
            if turkish.clicked() {
                self.set_language(Language::Turkish, app_data_dir);
            }
        });

        ui.add_space(12.0);
        let mut autostart = self.autostart;
        if ui
            .checkbox(
                &mut autostart,
                if tr {
                    "Windows açıldığında ClutchBoard'ı başlat"
                } else {
                    "Start ClutchBoard when Windows starts"
                },
            )
            .changed()
        {
            match crate::startup::set_enabled(app_data_dir, autostart) {
                Ok(()) => {
                    self.autostart = autostart;
                    self.startup_message = Some((
                        true,
                        if tr {
                            "Başlangıç tercihi kaydedildi."
                        } else {
                            "Startup preference saved."
                        }
                        .into(),
                    ));
                }
                Err(error) => self.startup_message = Some((false, error)),
            }
        }
        if let Some((ok, message)) = &self.startup_message {
            ui.colored_label(
                if *ok {
                    egui::Color32::from_rgb(112, 205, 154)
                } else {
                    egui::Color32::from_rgb(255, 112, 124)
                },
                message,
            );
        }
        let mut close_to_tray = self.close_to_tray;
        if ui
            .checkbox(
                &mut close_to_tray,
                if tr {
                    "X ile kapatınca tepsiye küçült"
                } else {
                    "Minimize to tray when closing with X"
                },
            )
            .changed()
        {
            match crate::startup::set_close_to_tray(app_data_dir, close_to_tray) {
                Ok(()) => {
                    self.close_to_tray = close_to_tray;
                    self.startup_message = Some((
                        true,
                        if tr {
                            "Tepsi tercihi kaydedildi."
                        } else {
                            "Tray preference saved."
                        }
                        .into(),
                    ));
                }
                Err(error) => self.startup_message = Some((false, error)),
            }
        }

        ui.add_space(24.0);
        ui.separator();
        ui.add_space(16.0);
        ui.label(
            RichText::new(if tr {
                "HenrikDev API anahtarı"
            } else {
                "HenrikDev API key"
            })
            .strong(),
        );

        ui.add_space(22.0);
        ui.separator();
        ui.add_space(16.0);
        ui.label(
            RichText::new(if tr {
                "Uygulama güncellemesi"
            } else {
                "Application updates"
            })
            .strong(),
        );
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    !self.update_busy,
                    Button::new(if tr {
                        "Güncellemeleri denetle"
                    } else {
                        "Check for updates"
                    }),
                )
                .clicked()
            {
                self.check_for_update(update_cache_dir.to_path_buf());
            }
            ui.label(
                RichText::new(format!(
                    "{} {}",
                    if tr {
                        "Geçerli sürüm:"
                    } else {
                        "Current version:"
                    },
                    env!("CARGO_PKG_VERSION")
                ))
                .color(egui::Color32::from_gray(160)),
            );
        });
        if self.update_busy {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(if tr {
                    "Güncelleme işlemi sürüyor…"
                } else {
                    "Update operation in progress…"
                });
            });
        }
        if let Some(release) = &self.update_release {
            ui.add_space(6.0);
            ui.label(if tr {
                format!("{} sürümü kullanılabilir.", release.version())
            } else {
                format!("Version {} is available.", release.version())
            });
            if let Some(notes) = &release.notes {
                if !notes.trim().is_empty() {
                    ui.label(
                        RichText::new(notes)
                            .small()
                            .color(egui::Color32::from_gray(160)),
                    );
                }
            }
            if self.verified_installer.is_none()
                && ui
                    .add_enabled(
                        !self.update_busy,
                        Button::primary(if tr {
                            "İmzalı yükleyiciyi indir"
                        } else {
                            "Download signed installer"
                        }),
                    )
                    .clicked()
            {
                self.download_update(update_cache_dir.to_path_buf());
            }
        }
        if let Some(installer) = &self.verified_installer {
            ui.add_space(6.0);
            ui.label(if tr {
                format!("{} sürümü imza doğrulamasından geçti.", installer.version())
            } else {
                format!(
                    "Version {} passed signature verification.",
                    installer.version()
                )
            });
            if ui
                .add_enabled(
                    !self.update_busy,
                    Button::primary(if tr {
                        "Güncellemeyi yükle ve yeniden başlat"
                    } else {
                        "Install update and restart"
                    }),
                )
                .clicked()
            {
                self.install_update();
            }
        }
        if let Some((success, message)) = &self.update_message {
            let (success, message) = (*success, message.clone());
            ui.horizontal(|ui| {
                let color = if success {
                    egui::Color32::from_rgb(112, 205, 154)
                } else {
                    egui::Color32::from_rgb(255, 112, 124)
                };
                ui.label(RichText::new(message).color(color));
                if ui.small_button("×").clicked() {
                    self.dismiss_update_notice();
                }
            });
        }
        ui.add_space(5.0);
        let key_text = match (self.key_present, self.checking_key) {
            (_, true) | (None, _) => {
                if tr {
                    "Anahtar durumu kontrol ediliyor…"
                } else {
                    "Checking key status…"
                }
            }
            (Some(true), _) => {
                if tr {
                    "API anahtarı kayıtlı."
                } else {
                    "An API key is saved."
                }
            }
            (Some(false), _) => {
                if tr {
                    "API anahtarı kayıtlı değil."
                } else {
                    "No API key is saved."
                }
            }
        };
        ui.label(RichText::new(key_text).color(egui::Color32::from_gray(160)));
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.add_sized(
                [360.0, 38.0],
                egui::TextEdit::singleline(&mut self.key_input)
                    .password(true)
                    .hint_text(if tr {
                        "API anahtarını yapıştır"
                    } else {
                        "Paste API key"
                    }),
            );
            let save = ui.add_enabled(
                !self.busy && !self.key_input.trim().is_empty(),
                Button::primary(if tr { "Kaydet" } else { "Save key" }),
            );
            if save.clicked() {
                self.save_key(henrik.clone());
            }
        });
        ui.label(
            RichText::new(if tr {
                "Anahtar yalnızca bu bilgisayarda saklanır."
            } else {
                "The key is stored only on this computer."
            })
            .small()
            .color(egui::Color32::from_gray(145)),
        );

        ui.add_space(22.0);
        ui.separator();
        ui.add_space(16.0);
        ui.label(RichText::new(if tr { "Önbellek" } else { "Cache" }).strong());
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    !self.busy,
                    Button::new(if tr {
                        "Henrik önbelleğini temizle"
                    } else {
                        "Clear Henrik cache"
                    }),
                )
                .clicked()
            {
                self.clear_cache(henrik.clone());
            }
        });
        ui.label(
            RichText::new(if tr {
                "Bu işlem kalıcı maç arşivini veya API anahtarını silmez."
            } else {
                "This does not delete the saved match archive or API key."
            })
            .small()
            .color(egui::Color32::from_gray(145)),
        );

        if let Some((success, message)) = &self.message {
            ui.add_space(12.0);
            let color = if *success {
                egui::Color32::from_rgb(112, 205, 154)
            } else {
                egui::Color32::from_rgb(255, 112, 124)
            };
            ui.label(RichText::new(message).color(color));
        }
        if action == SettingsAction::ExitForUpdate {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        }
        action
    }

    fn load_preferences(&mut self, app_data_dir: &Path) {
        let path = app_data_dir.join("native-preferences.json");
        if self.loaded_path.as_ref() == Some(&path) {
            return;
        }
        let saved = read_preferences(&path);
        self.language = Language::from_value(saved.as_deref());
        self.autostart = crate::startup::initialize(app_data_dir);
        self.close_to_tray = crate::startup::close_to_tray(app_data_dir);
        self.loaded_path = Some(path);
    }

    fn set_language(&mut self, language: Language, app_data_dir: &Path) {
        if self.language == language {
            return;
        }
        self.language = language;
        match write_language(
            &app_data_dir.join("native-preferences.json"),
            language.value(),
        ) {
            Ok(()) => {
                self.message = Some((
                    true,
                    if language == Language::Turkish {
                        "Dil tercihi kaydedildi.".into()
                    } else {
                        "Language preference saved.".into()
                    },
                ))
            }
            Err(error) => self.message = Some((false, error)),
        }
    }

    fn check_key(&mut self, henrik: Arc<Henrik>) {
        self.checking_key = true;
        let tx = self.tx.clone();
        thread::spawn(move || {
            let result = Runtime::new().map(|runtime| runtime.block_on(henrik.has_key()));
            let _ = tx.send(match result {
                Ok(present) => ResultMessage::KeyStatus(present),
                Err(error) => ResultMessage::Error(error.to_string()),
            });
        });
    }

    fn save_key(&mut self, henrik: Arc<Henrik>) {
        let key = self.key_input.trim().to_owned();
        if key.is_empty() || self.busy {
            return;
        }
        self.busy = true;
        self.message = None;
        let tx = self.tx.clone();
        thread::spawn(move || {
            let result = Runtime::new()
                .map_err(|error| error.to_string())
                .and_then(|runtime| runtime.block_on(henrik.set_key(key)));
            let _ = tx.send(match result {
                Ok(()) => ResultMessage::KeySaved,
                Err(error) => ResultMessage::Error(error),
            });
        });
    }

    fn clear_cache(&mut self, henrik: Arc<Henrik>) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.message = None;
        let tx = self.tx.clone();
        thread::spawn(move || {
            let _ = tx.send(match henrik.clear_cache() {
                Ok(()) => ResultMessage::CacheCleared,
                Err(error) => ResultMessage::Error(error),
            });
        });
    }

    fn check_for_update(&mut self, update_cache_dir: PathBuf) {
        if self.update_busy {
            return;
        }
        self.update_busy = true;
        self.update_notice_dismissed = false;
        self.update_message = None;
        self.update_release = None;
        self.verified_installer = None;
        let tx = self.tx.clone();
        thread::spawn(move || {
            let result = Runtime::new()
                .map_err(|error| error.to_string())
                .and_then(|runtime| {
                    let service = UpdateService::new(env!("CARGO_PKG_VERSION"), update_cache_dir)?;
                    runtime.block_on(service.check())
                });
            let _ = tx.send(ResultMessage::UpdateChecked(result));
        });
    }

    fn download_update(&mut self, update_cache_dir: PathBuf) {
        let Some(release) = self.update_release.clone() else {
            return;
        };
        if self.update_busy {
            return;
        }
        self.update_busy = true;
        self.update_message = None;
        let tx = self.tx.clone();
        thread::spawn(move || {
            let result = Runtime::new()
                .map_err(|error| error.to_string())
                .and_then(|runtime| {
                    let service = UpdateService::new(env!("CARGO_PKG_VERSION"), update_cache_dir)?;
                    runtime.block_on(service.download_verified(&release))
                });
            let _ = tx.send(ResultMessage::UpdateDownloaded(result));
        });
    }

    fn install_update(&mut self) {
        let Some(installer) = self.verified_installer.take() else {
            return;
        };
        self.update_busy = true;
        self.update_message = None;
        let tx = self.tx.clone();
        thread::spawn(move || {
            let result = installer.install().map(|_child| ());
            let _ = tx.send(ResultMessage::UpdateInstalled(result));
        });
    }

    fn poll_results(&mut self, ctx: &egui::Context) -> SettingsAction {
        let mut received = false;
        let mut action = SettingsAction::None;
        while let Ok(result) = self.rx.try_recv() {
            received = true;
            match result {
                ResultMessage::KeyStatus(present) => {
                    self.key_present = Some(present);
                    self.checking_key = false;
                }
                ResultMessage::KeySaved => {
                    self.key_present = Some(true);
                    self.key_input.clear();
                    self.busy = false;
                    let tr = self.language == Language::Turkish;
                    self.message = Some((
                        true,
                        if tr {
                            "API anahtarı kaydedildi.".into()
                        } else {
                            "API key saved.".into()
                        },
                    ));
                }
                ResultMessage::CacheCleared => {
                    self.busy = false;
                    let tr = self.language == Language::Turkish;
                    self.message = Some((
                        true,
                        if tr {
                            "Henrik önbelleği temizlendi.".into()
                        } else {
                            "Henrik cache cleared.".into()
                        },
                    ));
                }
                ResultMessage::UpdateChecked(result) => {
                    self.update_busy = false;
                    let tr = self.language == Language::Turkish;
                    match result {
                        Ok(Some(release)) => {
                            self.update_release = Some(release);
                            self.update_message = Some((
                                true,
                                if tr {
                                    "Yeni sürüm bulundu."
                                } else {
                                    "An update is available."
                                }
                                .into(),
                            ));
                        }
                        Ok(None) => {
                            self.update_release = None;
                            self.update_message = Some((
                                true,
                                if tr {
                                    "Uygulama güncel."
                                } else {
                                    "The app is up to date."
                                }
                                .into(),
                            ));
                        }
                        Err(error) => self.update_message = Some((false, error)),
                    }
                }
                ResultMessage::UpdateDownloaded(result) => {
                    self.update_busy = false;
                    match result {
                        Ok(installer) => {
                            let tr = self.language == Language::Turkish;
                            self.verified_installer = Some(installer);
                            self.update_message = Some((
                                true,
                                if tr {
                                    "İmza doğrulandı. Yüklemeyi başlatabilirsiniz."
                                } else {
                                    "Signature verified. You can start the installation."
                                }
                                .into(),
                            ));
                        }
                        Err(error) => self.update_message = Some((false, error)),
                    }
                }
                ResultMessage::UpdateInstalled(result) => {
                    self.update_busy = false;
                    match result {
                        Ok(()) => {
                            action = SettingsAction::ExitForUpdate;
                        }
                        Err(error) => self.update_message = Some((false, error)),
                    }
                }
                ResultMessage::Error(error) => {
                    self.checking_key = false;
                    self.busy = false;
                    self.message = Some((false, error));
                }
            }
        }
        if !received && (self.checking_key || self.busy || self.update_busy) {
            ctx.request_repaint_after(std::time::Duration::from_millis(120));
        }
        action
    }
}

fn read_preferences(path: &Path) -> Option<String> {
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .and_then(|value| {
            value
                .get("language")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
}

fn write_language(path: &Path, language: &str) -> Result<(), String> {
    let mut preferences = std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .and_then(|value| value.as_object().cloned())
        .unwrap_or_default();
    preferences.insert("language".into(), json!(language));
    let bytes =
        serde_json::to_vec(&Value::Object(preferences)).map_err(|error| error.to_string())?;
    let parent = path.parent().ok_or("Invalid settings path")?;
    std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    let temp = parent.join("native-preferences.json.tmp");
    std::fs::write(&temp, bytes).map_err(|error| error.to_string())?;
    std::fs::rename(temp, path).map_err(|error| error.to_string())
}
