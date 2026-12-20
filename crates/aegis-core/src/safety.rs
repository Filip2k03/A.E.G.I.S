//! Action gate. Blocked actions are never executed. Confirm actions need a person.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Risk {
    Safe,
    Confirm,
    Blocked,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Action {
    pub kind: String,
    pub x: Option<i32>,
    pub y: Option<i32>,
    pub text: Option<String>,
    pub key: Option<String>,
    pub modifiers: Vec<String>,
    pub app: Option<String>,
    pub reason: String,
    pub secret: bool,
    pub dx: Option<i32>,
    pub dy: Option<i32>,
    pub seconds: Option<f64>,
}

impl Action {
    pub fn new(kind: impl Into<String>) -> Self {
        Self {
            kind: kind.into(),
            x: None,
            y: None,
            text: None,
            key: None,
            modifiers: Vec::new(),
            app: None,
            reason: String::new(),
            secret: false,
            dx: None,
            dy: None,
            seconds: None,
        }
    }
}

const CONFIRM_TERMS: &[&str] = &[
    "send", "submit", "delete", "remove", "erase", "trash", "pay", "purchase", "buy",
    "checkout", "transfer", "wire", "authorize", "sign in", "log in", "login", "password",
    "passwd", "format", "empty trash", "permanently",
];

pub fn assess(action: &Action, focused_secure: Option<bool>) -> (Risk, String) {
    let kind = action.kind.to_ascii_lowercase();
    if !matches!(
        kind.as_str(),
        "click"
            | "double_click"
            | "right_click"
            | "move"
            | "drag"
            | "type"
            | "set_value"
            | "key"
            | "scroll"
            | "open_app"
            | "wait"
            | "ax_press"
            | "window"
            | "switch_app"
            | "clipboard"
            | "file"
    ) {
        return (Risk::Blocked, format!("Unknown action kind '{kind}'."));
    }
    if action.secret || action.text.as_deref().is_some_and(looks_like_secret) {
        return (
            Risk::Blocked,
            "Refusing to type or submit a password, key, or card number.".into(),
        );
    }
    if kind == "clipboard" {
        let op = action.key.as_deref().unwrap_or("").to_ascii_lowercase();
        if op != "get" && op != "set" {
            return (Risk::Blocked, "Clipboard needs key get or set.".into());
        }
        if op == "set" {
            return (Risk::Confirm, "Copying text to the clipboard can expose it.".into());
        }
    }
    if kind == "file" {
        let op = action.key.as_deref().unwrap_or("").to_ascii_lowercase();
        if op != "list" && op != "read" && op != "write" {
            return (Risk::Blocked, "File actions are list, read, or write. Delete is refused.".into());
        }
        if op == "write" {
            return (Risk::Confirm, "Writing a file changes the disk.".into());
        }
    }
    let typing = kind == "type" || kind == "set_value" || kind == "key";
    if typing && focused_secure == Some(true) {
        return (
            Risk::Blocked,
            "The focused control is a secure password field.".into(),
        );
    }
    if is_paste(action) && focused_secure != Some(false) {
        return (
            Risk::Blocked,
            "Refusing to paste into a field that may be a password.".into(),
        );
    }
    if typing && focused_secure.is_none() && blob(action).contains("password") {
        return (
            Risk::Blocked,
            "Refusing to type into a field that may be a password.".into(),
        );
    }
    if kind == "window" && action.key.as_deref().unwrap_or("").eq_ignore_ascii_case("close") {
        return (Risk::Confirm, "Closing a window can discard unsaved work.".into());
    }
    if kind == "key" && destructive_shortcut(action) {
        return (Risk::Confirm, "This shortcut can delete or send.".into());
    }
    let hay = blob(action);
    if CONFIRM_TERMS.iter().any(|term| hay.contains(term)) {
        return (
            Risk::Confirm,
            "This may send, delete, pay, sign in, or discard data.".into(),
        );
    }
    if (kind == "type" || kind == "set_value") && focused_secure.is_none() {
        return (
            Risk::Confirm,
            "Could not verify that the focused field is not a password field.".into(),
        );
    }
    (Risk::Safe, String::new())
}

