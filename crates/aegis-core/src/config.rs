//! TOML config. Unknown tables are ignored so the Python-era file still loads.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    DryRun,
    Guide,
    Background,
    Drive,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::DryRun => "dry_run",
            Self::Guide => "guide",
            Self::Background => "background",
            Self::Drive => "drive",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "dry_run" => Some(Self::DryRun),
            "guide" => Some(Self::Guide),
            "background" => Some(Self::Background),
            "drive" => Some(Self::Drive),
            _ => None,
        }
    }

    pub fn executes(self) -> bool {
        matches!(self, Self::Background | Self::Drive)
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct ModelProfile {
    pub provider: String,
    pub model: String,
    #[serde(default)]
    pub base_url: String,
    #[serde(default)]
    pub vision: bool,
    #[serde(default)]
    pub api_key_env: String,
    #[serde(default)]
    pub api_key_optional: bool,
    #[serde(default)]
    pub api_style: String,
    #[serde(default)]
    pub bot_id: String,
}

impl ModelProfile {
    pub fn is_local(&self) -> bool {
        let host = self
            .base_url
            .split("://")
            .nth(1)
            .unwrap_or("")
            .split(['/', ':'])
            .next()
            .unwrap_or("");
        matches!(host, "localhost" | "127.0.0.1" | "::1")
            || matches!(self.provider.as_str(), "ollama" | "lmstudio" | "vllm" | "local")
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct McpServerConfig {
    pub name: String,
    #[serde(default)]
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub enabled: bool,
    /// `stdio` (default) or `http`.
    #[serde(default = "default_transport")]
    pub transport: String,
    #[serde(default)]
    pub url: String,
}

fn default_transport() -> String {
    "stdio".into()
}

#[derive(Debug, Clone)]
pub struct Config {
    pub path: PathBuf,
    pub mode: Mode,
    pub speak: bool,
    pub planner: String,
    pub fast: String,
    pub fallback: Vec<String>,
    pub host: String,
    pub port: u16,
    pub pairing_token: String,
    pub capture_private: bool,
    pub models: BTreeMap<String, ModelProfile>,
    pub grok_model: String,
    pub chatgpt_model: String,
    pub mcp_servers: Vec<McpServerConfig>,
    pub mcp_idle_secs: u64,
    pub push_to_talk: String,
    pub max_steps: u8,
    pub capture_scope: String,
    pub wake: String,
    pub wake_enabled: bool,
}

#[derive(Deserialize)]
struct FileConfig {
    #[serde(default)]
    agent: AgentFile,
    #[serde(default)]
    server: ServerFile,
    #[serde(default)]
    capture: CaptureFile,
    #[serde(default)]
    models: BTreeMap<String, ModelProfile>,
    #[serde(default)]
    collaborators: CollabFile,
    #[serde(default)]
    mcp: McpFile,
    #[serde(default)]
    hotkey: HotkeyFile,
    #[serde(default)]
    voice: VoiceFile,
}

#[derive(Default, Deserialize)]
struct AgentFile {
    #[serde(default = "default_mode")]
    mode: String,
    #[serde(default = "yes")]
    speak_replies: bool,
    #[serde(default = "default_planner")]
    planner: String,
    #[serde(default = "default_fast")]
    fast: String,
    #[serde(default)]
    fallback: Vec<String>,
    #[serde(default = "default_steps")]
    max_steps: u8,
}

#[derive(Default, Deserialize)]
struct ServerFile {
    #[serde(default = "default_host")]
    host: String,
    #[serde(default = "default_port")]
    port: u16,
    #[serde(default)]
    pairing_token: String,
}

#[derive(Default, Deserialize)]
struct CaptureFile {
    #[serde(default)]
    private: bool,
    #[serde(default = "default_scope")]
    scope: String,
}

#[derive(Default, Deserialize)]
struct CollabFile {
    #[serde(default = "default_planner")]
    grok_model: String,
    #[serde(default = "default_openai")]
    chatgpt_model: String,
}

#[derive(Deserialize)]
struct McpFile {
    #[serde(default = "default_idle")]
    idle_secs: u64,
    #[serde(default)]
    servers: Vec<McpServerConfig>,
}

impl Default for McpFile {
    fn default() -> Self {
        Self {
            idle_secs: default_idle(),
            servers: Vec::new(),
        }
    }
}

#[derive(Deserialize)]
struct HotkeyFile {
    #[serde(default = "default_ptt")]
    push_to_talk: String,
}

impl Default for HotkeyFile {
    fn default() -> Self {
        Self {
            push_to_talk: default_ptt(),
        }
    }
}

fn yes() -> bool { true }
fn default_mode() -> String { "dry_run".into() }
fn default_planner() -> String { "grok-planner".into() }
fn default_fast() -> String { "grok-fast".into() }
fn default_openai() -> String { "openai-planner".into() }
fn default_host() -> String { "127.0.0.1".into() }
fn default_port() -> u16 { 8765 }
fn default_idle() -> u64 { 60 }
fn default_ptt() -> String { "ctrl+space".into() }
fn default_steps() -> u8 { 8 }
fn default_scope() -> String { "full".into() }
fn default_wake() -> String { "hey aegis".into() }

#[derive(Deserialize)]
struct VoiceFile {
    #[serde(default = "default_wake")]
    wake: String,
    #[serde(default = "yes")]
    wake_enabled: bool,
}

impl Default for VoiceFile {
    fn default() -> Self {
        Self {
            wake: default_wake(),
            wake_enabled: true,
        }
    }
}

pub fn load_config(path: Option<&Path>) -> Result<Config, String> {
    let path = path.map(Path::to_path_buf).unwrap_or_else(default_path);
    let text = fs::read_to_string(&path).map_err(|err| format!("read {}: {err}", path.display()))?;
    let file: FileConfig = toml::from_str(&text).map_err(|err| format!("parse {}: {err}", path.display()))?;
    let mode = Mode::parse(&file.agent.mode).ok_or_else(|| format!("unknown mode {}", file.agent.mode))?;
    Ok(Config {
        path,
        mode,
        speak: file.agent.speak_replies,
        planner: file.agent.planner,
        fast: file.agent.fast,
        fallback: file.agent.fallback,
        host: file.server.host,
        port: file.server.port,
        pairing_token: file.server.pairing_token,
        capture_private: file.capture.private,
        models: file.models,
        grok_model: file.collaborators.grok_model,
        chatgpt_model: file.collaborators.chatgpt_model,
        mcp_servers: file.mcp.servers,
        mcp_idle_secs: file.mcp.idle_secs.max(5),
        push_to_talk: if file.hotkey.push_to_talk.is_empty() {
            default_ptt()
        } else {
            file.hotkey.push_to_talk
        },
        max_steps: match file.agent.max_steps {
            0 => default_steps(),
            steps => steps.min(8),
        },
        capture_scope: if file.capture.scope.is_empty() {
            default_scope()
        } else {
            file.capture.scope
        },
        wake: if file.voice.wake.trim().is_empty() {
            default_wake()
        } else {
            file.voice.wake
        },
        wake_enabled: file.voice.wake_enabled,
    })
}

fn default_path() -> PathBuf {
    if let Ok(home) = std::env::var("AEGIS_HOME") {
        let candidate = PathBuf::from(home).join("config.toml");
        if candidate.exists() {
            return candidate;
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        let candidate = PathBuf::from(home).join(".aegis").join("config.toml");
        if candidate.exists() {
            return candidate;
        }
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../config/default.toml")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_config_loads() {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../config/default.toml");
        let config = load_config(Some(&path)).expect("config");
        assert_eq!(config.mode, Mode::DryRun);
        assert_eq!(config.models["grok-planner"].model, "grok-4.7");
        assert!(config.models["local"].is_local());
        assert!(!config.models["openai-fast"].is_local());
        assert_eq!(config.push_to_talk, "ctrl+space");
        assert!(config.mcp_idle_secs >= 5);
        assert_eq!(config.max_steps, 8);
        assert_eq!(config.capture_scope, "full");
        assert_eq!(config.wake, "hey aegis");
        assert!(config.wake_enabled);
    }
}
