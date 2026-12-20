//! Menu-bar WebSocket on `port` and a small HTTP API on `port + 1`.

use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::Message;

use crate::bridge::{Bridge, Client};
use crate::state::Shared;
use crate::turn;

pub async fn run(shared: Shared, token: String) -> Result<(), String> {
    let host = shared.config.host.clone();
    let port = shared.config.port;
    let bridge = Bridge::new();
    let ws = TcpListener::bind((host.as_str(), port))
        .await
        .map_err(|err| format!("websocket {host}:{port}: {err}"))?;
    let http = TcpListener::bind((host.as_str(), port + 1))
        .await
        .map_err(|err| format!("http {host}:{}: {err}", port + 1))?;
    eprintln!(
        "A.E.G.I.S. {} listening on {host}:{port} (http {}). Mode {}.",
        env!("CARGO_PKG_VERSION"),
        port + 1,
        shared.inner.lock().await.mode.as_str()
    );
    loop {
        tokio::select! {
            accepted = ws.accept() => {
                let (stream, _) = accepted.map_err(|err| err.to_string())?;
                let shared = shared.clone();
                let bridge = Arc::clone(&bridge);
                let token = token.clone();
                tokio::spawn(async move {
                    if let Err(err) = socket(stream, shared, bridge, token).await {
                        tracing::debug!(%err, "socket closed");
                    }
                });
            }
            accepted = http.accept() => {
                let (stream, _) = accepted.map_err(|err| err.to_string())?;
                let shared = shared.clone();
                let bridge = Arc::clone(&bridge);
                let token = token.clone();
                tokio::spawn(async move {
                    let _ = http_client(stream, shared, bridge, token).await;
                });
            }
        }
    }
}

async fn socket(stream: TcpStream, shared: Shared, bridge: Arc<Bridge>, token: String) -> Result<(), String> {
    let config = WebSocketConfig::default()
        .max_message_size(Some(8 * 1024 * 1024))
        .max_frame_size(Some(8 * 1024 * 1024));
    let socket = tokio_tungstenite::accept_async_with_config(stream, Some(config))
        .await
        .map_err(|err| err.to_string())?;
    let (mut sink, mut reader) = socket.split();
    let (tx, mut rx) = mpsc::unbounded_channel::<String>();
    let mut trusted = false;
    loop {
        tokio::select! {
            incoming = reader.next() => {
                let Some(message) = incoming else { break };
                let message = message.map_err(|err| err.to_string())?;
                let text = match message {
                    Message::Text(text) => text.to_string(),
                    Message::Close(_) => break,
                    Message::Ping(payload) => {
                        let _ = sink.send(Message::Pong(payload)).await;
                        continue;
                    }
                    _ => continue,
                };
                let value: Value = match serde_json::from_str(&text) {
                    Ok(value) => value,
                    Err(_) => {
                        let _ = sink.send(Message::Text(json!({"type":"error","message":"Expected JSON."}).to_string().into())).await;
                        continue;
                    }
                };
                let kind = value.get("type").and_then(Value::as_str).unwrap_or("");
                if kind == "hello" {
                    if value.get("token").and_then(Value::as_str) != Some(token.as_str()) {
                        let _ = sink.send(Message::Text(json!({"type":"error","message":"Pairing token rejected."}).to_string().into())).await;
                        break;
                    }
                    trusted = true;
                    let inputs = value.get("inputs").and_then(Value::as_bool).unwrap_or(false);
                    let speaks = value.get("speaks").and_then(Value::as_bool).unwrap_or(false);
                    let captures = value.get("captures").and_then(Value::as_bool).unwrap_or(false);
                    bridge.register(Client {
                        inputs,
                        speaks,
                        captures,
                        tx: tx.clone(),
                    }).await;
                    let (front_app, mode, speak, stopped, state) = {
                        let session = shared.inner.lock().await;
                        (
                            session.front_app.clone(),
                            session.mode,
                            session.speak,
                            session.stopped,
                            session.status.clone(),
                        )
                    };
                    let mac_captures = bridge.has_capture().await;
                    let hello = json!({
                        "type": "hello",
                        "mode": mode.as_str(),
                        "speak": speak,
                        "inputs": inputs,
                        "speaks": speaks,
                        "captures": captures,
                        "stopped": stopped,
                        "state": state,
                        "mac_captures": mac_captures,
                        "front_app": front_app,
                        "version": env!("CARGO_PKG_VERSION"),
                    });
                    let _ = tx.send(hello.to_string());
                    bridge.broadcast(&json!({
                        "type": "front_app",
                        "name": front_app,
                        "captures": mac_captures,
                    })).await;
                    continue;
                }
                if !trusted {
                    let _ = sink.send(Message::Text(json!({"type":"error","message":"Client has not paired."}).to_string().into())).await;
                    continue;
                }
                dispatch(&shared, Arc::clone(&bridge), &value, kind).await;
            }
            outgoing = rx.recv() => {
                let Some(text) = outgoing else { break };
                if sink.send(Message::Text(text.into())).await.is_err() {
                    break;
                }
            }
        }
    }
    Ok(())
}

