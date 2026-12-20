//! `~/.aegis` files. The pairing token is written, not logged.

use std::fs::{self, File};
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use aegis_core::{load_config, Config};

pub struct Ready {
    pub config: Config,
    pub token: String,
    pub dir: PathBuf,
}

pub fn state_dir() -> PathBuf {
    if let Ok(home) = std::env::var("AEGIS_HOME") {
        return PathBuf::from(home);
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
    PathBuf::from(home).join(".aegis")
}

pub fn prepare(config: &Config) -> Result<Ready, String> {
    let dir = state_dir();
    fs::create_dir_all(&dir).map_err(|err| err.to_string())?;
    let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(0o700));
    let dest = dir.join("config.toml");
    if !dest.exists() {
        fs::copy(&config.path, &dest).map_err(|err| format!("copy config: {err}"))?;
        let _ = fs::set_permissions(&dest, fs::Permissions::from_mode(0o600));
    }
    let mut loaded = load_config(Some(&dest))?;
    if loaded.pairing_token.is_empty() {
        let token = random_token()?;
        patch_token(&dest, &token)?;
        loaded.pairing_token = token;
    }
    write_runtime(&dir, &loaded)?;
    let token = loaded.pairing_token.clone();
    Ok(Ready {
        config: loaded,
        token,
        dir,
    })
}

pub fn append_action(line: &str) {
    let dir = state_dir();
    let _ = fs::create_dir_all(&dir);
    let path = dir.join("actions.log");
    let mut lines = fs::read_to_string(&path).unwrap_or_default().lines().map(str::to_string).collect::<Vec<_>>();
    lines.push(line.chars().take(240).collect());
    if lines.len() > 40 {
        lines.drain(0..lines.len() - 40);
    }
    let _ = fs::write(path, lines.join("\n") + "\n");
}

pub fn recent_actions() -> Vec<String> {
    let path = state_dir().join("actions.log");
    fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .rev()
        .take(20)
        .map(str::to_string)
        .collect()
}

pub fn clear_actions() {
    let path = state_dir().join("actions.log");
    let _ = fs::write(path, "");
}

pub fn write_runtime(dir: &Path, config: &Config) -> Result<(), String> {
    let payload = serde_json::json!({
        "host": config.host,
        "port": config.port,
        "http_port": config.port + 1,
        "token": config.pairing_token,
        "mode": config.mode.as_str(),
        "push_to_talk": config.push_to_talk,
        "wake": config.wake,
        "wake_enabled": config.wake_enabled,
    });
    let path = dir.join("runtime.json");
    let temporary = dir.join("runtime.json.tmp");
    fs::write(&temporary, serde_json::to_string_pretty(&payload).unwrap_or_default())
        .map_err(|err| err.to_string())?;
    let _ = fs::set_permissions(&temporary, fs::Permissions::from_mode(0o600));
    fs::rename(&temporary, &path).map_err(|err| err.to_string())?;
    Ok(())
}

fn patch_token(path: &Path, token: &str) -> Result<(), String> {
    let text = fs::read_to_string(path).map_err(|err| err.to_string())?;
    let replacement = format!("pairing_token = \"{token}\"");
    let updated = if let Some(start) = text.find("pairing_token") {
        let rest = &text[start..];
        let end = rest.find('\n').map(|index| start + index).unwrap_or(text.len());
        format!("{}{}{}", &text[..start], replacement, &text[end..])
    } else {
        format!("{}\n{replacement}\n", text.trim_end())
    };
    fs::write(path, updated).map_err(|err| err.to_string())?;
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    Ok(())
}

fn random_token() -> Result<String, String> {
    let mut bytes = [0u8; 24];
    let mut file = File::open("/dev/urandom").map_err(|err| err.to_string())?;
    file.read_exact(&mut bytes).map_err(|err| err.to_string())?;
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0xf) as usize] as char);
    }
    Ok(out)
}
