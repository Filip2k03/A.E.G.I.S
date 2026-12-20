//! Provider calls. The HTTP client is built on the first request, not at process start.

use std::process::Command;
use std::time::Duration;

use serde_json::{json, Value};

use crate::b64::encode;
use crate::config::{Config, ModelProfile};

#[derive(Debug)]
pub struct ModelError(pub String);

impl std::fmt::Display for ModelError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

pub async fn complete(config: &Config, profile_name: &str, system: &str, user: &str) -> Result<String, ModelError> {
    complete_with(config, profile_name, system, user, None).await
}

/// `image` is PNG bytes for this call only. Private capture never sends them to a non-local profile.
pub async fn complete_with(
    config: &Config,
    profile_name: &str,
    system: &str,
    user: &str,
    image: Option<&[u8]>,
) -> Result<String, ModelError> {
    let encoded = image.map(encode);
    if encoded.as_ref().is_some_and(|value| value.len() > 6_000_000) {
        return Err(ModelError("Screenshot is too large to send.".into()));
    }
    let mut errors = Vec::new();
    let mut eligible = false;
    for name in chain(config, profile_name) {
        let Some(profile) = config.models.get(&name) else {
            errors.push(format!("{name}: missing profile"));
            continue;
        };
        let shot = if encoded.is_some() {
            if !allows_image(profile, config.capture_private) {
                let why = if config.capture_private && !profile.is_local() {
                    "private capture withheld the screenshot"
                } else {
                    "profile has no vision"
                };
                errors.push(format!("{name}: {why}"));
                continue;
            }
            eligible = true;
            encoded.as_deref()
        } else {
            None
        };
        match complete_one(profile, system, user, shot).await {
            Ok(text) => return Ok(text),
            Err(err) => errors.push(format!("{name}: {err}")),
        }
    }
    if encoded.is_some() && !eligible {
        return Err(ModelError(
            if config.capture_private {
                "Private capture refused a cloud screenshot, and no local vision model is configured.".into()
            } else {
                "No configured model accepts images.".into()
            },
        ));
    }
    Err(ModelError(format!("Every model failed. {}", errors.join("; "))))
}

pub fn allows_image(profile: &ModelProfile, private_capture: bool) -> bool {
    profile.vision && (!private_capture || profile.is_local())
}

fn chain(config: &Config, primary: &str) -> Vec<String> {
    let mut names = vec![primary.to_string()];
    for name in &config.fallback {
        if !names.iter().any(|item| item == name) {
            names.push(name.clone());
        }
    }
    names
}

async fn complete_one(profile: &ModelProfile, system: &str, user: &str, image_b64: Option<&str>) -> Result<String, ModelError> {
    let key = api_key(profile)?;
    let style = if profile.api_style.is_empty() {
        match profile.provider.as_str() {
            "anthropic" => "anthropic",
            "gemini" => "gemini",
            "xai" => "responses",
            _ => "chat",
        }
    } else {
        profile.api_style.as_str()
    };
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(60))
        .build()
        .map_err(|err| ModelError(err.to_string()))?;
    match style {
        "responses" => responses(&client, profile, &key, system, user, image_b64).await,
        "anthropic" => anthropic(&client, profile, &key, system, user, image_b64).await,
        "gemini" => gemini(&client, profile, &key, system, user, image_b64).await,
        _ => chat(&client, profile, &key, system, user, image_b64).await,
    }
}

/// `env`, `keychain`, `optional`, or `missing`. The secret itself is not returned.
pub fn credential_state(profile: &ModelProfile) -> &'static str {
    if profile.api_key_env.is_empty() {
        return if profile.api_key_optional { "optional" } else { "missing" };
    }
    if std::env::var(&profile.api_key_env).ok().is_some_and(|value| !value.is_empty()) {
        return "env";
    }
    if keychain(&profile.api_key_env).is_some() {
        return "keychain";
    }
    if profile.api_key_optional { "optional" } else { "missing" }
}

