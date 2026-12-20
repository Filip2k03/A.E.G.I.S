//! One request. Dry-run describes an action. Confirm is never self-approved.
//! A screen phrase never injects unless a menu-bar client has announced capture.

use std::time::Duration;

use aegis_core::{assess, complete, complete_with, decode_base64, Action, Mode, Risk};
use serde_json::{json, Value};

use crate::bridge::Bridge;
use crate::screen;
use crate::state::Shared;

const REPLY: &str = "You are A.E.G.I.S., a local executive assistant. Reply in plain sentences. \
Be brief. Do not wrap the answer in JSON. Never include a password, key, or card number.";

const DELEGATE: &str = "You are A.E.G.I.S. answering through a named collaborator. Reply in plain sentences. \
Do not return an action, a click, or a tool call. Never include a password, key, or card number.";

const SCREEN: &str = "You are A.E.G.I.S. You control the user's Mac one step at a time. \
You are given the current screenshot and the goal. Reply with JSON only, no markdown: \
{\"say\":\"short spoken line\",\"done\":false,\"actions\":[{\"kind\":\"click\",\"x\":120,\"y\":80,\"reason\":\"why\"}]} \
kind is one of: click, double_click, right_click, move, drag, type, set_value, key, scroll, open_app, switch_app, wait, ax_press, window, clipboard, file. \
Coordinates are pixels from the top-left of the screenshot. \
type uses text. key uses key and optional modifiers (command, shift, option, control). \
scroll uses dx and dy in lines (positive dy scrolls up). open_app and switch_app use app. \
window uses key raise, minimize, or close, and text as a title fragment. \
clipboard uses key get or set, and text when setting. file uses key list, read, or write, app as a path under the home directory, and text as the write body. \
wait uses seconds. Set secret true only to refuse a password. Never put a password, key, or card number in text. \
Prefer ax_press, switch_app, or open_app when the control or app name is known. Use a click only when you need a point. \
say is one short sentence, calm and precise: what you see, then the one next action. \
Prefer one action. After open_app or switch_app, look again before you type. \
Set done true only when the screen shows the goal is finished. \
If you only need to speak, return an empty actions list and done true.";

const NEED_MENU: &str = "The menu-bar app has to be running to see the screen. Nothing was clicked.";
const NEED_PERMISSION: &str = "Capture off. Grant Accessibility and Screen Recording to the Aegis.app shown in the permissions dialog, then quit and reopen.";
const CHROME_BUNDLE_ID: &str = "com.google.Chrome";
const MAX_PNG: usize = 4_000_000;
const MAX_PNG_B64: usize = 6_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    Reply,
    Screen,
    Optimize,
    Recommend,
    DelegateGrok,
    DelegateChatgpt,
}

pub struct Step {
    pub say: String,
    pub done: bool,
    pub actions: Vec<Action>,
}

pub async fn handle_text(shared: &Shared, bridge: Option<&Bridge>, text: &str, approve_confirm: bool) -> String {
    let text = text.trim();
    if text.is_empty() {
        return "Nothing was said.".into();
    }
    if shared.inner.lock().await.stopped {
        return "Stopped. Resume before the next request.".into();
    }
    set_status(shared, bridge, "thinking").await;
    if is_app_list(text) {
        let reply = apps_summary(bridge).await;
        store_reply(shared, &reply).await;
        speak(shared, bridge, &reply).await;
        set_status(shared, bridge, "idle").await;
        return reply;
    }
    if let Some(bridge) = bridge {
        bridge.broadcast(&json!({"type": "speech_stop"})).await;
        bridge
            .broadcast(&json!({"type": "transcript", "role": "user", "text": text, "final": true}))
            .await;
    }
    let outcome = match route_of(text) {
        Route::Screen => screen_turn(shared, bridge, text, approve_confirm).await,
        Route::DelegateGrok => {
            let profile = shared.config.grok_model.clone();
            reply_with(shared, bridge, &profile, DELEGATE, text).await
        }
        Route::DelegateChatgpt => {
            let profile = shared.config.chatgpt_model.clone();
            reply_with(shared, bridge, &profile, DELEGATE, text).await
        }
        Route::Optimize => optimize(shared, bridge, text).await,
        Route::Recommend => recommend(shared, bridge, text).await,
        Route::Reply => {
            let profile = runtime_config(shared).await.fast;
            reply_with(shared, bridge, &profile, REPLY, text).await
        }
    };
    if shared.inner.lock().await.stopped {
        set_status(shared, bridge, "stopped").await;
    } else {
        set_status(shared, bridge, "idle").await;
    }
    outcome
}

async fn reply_with(shared: &Shared, bridge: Option<&Bridge>, profile: &str, system: &str, text: &str) -> String {
    let reply = match complete(&shared.config, profile, system, text).await {
        Ok(reply) => reply,
        Err(err) => {
            let message = err.0;
            if let Some(bridge) = bridge {
                bridge.broadcast(&json!({"type": "error", "message": message})).await;
            }
            return message;
        }
    };
    if shared.inner.lock().await.stopped {
        return "Stopped.".into();
    }
    {
        let mut session = shared.inner.lock().await;
        session.last_reply = reply.clone();
    }
    speak(shared, bridge, &reply).await;
    reply
}

