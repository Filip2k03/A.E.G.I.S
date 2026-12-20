//! The brain never injects input. Only the menu-bar app can.

use aegis_core::{Action, Mode, Risk};

pub fn describe(action: &Action, risk: &Risk, reason: &str) -> String {
    format!(
        "{} {}{} — {} {}",
        risk_word(risk),
        action.kind,
        detail(action),
        action.reason,
        reason
    )
}

fn detail(action: &Action) -> String {
    match action.kind.as_str() {
        "scroll" => format!(" dx {} dy {}", action.dx.unwrap_or(0), action.dy.unwrap_or(0)),
        "open_app" | "switch_app" => trailing(action.app.as_deref()),
        "clipboard" | "window" | "key" => trailing(action.key.as_deref()),
        "file" => format!(
            " {} {}",
            action.key.as_deref().unwrap_or("file"),
            action.app.as_deref().unwrap_or("")
        ),
        "wait" => format!(" {:.1}s", action.seconds.unwrap_or(0.0)),
        "ax_press" if action.x.is_none() && action.y.is_none() => {
            format!("{}{}", trailing(action.text.as_deref()), trailing(action.app.as_deref()))
        }
        "click" | "double_click" | "right_click" | "move" | "drag" | "ax_press" => {
            format!(" at ({}, {})", action.x.unwrap_or(-1), action.y.unwrap_or(-1))
        }
        _ => String::new(),
    }
}

fn trailing(value: Option<&str>) -> String {
    match value {
        Some(text) if !text.is_empty() => format!(" {text}"),
        _ => String::new(),
    }
}

fn risk_word(risk: &Risk) -> &'static str {
    match risk {
        Risk::Safe => "safe",
        Risk::Confirm => "confirm",
        Risk::Blocked => "blocked",
    }
}

/// Dry-run and guide report that nothing ran. Executing modes still do not
/// inject here; the menu-bar process is the only one allowed to.
pub fn execute(_action: &Action, mode: Mode) -> Result<bool, String> {
    if !mode.executes() {
        return Ok(false);
    }
    Err("The menu-bar app is the only process that can capture or inject.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn background_click_does_not_spawn() {
        let mut action = Action::new("click");
        action.x = Some(1);
        action.y = Some(1);
        let err = execute(&action, Mode::Background).unwrap_err();
        assert!(err.contains("menu-bar"));
    }

    #[test]
    fn drive_click_does_not_spawn() {
        let mut action = Action::new("click");
        action.x = Some(1);
        action.y = Some(1);
        let err = execute(&action, Mode::Drive).unwrap_err();
        assert!(err.contains("menu-bar"));
    }

    #[test]
    fn dry_run_click_does_not_spawn() {
        let mut action = Action::new("click");
        action.x = Some(1);
        action.y = Some(1);
        assert_eq!(execute(&action, Mode::DryRun).unwrap(), false);
    }

    #[test]
    fn log_line_names_scroll_and_app_switch() {
        let mut scroll = Action::new("scroll");
        scroll.dx = Some(0);
        scroll.dy = Some(-3);
        scroll.reason = "smoke".into();
        assert!(describe(&scroll, &Risk::Safe, "").contains("dx 0 dy -3"));
        let mut switched = Action::new("switch_app");
        switched.app = Some("Notes".into());
        assert!(describe(&switched, &Risk::Safe, "").contains("switch_app Notes"));
    }
}
