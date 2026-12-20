//! Panel settings. They override the running session and are replayed on the next start.

use std::fs;
use std::path::PathBuf;

use aegis_core::Config;
use serde_json::{json, Value};

use crate::runtime;
use crate::state::Session;

#[derive(Debug, Clone)]
pub struct Patch {
    pub wake: Option<String>,
    pub speak: Option<bool>,
    pub fast: Option<String>,
    pub capture_private: Option<bool>,
    pub confirm: Option<String>,
}

pub fn load_into(session: &mut Session, config: &Config) {
    let Some(value) = read_file() else {
        return;
    };
    if let Some(wake) = value.get("wake").and_then(Value::as_str) {
        if let Ok(wake) = clean_wake(wake) {
            session.wake = wake;
        }
    }
    if let Some(speak) = value.get("speak").and_then(Value::as_bool) {
        session.speak = speak;
    }
    if let Some(name) = value.get("fast").and_then(Value::as_str) {
        if config.models.contains_key(name) {
            session.fast = name.to_string();
            if config.models[name].vision {
                session.planner = name.to_string();
            }
        }
    }
    if let Some(flag) = value.get("capture_private").and_then(Value::as_bool) {
        session.capture_private = flag;
    }
    if let Some(level) = value.get("confirm").and_then(Value::as_str) {
        if level == "normal" || level == "strict" {
            session.confirm = level.to_string();
        }
    }
}

pub fn apply(session: &mut Session, config: &Config, patch: &Patch) -> Result<(), String> {
    if let Some(wake) = &patch.wake {
        session.wake = clean_wake(wake)?;
    }
    if let Some(speak) = patch.speak {
        session.speak = speak;
    }
    if let Some(name) = &patch.fast {
        if !config.models.contains_key(name) {
            return Err(format!("Unknown model profile {name}."));
        }
        session.fast = name.clone();
        if config.models[name].vision {
            session.planner = name.clone();
        }
    }
    if let Some(flag) = patch.capture_private {
        session.capture_private = flag;
    }
    if let Some(level) = &patch.confirm {
        if level != "normal" && level != "strict" {
            return Err("Confirmation is normal or strict.".into());
        }
        session.confirm = level.clone();
    }
    write_file(session)?;
    let mut runtime_config = config.clone();
    runtime_config.wake = session.wake.clone();
    runtime_config.speak = session.speak;
    runtime_config.capture_private = session.capture_private;
    let _ = runtime::write_runtime(&runtime::state_dir(), &runtime_config);
    Ok(())
}

pub fn clean_wake(text: &str) -> Result<String, String> {
    let wake = text.trim().to_ascii_lowercase();
    let ok = wake.len() >= 3
        && wake.len() <= 40
        && wake.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == ' ' || ch == '\'');
    if ok {
        Ok(wake)
    } else {
        Err("The wake phrase needs 3 to 40 letters, numbers, or spaces.".into())
    }
}

fn path() -> PathBuf {
    runtime::state_dir().join("settings.json")
}

fn read_file() -> Option<Value> {
    let bytes = fs::read(path()).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn write_file(session: &Session) -> Result<(), String> {
    let dir = runtime::state_dir();
    fs::create_dir_all(&dir).map_err(|err| err.to_string())?;
    let body = json!({
        "wake": session.wake,
        "speak": session.speak,
        "fast": session.fast,
        "planner": session.planner,
        "capture_private": session.capture_private,
        "confirm": session.confirm,
    });
    fs::write(path(), body.to_string()).map_err(|err| err.to_string())
}