async fn screen_turn(shared: &Shared, bridge: Option<&Bridge>, goal: &str, approve_confirm: bool) -> String {
    let Some(bridge) = bridge else {
        speak(shared, None, NEED_MENU).await;
        return NEED_MENU.into();
    };
    if let Some(done) = direct_desktop(shared, bridge, goal, approve_confirm).await {
        return done;
    }
    let config = runtime_config(shared).await;
    let steps = config.max_steps.clamp(1, 8);
    let mut notes = String::new();
    let mut last = String::new();
    for step in 1..=steps {
        if shared.inner.lock().await.stopped {
            return "Stopped.".into();
        }
        set_status(shared, Some(bridge), "looking").await;
        match ax_step(shared, bridge, &config, goal, step, steps, &mut notes, approve_confirm).await {
            AxLook::Done(text) => return text,
            AxLook::More => continue,
            AxLook::Shot => {}
        }
        if !bridge.has_capture().await {
            let message = if bridge.any_client().await { NEED_PERMISSION } else { NEED_MENU };
            speak(shared, Some(bridge), message).await;
            return message.into();
        }
        let png = match take_screenshot(bridge, &config.capture_scope).await {
            Ok(png) => png,
            Err(err) => {
                speak(shared, Some(bridge), &err).await;
                store_reply(shared, &err).await;
                return err;
            }
        };
        let prompt = format!("Goal: {goal}\nStep {step} of {steps}.\nPrior actions:\n{notes}");
        let reply = complete_with(&config, &config.planner, SCREEN, &prompt, Some(&png)).await;
        drop(png);
        let reply = match reply {
            Ok(reply) => reply,
            Err(err) => {
                let message = err.0;
                bridge.broadcast(&json!({"type": "error", "message": message})).await;
                store_reply(shared, &message).await;
                return message;
            }
        };
        if shared.inner.lock().await.stopped {
            return "Stopped.".into();
        }
        let parsed = parse_step(&reply);
        if parsed.actions.is_empty() {
            let spoken = if parsed.say.is_empty() { reply.trim().to_string() } else { parsed.say.clone() };
            if !spoken.is_empty() {
                speak(shared, Some(bridge), &spoken).await;
                last = spoken;
            }
            store_reply(shared, &last).await;
            if parsed.done {
                return last;
            }
            continue;
        }
        match run_actions(shared, bridge, &parsed, &mut notes, approve_confirm).await {
            StepEnd::Done(text) => return text,
            StepEnd::Next(text) => last = text,
        }
    }
    let report = if last.is_empty() {
        "I stopped at the step limit. Nothing else was done.".to_string()
    } else {
        format!("That's the end of this turn. {last}")
    };
    speak(shared, Some(bridge), &report).await;
    store_reply(shared, &report).await;
    report
}

enum StepEnd {
    Done(String),
    Next(String),
}

async fn run_actions(
    shared: &Shared,
    bridge: &Bridge,
    parsed: &Step,
    notes: &mut String,
    approve_confirm: bool,
) -> StepEnd {
    let mut last = parsed.say.clone();
    if !parsed.say.is_empty() {
        speak(shared, Some(bridge), &parsed.say).await;
    }
    for action in &parsed.actions {
        if shared.inner.lock().await.stopped {
            return StepEnd::Done("Stopped.".into());
        }
        set_status(shared, Some(bridge), "acting").await;
        let outcome = gate(shared, Some(bridge), action, approve_confirm).await;
        if notes.is_empty() {
            *notes = outcome.clone();
        } else {
            notes.push('\n');
            notes.push_str(&outcome);
        }
        last = outcome.clone();
        store_reply(shared, &outcome).await;
        speak(shared, Some(bridge), &outcome).await;
        if !step_continues(&outcome) {
            return StepEnd::Done(outcome);
        }
        if matches!(action.kind.as_str(), "open_app" | "switch_app") {
            tokio::time::sleep(Duration::from_millis(400)).await;
        }
    }
    if parsed.done {
        StepEnd::Done(last)
    } else {
        StepEnd::Next(last)
    }
}

const AX_PLAN: &str = "You are A.E.G.I.S. You can see an accessibility tree, not a screenshot. \
Reply with JSON only: {\"say\":\"one short sentence\",\"done\":false,\"actions\":[{\"kind\":\"ax_press\",\"app\":\"Safari\",\"text\":\"Reload\",\"reason\":\"why\"}]}. \
Use ax_press, switch_app, open_app, key, type, or wait when the tree names the control. \
If you need a coordinate, reply {\"need_shot\":true,\"say\":\"I need the screen.\"} and no actions. \
Never invent a password.";

enum AxLook {
    Done(String),
    More,
    Shot,
}

async fn ax_step(
    shared: &Shared,
    bridge: &Bridge,
    config: &aegis_core::Config,
    goal: &str,
    step: u8,
    steps: u8,
    notes: &mut String,
    approve_confirm: bool,
) -> AxLook {
    let apps = running_apps(bridge).await.unwrap_or_default();
    let chrome = apps.iter().find(|app| {
        app.get("front").and_then(Value::as_bool) == Some(true) && is_chrome(app)
    });
    let target = chrome.map_or_else(
        || json!({"op": "tree", "depth": 2}),
        |app| chrome_tree_query(app),
    );
    let Ok(tree) = bridge.request("ax_query", target, Duration::from_secs(2)).await else {
        return AxLook::Shot;
    };
    if tree.get("ok").and_then(Value::as_bool) == Some(false) {
        return AxLook::Shot;
    }
    let mut nodes = tree.get("nodes").and_then(Value::as_array).cloned().unwrap_or_default();
    if nodes.is_empty() {
        return AxLook::Shot;
    }
    if chrome.is_some() {
        nodes.sort_by_key(|node| node.get("web").and_then(Value::as_bool) != Some(true));
    }
    let chrome_windows = if let Some(app) = chrome {
        bridge
            .request("ax_query", json!({"op": "windows", "pid": app.get("pid")}), Duration::from_secs(2))
            .await
            .ok()
    } else {
        None
    };
    let mut clipped = String::new();
    for node in nodes {
        let line = node.to_string();
        if clipped.len() + line.len() + 1 > 3200 {
            break;
        }
        clipped.push_str(&line);
        clipped.push('\n');
    }
    let target = if chrome.is_some() {
        let front_window = tree.get("window").and_then(Value::as_str).unwrap_or("");
        let listed = chrome_windows.as_ref().map(chrome_windows_line).unwrap_or_default();
        format!(
            "Google Chrome is frontmost. Front window: {front_window}. {listed} Prefer ax_press with the exact title of a button, field, or link in this window. If the target is ambiguous, ask for its label."
        )
    } else {
        String::new()
    };
    let prompt = format!("Goal: {goal}\n{target}\nStep {step} of {steps}.\nTree:\n{clipped}\nPrior actions:\n{notes}");
    let Ok(reply) = complete_with(config, &config.fast, AX_PLAN, &prompt, None).await else {
        return AxLook::Shot;
    };
    if reply.contains("need_shot") {
        return AxLook::Shot;
    }
    let mut parsed = parse_step(&reply);
    if chrome.is_some() {
        for action in &mut parsed.actions {
            if action.kind.eq_ignore_ascii_case("ax_press") && action.app.is_none() {
                action.app = Some(CHROME_BUNDLE_ID.into());
            }
        }
    }
    if !usable_without_shot(&parsed) {
        return AxLook::Shot;
    }
    match run_actions(shared, bridge, &parsed, notes, approve_confirm).await {
        StepEnd::Done(text) => AxLook::Done(text),
        StepEnd::Next(_) => AxLook::More,
    }
}