pub fn looks_like_secret(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    if lower.contains("api_key")
        || lower.contains("api key")
        || lower.contains("begin private key")
        || lower.contains("begin rsa")
        || lower.contains("password=")
    {
        return true;
    }
    let digits: String = text.chars().filter(|ch| ch.is_ascii_digit()).collect();
    digits.len() >= 13 && digits.len() <= 19 && text.chars().filter(|ch| !ch.is_ascii_digit() && *ch != ' ' && *ch != '-').count() == 0
}

fn blob(action: &Action) -> String {
    format!(
        "{} {} {} {} {}",
        action.reason,
        action.text.as_deref().unwrap_or(""),
        action.app.as_deref().unwrap_or(""),
        action.key.as_deref().unwrap_or(""),
        action.kind
    )
    .to_ascii_lowercase()
}

fn is_paste(action: &Action) -> bool {
    if !action.kind.eq_ignore_ascii_case("key") {
        return false;
    }
    let key = action.key.as_deref().unwrap_or("");
    if !key.eq_ignore_ascii_case("v") {
        return false;
    }
    action.modifiers.iter().any(|modifier| {
        modifier.eq_ignore_ascii_case("command")
            || modifier.eq_ignore_ascii_case("cmd")
            || modifier.eq_ignore_ascii_case("control")
            || modifier.eq_ignore_ascii_case("ctrl")
    })
}

fn destructive_shortcut(action: &Action) -> bool {
    let key = action.key.as_deref().unwrap_or("").to_ascii_lowercase();
    let command = action.modifiers.iter().any(|m| m.eq_ignore_ascii_case("command") || m == "cmd");
    command && matches!(key.as_str(), "delete" | "forwarddelete" | "return" | "enter")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_field_is_blocked() {
        let mut action = Action::new("type");
        action.text = Some("correct horse".into());
        let (risk, _) = assess(&action, Some(true));
        assert_eq!(risk, Risk::Blocked);
        let mut key = Action::new("key");
        key.key = Some("a".into());
        assert_eq!(assess(&key, Some(true)).0, Risk::Blocked);
        let mut paste = Action::new("key");
        paste.key = Some("v".into());
        paste.modifiers = vec!["command".into()];
        assert_eq!(assess(&paste, None).0, Risk::Blocked);
        paste.reason = "Paste the note".into();
        assert_eq!(assess(&paste, Some(false)).0, Risk::Safe);
    }

    #[test]
    fn secret_text_is_blocked() {
        let mut action = Action::new("type");
        action.text = Some("api_key=sk-live-abcdef".into());
        action.reason = "paste the credential".into();
        let (risk, _) = assess(&action, Some(false));
        assert_eq!(risk, Risk::Blocked);
    }

    #[test]
    fn send_confirms() {
        let mut action = Action::new("key");
        action.key = Some("return".into());
        action.reason = "Send the email".into();
        let (risk, _) = assess(&action, Some(false));
        assert_eq!(risk, Risk::Confirm);
    }

    #[test]
    fn window_close_confirms_and_press_is_known() {
        let mut close = Action::new("window");
        close.key = Some("close".into());
        assert_eq!(assess(&close, None).0, Risk::Confirm);
        let mut press = Action::new("ax_press");
        press.reason = "Press Save".into();
        assert_eq!(assess(&press, Some(false)).0, Risk::Safe);
        let drag = Action::new("drag");
        assert_eq!(assess(&drag, None).0, Risk::Safe);
    }

    #[test]
    fn clipboard_and_files_stay_gated() {
        let mut get = Action::new("clipboard");
        get.key = Some("get".into());
        assert_eq!(assess(&get, None).0, Risk::Safe);
        let mut set = Action::new("clipboard");
        set.key = Some("set".into());
        set.text = Some("api_key=sk-live-abcdef".into());
        assert_eq!(assess(&set, Some(false)).0, Risk::Blocked);
        let mut write = Action::new("file");
        write.key = Some("write".into());
        write.app = Some("notes/today.txt".into());
        write.text = Some("agenda".into());
        assert_eq!(assess(&write, None).0, Risk::Confirm);
        let mut remove = Action::new("file");
        remove.key = Some("delete".into());
        assert_eq!(assess(&remove, None).0, Risk::Blocked);
    }

    #[test]
    fn ordinary_click_is_safe() {
        let mut action = Action::new("click");
        action.x = Some(10);
        action.y = Some(12);
        action.reason = "Focus the search field".into();
        let (risk, _) = assess(&action, Some(false));
        assert_eq!(risk, Risk::Safe);
    }
}