async fn dispatch(shared: &Shared, bridge: Arc<Bridge>, value: &Value, kind: &str) {
    match kind {
        "utterance" => {
            let text = value.get("text").and_then(Value::as_str).unwrap_or("").to_string();
            let shared = shared.clone();
            tokio::spawn(async move {
                turn::handle_text(&shared, Some(bridge.as_ref()), &text, false).await;
            });
        }
        "set_mode" => {
            if let Some(mode) = value.get("mode").and_then(Value::as_str).and_then(aegis_core::Mode::parse) {
                shared.inner.lock().await.mode = mode;
                bridge.broadcast(&json!({"type": "mode", "mode": mode.as_str()})).await;
            }
        }
        "set_speak" => {
            let enabled = value.get("enabled").and_then(Value::as_bool).unwrap_or(false);
            shared.inner.lock().await.speak = enabled;
            bridge.broadcast(&json!({"type": "speak", "enabled": enabled})).await;
        }
        "confirm" | "capture_result" | "action_result" | "focus_result" | "pointer_result" | "ax_result" => {
            let id = value.get("id").and_then(Value::as_str).unwrap_or("");
            if kind == "capture_result" {
                note_capture(shared, value).await;
            }
            bridge.resolve(id, value.clone()).await;
        }
        "emergency_stop" => {
            let mut session = shared.inner.lock().await;
            session.stopped = true;
            session.status = "stopped".into();
            drop(session);
            bridge.broadcast(&json!({"type": "speech_stop"})).await;
            bridge.broadcast(&json!({"type": "status", "state": "stopped", "stopped": true})).await;
        }
        "resume" => {
            let mut session = shared.inner.lock().await;
            session.stopped = false;
            session.status = "idle".into();
            drop(session);
            bridge.broadcast(&json!({"type": "status", "state": "idle", "stopped": false})).await;
        }
        "interrupt_local" => {
            bridge.broadcast(&json!({"type": "speech_stop"})).await;
        }
        "ping" => bridge.broadcast(&json!({"type": "pong"})).await,
        "front_app" => {
            let name = value.get("name").and_then(Value::as_str).unwrap_or("");
            let name: String = name.chars().filter(|ch| !ch.is_control()).take(80).collect();
            shared.inner.lock().await.front_app = name.clone();
            bridge.broadcast(&json!({
                "type": "front_app",
                "name": name,
                "captures": bridge.has_capture().await,
            })).await;
        }
        "live_start" | "live_audio" | "live_commit" | "audio" => {
            bridge.broadcast(&json!({"type": "error", "message": "Live audio is not in this build. Push-to-talk still sends text."})).await;
        }
        _ => {}
    }
}

