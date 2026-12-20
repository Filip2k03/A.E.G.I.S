//! Talk to the menu-bar brain on localhost. A missing listener is not an error.

use std::fs;
use std::time::Duration;

use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::timeout;

use crate::runtime;

pub enum Live {
    Down,
    Ready(Value),
}

pub async fn get(path: &str) -> Live {
    exchange("GET", path, None).await
}

pub async fn post(path: &str, body: Value) -> Live {
    exchange("POST", path, Some(body)).await
}

async fn exchange(method: &str, path: &str, body: Option<Value>) -> Live {
    let Some((port, token)) = endpoint() else {
        return Live::Down;
    };
    let payload = body.unwrap_or_else(|| json!({})).to_string();
    let request = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
        payload.len()
    );
    let connect = TcpStream::connect(("127.0.0.1", port));
    let Ok(Ok(mut stream)) = timeout(Duration::from_millis(400), connect).await else {
        return Live::Down;
    };
    if stream.write_all(request.as_bytes()).await.is_err() {
        return Live::Down;
    }
    let mut buffer = Vec::new();
    let _ = timeout(Duration::from_secs(30), stream.read_to_end(&mut buffer)).await;
    let text = String::from_utf8_lossy(&buffer);
    let Some(raw) = text.split("\r\n\r\n").nth(1) else {
        return Live::Down;
    };
    match serde_json::from_str::<Value>(raw.trim()) {
        Ok(value) => Live::Ready(value),
        Err(_) => Live::Down,
    }
}

fn endpoint() -> Option<(u16, String)> {
    let path = runtime::state_dir().join("runtime.json");
    let value: Value = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
    let port = value.get("http_port").and_then(Value::as_u64).unwrap_or(0);
    let port = u16::try_from(port).ok()?;
    let token = value.get("token").and_then(Value::as_str).unwrap_or("").to_string();
    if port == 0 || token.is_empty() {
        None
    } else {
        Some((port, token))
    }
}