enum Direct {
    Focus(String),
    Open(String),
    Press { app: String, query: String },
}

async fn direct_desktop(shared: &Shared, bridge: &Bridge, goal: &str, approve_confirm: bool) -> Option<String> {
    let direct = direct_goal(goal)?;
    set_status(shared, Some(bridge), "acting").await;
    let mut single_button = false;
    let (kind, app, text, reason) = match direct {
        Direct::Focus(name) => {
            let resolved = resolve_app_name(bridge, &name).await;
            let kind = if resolved.is_some() { "switch_app" } else { "open_app" };
            let app = resolved.unwrap_or(name);
            (kind, app.clone(), None, format!("focus {app}"))
        }
        Direct::Open(name) => {
            let app = resolve_app_name(bridge, &name).await.unwrap_or(name);
            ("open_app", app.clone(), None, format!("open {app}"))
        }
        Direct::Press { app, query } => {
            let apps = running_apps(bridge).await.unwrap_or_default();
            let Some(resolved) = best_app(&apps, &app) else {
                let message = format!("I don't see {app} running. Nothing was clicked.");
                speak(shared, Some(bridge), &message).await;
                store_reply(shared, &message).await;
                return Some(message);
            };
            let target = if is_chrome(resolved) { CHROME_BUNDLE_ID } else { app_name(resolved) };
            let query = if query == "button" {
                if is_chrome(resolved) && !bridge.has_capture().await {
                    speak(shared, Some(bridge), NEED_PERMISSION).await;
                    store_reply(shared, NEED_PERMISSION).await;
                    return Some(NEED_PERMISSION.into());
                }
                let title = if is_chrome(resolved) {
                    bridge
                        .request("ax_query", chrome_tree_query(resolved), Duration::from_secs(2))
                        .await
                        .ok()
                        .as_ref()
                        .and_then(single_web_button)
                } else {
                    None
                };
                let Some(title) = title else {
                    let message = format!("Which button in {}? Say its label.", app_name(resolved));
                    speak(shared, Some(bridge), &message).await;
                    store_reply(shared, &message).await;
                    return Some(message);
                };
                single_button = true;
                title
            } else {
                query
            };
            ("ax_press", target.into(), Some(query.clone()), format!("press {query}"))
        }
    };
    let mut action = Action::new(kind);
    action.app = Some(app);
    if single_button {
        action.key = Some("single_web_button".into());
    }
    action.text = text;
    action.reason = reason;
    let outcome = gate(shared, Some(bridge), &action, approve_confirm).await;
    store_reply(shared, &outcome).await;
    Some(outcome)
}

async fn running_apps(bridge: &Bridge) -> Result<Vec<Value>, String> {
    let value = bridge
        .request("ax_query", json!({"op": "apps", "include_windows": false}), Duration::from_secs(2))
        .await?;
    Ok(value.get("apps").and_then(Value::as_array).cloned().unwrap_or_default())
}

async fn resolve_app_name(bridge: &Bridge, needle: &str) -> Option<String> {
    let apps = running_apps(bridge).await.ok()?;
    best_app(&apps, needle).map(|app| app_name(app).to_string())
}

fn app_name(app: &Value) -> &str {
    app.get("name").and_then(Value::as_str).unwrap_or("")
}

fn app_bundle(app: &Value) -> &str {
    app.get("bundle_id").and_then(Value::as_str).unwrap_or("")
}

fn best_app<'a>(apps: &'a [Value], needle: &str) -> Option<&'a Value> {
    let needle = needle.trim().to_ascii_lowercase();
    let mut best = None;
    let mut best_score = 0;
    for app in apps.iter().filter(|app| !app_name(app).is_empty()) {
        let score = score_app(app_name(app), app_bundle(app), &needle);
        if score > best_score {
            best = Some(app);
            best_score = score;
        }
    }
    best
}

fn is_chrome(app: &Value) -> bool {
    app_bundle(app).eq_ignore_ascii_case(CHROME_BUNDLE_ID)
}

fn chrome_tree_query(app: &Value) -> Value {
    json!({"op": "tree", "scope": "chrome_window", "pid": app.get("pid")})
}

fn chrome_windows_line(value: &Value) -> String {
    let Some(list) = value.get("windows").and_then(Value::as_array) else {
        return String::new();
    };
    let titles: Vec<&str> = list
        .iter()
        .filter_map(|window| window.get("title").and_then(Value::as_str))
        .filter(|title| !title.is_empty())
        .take(8)
        .collect();
    if titles.is_empty() {
        String::new()
    } else {
        format!("Chrome windows: {}.", titles.join(" | "))
    }
}

fn single_web_button(tree: &Value) -> Option<String> {
    if tree.get("complete").and_then(Value::as_bool) != Some(true) {
        return None;
    }
    let mut buttons = tree.get("nodes")?.as_array()?.iter().filter(|node| {
        node.get("web").and_then(Value::as_bool) == Some(true)
            && node.get("role").and_then(Value::as_str) == Some("AXButton")
    });
    let title = buttons.next()?.get("title")?.as_str()?;
    (buttons.next().is_none() && !title.is_empty() && title.chars().count() < 180).then(|| title.to_string())
}

fn score_app(name: &str, bundle: &str, needle: &str) -> i32 {
    let title = name.to_ascii_lowercase();
    let bundle = bundle.to_ascii_lowercase();
    if title == needle || bundle == needle {
        return 100;
    }
    if bundle.rsplit('.').next() == Some(needle) {
        return 80;
    }
    if title.split_whitespace().any(|word| word == needle) {
        return 70;
    }
    if needle.len() >= 4 && (title.contains(needle) || bundle.contains(needle)) {
        return 50;
    }
    0
}

