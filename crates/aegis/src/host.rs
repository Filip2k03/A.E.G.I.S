//! MCP host. Child servers start on the first call and are dropped after idle.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use aegis_core::McpServerConfig;
use rmcp::model::CallToolRequestParams;
use rmcp::service::RunningService;
use rmcp::transport::{ConfigureCommandExt, TokioChildProcess};
use rmcp::{RoleClient, ServiceExt};
use serde_json::{json, Value};
use tokio::process::Command;
use tokio::sync::Mutex;

struct Child {
    service: RunningService<RoleClient, ()>,
    last: Instant,
}

struct Inner {
    specs: Vec<McpServerConfig>,
    idle: Duration,
    children: Mutex<HashMap<String, Child>>,
}

#[derive(Clone)]
pub struct Host {
    inner: Arc<Inner>,
}

impl Host {
    pub fn new(specs: Vec<McpServerConfig>, idle_secs: u64) -> Self {
        Self {
            inner: Arc::new(Inner {
                specs,
                idle: Duration::from_secs(idle_secs.max(5)),
                children: Mutex::new(HashMap::new()),
            }),
        }
    }

    pub fn list_specs(&self) -> Value {
        Value::Array(
            self.inner
                .specs
                .iter()
                .filter(|spec| spec.enabled && !spec.command.is_empty())
                .map(|spec| {
                    json!({
                        "name": spec.name,
                        "transport": spec.transport,
                        "command": spec.command,
                    })
                })
                .collect(),
        )
    }

    pub async fn list_tools(&self, name: &str) -> Result<String, String> {
        self.ensure(name).await?;
        let mut children = self.inner.children.lock().await;
        let child = children.get_mut(name).ok_or_else(|| format!("MCP server '{name}' is not connected."))?;
        child.last = Instant::now();
        let tools = child.service.list_all_tools().await.map_err(|err| err.to_string())?;
        let names: Vec<_> = tools.into_iter().map(|tool| tool.name.to_string()).collect();
        Ok(names.join("\n"))
    }

    pub async fn call(&self, name: &str, tool: &str, arguments: Value) -> Result<String, String> {
        self.ensure(name).await?;
        let object = arguments.as_object().cloned().unwrap_or_default();
        let mut children = self.inner.children.lock().await;
        let child = children.get_mut(name).ok_or_else(|| format!("MCP server '{name}' is not connected."))?;
        child.last = Instant::now();
        let result = child
            .service
            .call_tool(CallToolRequestParams::new(tool.to_string()).with_arguments(object))
            .await
            .map_err(|err| err.to_string())?;
        Ok(tool_text(&result))
    }

    pub async fn reap(&self) {
        let mut children = self.inner.children.lock().await;
        let idle = self.inner.idle;
        let stale: Vec<_> = children
            .iter()
            .filter(|(_, child)| child.last.elapsed() > idle)
            .map(|(name, _)| name.clone())
            .collect();
        for name in stale {
            if let Some(child) = children.remove(&name) {
                let _ = child.service.cancel().await;
            }
        }
    }

    async fn ensure(&self, name: &str) -> Result<(), String> {
        self.reap().await;
        let spec = self
            .inner
            .specs
            .iter()
            .find(|spec| spec.name == name && spec.enabled)
            .cloned()
            .ok_or_else(|| format!("MCP server '{name}' is not enabled in config."))?;
        if spec.transport != "stdio" {
            return Err("Only stdio MCP servers are started by this build. Streamable HTTP is accepted in config and is not opened at idle.".into());
        }
        if spec.command.is_empty() {
            return Err(format!("MCP server '{name}' has no command."));
        }
        if self.inner.children.lock().await.contains_key(name) {
            return Ok(());
        }
        let command = Command::new(&spec.command).configure(|cmd| {
            cmd.args(&spec.args);
        });
        let service = ()
            .serve(TokioChildProcess::new(command).map_err(|err| err.to_string())?)
            .await
            .map_err(|err| format!("failed to start {name}: {err}"))?;
        let mut children = self.inner.children.lock().await;
        if children.contains_key(name) {
            drop(children);
            let _ = service.cancel().await;
            return Ok(());
        }
        children.insert(
            name.to_string(),
            Child {
                service,
                last: Instant::now(),
            },
        );
        Ok(())
    }
}

fn tool_text(result: &rmcp::model::CallToolResult) -> String {
    let mut text = String::new();
    for block in &result.content {
        if let Some(line) = block.as_text() {
            text.push_str(&line.text);
            text.push('\n');
        }
    }
    if text.trim().is_empty() {
        serde_json::to_string(result).unwrap_or_default()
    } else {
        text.trim().to_string()
    }
}
