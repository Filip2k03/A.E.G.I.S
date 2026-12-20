//! Status and settings for the running brain. This process does not capture or click.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use eframe::egui;
use serde_json::{json, Value};

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([680.0, 560.0])
            .with_title("A.E.G.I.S."),
        ..Default::default()
    };
    eframe::run_native(
        "A.E.G.I.S.",
        options,
        Box::new(|_cc| Ok(Box::new(Panel::new()))),
    )
}

struct Panel {
    endpoint: Option<Endpoint>,
    status: Value,
    error: String,
    wake: String,
    fast: String,
    confirm: String,
    speak: bool,
    private_capture: bool,
    form_ready: bool,
    last_poll: Instant,
}

struct Endpoint {
    port: u16,
    token: String,
}

impl Panel {
    fn new() -> Self {
        Self {
            endpoint: Endpoint::load(),
            status: json!({}),
            error: String::new(),
            wake: "hey aegis".into(),
            fast: String::new(),
            confirm: "normal".into(),
            speak: true,
            private_capture: false,
            form_ready: false,
            last_poll: Instant::now() - Duration::from_secs(2),
        }
    }

    fn poll(&mut self) {
        self.last_poll = Instant::now();
        let Some(endpoint) = &self.endpoint else {
            self.error = "No pairing token. Start Aegis.app once so ~/.aegis/runtime.json exists.".into();
            return;
        };
        match endpoint.request("GET", "/v1/status", &json!({})) {
            Ok(value) => {
                self.status = value;
                self.error.clear();
                if !self.form_ready {
                    self.wake = self.status.get("wake").and_then(Value::as_str).unwrap_or("hey aegis").to_string();
                    self.fast = self.status.get("fast").and_then(Value::as_str).unwrap_or("").to_string();
                    self.confirm = self.status.get("confirm").and_then(Value::as_str).unwrap_or("normal").to_string();
                    self.speak = self.status.get("speak").and_then(Value::as_bool).unwrap_or(true);
                    self.private_capture = self.status.get("capture_private").and_then(Value::as_bool).unwrap_or(false);
                    self.form_ready = true;
                }
            }
            Err(err) => {
                self.error = err;
                self.status = json!({});
            }
        }
    }

    fn save(&mut self) {
        let Some(endpoint) = &self.endpoint else {
            return;
        };
        let body = json!({
            "wake": self.wake,
            "speak": self.speak,
            "fast": self.fast,
            "capture_private": self.private_capture,
            "confirm": self.confirm,
        });
        match endpoint.request("POST", "/v1/settings", &body) {
            Ok(_) => {
                self.error.clear();
                self.form_ready = false;
                self.poll();
            }
            Err(err) => self.error = err,
        }
    }

    fn post(&mut self, path: &str) {
        let Some(endpoint) = &self.endpoint else {
            return;
        };
        if let Err(err) = endpoint.request("POST", path, &json!({})) {
            self.error = err;
        }
        self.poll();
    }
}

