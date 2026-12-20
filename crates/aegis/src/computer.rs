//! Loopback reads from `aegis mcp` into the menu-bar session. The token stays in memory.

use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::{timeout, Duration};

use crate::runtime::state_dir;

const OFFLINE: &str = "The menu-bar session is not running. Open Aegis.app and grant Accessibility.";

pub async fn read_desktop(op: &str, extra: Value) -> Result<String, String> {
    if !matches!(op, "permissions" | "apps" | "windows" | "tree" | "find") {
        return Err("That desktop read is not available.".into());
    }
    let mut body = if extra.is_object() { extra } else { json!({}) };
    body["op"] = json!(op);
    let value = post("/v1/computer", &body).await?;
    Ok(value.to_string())
}

async fn post(path: &str, body: &Value) -> Result<Value, String> {
    let runtime = std::fs::read_to_string(state_dir().join("runtime.json")).map_err(|_| OFFLINE.to_string())?;
    let runtime: Value = serde_json::from_str(&runtime).map_err(|err| err.to_string())?;
    let token = runtime.get("token").and_then(Value::as_str).unwrap_or("");
    if token.is_empty() {
        return Err("The menu-bar session has no pairing token.".into());
    }
    let port = runtime.get("http_port").and_then(Value::as_u64).unwrap_or(8766);
    let port = u16::try_from(port).map_err(|_| "The HTTP port in runtime.json is not valid.".to_string())?;
    let payload = body.to_string();
    let request = format!(
        "POST {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
        payload.len()
    );
    let connect = timeout(Duration::from_secs(2), TcpStream::connect(("127.0.0.1", port))).await;
    let mut stream = match connect {
        Ok(Ok(stream)) => stream,
        _ => return Err(OFFLINE.into()),
    };
    let buf = timeout(Duration::from_secs(8), async {
        stream.write_all(request.as_bytes()).await.map_err(|err| err.to_string())?;
        let mut buf = Vec::new();
        stream.read_to_end(&mut buf).await.map_err(|err| err.to_string())?;
        Ok::<Vec<u8>, String>(buf)
    })
    .await
    .map_err(|_| "The menu bar did not answer in time.".to_string())??;
    let text = String::from_utf8_lossy(&buf);
    let Some((_, raw)) = text.split_once("\r\n\r\n") else {
        return Err("The menu bar returned an incomplete response.".into());
    };
    let status: u16 = text
        .split_whitespace()
        .nth(1)
        .and_then(|item| item.parse().ok())
        .unwrap_or(0);
    let value: Value = serde_json::from_str(raw.trim()).unwrap_or(json!({"ok": false, "detail": "The menu bar returned an unreadable body."}));
    if status != 200 {
        let detail = value.get("detail").or_else(|| value.get("error")).and_then(Value::as_str).unwrap_or("The menu bar refused the read.");
        return Err(detail.to_string());
    }
    Ok(value)
}