async fn note_capture(shared: &Shared, value: &Value) {
    let note = if let Some(err) = value.get("error").and_then(Value::as_str) {
        format!("Screenshot failed: {err}")
    } else {
        let width = value.get("width").and_then(Value::as_u64).unwrap_or(0);
        let height = value.get("height").and_then(Value::as_u64).unwrap_or(0);
        format!("Screenshot {width}x{height} received. The session does not keep the pixels.")
    };
    shared.inner.lock().await.screen_note = note;
}

async fn http_client(mut stream: TcpStream, shared: Shared, bridge: Arc<Bridge>, token: String) -> Result<(), String> {
    let request = match read_http(&mut stream).await {
        Some(request) => request,
        None => {
            write_http(&mut stream, 400, &json!({"error": "Bad request"})).await;
            return Ok(());
        }
    };
    let (status, body) = handle_http(&request, &shared, &bridge, &token).await;
    write_http(&mut stream, status, &body).await;
    Ok(())
}

struct HttpRequest {
    method: String,
    path: String,
    authorization: String,
    body: Value,
}

async fn read_http(stream: &mut TcpStream) -> Option<HttpRequest> {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 1024];
    let header_end = loop {
        let n = tokio::time::timeout(Duration::from_secs(10), stream.read(&mut tmp)).await.ok()?.ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(index) = buf.windows(4).position(|window| window == b"\r\n\r\n") {
            break index + 4;
        }
        if buf.len() > 65_536 {
            return None;
        }
    };
    let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let rest = buf[header_end..].to_vec();
    let mut lines = head.split("\r\n");
    let request_line = lines.next()?;
    let mut parts = request_line.split(' ');
    let method = parts.next()?.to_ascii_uppercase();
    let path = parts.next()?.split('?').next()?.to_string();
    let mut authorization = String::new();
    let mut length = 0usize;
    for line in lines {
        if let Some((key, value)) = line.split_once(':') {
            if key.eq_ignore_ascii_case("authorization") {
                authorization = value.trim().to_string();
            }
            if key.eq_ignore_ascii_case("content-length") {
                length = value.trim().parse().unwrap_or(0);
            }
        }
    }
    if length > 1_000_000 {
        return None;
    }
    let mut body = rest;
    while body.len() < length {
        let n = stream.read(&mut tmp).await.ok()?;
        if n == 0 {
            return None;
        }
        body.extend_from_slice(&tmp[..n]);
    }
    body.truncate(length);
    let parsed = if body.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&body).unwrap_or(Value::Null)
    };
    Some(HttpRequest {
        method,
        path,
        authorization,
        body: parsed,
    })
}