impl eframe::App for Panel {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        ctx.request_repaint_after(Duration::from_secs(1));
        if self.last_poll.elapsed() >= Duration::from_secs(1) {
            self.poll();
        }
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading("A.E.G.I.S.");
            ui.label("Status window. Permissions and clicks stay in the menu-bar app.");
            if !self.error.is_empty() {
                ui.colored_label(egui::Color32::from_rgb(176, 96, 48), &self.error);
            }
            ui.separator();
            ui.label(format!("Brain: {}", flag(self.status.get("connected").and_then(Value::as_bool).unwrap_or(false), "Connected", "Offline")));
            ui.label(format!("Mode: {}", text(&self.status, "mode")));
            let captures_on = self.status.get("captures").and_then(Value::as_bool).unwrap_or(false);
            ui.label(format!("Captures: {}", if captures_on { "on" } else { "off" }));
            if !captures_on {
                ui.label("Grant Accessibility and Screen Recording to Aegis.app, then quit and reopen. Capture stays off until then.");
            }
            ui.label(format!("State: {}", text(&self.status, "status")));
            ui.label(format!(
                "Emergency stop: {}",
                flag(self.status.get("stopped").and_then(Value::as_bool).unwrap_or(false), "stopped", "clear")
            ));
            ui.label(format!("Last action: {}", text(&self.status, "last_action")));
            ui.label(format!("Front app: {}", text(&self.status, "front_app")));
            let tone = self
                .status
                .get("persona")
                .and_then(|persona| persona.get("tone"))
                .and_then(Value::as_str)
                .unwrap_or("calm, precise, brief");
            ui.label(format!("Tone: {tone}"));
            ui.label(format!("Last reply: {}", text(&self.status, "last_reply")));
            ui.separator();
            ui.label("Recent actions");
            egui::ScrollArea::vertical().max_height(140.0).show(ui, |ui| {
                let empty = Vec::new();
                let lines = self.status.get("actions").and_then(Value::as_array).unwrap_or(&empty);
                if lines.is_empty() {
                    ui.label("No actions yet.");
                }
                for line in lines {
                    ui.label(line.as_str().unwrap_or(""));
                }
            });
            if ui.button("Clear log").clicked() {
                self.post("/v1/log/clear");
            }
            ui.separator();
            egui::CollapsingHeader::new("Settings").default_open(true).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label("Wake phrase");
                ui.text_edit_singleline(&mut self.wake);
            });
            ui.checkbox(&mut self.speak, "Voice talk-back");
            ui.horizontal(|ui| {
                ui.label("Reply model");
                egui::ComboBox::from_id_salt("model")
                    .selected_text(if self.fast.is_empty() { "—" } else { &self.fast })
                    .show_ui(ui, |ui| {
                        let empty = Vec::new();
                        let models = self.status.get("models").and_then(Value::as_array).unwrap_or(&empty);
                        for model in models {
                            let Some(name) = model.as_str() else { continue };
                            ui.selectable_value(&mut self.fast, name.to_string(), name);
                        }
                    });
            });
            ui.label(format!("Screen planner: {}", text(&self.status, "planner")));
            ui.horizontal(|ui| {
                ui.label("Confirmation");
                egui::ComboBox::from_id_salt("confirm")
                    .selected_text(&self.confirm)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.confirm, "normal".into(), "normal");
                        ui.selectable_value(&mut self.confirm, "strict".into(), "strict");
                    });
            });
            ui.checkbox(&mut self.private_capture, "Private capture (screenshots stay off cloud models)");
            ui.horizontal(|ui| {
                if ui.button("Save settings").clicked() {
                    self.save();
                }
                if ui.button("Resume").clicked() {
                    self.post("/v1/resume");
                }
                if ui.button("Emergency stop").clicked() {
                    self.post("/v1/stop");
                }
            });
            ui.label("Strict confirmation asks before every action except wait. Blocked actions stay blocked. Live voice stays off.");
            });
        });
    }
}

fn text(value: &Value, key: &str) -> String {
    value.get(key).and_then(Value::as_str).unwrap_or("—").to_string()
}

fn flag(on: bool, yes: &str, no: &str) -> &'static str {
    if on { leak(yes) } else { leak(no) }
}

fn leak(text: &str) -> &'static str {
    match text {
        "Connected" => "Connected",
        "Offline" => "Offline",
        "true" => "true",
        "false" => "false",
        "stopped" => "stopped",
        "clear" => "clear",
        _ => "—",
    }
}

impl Endpoint {
    fn load() -> Option<Self> {
        let path = state_dir().join("runtime.json");
        let bytes = std::fs::read(path).ok()?;
        let value: Value = serde_json::from_slice(&bytes).ok()?;
        let port = value.get("http_port").and_then(Value::as_u64)? as u16;
        let token = value.get("token").and_then(Value::as_str)?.to_string();
        if port == 0 || token.is_empty() {
            None
        } else {
            Some(Self { port, token })
        }
    }

    fn request(&self, method: &str, path: &str, body: &Value) -> Result<Value, String> {
        let payload = body.to_string();
        let mut stream = TcpStream::connect_timeout(
            &format!("127.0.0.1:{}", self.port).parse().map_err(|_| "Bad port".to_string())?,
            Duration::from_millis(700),
        )
        .map_err(|_| "The brain is not listening. Open Aegis.app.".to_string())?;
        stream.set_read_timeout(Some(Duration::from_secs(8))).ok();
        let head = format!(
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            self.token,
            payload.len()
        );
        stream.write_all(head.as_bytes()).map_err(|err| err.to_string())?;
        stream.write_all(payload.as_bytes()).map_err(|err| err.to_string())?;
        let mut buffer = String::new();
        stream.read_to_string(&mut buffer).ok();
        let raw = buffer.split("\r\n\r\n").nth(1).unwrap_or("").trim();
        if buffer.starts_with("HTTP/1.1 401") {
            return Err("The pairing token was refused.".into());
        }
        if raw.is_empty() {
            return Err("The brain returned an empty response.".into());
        }
        let value: Value = serde_json::from_str(raw).map_err(|_| "The brain returned an unreadable body.".to_string())?;
        if let Some(error) = value.get("error").and_then(Value::as_str) {
            return Err(error.to_string());
        }
        Ok(value)
    }
}

fn state_dir() -> PathBuf {
    if let Ok(home) = std::env::var("AEGIS_HOME") {
        if !home.is_empty() {
            return PathBuf::from(home);
        }
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
    PathBuf::from(home).join(".aegis")
}