fn direct_goal(text: &str) -> Option<Direct> {
    let folded = text.split_whitespace().collect::<Vec<_>>().join(" ").to_ascii_lowercase();
    let lowered = folded.trim_matches(|ch: char| matches!(ch, '?' | '.' | '!' | ','));
    if lowered.contains(" and ") {
        return None;
    }
    for prefix in ["focus ", "switch to ", "activate "] {
        if let Some(name) = lowered.strip_prefix(prefix) {
            let name = name.trim().trim_end_matches(" forward").trim();
            if !name.is_empty() && !name.contains("click") {
                return Some(Direct::Focus(name.to_string()));
            }
        }
    }
    for prefix in ["open ", "launch "] {
        if let Some(name) = lowered.strip_prefix(prefix) {
            let name = name.trim();
            if !name.is_empty() && !name.contains("click") {
                return Some(Direct::Open(name.to_string()));
            }
        }
    }
    let rest = lowered.strip_prefix("click ")?.trim().trim_start_matches("the ");
    let (left, app) = rest.rsplit_once(" in ").or_else(|| rest.rsplit_once(" on "))?;
    let app = app.trim();
    let query = left.trim().trim_end_matches(" button").trim();
    if app.is_empty() || query.is_empty() || app.split_whitespace().count() > 4 {
        return None;
    }
    Some(Direct::Press { app: app.to_string(), query: query.to_string() })
}

fn usable_without_shot(step: &Step) -> bool {
    !step.actions.is_empty()
        && step.actions.iter().all(|action| {
            let kind = action.kind.to_ascii_lowercase();
            action.x.is_none()
                && action.y.is_none()
                && matches!(
                    kind.as_str(),
                    "ax_press" | "switch_app" | "open_app" | "key" | "type" | "set_value" | "wait" | "window" | "scroll"
                )
        })
}

pub async fn screenshot_b64(bridge: &Bridge, scope: &str) -> Result<String, String> {
    let bytes = take_screenshot(bridge, scope).await?;
    Ok(encode_base64(&bytes))
}

fn encode_base64(bytes: &[u8]) -> String {
    const TABLE: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    let mut index = 0;
    while index + 3 <= bytes.len() {
        let n = ((bytes[index] as u32) << 16) | ((bytes[index + 1] as u32) << 8) | bytes[index + 2] as u32;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(TABLE[((n >> 6) & 63) as usize] as char);
        out.push(TABLE[(n & 63) as usize] as char);
        index += 3;
    }
    if index < bytes.len() {
        let left = bytes.len() - index;
        let mut n = (bytes[index] as u32) << 16;
        if left == 2 {
            n |= (bytes[index + 1] as u32) << 8;
        }
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        if left == 2 {
            out.push(TABLE[((n >> 6) & 63) as usize] as char);
            out.push('=');
        } else {
            out.push('=');
            out.push('=');
        }
    }
    out
}

enum Hold {
    Observe,
    Stopped,
    Captures,
    Go,
}

/// Dry-run and guide never inject. A stop wins before a click. Screen actions need captures.
fn injection_hold(dry_run: bool, executes: bool, stopped: bool, captures: bool, kind: &str) -> Hold {
    if dry_run || !executes {
        return Hold::Observe;
    }
    if stopped {
        return Hold::Stopped;
    }
    if requires_capture(kind) && !captures {
        return Hold::Captures;
    }
    Hold::Go
}

fn requires_capture(kind: &str) -> bool {
    !matches!(kind, "clipboard" | "file" | "wait")
}

fn rust_capture_enabled() -> bool {
    std::env::var("AEGIS_CAPTURE_BACKEND")
        .ok()
        .is_some_and(|value| value.eq_ignore_ascii_case("screencapturekit"))
}

async fn take_screenshot(bridge: &Bridge, scope: &str) -> Result<Vec<u8>, String> {
    if !bridge.has_capture().await {
        return Err("captures are off. Nothing was captured.".into());
    }
    // Default: the menu-bar app owns Screen Recording and returns one PNG.
    // The helper's screencapturekit path is opt-in because it is a different signature.
    if rust_capture_enabled() {
        #[cfg(target_os = "macos")]
        {
            let owned = scope.to_string();
            return tokio::task::spawn_blocking(move || crate::capture_kit::capture_png(&owned))
                .await
                .map_err(|err| err.to_string())
                .and_then(|result| result);
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = scope;
            return Err("screencapturekit is only available on macOS.".into());
        }
    }
    let value = bridge
        .request("capture_request", json!({"scope": scope}), Duration::from_secs(8))
        .await?;
    if let Some(err) = value.get("error").and_then(Value::as_str) {
        return Err(format!("Screenshot failed: {err}"));
    }
    let encoded = value.get("png_b64").and_then(Value::as_str).unwrap_or("").to_string();
    drop(value);
    if encoded.is_empty() {
        return Err("The menu-bar app returned an empty screenshot.".into());
    }
    if encoded.len() > MAX_PNG_B64 {
        return Err("Screenshot is too large to send.".into());
    }
    let bytes = decode_base64(&encoded)?;
    drop(encoded);
    if bytes.len() > MAX_PNG {
        return Err("Screenshot is too large to send.".into());
    }
    Ok(bytes)
}

pub async fn gate(shared: &Shared, bridge: Option<&Bridge>, action: &Action, approve_confirm: bool) -> String {
    gate_with(shared, bridge, action, approve_confirm, false).await
}