async fn handle_http(request: &HttpRequest, shared: &Shared, bridge: &Bridge, token: &str) -> (u16, Value) {
    if !authorized(&request.authorization, &request.body, token) {
        return (401, json!({"error": "Unauthorized"}));
    }
    let session = shared.inner.lock().await;
    match (request.method.as_str(), request.path.as_str()) {
        ("GET", "/health") | ("GET", "/v1/status") => {
            let mut body = session.status_json();
            drop(session);
            let (inputs, speaks, captures) = (
                bridge.has_input().await,
                bridge.has_speaker().await,
                bridge.has_capture().await,
            );
            let clients = bridge.population().await;
            if let Some(map) = body.as_object_mut() {
                map.insert("ok".into(), json!(true));
                map.insert("connected".into(), json!(clients > 0));
                map.insert("clients".into(), json!(clients));
                map.insert("inputs".into(), json!(inputs));
                map.insert("speaks".into(), json!(speaks));
                map.insert("captures".into(), json!(captures));
                map.insert(
                    "models".into(),
                    json!(shared.config.models.keys().cloned().collect::<Vec<_>>()),
                );
            }
            (200, body)
        }
        ("POST", "/v1/settings") => {
            drop(session);
            let patch = crate::settings::Patch {
                wake: request.body.get("wake").and_then(Value::as_str).map(str::to_string),
                speak: request.body.get("speak").and_then(Value::as_bool),
                fast: request.body.get("fast").and_then(Value::as_str).map(str::to_string),
                capture_private: request.body.get("capture_private").and_then(Value::as_bool),
                confirm: request.body.get("confirm").and_then(Value::as_str).map(str::to_string),
            };
            let mut live = shared.inner.lock().await;
            if let Err(err) = crate::settings::apply(&mut live, &shared.config, &patch) {
                return (400, json!({"ok": false, "error": err}));
            }
            let wake = live.wake.clone();
            let speak = live.speak;
            drop(live);
            bridge
                .broadcast(&json!({"type": "settings", "wake": wake, "speak": speak}))
                .await;
            bridge.broadcast(&json!({"type": "speak", "enabled": speak})).await;
            (200, json!({"ok": true}))
        }
        ("POST", "/v1/resume") => {
            drop(session);
            let mut live = shared.inner.lock().await;
            live.stopped = false;
            live.status = "idle".into();
            drop(live);
            bridge.broadcast(&json!({"type": "status", "state": "idle", "stopped": false})).await;
            (200, json!({"ok": true, "status": "idle"}))
        }
        ("POST", "/v1/optimize") => {
            let text = request.body.get("text").and_then(Value::as_str).unwrap_or("").to_string();
            drop(session);
            let reply = turn::optimize(shared, Some(bridge), &text).await;
            (200, json!({"reply": reply}))
        }
        ("POST", "/v1/screenshot") => {
            drop(session);
            if shared.inner.lock().await.stopped {
                return (409, json!({"ok": false, "error": "Stopped. Nothing was captured."}));
            }
            if !bridge.has_capture().await {
                return (409, json!({"ok": false, "error": "captures are off. Nothing was captured."}));
            }
            let scope = shared.config.capture_scope.clone();
            match turn::screenshot_b64(bridge, &scope).await {
                Ok(png) => (200, json!({"ok": true, "mime": "image/png", "png_b64": png})),
                Err(err) => (502, json!({"ok": false, "error": err})),
            }
        }
        ("POST", "/v1/action") => {
            drop(session);
            let Some(kind) = request.body.get("kind").and_then(Value::as_str) else {
                return (400, json!({"error": "kind is required"}));
            };
            let mut action = aegis_core::Action::new(kind);
            fill_action(&mut action, &request.body);
            let approved = request.body.get("approved").and_then(Value::as_bool).unwrap_or(false);
            let dry_run = request.body.get("dry_run").and_then(Value::as_bool).unwrap_or(false);
            let outcome = turn::gate_with(shared, Some(bridge), &action, approved, dry_run).await;
            (200, json!({"ok": true, "result": outcome}))
        }
        ("POST", "/v1/log/clear") => {
            drop(session);
            shared.inner.lock().await.actions.clear();
            shared.inner.lock().await.screen_note = "Log cleared.".into();
            crate::runtime::clear_actions();
            (200, json!({"ok": true}))
        }
        ("POST", "/v1/utterance") => {
            let text = request.body.get("text").and_then(Value::as_str).unwrap_or("").to_string();
            drop(session);
            let reply = turn::handle_text(shared, Some(bridge), &text, false).await;
            let mode = shared.inner.lock().await.mode;
            (200, json!({"reply": reply, "mode": mode.as_str()}))
        }
        ("POST", "/v1/confirm") => {
            drop(session);
            let id = request.body.get("id").and_then(Value::as_str).unwrap_or("");
            bridge.resolve(id, request.body.clone()).await;
            (200, json!({"ok": true}))
        }
        ("POST", "/v1/stop") => {
            drop(session);
            let mut live = shared.inner.lock().await;
            live.stopped = true;
            live.status = "stopped".into();
            drop(live);
            bridge.broadcast(&json!({"type": "status", "state": "stopped", "stopped": true})).await;
            (200, json!({"ok": true}))
        }
        ("POST", "/v1/computer") => {
            drop(session);
            if !bridge.has_input().await {
                return (
                    409,
                    json!({"ok": false, "detail": "Open the menu-bar app. Accessibility runs inside Aegis.app."}),
                );
            }
            let body = if request.body.is_object() {
                request.body.clone()
            } else {
                json!({})
            };
            match bridge.request("ax_query", body, Duration::from_secs(8)).await {
                Ok(value) => (200, value),
                Err(err) => (504, json!({"ok": false, "detail": err})),
            }
        }
        ("POST", "/v1/mode") => {
            drop(session);
            let Some(mode) = request.body.get("mode").and_then(Value::as_str).and_then(aegis_core::Mode::parse) else {
                return (400, json!({"error": "Unknown mode"}));
            };
            shared.inner.lock().await.mode = mode;
            bridge.broadcast(&json!({"type": "mode", "mode": mode.as_str()})).await;
            (200, json!({"mode": mode.as_str()}))
        }
        _ => (404, json!({"error": "Not found"})),
    }
}

