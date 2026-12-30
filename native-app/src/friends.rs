use crate::riot_local::RiotLocal;
use eframe::egui::{self, Color32, RichText};
use fastframe_ui::Button;
use serde_json::Value;
use std::sync::{mpsc, Arc};
use std::thread;
use tokio::runtime::Runtime;

const MUTED: Color32 = Color32::from_rgb(149, 158, 174);

enum Message {
    Friends(Result<Option<Value>, String>),
    Conversation(String, Result<Option<Value>, String>),
    Sent(String, Result<(), String>),
}

/// Transient Riot Client friends and one selected direct-message conversation.
pub struct FriendsView {
    tx: mpsc::Sender<Message>,
    rx: mpsc::Receiver<Message>,
    me: Option<String>,
    friends: Vec<Value>,
    error: Option<String>,
    loaded: bool,
    loading: bool,
    selected_pid: Option<String>,
    messages: Vec<Value>,
    conversation_error: Option<String>,
    conversation_loading: bool,
    message_text: String,
    sending: bool,
    overlay_target: Option<String>,
}

impl Default for FriendsView {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            tx,
            rx,
            me: None,
            friends: Vec::new(),
            error: None,
            loaded: false,
            loading: false,
            selected_pid: None,
            messages: Vec::new(),
            conversation_error: None,
            conversation_loading: false,
            message_text: String::new(),
            sending: false,
            overlay_target: None,
        }
    }
}