pub async fn gate_with(
    shared: &Shared,
    bridge: Option<&Bridge>,
    action: &Action,
    approve_confirm: bool,
    dry_run: bool,
) -> String {
    let focused = focus_secure(bridge, &action.kind).await;
    let (mut risk, reason) = assess(action, focused);
    let confirm_level = shared.inner.lock().await.confirm.clone();
    risk = tighten(risk, &confirm_level, &action.kind);
    let preview = screen::describe(action, &risk, &reason);
    if let Some(bridge) = bridge {
        let mut body = json!({
            "type": "action_preview",
            "risk": risk_name(&risk),
            "summary": preview,
        });
        if let (Some(x), Some(y)) = (action.x, action.y) {
            body["x"] = json!(x as f64);
            body["y"] = json!(y as f64);
        }
        bridge.broadcast(&body).await;
    }
    {
        let mut session = shared.inner.lock().await;
        session.push_action(preview.clone());
        session.screen_note = preview.clone();
    }
    crate::runtime::append_action(&preview);
    if risk == Risk::Blocked {
        return format!("blocked: {reason}");
    }
    if risk == Risk::Confirm && !approve_confirm {
        let allowed = match bridge {
            Some(bridge) if bridge.any_client().await => confirm(bridge, &preview).await,
            Some(_) => false,
            None => false,
        };
        if !allowed {
            return format!("confirmation required and was not granted. {preview}");
        }
    }
    let captures = match bridge {
        Some(bridge) => bridge.has_capture().await,
        None => false,
    };
    let (mode, stopped) = {
        let session = shared.inner.lock().await;
        (session.mode, session.stopped)
    };
    match injection_hold(dry_run, mode.executes(), stopped, captures, &action.kind.to_ascii_lowercase()) {
        Hold::Observe => {
            let label = if dry_run { "dry_run" } else { mode.as_str() };
            return format!("{label}: {preview}");
        }
        Hold::Stopped => return "Stopped before the action.".into(),
        Hold::Captures => return format!("captures are off. Nothing was injected. {preview}"),
        Hold::Go => {}
    }
    match perform(bridge, action, mode).await {
        Ok(Some(detail)) if detail.is_empty() => format!("performed: {preview}"),
        Ok(Some(detail)) => format!("performed: {preview} {detail}"),
        Ok(None) => format!("not injected: {preview}"),
        Err(err) => format!("not performed: {err}. {preview}"),
    }
}

/// Suggest a repeated workflow and classify each step. Nothing is injected.
pub async fn optimize(shared: &Shared, bridge: Option<&Bridge>, text: &str) -> String {
    let text = text.trim();
    if text.is_empty() {
        return "Describe the workflow to optimize.".into();
    }
    if shared.inner.lock().await.stopped {
        return "Stopped. Resume before the next request.".into();
    }
    set_status(shared, bridge, "thinking").await;
    let config = runtime_config(shared).await;
    let system = "You plan a repeated Mac workflow for A.E.G.I.S. Reply with JSON only: \
{\"say\":\"one calm sentence\",\"actions\":[{\"kind\":\"switch_app\",\"app\":\"Notes\",\"reason\":\"why\"}]}. \
Use open_app, switch_app, window, ax_press, click, type, key, wait, clipboard, or file. \
At most six steps. Never include a password, key, or card number. \
The plan is a dry run. Do not claim that anything was clicked.";
    let reply = match complete(&config, &config.planner, system, text).await {
        Ok(reply) => reply,
        Err(err) => return err.0,
    };
    let step = parse_plan(&reply);
    finish_suggestion(shared, bridge, &step).await
}

/// One to three next actions. Nothing is injected.
pub async fn recommend(shared: &Shared, bridge: Option<&Bridge>, text: &str) -> String {
    if shared.inner.lock().await.stopped {
        return "Stopped. Resume before the next request.".into();
    }
    set_status(shared, bridge, "thinking").await;
    let (front, recent, last) = {
        let session = shared.inner.lock().await;
        let recent = session.actions.iter().take(5).cloned().collect::<Vec<_>>().join("\n");
        (session.front_app.clone(), recent, session.last_reply.clone())
    };
    let config = runtime_config(shared).await;
    let system = "You are A.E.G.I.S. The user asked what to do next. \
Suggest one to three concrete next actions. Tone: calm, precise, brief. \
Reply with JSON only: {\"say\":\"one or two sentences\",\"actions\":[{\"kind\":\"switch_app\",\"app\":\"Notes\",\"reason\":\"why\"}]}. \
At most three actions. This is a recommendation, not an injection. \
Do not claim that anything was clicked. Never include a password, key, or card number.";
    let request = format!("Front app: {front}\nRecent actions:\n{recent}\nLast reply: {last}\nRequest: {text}");
    let reply = match complete(&config, &config.fast, system, &request).await {
        Ok(reply) => reply,
        Err(err) => return err.0,
    };
    let mut step = parse_plan(&reply);
    step.actions.truncate(3);
    finish_suggestion(shared, bridge, &step).await
}

async fn finish_suggestion(shared: &Shared, bridge: Option<&Bridge>, step: &Step) -> String {
    let mut lines = Vec::new();
    if !step.say.is_empty() {
        lines.push(step.say.clone());
        speak(shared, bridge, &step.say).await;
    }
    if step.actions.is_empty() {
        lines.push("No actions were suggested.".into());
    }
    let confirm = config_confirm(shared).await;
    for action in &step.actions {
        let (mut risk, reason) = assess(action, None);
        risk = tighten(risk, &confirm, &action.kind);
        let preview = screen::describe(action, &risk, &reason);
        {
            let mut session = shared.inner.lock().await;
            session.push_action(format!("suggest: {preview}"));
            session.screen_note = preview.clone();
        }
        crate::runtime::append_action(&format!("suggest: {preview}"));
        lines.push(format!("dry_run: {preview}"));
        if risk == Risk::Blocked {
            lines.push(format!("blocked: {reason}"));
        }
    }
    let outcome = lines.join("\n");
    store_reply(shared, &outcome).await;
    if shared.inner.lock().await.stopped {
        set_status(shared, bridge, "stopped").await;
    } else {
        set_status(shared, bridge, "idle").await;
    }
    outcome
}

async fn config_confirm(shared: &Shared) -> String {
    shared.inner.lock().await.confirm.clone()
}

pub fn tighten(risk: Risk, confirm: &str, kind: &str) -> Risk {
    if risk == Risk::Blocked {
        return risk;
    }
    if confirm == "strict" && kind != "wait" && risk == Risk::Safe {
        return Risk::Confirm;
    }
    risk
}

async fn runtime_config(shared: &Shared) -> aegis_core::Config {
    let mut config = shared.config.as_ref().clone();
    let session = shared.inner.lock().await;
    config.capture_private = session.capture_private;
    config.fast = session.fast.clone();
    config.planner = session.planner.clone();
    config.wake = session.wake.clone();
    config.speak = session.speak;
    config
}

fn step_continues(outcome: &str) -> bool {
    outcome.starts_with("dry_run:")
        || outcome.starts_with("guide:")
        || outcome.starts_with("performed:")
        || outcome.starts_with("not injected:")
}

