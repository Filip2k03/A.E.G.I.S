//! MCP server. Tools, resources, and prompts. Blocked actions stay blocked.

use aegis_core::{assess, complete, Action, Mode};
use rmcp::handler::server::router::prompt::PromptRouter;
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::*;
use rmcp::service::RequestContext;
use rmcp::{
    prompt, prompt_handler, prompt_router, schemars, tool, tool_handler, tool_router, ErrorData as McpError,
    RoleServer, ServerHandler,
};
use serde_json::{json, Value};

use crate::computer;
use crate::host::Host;
use crate::state::Shared;
use crate::turn;

#[derive(Clone)]
pub struct Aegis {
    shared: Shared,
    host: Host,
    tool_router: ToolRouter<Aegis>,
    prompt_router: PromptRouter<Aegis>,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct ModeArgs {
    mode: String,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct TextArgs {
    text: String,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct RouteArgs {
    profile: String,
    text: String,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct VoiceArgs {
    text: String,
    #[serde(default)]
    speak: bool,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct ScreenArgs {
    kind: String,
    #[serde(default)]
    x: Option<i32>,
    #[serde(default)]
    y: Option<i32>,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    key: Option<String>,
    #[serde(default)]
    app: Option<String>,
    #[serde(default)]
    reason: String,
    #[serde(default)]
    dx: Option<i32>,
    #[serde(default)]
    dy: Option<i32>,
    #[serde(default)]
    seconds: Option<f64>,
    #[serde(default)]
    modifiers: Vec<String>,
    /// Covers a confirm-level action only. A blocked action stays blocked.
    #[serde(default)]
    approved: bool,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct ServerArgs {
    server: String,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct CallArgs {
    server: String,
    tool: String,
    #[serde(default)]
    arguments: serde_json::Value,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct TaskArgs {
    task: String,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct ClickArgs {
    x: f64,
    y: f64,
    /// When true, classify the click and do not inject, whatever the current mode is.
    #[serde(default)]
    dry_run: bool,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct TypeArgs {
    text: String,
    #[serde(default)]
    dry_run: bool,
    /// Covers a confirm-level action only. A password stays blocked.
    #[serde(default)]
    approved: bool,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct AppArgs {
    app: String,
    #[serde(default)]
    dry_run: bool,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct WindowArgs {
    /// raise, focus, minimize, or close.
    action: String,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    app: Option<String>,
    #[serde(default)]
    dry_run: bool,
    /// Covers a confirm-level close only. A blocked action stays blocked.
    #[serde(default)]
    approved: bool,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct ClipboardSetArgs {
    text: String,
    #[serde(default)]
    dry_run: bool,
    /// Covers a confirm-level action only. A secret stays blocked.
    #[serde(default)]
    approved: bool,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct FileArgs {
    path: String,
    #[serde(default)]
    text: String,
    #[serde(default)]
    dry_run: bool,
    /// Covers a confirm-level write only. A secret stays blocked.
    #[serde(default)]
    approved: bool,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
struct AxArgs {
    /// permissions, apps, windows, tree, or find. This tool never clicks.
    op: String,
    #[serde(default)]
    pid: Option<i32>,
    #[serde(default)]
    query: Option<String>,
    #[serde(default)]
    depth: Option<u8>,
}

#[tool_router]
impl Aegis {
    pub fn new(shared: Shared, host: Host) -> Self {
        Self {
            shared,
            host,
            tool_router: Self::tool_router(),
            prompt_router: Self::prompt_router(),
        }
    }

    #[tool(name = "aegis_status", description = "Read mode, speech, stop state, capture, and the last reply. Uses the running menu-bar brain when it is up.")]
    async fn aegis_status(&self) -> Result<CallToolResult, McpError> {
        if let Some(body) = live_body(crate::live::get("/v1/status").await) {
            return Ok(text_result(body));
        }
        let session = self.shared.inner.lock().await;
        Ok(text_result(session.status_json().to_string()))
    }

    #[tool(name = "aegis_set_mode", description = "Set dry_run, guide, background, or drive. Irreversible actions still confirm.")]
    async fn aegis_set_mode(&self, Parameters(args): Parameters<ModeArgs>) -> Result<CallToolResult, McpError> {
        let Some(mode) = Mode::parse(&args.mode) else {
            return Err(McpError::invalid_params(format!("Unknown mode {}.", args.mode), None));
        };
        if let Some(body) = live_body(crate::live::post("/v1/mode", json!({"mode": mode.as_str()})).await) {
            return Ok(text_result(body));
        }
        self.shared.inner.lock().await.mode = mode;
        Ok(text_result(mode.as_str()))
    }

    #[tool(name = "aegis_submit", description = "Send one request through the model and the safety gate. This channel cannot approve a confirmation.")]
    async fn aegis_submit(&self, Parameters(args): Parameters<TextArgs>) -> Result<CallToolResult, McpError> {
        if let Some(body) = live_body(crate::live::post("/v1/utterance", json!({"text": args.text})).await) {
            return Ok(text_result(body));
        }
        Ok(text_result(turn::handle_text(&self.shared, None, &args.text, false).await))
    }

    #[tool(name = "aegis_stop", description = "Emergency-stop the current turn.")]
    async fn aegis_stop(&self) -> Result<CallToolResult, McpError> {
        if let Some(body) = live_body(crate::live::post("/v1/stop", json!({})).await) {
            return Ok(text_result(body));
        }
        let mut session = self.shared.inner.lock().await;
        session.stopped = true;
        session.status = "stopped".into();
        Ok(text_result("stopped"))
    }

    #[tool(name = "aegis_resume", description = "Clear an emergency stop.")]
    async fn aegis_resume(&self) -> Result<CallToolResult, McpError> {
        if let Some(body) = live_body(crate::live::post("/v1/resume", json!({})).await) {
            return Ok(text_result(body));
        }
        let mut session = self.shared.inner.lock().await;
        session.stopped = false;
        session.status = "idle".into();
        Ok(text_result("idle"))
    }

    #[tool(
        name = "aegis_optimize",
        description = "Suggest a repeated workflow and dry-run each step. Does not click, even in background or drive."
    )]
    async fn aegis_optimize(&self, Parameters(args): Parameters<TextArgs>) -> Result<CallToolResult, McpError> {
        self.optimize_text(&args.text).await
    }

    #[tool(
        name = "aegis_ax",
        description = "Read the Mac through the menu-bar app: permissions, apps, windows, a bounded accessibility tree, or a find. Never clicks. Secure fields omit their values."
    )]
    async fn aegis_ax(&self, Parameters(args): Parameters<AxArgs>) -> Result<CallToolResult, McpError> {
        if args.op == "find" && args.query.as_deref().unwrap_or("").trim().is_empty() {
            return Err(McpError::invalid_params("find needs a query", None));
        }
        let depth = args.depth.unwrap_or(3).clamp(1, 4);
        let body = json!({
            "pid": args.pid,
            "query": args.query,
            "depth": depth,
        });
        match computer::read_desktop(&args.op, body).await {
            Ok(text) => Ok(text_result(text)),
            Err(err) => Err(McpError::internal_error(err, None)),
        }
    }

    #[tool(name = "aegis_screen", description = "Classify and maybe perform one action. Background uses Accessibility and does not move the pointer. Drive may. approved covers confirm only, never a block. Dry-run does not inject.")]
    async fn aegis_screen(&self, Parameters(args): Parameters<ScreenArgs>) -> Result<CallToolResult, McpError> {
        let mut action = Action::new(args.kind);
        action.x = args.x;
        action.y = args.y;
        action.text = args.text;
        action.key = args.key;
        action.app = args.app;
        action.reason = args.reason;
        action.dx = args.dx;
        action.dy = args.dy;
        action.seconds = args.seconds;
        action.modifiers = args.modifiers.clone();
        self.run_gated(&action, args.approved, false).await
    }

    #[tool(description = "Click at screen coordinates. Refuses unless the menu-bar app announced captures. Dry-run and guide never inject. A stop halts before the click.")]
    async fn click(&self, Parameters(args): Parameters<ClickArgs>) -> Result<CallToolResult, McpError> {
        let (x, y) = point(args.x, args.y).map_err(|err| McpError::invalid_params(err, None))?;
        let mut action = Action::new("click");
        action.x = Some(x);
        action.y = Some(y);
        action.reason = "click".into();
        self.run_gated(&action, false, args.dry_run).await
    }

    #[tool(description = "Type text through the menu-bar app. Passwords and secrets stay blocked even when approved.")]
    async fn type_text(&self, Parameters(args): Parameters<TypeArgs>) -> Result<CallToolResult, McpError> {
        if args.text.is_empty() {
            return Err(McpError::invalid_params("text is empty", None));
        }
        let mut action = Action::new("type");
        action.text = Some(args.text);
        action.reason = "type".into();
        self.run_gated(&action, args.approved, args.dry_run).await
    }

    #[tool(description = "Ask the menu-bar app for one screenshot. Refuses when captures is off or the session is stopped. The image is not saved.")]
    async fn take_screenshot(&self) -> Result<CallToolResult, McpError> {
        match crate::live::post("/v1/screenshot", json!({})).await {
            crate::live::Live::Ready(value) => {
                if let Some(png) = value.get("png_b64").and_then(Value::as_str) {
                    return Ok(CallToolResult::success(vec![ContentBlock::image(png, "image/png")]));
                }
                let err = value
                    .get("error")
                    .and_then(Value::as_str)
                    .unwrap_or("The menu-bar app did not return a screenshot.");
                Ok(text_result(err))
            }
            crate::live::Live::Down => Err(McpError::internal_error(
                "The menu-bar app is not running. Nothing was captured.",
                None,
            )),
        }
    }

    #[tool(description = "List running regular applications: name, bundle_id, pid, front, and window titles when Accessibility allows. Does not click. Requires the menu-bar app.")]
    async fn list_apps(&self) -> Result<CallToolResult, McpError> {
        match computer::read_desktop("apps", json!({})).await {
            Ok(text) => Ok(text_result(text)),
            Err(err) => Err(McpError::internal_error(err, None)),
        }
    }

    #[tool(description = "Raise, minimize, or close a window through the menu-bar app. close confirms. Dry-run does not change the window. A password field is never the target.")]
    async fn manage_window(&self, Parameters(args): Parameters<WindowArgs>) -> Result<CallToolResult, McpError> {
        let key = args.action.trim().to_ascii_lowercase();
        let key = if key == "focus" { "raise" } else { key.as_str() };
        if !matches!(key, "raise" | "minimize" | "close") {
            return Err(McpError::invalid_params("action must be raise, focus, minimize, or close", None));
        }
        let mut action = Action::new("window");
        action.key = Some(key.to_string());
        action.text = args.title.filter(|title| !title.trim().is_empty());
        action.app = args.app.filter(|app| !app.trim().is_empty());
        action.reason = format!("window {key}");
        self.run_gated(&action, args.approved, args.dry_run).await
    }

    #[tool(description = "List windows through the menu-bar app. Does not click.")]
    async fn list_windows(&self) -> Result<CallToolResult, McpError> {
        match computer::read_desktop("windows", json!({})).await {
            Ok(text) => Ok(text_result(text)),
            Err(err) => Err(McpError::internal_error(err, None)),
        }
    }

    #[tool(description = "Bring an app to the front. Requires captures from the menu-bar app. Dry-run does not switch.")]
    async fn switch_app(&self, Parameters(args): Parameters<AppArgs>) -> Result<CallToolResult, McpError> {
        let app = args.app.trim();
        if app.is_empty() {
            return Err(McpError::invalid_params("app is empty", None));
        }
        let mut action = Action::new("switch_app");
        action.app = Some(app.to_string());
        action.reason = "switch app".into();
        self.run_gated(&action, false, args.dry_run).await
    }

    #[tool(description = "Read the clipboard through the menu-bar session. Secrets are redacted. Does not click.")]
    async fn clipboard_get(&self) -> Result<CallToolResult, McpError> {
        let mut action = Action::new("clipboard");
        action.key = Some("get".into());
        action.reason = "clipboard".into();
        self.run_gated(&action, false, false).await
    }

    #[tool(description = "Replace the clipboard. A secret stays blocked even when approved. Dry-run does not write.")]
    async fn clipboard_set(&self, Parameters(args): Parameters<ClipboardSetArgs>) -> Result<CallToolResult, McpError> {
        if args.text.is_empty() {
            return Err(McpError::invalid_params("text is empty", None));
        }
        let mut action = Action::new("clipboard");
        action.key = Some("set".into());
        action.text = Some(args.text);
        action.reason = "clipboard".into();
        self.run_gated(&action, args.approved, args.dry_run).await
    }

    #[tool(description = "List a directory under the home folder. Does not click.")]
    async fn file_list(&self, Parameters(args): Parameters<FileArgs>) -> Result<CallToolResult, McpError> {
        self.file_tool("list", args).await
    }

    #[tool(description = "Read a text file under the home folder. Secret paths and secret contents are refused.")]
    async fn file_read(&self, Parameters(args): Parameters<FileArgs>) -> Result<CallToolResult, McpError> {
        self.file_tool("read", args).await
    }

    #[tool(description = "Write a text file under the home folder. A secret stays blocked even when approved. Delete is not available.")]
    async fn file_write(&self, Parameters(args): Parameters<FileArgs>) -> Result<CallToolResult, McpError> {
        self.file_tool("write", args).await
    }

    #[tool(description = "Optimize this workflow. Suggest a repeated sequence and dry-run every step. Does not inject, even in background or drive.")]
    async fn optimize_workflow(&self, Parameters(args): Parameters<TextArgs>) -> Result<CallToolResult, McpError> {
        self.optimize_text(&args.text).await
    }

    async fn file_tool(&self, op: &str, args: FileArgs) -> Result<CallToolResult, McpError> {
        if args.path.trim().is_empty() {
            return Err(McpError::invalid_params("path is empty", None));
        }
        let mut action = Action::new("file");
        action.key = Some(op.into());
        action.app = Some(args.path);
        if op == "write" {
            action.text = Some(args.text);
        }
        action.reason = format!("file {op}");
        let approved = op == "write" && args.approved;
        self.run_gated(&action, approved, args.dry_run).await
    }

    async fn optimize_text(&self, text: &str) -> Result<CallToolResult, McpError> {
        if let Some(body) = live_body(crate::live::post("/v1/optimize", json!({"text": text})).await) {
            return Ok(text_result(body));
        }
        Ok(text_result(turn::optimize(&self.shared, None, text).await))
    }

    async fn run_gated(&self, action: &Action, approved: bool, dry_run: bool) -> Result<CallToolResult, McpError> {
        if let Some(body) = live_body(crate::live::post(
            "/v1/action",
            json!({
                "kind": action.kind,
                "x": action.x,
                "y": action.y,
                "text": action.text,
                "key": action.key,
                "app": action.app,
                "reason": action.reason,
                "dx": action.dx,
                "dy": action.dy,
                "seconds": action.seconds,
                "modifiers": action.modifiers,
                "secret": action.secret,
                "approved": approved,
                "dry_run": dry_run,
            }),
        ).await)
        {
            return Ok(text_result(body));
        }
        Ok(text_result(turn::gate_with(&self.shared, None, action, approved, dry_run).await))
    }

    #[tool(name = "aegis_voice", description = "Store a talk-back line. speak=true uses the system voice on macOS.")]
    async fn aegis_voice(&self, Parameters(args): Parameters<VoiceArgs>) -> Result<CallToolResult, McpError> {
        if args.text.trim().is_empty() {
            return Err(McpError::invalid_params("text is empty", None));
        }
        self.shared.inner.lock().await.last_reply = args.text.clone();
        if args.speak && self.shared.inner.lock().await.speak && cfg!(target_os = "macos") {
            let _ = std::process::Command::new("say").arg(&args.text).spawn();
        }
        Ok(text_result(args.text))
    }

    #[tool(name = "aegis_route", description = "Send text to one configured model profile, then its fallbacks. Does not click.")]
    async fn aegis_route(&self, Parameters(args): Parameters<RouteArgs>) -> Result<CallToolResult, McpError> {
        match complete(&self.shared.config, &args.profile, "You are A.E.G.I.S. Answer in plain sentences.", &args.text).await {
            Ok(text) => {
                self.shared.inner.lock().await.last_reply = text.clone();
                Ok(text_result(text))
            }
            Err(err) => Err(McpError::internal_error(err.0, None)),
        }
    }

    #[tool(name = "aegis_system", description = "Process and machine facts. No secrets and no screenshot.")]
    async fn aegis_system(&self) -> Result<CallToolResult, McpError> {
        let session = self.shared.inner.lock().await;
        let body = json!({
            "version": env!("CARGO_PKG_VERSION"),
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "pid": std::process::id(),
            "mode": session.mode.as_str(),
            "telemetry": false,
            "mcp_servers": self.host.list_specs(),
        });
        Ok(text_result(body.to_string()))
    }

    #[tool(name = "aegis_list_servers", description = "Enabled external MCP servers from config. Nothing is spawned.")]
    async fn aegis_list_servers(&self) -> Result<CallToolResult, McpError> {
        Ok(text_result(self.host.list_specs().to_string()))
    }

    #[tool(name = "aegis_list_tools", description = "Spawn one configured stdio MCP server if needed and list its tools.")]
    async fn aegis_list_tools(&self, Parameters(args): Parameters<ServerArgs>) -> Result<CallToolResult, McpError> {
        match self.host.list_tools(&args.server).await {
            Ok(text) => Ok(text_result(text)),
            Err(err) => Err(McpError::invalid_params(err, None)),
        }
    }

    #[tool(name = "aegis_call_tool", description = "Call a tool on a configured stdio MCP server.")]
    async fn aegis_call_tool(&self, Parameters(args): Parameters<CallArgs>) -> Result<CallToolResult, McpError> {
        match self.host.call(&args.server, &args.tool, args.arguments).await {
            Ok(text) => Ok(text_result(text)),
            Err(err) => Err(McpError::invalid_params(err, None)),
        }
    }

    #[tool(name = "aegis_assess", description = "Return safe, confirm, or blocked for one action. Does not perform it.")]
    async fn aegis_assess(&self, Parameters(args): Parameters<ScreenArgs>) -> Result<CallToolResult, McpError> {
        let mut action = Action::new(args.kind);
        action.text = args.text;
        action.key = args.key;
        action.app = args.app;
        action.reason = args.reason;
        let (risk, reason) = assess(&action, None);
        let name = match risk {
            aegis_core::Risk::Safe => "safe",
            aegis_core::Risk::Confirm => "confirm",
            aegis_core::Risk::Blocked => "blocked",
        };
        Ok(text_result(format!("{name}: {reason}")))
    }
}

#[prompt_router]
impl Aegis {
    #[prompt(name = "morning_brief")]
    async fn morning_brief(&self, Parameters(args): Parameters<TaskArgs>) -> Result<GetPromptResult, McpError> {
        Ok(prompt_result(
            "Morning brief",
            format!("Prepare a short morning brief for this task, with decisions and nothing speculative presented as fact:\n{}", args.task),
        ))
    }

    #[prompt(name = "Optimize this workflow", description = "Optimize this workflow")]
    async fn optimize_this_workflow(&self, Parameters(args): Parameters<TaskArgs>) -> Result<GetPromptResult, McpError> {
        Ok(prompt_result(
            "Optimize this workflow",
            format!(
                "Optimize this workflow. Suggest a shorter repeated sequence and dry-run it with optimize_workflow. \
Do not inject clicks, typing, or keystrokes. Passwords stay blocked. \
If captures is not true, do not request a screenshot.\n{}",
                args.task
            ),
        ))
    }

    #[prompt(name = "screen_task")]
    async fn screen_task(&self, Parameters(args): Parameters<TaskArgs>) -> Result<GetPromptResult, McpError> {
        Ok(prompt_result(
            "Screen task",
            format!("Plan this screen task as dry-run steps. Do not assume a click has happened.\n{}", args.task),
        ))
    }

    #[prompt(name = "delegate_grok")]
    async fn delegate_grok(&self, Parameters(args): Parameters<TaskArgs>) -> Result<GetPromptResult, McpError> {
        let profile = self.shared.config.grok_model.clone();
        Ok(prompt_result(
            "Delegate to Grok",
            format!("Use the A.E.G.I.S. model profile '{profile}' for this task and return the answer without acting on the screen:\n{}", args.task),
        ))
    }

    #[prompt(name = "delegate_chatgpt")]
    async fn delegate_chatgpt(&self, Parameters(args): Parameters<TaskArgs>) -> Result<GetPromptResult, McpError> {
        let profile = self.shared.config.chatgpt_model.clone();
        Ok(prompt_result(
            "Delegate to ChatGPT",
            format!("Use the A.E.G.I.S. model profile '{profile}' for this task and return the answer without acting on the screen:\n{}", args.task),
        ))
    }
}

#[tool_handler(router = self.tool_router)]
#[prompt_handler(router = self.prompt_router)]
impl ServerHandler for Aegis {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(
            ServerCapabilities::builder()
                .enable_prompts()
                .enable_resources()
                .enable_tools()
                .build(),
        )
        .with_server_info(Implementation::from_build_env())
        .with_protocol_version(ProtocolVersion::V_2024_11_05)
        .with_instructions(
            "A.E.G.I.S. is a local executive agent. Default mode is dry-run. \
Password fields, secrets, and unknown actions are blocked. \
approved=true covers a confirm-level screen action only. \
This stdio process does not inject. The menu-bar app is the only process that can announce captures or click. \
Dry-run and guide never inject. Passwords stay blocked. Escape twice stops a turn before the next click. \
Resources are text. Screenshot pixels are not retained.",
        )
    }

    async fn list_resources(
        &self,
        _request: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> Result<ListResourcesResult, McpError> {
        Ok(ListResourcesResult {
            resources: vec![
                Resource::new("aegis://status", "status"),
                Resource::new("aegis://last-action", "last-action"),
                Resource::new("aegis://mode", "mode"),
                Resource::new("aegis://config", "config"),
                Resource::new("aegis://actions", "actions"),
                Resource::new("aegis://screen", "screen"),
                Resource::new("aegis://apps", "apps"),
                Resource::new("aegis://persona", "persona"),
            ],
            ..Default::default()
        })
    }

    async fn read_resource(
        &self,
        request: ReadResourceRequestParams,
        _: RequestContext<RoleServer>,
    ) -> Result<ReadResourceResponse, McpError> {
        let uri = request.uri.clone();
        let live = match crate::live::get("/v1/status").await {
            crate::live::Live::Ready(value) => Some(value),
            crate::live::Live::Down => None,
        };
        let body = match uri.as_str() {
            "aegis://status" => match &live {
                Some(value) => value.to_string(),
                None => self.shared.inner.lock().await.status_json().to_string(),
            },
            "aegis://mode" => match &live {
                Some(value) => value.get("mode").and_then(Value::as_str).unwrap_or("dry_run").to_string(),
                None => self.shared.inner.lock().await.mode.as_str().to_string(),
            },
            "aegis://last-action" => match &live {
                Some(value) => value.get("last_action").and_then(Value::as_str).unwrap_or("").to_string(),
                None => self.shared.inner.lock().await.screen_note.clone(),
            },
            "aegis://config" => public_config(&self.shared),
            "aegis://actions" => match &live {
                Some(value) => value
                    .get("actions")
                    .and_then(Value::as_array)
                    .map(|lines| {
                        lines
                            .iter()
                            .filter_map(Value::as_str)
                            .collect::<Vec<_>>()
                            .join("\n")
                    })
                    .unwrap_or_default(),
                None => {
                    let session = self.shared.inner.lock().await;
                    session.actions.iter().cloned().collect::<Vec<_>>().join("\n")
                }
            },
            "aegis://screen" => match &live {
                Some(value) => value.get("last_action").and_then(Value::as_str).unwrap_or("").to_string(),
                None => self.shared.inner.lock().await.screen_note.clone(),
            },
            "aegis://apps" => match computer::read_desktop("apps", json!({})).await {
                Ok(text) => text,
                Err(err) => err,
            },
            "aegis://persona" => {
                let session = self.shared.inner.lock().await;
                let captures = live.as_ref().and_then(|value| value.get("captures")).and_then(Value::as_bool);
                json!({
                    "persona": crate::state::persona_json(),
                    "mode": session.mode.as_str(),
                    "status": session.status,
                    "stopped": session.stopped,
                    "speak": session.speak,
                    "front_app": session.front_app,
                    "captures": captures,
                })
                .to_string()
            }
            _ => {
                return Err(McpError::resource_not_found(
                    "resource_not_found",
                    Some(json!({"uri": uri})),
                ))
            }
        };
        Ok(ReadResourceResult::new(vec![ResourceContents::text(body, uri)]).into())
    }

    async fn initialize(
        &self,
        request: InitializeRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<InitializeResult, McpError> {
        context.peer.set_peer_info(request.clone());
        self.negotiate_initialize(&request)
    }
}

fn point(x: f64, y: f64) -> Result<(i32, i32), String> {
    if !x.is_finite() || !y.is_finite() {
        return Err("Coordinates must be finite.".into());
    }
    if !(0.0..=20_000.0).contains(&x) || !(0.0..=20_000.0).contains(&y) {
        return Err("Coordinates are off the screen.".into());
    }
    Ok((x.round() as i32, y.round() as i32))
}

fn live_body(live: crate::live::Live) -> Option<String> {
    match live {
        crate::live::Live::Ready(value) => Some(value.to_string()),
        crate::live::Live::Down => None,
    }
}

fn text_result(text: impl Into<String>) -> CallToolResult {
    CallToolResult::success(vec![ContentBlock::text(text.into())])
}

fn prompt_result(description: &str, text: String) -> GetPromptResult {
    GetPromptResult::new(vec![PromptMessage::new_text(Role::User, text)]).with_description(description)
}

fn public_config(shared: &Shared) -> String {
    let config = &shared.config;
    let models: Vec<_> = config
        .models
        .iter()
        .map(|(name, profile)| {
            json!({
                "name": name,
                "provider": profile.provider,
                "model": profile.model,
                "local": profile.is_local(),
            })
        })
        .collect();
    json!({
        "mode": config.mode.as_str(),
        "planner": config.planner,
        "fast": config.fast,
        "fallback": config.fallback,
        "host": config.host,
        "port": config.port,
        "capture_private": config.capture_private,
        "pairing_token": "redacted",
        "models": models,
    })
    .to_string()
}

pub fn server(shared: Shared) -> Aegis {
    let host = Host::new(shared.config.mcp_servers.clone(), shared.config.mcp_idle_secs);
    let host_for_reap = host.clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(30)).await;
            host_for_reap.reap().await;
        }
    });
    Aegis::new(shared, host)
}
