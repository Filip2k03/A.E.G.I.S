//! A.E.G.I.S. brain. Stdout stays quiet unless a command prints a result.

mod bridge;
#[cfg(target_os = "macos")]
mod capture_kit;
mod computer;
mod desktop;
mod host;
mod live;
mod mcp_server;
mod runtime;
mod screen;
mod serve;
mod settings;
mod state;
mod turn;

use std::io::{self, Read};
use std::process::Command;

use aegis_core::{credential_state, load_config};
use rmcp::transport::io::stdio;
use rmcp::ServiceExt;

#[tokio::main(flavor = "current_thread")]
async fn main() {
    init_log();
    let mut args = std::env::args().skip(1);
    let command = args.next().unwrap_or_else(|| "serve".into());
    let code = match command.as_str() {
        "mcp" => mcp().await,
        "serve" => serve().await,
        "doctor" => doctor(),
        "once" => once(args).await,
        "token" => token(),
        "keys" => keys(args),
        "help" | "--help" | "-h" => {
            println!(
                "aegis mcp | serve | doctor | once [--yes] TEXT | token | keys set NAME\n\
A.E.G.I.S. {}  default mode is dry-run",
                env!("CARGO_PKG_VERSION")
            );
            0
        }
        other => {
            eprintln!("Unknown command '{other}'. Try `aegis help`.");
            2
        }
    };
    std::process::exit(code);
}

fn init_log() {
    if std::env::var_os("RUST_LOG").is_none() {
        return;
    }
    let _ = tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .with_writer(std::io::stderr)
        .try_init();
}

async fn mcp() -> i32 {
    let config = match load_config(None) {
        Ok(config) => config,
        Err(err) => {
            eprintln!("{err}");
            return 1;
        }
    };
    let shared = state::Shared::new(config);
    let server = mcp_server::server(shared);
    match server.serve(stdio()).await {
        Ok(running) => {
            if let Err(err) = running.waiting().await {
                eprintln!("mcp stopped: {err}");
                return 1;
            }
            0
        }
        Err(err) => {
            eprintln!("mcp failed: {err}");
            1
        }
    }
}

async fn serve() -> i32 {
    let config = match load_config(None) {
        Ok(config) => config,
        Err(err) => {
            eprintln!("{err}");
            return 1;
        }
    };
    let ready = match runtime::prepare(&config) {
        Ok(ready) => ready,
        Err(err) => {
            eprintln!("{err}");
            return 1;
        }
    };
    let token = ready.token;
    let shared = state::Shared::new(ready.config);
    {
        let mut session = shared.inner.lock().await;
        settings::load_into(&mut session, &shared.config);
        for line in runtime::recent_actions() {
            session.actions.push_back(line);
        }
    }
    if let Err(err) = serve::run(shared, token).await {
        eprintln!("{err}");
        return 1;
    }
    0
}

fn doctor() -> i32 {
    let config = match load_config(None) {
        Ok(config) => config,
        Err(err) => {
            eprintln!("{err}");
            return 1;
        }
    };
    let ready = match runtime::prepare(&config) {
        Ok(ready) => ready,
        Err(err) => {
            eprintln!("{err}");
            return 1;
        }
    };
    let config = ready.config;
    println!("A.E.G.I.S. {}", env!("CARGO_PKG_VERSION"));
    println!("config: {}", config.path.display());
    println!("mode: {}", config.mode.as_str());
    println!("telemetry: off");
    println!("state: {}", ready.dir.display());
    let mut missing = false;
    for name in std::iter::once(config.planner.as_str())
        .chain(std::iter::once(config.fast.as_str()))
        .chain(config.fallback.iter().map(String::as_str))
    {
        let Some(profile) = config.models.get(name) else {
            println!("model {name}: missing profile");
            missing = true;
            continue;
        };
        let state = credential_state(profile);
        println!("model {name}: {} ({}) key: {state}", profile.provider, profile.model);
        if state == "missing" && name == config.planner {
            missing = true;
        }
    }
    for tool in ["say", "screencapture", "osascript"] {
        let found = Command::new("/usr/bin/which")
            .arg(tool)
            .output()
            .map(|out| out.status.success())
            .unwrap_or(false);
        println!("{tool}: {}", if found { "yes" } else { "no" });
    }
    let enabled = config
        .mcp_servers
        .iter()
        .filter(|spec| spec.enabled && !spec.command.is_empty())
        .count();
    println!("mcp servers enabled: {enabled}");
    let backend = std::env::var("AEGIS_CAPTURE_BACKEND").unwrap_or_else(|_| "menu-bar".into());
    println!("capture backend: {backend}");
    #[cfg(target_os = "macos")]
    println!(
        "iosurface zero-copy: {}",
        if capture_kit::iosurface_zero_copy_enabled() { "on" } else { "off" }
    );
    if missing { 1 } else { 0 }
}

async fn once(args: impl Iterator<Item = String>) -> i32 {
    let args: Vec<String> = args.collect();
    let approve = args.iter().any(|arg| arg == "--yes");
    let text = args.into_iter().filter(|arg| arg != "--yes").collect::<Vec<_>>().join(" ");
    if text.trim().is_empty() {
        eprintln!("Usage: aegis once [--yes] TEXT");
        return 2;
    }
    let config = match load_config(None) {
        Ok(config) => config,
        Err(err) => {
            eprintln!("{err}");
            return 1;
        }
    };
    let shared = state::Shared::new(config);
    let reply = turn::handle_text(&shared, None, &text, approve).await;
    println!("{reply}");
    if reply.starts_with("blocked:") { 1 } else { 0 }
}

fn token() -> i32 {
    let config = match load_config(None) {
        Ok(config) => config,
        Err(err) => {
            eprintln!("{err}");
            return 1;
        }
    };
    match runtime::prepare(&config) {
        Ok(ready) => {
            println!("{}", ready.token);
            0
        }
        Err(err) => {
            eprintln!("{err}");
            1
        }
    }
}

fn keys(mut args: impl Iterator<Item = String>) -> i32 {
    let Some(action) = args.next() else {
        eprintln!("Usage: printf '%s' \"$KEY\" | aegis keys set NAME");
        return 2;
    };
    if action != "set" {
        eprintln!("Usage: printf '%s' \"$KEY\" | aegis keys set NAME");
        return 2;
    }
    let Some(name) = args.next() else {
        eprintln!("Usage: printf '%s' \"$KEY\" | aegis keys set NAME");
        return 2;
    };
    if !name.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '_') {
        eprintln!("Key name must be ASCII letters, digits, or underscore.");
        return 2;
    }
    let mut secret = String::new();
    if io::stdin().read_to_string(&mut secret).is_err() {
        eprintln!("Could not read the key from stdin.");
        return 1;
    }
    let secret = secret.trim().to_string();
    if secret.is_empty() || secret.contains(['\n', '\r', '\0']) {
        eprintln!("The key was empty.");
        return 1;
    }
    if !cfg!(target_os = "macos") {
        eprintln!("Keychain storage is implemented for macOS. Export {name} in the environment instead.");
        return 1;
    }
    let output = Command::new("security")
        .args(["add-generic-password", "-U", "-s", "AEGIS", "-a", &name, "-w", &secret])
        .output();
    drop(secret);
    match output {
        Ok(output) if output.status.success() => {
            println!("Stored {name} in the Keychain under service AEGIS.");
            0
        }
        Ok(output) => {
            eprintln!("{}", String::from_utf8_lossy(&output.stderr).trim());
            1
        }
        Err(err) => {
            eprintln!("{err}");
            1
        }
    }
}
