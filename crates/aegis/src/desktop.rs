//! Clipboard and files. These are not pointer injection. Paths stay under the home directory.

use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

use aegis_core::{looks_like_secret, Action};

const READ_LIMIT: usize = 32_000;

pub fn clipboard(action: &Action) -> Result<String, String> {
    let op = action.key.as_deref().unwrap_or("").to_ascii_lowercase();
    match op.as_str() {
        "get" => {
            let text = read_clipboard()?;
            if looks_like_secret(&text) {
                return Ok("clipboard redacted".into());
            }
            Ok(clip_text(&text))
        }
        "set" => {
            let text = action.text.as_deref().unwrap_or("");
            if text.is_empty() || text.len() > 4_000 || text.contains('\0') {
                return Err("Clipboard text is empty, too long, or not plain text.".into());
            }
            if looks_like_secret(text) {
                return Err("Refusing to copy a password, key, or card number.".into());
            }
            write_clipboard(text)?;
            Ok("clipboard set".into())
        }
        _ => Err("Clipboard needs key get or set.".into()),
    }
}

pub fn file_op(action: &Action) -> Result<String, String> {
    let home = home_dir()?;
    file_op_under(&home, action)
}

pub fn file_op_under(home: &Path, action: &Action) -> Result<String, String> {
    let op = action.key.as_deref().unwrap_or("").to_ascii_lowercase();
    let raw = action.app.as_deref().or(action.text.as_deref()).unwrap_or("").trim();
    if raw.is_empty() {
        return Err("A file action needs a path in app.".into());
    }
    match op.as_str() {
        "list" => {
            let path = resolve(home, raw, true)?;
            let mut names = Vec::new();
            for entry in fs::read_dir(&path).map_err(|err| err.to_string())?.take(40) {
                let entry = entry.map_err(|err| err.to_string())?;
                names.push(entry.file_name().to_string_lossy().into_owned());
            }
            names.sort();
            Ok(format!("list {} ({})", path.display(), names.join(", ")))
        }
        "read" => {
            let path = resolve(home, raw, true)?;
            if forbidden_name(&path) {
                return Err("That path is private and was not read.".into());
            }
            let bytes = fs::read(&path).map_err(|err| err.to_string())?;
            if bytes.len() > READ_LIMIT {
                return Err("The file is too large to read.".into());
            }
            let text = String::from_utf8_lossy(&bytes);
            if looks_like_secret(&text) {
                return Ok("file redacted".into());
            }
            Ok(clip_text(&text))
        }
        "write" => {
            let path = resolve(home, action.app.as_deref().unwrap_or(raw), false)?;
            if forbidden_name(&path) {
                return Err("That path is private and was not written.".into());
            }
            let text = action.text.as_deref().unwrap_or("");
            if text.len() > READ_LIMIT || looks_like_secret(text) {
                return Err("Refusing to write a secret or an oversized file.".into());
            }
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).map_err(|err| err.to_string())?;
            }
            fs::write(&path, text).map_err(|err| err.to_string())?;
            Ok(format!("wrote {}", path.display()))
        }
        _ => Err("File actions are list, read, or write.".into()),
    }
}

fn read_clipboard() -> Result<String, String> {
    if !cfg!(target_os = "macos") {
        return Err("Clipboard is available on macOS.".into());
    }
    let output = Command::new("pbpaste").output().map_err(|err| err.to_string())?;
    if !output.status.success() {
        return Err("Could not read the clipboard.".into());
    }
    Ok(String::from_utf8_lossy(&output.stdout).chars().take(4_000).collect())
}

fn write_clipboard(text: &str) -> Result<(), String> {
    if !cfg!(target_os = "macos") {
        return Err("Clipboard is available on macOS.".into());
    }
    let mut child = Command::new("pbcopy").stdin(std::process::Stdio::piped()).spawn().map_err(|err| err.to_string())?;
    use std::io::Write;
    child
        .stdin
        .as_mut()
        .ok_or_else(|| "Clipboard pipe failed.".to_string())?
        .write_all(text.as_bytes())
        .map_err(|err| err.to_string())?;
    let status = child.wait().map_err(|err| err.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err("Could not set the clipboard.".into())
    }
}

fn home_dir() -> Result<PathBuf, String> {
    std::env::var("HOME").map(PathBuf::from).map_err(|_| "HOME is not set.".to_string())
}

fn resolve(home: &Path, raw: &str, must_exist: bool) -> Result<PathBuf, String> {
    if raw.contains('\0') || raw.contains('\n') {
        return Err("The path is not valid.".into());
    }
    let relative = Path::new(raw);
    if relative.components().any(|part| matches!(part, Component::ParentDir)) {
        return Err("The path cannot contain '..'.".into());
    }
    let joined = if relative.is_absolute() {
        relative.to_path_buf()
    } else {
        home.join(relative)
    };
    let check = if must_exist {
        joined.canonicalize().map_err(|_| "The path does not exist.".to_string())?
    } else if joined.exists() {
        joined.canonicalize().map_err(|err| err.to_string())?
    } else {
        let parent = joined.parent().unwrap_or(home);
        let parent = if parent.exists() {
            parent.canonicalize().map_err(|err| err.to_string())?
        } else {
            parent.to_path_buf()
        };
        parent.join(joined.file_name().unwrap_or_default())
    };
    let home = home.canonicalize().unwrap_or_else(|_| home.to_path_buf());
    if !check.starts_with(&home) {
        return Err("The path is outside the home directory.".into());
    }
    Ok(check)
}

fn forbidden_name(path: &Path) -> bool {
    let text = path.to_string_lossy().to_ascii_lowercase();
    text.contains("/.ssh/")
        || text.contains("/.aegis/")
        || text.contains("/keychains/")
        || text.contains("/cookies/")
        || text.ends_with(".pem")
        || text.ends_with(".key")
}

fn clip_text(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.chars().count() <= 500 {
        trimmed.to_string()
    } else {
        format!("{}…", trimmed.chars().take(500).collect::<String>())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_write_stays_in_home_and_skips_secrets() {
        let root = std::env::temp_dir().join(format!("aegis-desk-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("notes")).unwrap();
        let mut write = Action::new("file");
        write.key = Some("write".into());
        write.app = Some("notes/today.txt".into());
        write.text = Some("agenda".into());
        let wrote = file_op_under(&root, &write).unwrap();
        assert!(wrote.contains("today.txt"));
        assert_eq!(fs::read_to_string(root.join("notes/today.txt")).unwrap(), "agenda");

        let mut escape = Action::new("file");
        escape.key = Some("read".into());
        escape.app = Some("../secret".into());
        assert!(file_op_under(&root, &escape).is_err());

        let mut key = Action::new("file");
        key.key = Some("write".into());
        key.app = Some("notes/id.txt".into());
        key.text = Some("api_key=sk-live-abcdef".into());
        assert!(file_op_under(&root, &key).is_err());
        let _ = fs::remove_dir_all(&root);
    }
}