fn api_key(profile: &ModelProfile) -> Result<String, ModelError> {
    if profile.api_key_env.is_empty() {
        return if profile.api_key_optional { Ok(String::new()) } else { Err(ModelError("no api_key_env".into())) };
    }
    if let Ok(value) = std::env::var(&profile.api_key_env) {
        if !value.is_empty() {
            return Ok(value);
        }
    }
    if let Some(value) = keychain(&profile.api_key_env) {
        return Ok(value);
    }
    if profile.api_key_optional {
        Ok(String::new())
    } else {
        Err(ModelError(format!("missing {}", profile.api_key_env)))
    }
}

fn keychain(account: &str) -> Option<String> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let output = Command::new("security")
        .args(["find-generic-password", "-s", "AEGIS", "-a", account, "-w"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8(output.stdout).ok()?.trim().to_string();
    if text.is_empty() { None } else { Some(text) }
}

async fn chat(
    client: &reqwest::Client,
    profile: &ModelProfile,
    key: &str,
    system: &str,
    user: &str,
    image_b64: Option<&str>,
) -> Result<String, ModelError> {
    let url = format!("{}/chat/completions", profile.base_url.trim_end_matches('/'));
    let user_content = match image_b64 {
        Some(image) => json!([
            {"type": "text", "text": user},
            {"type": "image_url", "image_url": {"url": format!("data:image/png;base64,{image}")}}
        ]),
        None => json!(user),
    };
    let mut request = client.post(url).json(&json!({
        "model": profile.model,
        "messages": [
            {"role": "system", "content": system},
            {"role": "user", "content": user_content}
        ],
        "max_tokens": 800
    }));
    if !key.is_empty() {
        request = request.bearer_auth(key);
    }
    if !profile.bot_id.is_empty() {
        request = request.header("x-grok-bot-id", &profile.bot_id);
    }
    let response = request.send().await.map_err(|err| ModelError(err.to_string()))?;
    let status = response.status();
    let body: Value = response.json().await.map_err(|err| ModelError(err.to_string()))?;
    if !status.is_success() {
        return Err(ModelError(format!("HTTP {status}: {}", trim_json(&body))));
    }
    parse_chat_body(&body).ok_or_else(|| ModelError("empty chat response".into()))
}

async fn responses(
    client: &reqwest::Client,
    profile: &ModelProfile,
    key: &str,
    system: &str,
    user: &str,
    image_b64: Option<&str>,
) -> Result<String, ModelError> {
    let url = format!("{}/responses", profile.base_url.trim_end_matches('/'));
    let mut parts = vec![json!({"type": "input_text", "text": user})];
    if let Some(image) = image_b64 {
        parts.push(json!({"type": "input_image", "image_url": format!("data:image/png;base64,{image}")}));
    }
    let mut request = client.post(url).json(&json!({
        "model": profile.model,
        "input": [
            {"role": "system", "content": [{"type": "input_text", "text": system}]},
            {"role": "user", "content": parts}
        ],
        "max_output_tokens": 800
    }));
    if !key.is_empty() {
        request = request.bearer_auth(key);
    }
    let response = request.send().await.map_err(|err| ModelError(err.to_string()))?;
    let status = response.status();
    let body: Value = response.json().await.map_err(|err| ModelError(err.to_string()))?;
    if !status.is_success() {
        return Err(ModelError(format!("HTTP {status}: {}", trim_json(&body))));
    }
    parse_responses_body(&body).ok_or_else(|| ModelError("empty responses body".into()))
}

async fn anthropic(
    client: &reqwest::Client,
    profile: &ModelProfile,
    key: &str,
    system: &str,
    user: &str,
    image_b64: Option<&str>,
) -> Result<String, ModelError> {
    let url = format!("{}/v1/messages", profile.base_url.trim_end_matches('/'));
    let content = match image_b64 {
        Some(image) => json!([
            {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": image}},
            {"type": "text", "text": user}
        ]),
        None => json!(user),
    };
    let response = client
        .post(url)
        .header("x-api-key", key)
        .header("anthropic-version", "2023-06-01")
        .json(&json!({
            "model": profile.model,
            "max_tokens": 800,
            "system": system,
            "messages": [{"role": "user", "content": content}]
        }))
        .send()
        .await
        .map_err(|err| ModelError(err.to_string()))?;
    let status = response.status();
    let body: Value = response.json().await.map_err(|err| ModelError(err.to_string()))?;
    if !status.is_success() {
        return Err(ModelError(format!("HTTP {status}: {}", trim_json(&body))));
    }
    let text = body["content"]
        .as_array()
        .and_then(|parts| parts.iter().filter_map(|part| part["text"].as_str()).next())
        .unwrap_or("");
    if text.is_empty() { Err(ModelError("empty anthropic response".into())) } else { Ok(text.to_string()) }
}

async fn gemini(
    client: &reqwest::Client,
    profile: &ModelProfile,
    key: &str,
    system: &str,
    user: &str,
    image_b64: Option<&str>,
) -> Result<String, ModelError> {
    let url = format!(
        "{}/models/{}:generateContent",
        profile.base_url.trim_end_matches('/'),
        profile.model
    );
    let mut parts = vec![json!({"text": user})];
    if let Some(image) = image_b64 {
        parts.push(json!({"inline_data": {"mime_type": "image/png", "data": image}}));
    }
    let response = client
        .post(url)
        .query(&[("key", key)])
        .json(&json!({
            "systemInstruction": {"parts": [{"text": system}]},
            "contents": [{"role": "user", "parts": parts}]
        }))
        .send()
        .await
        .map_err(|err| ModelError(err.to_string()))?;
    let status = response.status();
    let body: Value = response.json().await.map_err(|err| ModelError(err.to_string()))?;
    if !status.is_success() {
        return Err(ModelError(format!("HTTP {status}: {}", trim_json(&body))));
    }
    let text = body["candidates"][0]["content"]["parts"][0]["text"].as_str().unwrap_or("");
    if text.is_empty() { Err(ModelError("empty gemini response".into())) } else { Ok(text.to_string()) }
}

pub fn parse_chat_body(body: &Value) -> Option<String> {
    let text = body["choices"][0]["message"]["content"].as_str()?.trim();
    if text.is_empty() { None } else { Some(text.to_string()) }
}

pub fn parse_responses_body(body: &Value) -> Option<String> {
    if let Some(text) = body["output_text"].as_str() {
        if !text.trim().is_empty() {
            return Some(text.to_string());
        }
    }
    let mut out = String::new();
    for item in body["output"].as_array()? {
        if let Some(parts) = item["content"].as_array() {
            for part in parts {
                if let Some(text) = part["text"].as_str() {
                    out.push_str(text);
                }
            }
        }
    }
    if out.trim().is_empty() { None } else { Some(out) }
}

fn trim_json(body: &Value) -> String {
    let text = body.to_string();
    text.chars().take(240).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_chat_and_responses() {
        let chat = json!({"choices":[{"message":{"content":"Standing by."}}]});
        assert_eq!(parse_chat_body(&chat).as_deref(), Some("Standing by."));
        let responses = json!({"output":[{"content":[{"text":"Ready."}]}]});
        assert_eq!(parse_responses_body(&responses).as_deref(), Some("Ready."));
    }

    #[test]
    fn private_capture_skips_cloud_images() {
        let cloud = profile("xai", "https://api.x.ai/v1", true);
        let local = profile("ollama", "http://127.0.0.1:11434/v1", true);
        let blind = profile("ollama", "http://127.0.0.1:11434/v1", false);
        assert!(!allows_image(&cloud, true));
        assert!(allows_image(&local, true));
        assert!(allows_image(&cloud, false));
        assert!(!allows_image(&blind, false));
    }

    fn profile(provider: &str, base_url: &str, vision: bool) -> ModelProfile {
        ModelProfile {
            provider: provider.into(),
            model: "m".into(),
            base_url: base_url.into(),
            vision,
            api_key_env: String::new(),
            api_key_optional: true,
            api_style: String::new(),
            bot_id: String::new(),
        }
    }
}
