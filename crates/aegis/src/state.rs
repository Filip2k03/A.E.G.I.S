use std::collections::VecDeque;
use std::sync::Arc;

use aegis_core::{Config, Mode};
use tokio::sync::Mutex;

#[derive(Clone)]
pub struct Shared {
    pub config: Arc<Config>,
    pub inner: Arc<Mutex<Session>>,
}

#[derive(Debug)]
pub struct Session {
    pub mode: Mode,
    pub speak: bool,
    pub stopped: bool,
    pub status: String,
    pub last_reply: String,
    pub actions: VecDeque<String>,
    pub screen_note: String,
    pub fast: String,
    pub planner: String,
    pub wake: String,
    pub capture_private: bool,
    /// `normal` keeps the built-in gate. `strict` confirms every action except wait.
    pub confirm: String,
    /// Frontmost Mac app, reported by the menu bar. The phone cannot set capture from this.
    pub front_app: String,
}

impl Session {
    pub fn from_config(config: &Config) -> Self {
        Self {
            mode: config.mode,
            speak: config.speak,
            stopped: false,
            status: "idle".into(),
            last_reply: String::new(),
            actions: VecDeque::new(),
            screen_note: "No screenshot is kept in memory.".into(),
            fast: config.fast.clone(),
            planner: config.planner.clone(),
            wake: config.wake.clone(),
            capture_private: config.capture_private,
            confirm: "normal".into(),
            front_app: String::new(),
        }
    }

    pub fn push_action(&mut self, line: String) {
        self.actions.push_front(line);
        while self.actions.len() > 20 {
            self.actions.pop_back();
        }
    }

    pub fn status_json(&self) -> serde_json::Value {
        serde_json::json!({
            "mode": self.mode.as_str(),
            "speak": self.speak,
            "stopped": self.stopped,
            "status": self.status,
            "last_reply": self.last_reply,
            "last_action": self.screen_note,
            "actions": self.actions.iter().take(20).cloned().collect::<Vec<_>>(),
            "wake": self.wake,
            "fast": self.fast,
            "planner": self.planner,
            "capture_private": self.capture_private,
            "confirm": self.confirm,
            "front_app": self.front_app,
            "persona": persona_json(),
        })
    }
}

pub fn persona_json() -> serde_json::Value {
    serde_json::json!({
        "name": "A.E.G.I.S.",
        "tone": "calm, precise, brief",
        "style": "Say what is visible and the one next action. Stop when the step budget ends.",
    })
}

impl Shared {
    pub fn new(config: Config) -> Self {
        let session = Session::from_config(&config);
        Self {
            config: Arc::new(config),
            inner: Arc::new(Mutex::new(session)),
        }
    }
}