async fn focus_secure(bridge: Option<&Bridge>, kind: &str) -> Option<bool> {
    let Some(bridge) = bridge else {
        return None;
    };
    if !matches!(kind, "type" | "set_value" | "key") || !bridge.has_input().await {
        return None;
    }
    let value = bridge.request("query_focus", json!({}), Duration::from_secs(2)).await.ok()?;
    value.get("secure").and_then(Value::as_bool)
}

async fn confirm(bridge: &Bridge, summary: &str) -> bool {
    set_broadcast(bridge, "awaiting_confirmation").await;
    let value = bridge
        .request("confirm_request", json!({"summary": summary, "risk": "confirm"}), Duration::from_secs(120))
        .await;
    matches!(value, Ok(ref body) if body.get("approved").and_then(Value::as_bool) == Some(true))
}

async fn perform(bridge: Option<&Bridge>, action: &Action, mode: Mode) -> Result<Option<String>, String> {
    let kind = action.kind.to_ascii_lowercase();
    if matches!(kind.as_str(), "clipboard" | "file" | "switch_app") {
        let announced = match bridge {
            Some(bridge) => bridge.any_client().await,
            None => false,
        };
        if !announced {
            return Err("The menu-bar app has to be running. Nothing was changed.".into());
        }
    }
    if kind == "clipboard" {
        return crate::desktop::clipboard(action).map(Some);
    }
    if kind == "file" {
        return crate::desktop::file_op(action).map(Some);
    }
    if let Some(bridge) = bridge {
        if bridge.has_input().await {
            let pointer = if mode == Mode::Drive { "hid" } else { "ax" };
            let value = bridge
                .request(
                    "perform_action",
                    json!({
                        "restore_pointer": false,
                        "pointer": pointer,
                        "mode": mode.as_str(),
                        "action": action_json(action),
                    }),
                    Duration::from_secs(8),
                )
                .await?;
            if value.get("ok").and_then(Value::as_bool) == Some(false) {
                let detail = value.get("detail").and_then(Value::as_str).unwrap_or("The menu bar refused the action.");
                return Err(detail.to_string());
            }
            let executed = value.get("executed").and_then(Value::as_bool).unwrap_or(true);
            return Ok(executed.then(String::new));
        }
    }
    screen::execute(action, mode).map(|executed| executed.then(String::new))
}

fn action_json(action: &Action) -> Value {
    json!({
        "kind": action.kind,
        "x": action.x,
        "y": action.y,
        "text": action.text,
        "key": action.key,
        "modifiers": action.modifiers,
        "app": action.app,
        "reason": action.reason,
        "secret": action.secret,
        "dx": action.dx,
        "dy": action.dy,
        "seconds": action.seconds,
    })
}

async fn store_reply(shared: &Shared, text: &str) {
    shared.inner.lock().await.last_reply = text.to_string();
}

async fn speak(shared: &Shared, bridge: Option<&Bridge>, text: &str) {
    let speak = shared.inner.lock().await.speak;
    if !speak || text.is_empty() {
        return;
    }
    if let Some(bridge) = bridge {
        if bridge.has_speaker().await {
            bridge.broadcast(&json!({"type": "speech", "text": text})).await;
            bridge
                .broadcast(&json!({"type": "transcript", "role": "assistant", "text": text, "final": true}))
                .await;
            return;
        }
    }
    if cfg!(target_os = "macos") {
        let _ = std::process::Command::new("say").arg(text).spawn();
    }
}

async fn set_status(shared: &Shared, bridge: Option<&Bridge>, state: &str) {
    shared.inner.lock().await.status = state.to_string();
    if let Some(bridge) = bridge {
        set_broadcast(bridge, state).await;
    }
}

async fn set_broadcast(bridge: &Bridge, state: &str) {
    bridge.broadcast(&json!({"type": "status", "state": state})).await;
}

fn risk_name(risk: &Risk) -> &'static str {
    match risk {
        Risk::Safe => "safe",
        Risk::Confirm => "confirm",
        Risk::Blocked => "blocked",
    }
}

fn is_app_list(text: &str) -> bool {
    let folded = text.split_whitespace().collect::<Vec<_>>().join(" ").to_ascii_lowercase();
    let lowered = folded.trim_matches(|ch: char| matches!(ch, '?' | '.' | '!' | ','));
    matches!(
        lowered,
        "list apps"
            | "list applications"
            | "what apps are running"
            | "which apps are running"
            | "what applications are running"
            | "what is in front"
            | "what's in front"
            | "which app is in front"
            | "front app"
    )
}

async fn apps_summary(bridge: Option<&Bridge>) -> String {
    let Some(bridge) = bridge else {
        return "Open the menu-bar app to see which applications are running.".into();
    };
    let apps = match running_apps(bridge).await {
        Ok(apps) => apps,
        Err(err) => return err,
    };
    let mut front = "";
    let mut names = Vec::new();
    for app in apps.iter().take(20) {
        let Some(name) = app.get("name").and_then(Value::as_str).filter(|name| !name.is_empty()) else {
            continue;
        };
        if app.get("front").and_then(Value::as_bool) == Some(true) {
            front = name;
        }
        names.push(name);
    }
    if names.is_empty() {
        return "No regular applications are running.".into();
    }
    if front.is_empty() {
        format!("Running: {}", names.join(", "))
    } else {
        format!("Front: {front}. Running: {}", names.join(", "))
    }
}

pub fn route_of(text: &str) -> Route {
    let lowered = text.split_whitespace().collect::<Vec<_>>().join(" ").to_ascii_lowercase();
    if contains_phrase(
        &lowered,
        &["optimize this workflow", "optimize workflow", "optimise this workflow", "optimise workflow"],
    ) {
        return Route::Optimize;
    }
    if is_recommend(&lowered) {
        return Route::Recommend;
    }
    if contains_phrase(&lowered, &["ask grok", "use grok", "ask xai", "use xai"]) {
        return Route::DelegateGrok;
    }
    if contains_phrase(&lowered, &["ask chatgpt", "use chatgpt", "ask openai", "ask gpt"]) {
        return Route::DelegateChatgpt;
    }
    const HINTS: &[&str] = &[
        "click",
        "double-click",
        "double click",
        "right-click",
        "right click",
        "scroll",
        "open ",
        "launch ",
        "switch to",
        "type ",
        "press ",
        "on screen",
        "on the screen",
        "the button",
        "the menu",
        "clipboard",
        "minimize",
        "switch app",
    ];
    if HINTS.iter().any(|hint| lowered.contains(hint)) {
        return Route::Screen;
    }
    Route::Reply
}

