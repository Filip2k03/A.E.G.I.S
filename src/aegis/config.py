"""TOML configuration. User overrides live in ~/.aegis/config.toml."""

from __future__ import annotations

import os
import shutil
import tomllib
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any

from aegis.types import MODES


ROOT = Path(__file__).resolve().parents[2]
BUNDLED_CONFIG = ROOT / "config" / "default.toml"
USER_DIR = Path(os.environ.get("AEGIS_HOME", Path.home() / ".aegis")).expanduser()
USER_CONFIG = USER_DIR / "config.toml"
RUNTIME_JSON = USER_DIR / "runtime.json"


@dataclass(frozen=True)
class ModelProfile:
    name: str
    provider: str
    model: str
    base_url: str
    vision: bool = False
    api_key_env: str = ""
    api_key_optional: bool = False
    api_style: str = "chat"
    bot_id: str = ""

    @property
    def is_local(self) -> bool:
        from urllib.parse import urlparse

        host = (urlparse(self.base_url).hostname or "").lower()
        if host in {"localhost", "127.0.0.1", "::1"}:
            return True
        return self.provider in {"ollama", "lmstudio", "vllm", "local"}


@dataclass
class Settings:
    mode: str = "dry_run"
    speak_replies: bool = True
    planner: str = "grok-planner"
    fast: str = "grok-fast"
    fallback: list[str] = field(default_factory=list)
    max_steps: int = 8
    host: str = "127.0.0.1"
    port: int = 8765
    pairing_token: str = ""
    push_to_talk: str = "ctrl+space"
    capture_scope: str = "full"
    capture_private: bool = False
    stt: str = "auto"
    tts: str = "system"
    system_voice: str = "Samantha"
    live: bool = False
    live_provider: str = ""
    whisper_model: str = "small"
    parakeet_url: str = ""
    local_tts_url: str = ""
    openai_tts_model: str = "gpt-4o-mini-tts"
    openai_tts_voice: str = "alloy"
    eleven_voice: str = ""
    realtime_model: str = "gpt-realtime-2.1"
    gemini_live_model: str = "gemini-4-live"
    codex_enabled: bool = False
    chatgpt_desktop_enabled: bool = False
    grok_cli_command: list[str] = field(default_factory=list)
    models: dict[str, ModelProfile] = field(default_factory=dict)
    collaborator_models: dict[str, str] = field(default_factory=dict)
    path: Path = USER_CONFIG

    def profile(self, name: str) -> ModelProfile:
        try:
            return self.models[name]
        except KeyError as exc:
            known = ", ".join(sorted(self.models)) or "(none)"
            raise KeyError(f"Unknown model profile '{name}'. Configured: {known}") from exc


def ensure_user_config() -> Path:
    USER_DIR.mkdir(parents=True, exist_ok=True)
    try:
        os.chmod(USER_DIR, 0o700)
    except OSError:
        pass
    if not USER_CONFIG.exists():
        source = BUNDLED_CONFIG if BUNDLED_CONFIG.exists() else None
        if source is None:
            raise FileNotFoundError(f"Bundled config missing at {BUNDLED_CONFIG}")
        shutil.copy(source, USER_CONFIG)
        os.chmod(USER_CONFIG, 0o600)
    return USER_CONFIG


def load_settings(path: Path | None = None) -> Settings:
    config_path = path or (USER_CONFIG if USER_CONFIG.exists() else BUNDLED_CONFIG)
    if not config_path.exists():
        raise FileNotFoundError(f"No config at {config_path}")
    with config_path.open("rb") as handle:
        raw = tomllib.load(handle)
    return _from_dict(raw, config_path)


def _from_dict(raw: dict[str, Any], path: Path) -> Settings:
    agent = raw.get("agent") or {}
    server = raw.get("server") or {}
    hotkey = raw.get("hotkey") or {}
    capture = raw.get("capture") or {}
    voice = raw.get("voice") or {}
    whisper = voice.get("whisper") or {}
    parakeet = voice.get("parakeet") or {}
    local_tts = voice.get("local_tts") or {}
    collab = raw.get("collaborators") or {}
    mode = str(agent.get("mode") or "dry_run")
    if mode not in MODES:
        raise ValueError(f"agent.mode must be one of {MODES}, got {mode!r}")
    models: dict[str, ModelProfile] = {}
    for name, body in (raw.get("models") or {}).items():
        if not isinstance(body, dict):
            continue
        models[name] = ModelProfile(
            name=name,
            provider=str(body.get("provider") or "openai_compatible"),
            model=str(body.get("model") or ""),
            base_url=str(body.get("base_url") or "").rstrip("/"),
            vision=bool(body.get("vision") or False),
            api_key_env=str(body.get("api_key_env") or ""),
            api_key_optional=bool(body.get("api_key_optional") or False),
            api_style=str(body.get("api_style") or _default_style(str(body.get("provider") or ""))),
            bot_id=str(body.get("bot_id") or ""),
        )
    grok_cmd = collab.get("grok_cli_command") or []
    if isinstance(grok_cmd, str):
        grok_cmd = [grok_cmd]
    return Settings(
        mode=mode,
        speak_replies=bool(agent.get("speak_replies", True)),
        planner=str(agent.get("planner") or "grok-planner"),
        fast=str(agent.get("fast") or "grok-fast"),
        fallback=[str(item) for item in (agent.get("fallback") or [])],
        max_steps=int(agent.get("max_steps") or 8),
        host=str(server.get("host") or "127.0.0.1"),
        port=int(server.get("port") or 8765),
        pairing_token=str(server.get("pairing_token") or ""),
        push_to_talk=str(hotkey.get("push_to_talk") or "ctrl+space"),
        capture_scope=str(capture.get("scope") or "full"),
        capture_private=bool(capture.get("private") or False),
        stt=str(voice.get("stt") or "auto"),
        tts=str(voice.get("tts") or "system"),
        system_voice=str(voice.get("system_voice") or "Samantha"),
        live=bool(voice.get("live") or False),
        live_provider=str(voice.get("live_provider") or ""),
        whisper_model=str(whisper.get("model") or "small"),
        parakeet_url=str(parakeet.get("url") or ""),
        local_tts_url=str(local_tts.get("url") or ""),
        openai_tts_model=str(voice.get("openai_tts_model") or "gpt-4o-mini-tts"),
        openai_tts_voice=str(voice.get("openai_tts_voice") or "alloy"),
        eleven_voice=str(voice.get("eleven_voice") or ""),
        realtime_model=str(voice.get("realtime_model") or "gpt-realtime-2.1"),
        gemini_live_model=str(voice.get("gemini_live_model") or "gemini-4-live"),
        codex_enabled=bool(collab.get("codex") or False),
        chatgpt_desktop_enabled=bool(collab.get("chatgpt_desktop") or False),
        grok_cli_command=[str(part) for part in grok_cmd],
        models=models,
        collaborator_models={
            "grok": str(collab.get("grok_model") or "grok-planner"),
            "chatgpt": str(collab.get("chatgpt_model") or "openai-planner"),
        },
        path=path,
    )


def _default_style(provider: str) -> str:
    if provider == "anthropic":
        return "anthropic"
    if provider == "gemini":
        return "gemini"
    if provider == "xai":
        return "responses"
    return "chat"