impl FriendsView {
    pub fn clear(&mut self) {
        self.me = None;
        self.friends.clear();
        self.error = None;
        self.loaded = false;
        self.loading = false;
        self.selected_pid = None;
        self.messages.clear();
        self.conversation_error = None;
        self.conversation_loading = false;
        self.message_text.clear();
        self.sending = false;
        self.overlay_target = None;
    }

    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        riot: Arc<RiotLocal>,
        runtime: Arc<Runtime>,
    ) -> Option<String> {
        self.poll();
        if !self.loaded && !self.loading {
            self.fetch_friends(riot.clone(), runtime.clone());
        }

        let mut refresh = false;
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.heading("Friends & Messages");
                ui.label(RichText::new("Riot Client presence and direct messages").color(MUTED));
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled(!self.loading, Button::new("Refresh"))
                    .clicked()
                {
                    refresh = true;
                }
            });
        });
        if refresh {
            self.clear();
            self.fetch_friends(riot.clone(), runtime.clone());
        }
        ui.add_space(14.0);
        if self.loading {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Reading Riot Client friends…");
            });
            return self.overlay_target.take();
        }
        if let Some(error) = &self.error {
            ui.colored_label(Color32::from_rgb(243, 102, 117), error);
            return self.overlay_target.take();
        }
        if self.friends.is_empty() {
            ui.label("No friends available. Check that the Riot Client is signed in.");
            return self.overlay_target.take();
        }

        let mut selected = None;
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(250.0, ui.available_height()),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        for friend in &self.friends {
                            let Some(pid) = friend["pid"].as_str() else {
                                continue;
                            };
                            let name = friend["gameName"].as_str().unwrap_or("Unknown");
                            let tag = friend["gameTag"].as_str().unwrap_or_default();
                            let state = friend["state"].as_str().unwrap_or("offline");
                            let online = state.eq_ignore_ascii_case("online");
                            let response = ui.add_sized(
                                [ui.available_width(), 38.0],
                                Button::new(format!(
                                    "{}  {name}#{tag}",
                                    if online { "●" } else { "○" }
                                ))
                                .selected(self.selected_pid.as_deref() == Some(pid)),
                            );
                            if response.clicked() {
                                selected = Some(pid.to_owned());
                            }
                            if response.secondary_clicked() {
                                self.overlay_target = Some(pid.to_owned());
                            }
                        }
                    });
                },
            );
            ui.separator();
            ui.vertical(|ui| self.show_conversation(ui, riot.clone(), runtime.clone()));
        });
        if let Some(pid) = selected {
            self.open_conversation(pid, riot, runtime);
        }
        self.overlay_target.take()
    }

    fn fetch_friends(&mut self, riot: Arc<RiotLocal>, runtime: Arc<Runtime>) {
        self.loading = true;
        let tx = self.tx.clone();
        thread::spawn(move || {
            let result = runtime
                .block_on(riot.friends())
                .map_err(|error| format!("Riot Client request failed: {error}"));
            let _ = tx.send(Message::Friends(result));
        });
    }

    fn open_conversation(&mut self, pid: String, riot: Arc<RiotLocal>, runtime: Arc<Runtime>) {
        self.selected_pid = Some(pid.clone());
        self.messages.clear();
        self.conversation_error = None;
        self.conversation_loading = true;
        let tx = self.tx.clone();
        thread::spawn(move || {
            let result = runtime
                .block_on(riot.messages(Some(&pid)))
                .map_err(|error| format!("Riot chat request failed: {error}"));
            let _ = tx.send(Message::Conversation(pid, result));
        });
    }

    fn poll(&mut self) {
        while let Ok(message) = self.rx.try_recv() {
            match message {
                Message::Friends(result) => {
                    self.loading = false;
                    self.loaded = true;
                    match result {
                        Ok(Some(value)) => {
                            self.me = value["me"].as_str().map(str::to_owned);
                            self.friends = value["friends"].as_array().cloned().unwrap_or_default();
                            self.error = None;
                        }
                        Ok(None) => {
                            self.error =
                                Some("Riot Client is not signed in or is not running.".into())
                        }
                        Err(error) => self.error = Some(error),
                    }
                }
                Message::Conversation(pid, result)
                    if self.selected_pid.as_deref() == Some(&pid) =>
                {
                    self.conversation_loading = false;
                    match result {
                        Ok(Some(value)) => {
                            self.messages = value.as_array().cloned().unwrap_or_default();
                            self.messages
                                .sort_by(|a, b| message_time(a).total_cmp(&message_time(b)));
                            if self.messages.len() > 100 {
                                self.messages.drain(..self.messages.len() - 100);
                            }
                            self.conversation_error = None;
                        }
                        Ok(None) => {
                            self.conversation_error = Some("Riot Client is not available.".into())
                        }
                        Err(error) => self.conversation_error = Some(error),
                    }
                }
                Message::Sent(pid, result) if self.selected_pid.as_deref() == Some(&pid) => {
                    self.sending = false;
                    match result {
                        Ok(()) => self.message_text.clear(),
                        Err(error) => self.conversation_error = Some(error),
                    }
                }
                _ => {}
            }
        }
    }

    fn show_conversation(
        &mut self,
        ui: &mut egui::Ui,
        riot: Arc<RiotLocal>,
        runtime: Arc<Runtime>,
    ) {
        let Some(pid) = self.selected_pid.clone() else {
            ui.label("Select a friend to open direct messages.");
            return;
        };
        let title = self
            .friends
            .iter()
            .find(|friend| friend["pid"] == pid)
            .map(|friend| {
                format!(
                    "{}#{}",
                    friend["gameName"].as_str().unwrap_or("Unknown"),
                    friend["gameTag"].as_str().unwrap_or_default()
                )
            })
            .unwrap_or_else(|| "Direct messages".into());
        ui.heading(title);
        if ui.small_button("Refresh messages").clicked() {
            self.open_conversation(pid.clone(), riot.clone(), runtime.clone());
        }
        if self.conversation_loading {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Loading messages…");
            });
        }
        if let Some(error) = &self.conversation_error {
            ui.colored_label(Color32::from_rgb(243, 102, 117), error);
        }
        egui::ScrollArea::vertical()
            .stick_to_bottom(true)
            .show(ui, |ui| {
                for message in &self.messages {
                    let mine = self.me.as_deref().is_some_and(|me| message["puuid"] == me);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(if mine { "You" } else { "Friend" })
                                .color(MUTED)
                                .size(10.0),
                        );
                        ui.label(message["body"].as_str().unwrap_or_default());
                    });
                }
            });
        let mut send = false;
        ui.horizontal(|ui| {
            ui.add_sized(
                [ui.available_width() - 76.0, 34.0],
                egui::TextEdit::singleline(&mut self.message_text).hint_text("Message"),
            );
            if ui
                .add_enabled(
                    !self.sending && !self.message_text.trim().is_empty(),
                    Button::new("Send"),
                )
                .clicked()
            {
                send = true;
            }
        });
        if send {
            let body = self.message_text.trim().to_owned();
            self.sending = true;
            self.conversation_error = None;
            let tx = self.tx.clone();
            thread::spawn(move || {
                let result = runtime
                    .block_on(riot.send_message(&pid, &body))
                    .map_err(|error| format!("Riot send failed: {error}"));
                if result.is_ok() {
                    let messages = runtime
                        .block_on(riot.messages(Some(&pid)))
                        .map_err(|error| format!("Riot chat refresh failed: {error}"));
                    let _ = tx.send(Message::Conversation(pid.clone(), messages));
                }
                let _ = tx.send(Message::Sent(pid, result));
            });
        }
    }
}

fn message_time(message: &Value) -> f64 {
    message["time"]
        .as_f64()
        .or_else(|| message["time"].as_str().and_then(|time| time.parse().ok()))
        .unwrap_or_default()
}