fn is_recommend(text: &str) -> bool {
    let lowered = text.trim_matches(|ch: char| matches!(ch, '?' | '.' | '!' | ',')).to_ascii_lowercase();
    if lowered.contains("workflow") {
        return false;
    }
    matches!(
        lowered.as_str(),
        "what should i do next"
            | "what should i do"
            | "what next"
            | "what's next"
            | "whats next"
            | "recommend"
            | "any recommendations"
            | "what do you recommend"
            | "optimize this"
            | "optimise this"
    ) || lowered.starts_with("what should i do")
        || lowered.starts_with("optimize this")
        || lowered.starts_with("optimise this")
}

fn contains_phrase(text: &str, phrases: &[&str]) -> bool {
    phrases.iter().any(|phrase| text.contains(phrase))
}

pub fn extract_action(text: &str) -> Option<Action> {
    let value = json_object(text, false)?;
    action_from_value(&value)
}

pub fn parse_plan(text: &str) -> Step {
    parse_limited(text, 6)
}

pub fn parse_step(text: &str) -> Step {
    parse_limited(text, 2)
}

fn parse_limited(text: &str, max_actions: usize) -> Step {
    if let Some(action) = extract_action(text) {
        if let Some(value) = json_object(text, false) {
            if value.get("actions").is_none() {
                let done = value.get("done").and_then(Value::as_bool).unwrap_or(false);
                let say = value.get("say").and_then(Value::as_str).unwrap_or("").trim().to_string();
                return Step {
                    say,
                    done,
                    actions: vec![action],
                };
            }
        }
    }
    let Some(value) = json_object(text, true) else {
        return Step {
            say: text.trim().to_string(),
            done: true,
            actions: Vec::new(),
        };
    };
    let mut actions = Vec::new();
    if let Some(list) = value.get("actions").and_then(Value::as_array) {
        for item in list {
            if actions.len() == max_actions {
                break;
            }
            if let Some(action) = action_from_value(item) {
                actions.push(action);
            }
        }
    }
    let say = value.get("say").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let done = value.get("done").and_then(Value::as_bool).unwrap_or(actions.is_empty());
    Step { say, done, actions }
}

fn action_from_value(value: &Value) -> Option<Action> {
    let kind = value.get("kind").and_then(Value::as_str)?.trim().to_ascii_lowercase();
    if kind.is_empty() || kind == "done" {
        return None;
    }
    let mut action = Action::new(kind);
    action.x = number_i32(value, "x");
    action.y = number_i32(value, "y");
    action.dx = number_i32(value, "dx");
    action.dy = number_i32(value, "dy");
    action.seconds = value.get("seconds").and_then(Value::as_f64).filter(|n| n.is_finite()).or_else(|| {
        value.get("seconds").and_then(Value::as_i64).map(|n| n as f64)
    });
    action.text = value.get("text").and_then(Value::as_str).map(str::to_string);
    action.key = value.get("key").and_then(Value::as_str).map(str::to_string);
    action.app = value.get("app").and_then(Value::as_str).map(str::to_string);
    action.reason = value.get("reason").and_then(Value::as_str).unwrap_or("").to_string();
    action.secret = value.get("secret").and_then(Value::as_bool).unwrap_or(false);
    if let Some(list) = value.get("modifiers").and_then(Value::as_array) {
        action.modifiers = list
            .iter()
            .filter_map(Value::as_str)
            .take(8)
            .map(|item| item.chars().take(32).collect())
            .collect();
    }
    Some(action)
}

fn number_i32(value: &Value, key: &str) -> Option<i32> {
    let raw = value.get(key)?;
    if let Some(n) = raw.as_i64() {
        return i32::try_from(n).ok();
    }
    let n = raw.as_f64()?;
    if n.is_finite() && n >= i32::MIN as f64 && n <= i32::MAX as f64 {
        Some(n.round() as i32)
    } else {
        None
    }
}

