//! Live socket to the menu-bar app. Screenshot bytes are not stored.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use tokio::sync::{mpsc, Mutex, oneshot};

pub struct Client {
    pub inputs: bool,
    pub speaks: bool,
    pub captures: bool,
    pub tx: mpsc::UnboundedSender<String>,
}

pub struct Bridge {
    clients: Mutex<Vec<Client>>,
    pending: Mutex<std::collections::HashMap<String, oneshot::Sender<Value>>>,
    next: AtomicU64,
}

impl Bridge {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            clients: Mutex::new(Vec::new()),
            pending: Mutex::new(std::collections::HashMap::new()),
            next: AtomicU64::new(1),
        })
    }

    /// Insert the client, or refresh flags when the same socket says hello again.
    pub async fn register(&self, client: Client) {
        let mut clients = self.clients.lock().await;
        if let Some(existing) = clients.iter_mut().find(|item| item.tx.same_channel(&client.tx)) {
            existing.inputs = client.inputs;
            existing.speaks = client.speaks;
            existing.captures = client.captures;
        } else {
            clients.push(client);
        }
    }

    pub async fn population(&self) -> usize {
        self.clients.lock().await.len()
    }

    pub async fn has_input(&self) -> bool {
        self.clients.lock().await.iter().any(|client| client.inputs)
    }

    pub async fn any_client(&self) -> bool {
        !self.clients.lock().await.is_empty()
    }

    pub async fn has_speaker(&self) -> bool {
        self.clients.lock().await.iter().any(|client| client.speaks)
    }

    pub async fn has_capture(&self) -> bool {
        self.clients.lock().await.iter().any(|client| client.captures)
    }

    pub async fn broadcast(&self, value: &Value) {
        let text = value.to_string();
        let mut clients = self.clients.lock().await;
        clients.retain(|client| client.tx.send(text.clone()).is_ok());
    }

    pub async fn request(&self, kind: &str, mut body: Value, timeout: Duration) -> Result<Value, String> {
        let id = format!("{:016x}", self.next.fetch_add(1, Ordering::Relaxed));
        body["type"] = json!(kind);
        body["id"] = json!(id);
        let (tx, rx) = oneshot::channel();
        self.pending.lock().await.insert(id, tx);
        self.broadcast(&body).await;
        match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(value)) => Ok(value),
            Ok(Err(_)) => Err("The menu-bar app dropped the request.".into()),
            Err(_) => Err("The menu-bar app did not answer in time.".into()),
        }
    }

    pub async fn resolve(&self, id: &str, value: Value) {
        if let Some(tx) = self.pending.lock().await.remove(id) {
            let _ = tx.send(value);
        }
    }
}