fn i32_field(body: &Value, key: &str) -> Option<i32> {
    body.get(key).and_then(Value::as_i64).and_then(|n| i32::try_from(n).ok())
}

/// Copy the fields a bot may send. `approved` stays outside the action so the gate can refuse it.
fn fill_action(action: &mut aegis_core::Action, body: &Value) {
    action.x = i32_field(body, "x");
    action.y = i32_field(body, "y");
    action.dx = i32_field(body, "dx");
    action.dy = i32_field(body, "dy");
    action.seconds = body.get("seconds").and_then(Value::as_f64);
    action.text = body.get("text").and_then(Value::as_str).map(str::to_string);
    action.key = body.get("key").and_then(Value::as_str).map(str::to_string);
    action.app = body.get("app").and_then(Value::as_str).map(str::to_string);
    action.reason = body.get("reason").and_then(Value::as_str).unwrap_or("").to_string();
    action.modifiers = body
        .get("modifiers")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(|item| item.as_str().map(str::to_string)).collect())
        .unwrap_or_default();
    if body.get("secret").and_then(Value::as_bool) == Some(true) {
        action.secret = true;
    }
}

fn authorized(header: &str, body: &Value, token: &str) -> bool {
    if token.is_empty() {
        return false;
    }
    let supplied = header
        .strip_prefix("Bearer ")
        .or_else(|| header.strip_prefix("bearer "))
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .or_else(|| body.get("token").and_then(Value::as_str).map(str::to_string))
        .unwrap_or_default();
    supplied == token
}

async fn write_http(stream: &mut TcpStream, status: u16, body: &Value) {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        404 => "Not Found",
        _ => "Error",
    };
    let raw = body.to_string();
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        raw.len()
    );
    let _ = stream.write_all(head.as_bytes()).await;
    let _ = stream.write_all(raw.as_bytes()).await;
}

#[cfg(test)]
mod tests {
    use super::fill_action;
    use aegis_core::Action;
    use serde_json::json;

    #[test]
    fn http_action_keeps_scroll_wait_and_modifiers() {
        let mut action = Action::new("scroll");
        fill_action(
            &mut action,
            &json!({
                "dx": 0,
                "dy": -3,
                "seconds": 0.4,
                "modifiers": ["command", "shift"],
                "secret": true,
                "text": "notes"
            }),
        );
        assert_eq!(action.dx, Some(0));
        assert_eq!(action.dy, Some(-3));
        assert_eq!(action.seconds, Some(0.4));
        assert_eq!(action.modifiers, vec!["command".to_string(), "shift".to_string()]);
        assert!(action.secret);
        assert_eq!(action.text.as_deref(), Some("notes"));
    }
}