/// `embedded` finds a JSON object inside prose. A bare action parser stays strict.
fn json_object(text: &str, embedded: bool) -> Option<Value> {
    let trimmed = text.trim();
    let body = trimmed
        .strip_prefix("```json")
        .or_else(|| trimmed.strip_prefix("```"))
        .unwrap_or(trimmed)
        .trim()
        .trim_end_matches("```")
        .trim();
    if body.starts_with('{') {
        if let Ok(Value::Object(map)) = serde_json::from_str::<Value>(body) {
            return Some(Value::Object(map));
        }
    }
    if !embedded {
        return None;
    }
    let start = body.find('{')?;
    let end = body.rfind('}')?;
    if end <= start {
        return None;
    }
    match serde_json::from_str::<Value>(&body[start..=end]) {
        Ok(Value::Object(map)) => Some(Value::Object(map)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prose_is_not_an_action() {
        assert!(extract_action("Look at {this} later.").is_none());
    }

    #[test]
    fn json_action_parses() {
        let action = extract_action(r#"{"kind":"click","x":12,"y":40,"reason":"Open the note"}"#).unwrap();
        assert_eq!(action.kind, "click");
        assert_eq!(action.x, Some(12));
        assert_eq!(action.reason, "Open the note");
    }

    #[test]
    fn route_keeps_questions_and_delegates_before_screen_words() {
        assert_eq!(route_of("What time is it?"), Route::Reply);
        assert_eq!(route_of("ask grok to click the save button"), Route::DelegateGrok);
        assert_eq!(route_of("please ask xai for a brief"), Route::DelegateGrok);
        assert_eq!(route_of("ask gpt to draft this"), Route::DelegateChatgpt);
        assert_eq!(route_of("click the button"), Route::Screen);
        assert_eq!(route_of("please open Safari"), Route::Screen);
        assert_eq!(route_of("optimize this workflow for my morning notes"), Route::Optimize);
        assert_eq!(route_of("what should I do next?"), Route::Recommend);
        assert_eq!(route_of("optimize this"), Route::Recommend);
        assert!(is_app_list("list apps"));
        assert!(is_app_list("What is in front?"));
        assert!(!is_app_list("open Safari"));
        assert!(matches!(direct_goal("focus Safari"), Some(Direct::Focus(_))));
        assert!(matches!(direct_goal("click the reload button in Chrome"), Some(Direct::Press { .. })));
        assert!(direct_goal("open Safari and click the address bar").is_none());
        assert_eq!(score_app("Google Chrome", "com.google.Chrome", "chrome"), 80);
        assert_eq!(score_app("Safari", "com.apple.Safari", "safari"), 100);
        let click = Action::new("click");
        let mut named = Action::new("ax_press");
        named.text = Some("Reload".into());
        named.app = Some("Safari".into());
        assert!(!usable_without_shot(&Step { say: String::new(), done: false, actions: vec![click] }));
        assert!(usable_without_shot(&Step { say: String::new(), done: false, actions: vec![named] }));
    }

    #[test]
    fn chrome_uses_the_app_list_and_requires_an_unambiguous_web_button() {
        let apps = [
            json!({"name": "Google Chrome Helper", "bundle_id": "com.google.Chrome.helper", "pid": 7}),
            json!({"name": "Google Chrome", "bundle_id": "com.google.Chrome", "pid": 13, "front": true}),
        ];
        let chrome = best_app(&apps, "Chrome").unwrap();
        assert!(is_chrome(chrome));
        assert_eq!(chrome_tree_query(chrome)["pid"], 13);
        let listed = chrome_windows_line(&json!({"windows": [{"title": "Inbox"}, {"title": ""}]}));
        assert_eq!(listed, "Chrome windows: Inbox.");

        let web = json!({"role": "AXButton", "title": "Continue", "web": true});
        let toolbar = json!({"role": "AXButton", "title": "Reload", "web": false});
        assert_eq!(
            single_web_button(&json!({"complete": true, "nodes": [web, toolbar]})).as_deref(),
            Some("Continue")
        );
        assert_eq!(single_web_button(&json!({"complete": true, "nodes": [web, web]})), None);
        assert_eq!(single_web_button(&json!({"complete": false, "nodes": [web]})), None);
    }

    #[test]
    fn strict_confirmation_still_blocks_secrets() {
        assert_eq!(tighten(Risk::Safe, "strict", "click"), Risk::Confirm);
        assert_eq!(tighten(Risk::Safe, "strict", "wait"), Risk::Safe);
        assert_eq!(tighten(Risk::Blocked, "strict", "type"), Risk::Blocked);
        assert_eq!(tighten(Risk::Safe, "normal", "click"), Risk::Safe);
    }

    #[test]
    fn step_parses_actions_secret_and_motion() {
        let prose = parse_step("The note is already open.");
        assert!(prose.actions.is_empty());
        assert!(prose.done);
        assert_eq!(prose.say, "The note is already open.");

        let step = parse_step(
            r#"{"say":"Opening it.","done":false,"actions":[
                {"kind":"scroll","dx":0,"dy":3,"reason":"move down"},
                {"kind":"click","x":12.4,"y":8.6,"reason":"the note"},
                {"kind":"type","text":"extra","secret":true}
            ]}"#,
        );
        assert_eq!(step.actions.len(), 2);
        assert_eq!(step.actions[0].dy, Some(3));
        assert_eq!(step.actions[1].x, Some(12));
        assert!(!step.done);
        assert!(!step.actions.iter().any(|action| action.secret));

        let one = parse_step(r#"{"kind":"key","key":"tab","modifiers":["command","shift"],"seconds":0.4}"#);
        assert_eq!(one.actions.len(), 1);
        assert_eq!(one.actions[0].modifiers, vec!["command".to_string(), "shift".to_string()]);
        assert_eq!(one.actions[0].seconds, Some(0.4));
        assert!(!one.done);

        let refused = parse_step(r#"{"say":"No.","done":true,"actions":[{"kind":"type","text":"","secret":true,"reason":"password"}]}"#);
        assert!(refused.actions[0].secret);
        assert!(refused.done);
    }

    #[test]
    fn loop_stops_on_a_block_and_continues_a_preview() {
        assert!(!step_continues("blocked: Refusing to type or submit a password, key, or card number."));
        assert!(!step_continues("confirmation required and was not granted. confirm click"));
        assert!(!step_continues("not performed: Click needs x and y."));
        assert!(!step_continues("Stopped before the action."));
        assert!(step_continues("dry_run: safe click at (1, 2) —  "));
        assert!(step_continues("guide: safe click at (1, 2) —  "));
        assert!(step_continues("performed: safe click at (1, 2) —  "));
        assert!(step_continues("not injected: safe scroll at (-1, -1) —  "));
        assert!(!step_continues("captures are off. Nothing was injected. safe click"));
    }

    #[test]
    fn screenshot_base64_roundtrip() {
        let encoded = encode_base64(&[0, 1, 2, 254, 255]);
        assert_eq!(decode_base64(&encoded).unwrap(), vec![0, 1, 2, 254, 255]);
    }

    #[test]
    fn injection_stays_behind_stop_capture_and_dry_run() {
        assert!(matches!(injection_hold(true, true, false, true, "click"), Hold::Observe));
        assert!(matches!(injection_hold(false, false, false, true, "click"), Hold::Observe));
        assert!(matches!(injection_hold(false, true, true, true, "click"), Hold::Stopped));
        assert!(matches!(injection_hold(false, true, false, false, "click"), Hold::Captures));
        assert!(matches!(injection_hold(false, true, false, false, "type"), Hold::Captures));
        assert!(matches!(injection_hold(false, true, false, false, "switch_app"), Hold::Captures));
        assert!(matches!(injection_hold(false, true, false, true, "click"), Hold::Go));
        assert!(matches!(injection_hold(false, true, false, false, "clipboard"), Hold::Go));
        assert!(matches!(injection_hold(false, true, false, false, "file"), Hold::Go));
        assert!(matches!(injection_hold(false, true, false, false, "wait"), Hold::Go));
    }
}
