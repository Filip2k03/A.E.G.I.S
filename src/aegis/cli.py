"""Command line. `aegis serve` is what the menu-bar app launches."""

from __future__ import annotations

import argparse
import asyncio
import getpass
import logging
import os
import shutil
import sys

from aegis import __version__
from aegis.agent.loop import AgentLoop
from aegis.config import USER_CONFIG, Settings, ensure_user_config, load_settings
from aegis.http_api import HttpApi
from aegis.hub import Hub
from aegis.mcp.server import build_default, serve_stdio
from aegis.models.base import ModelError
from aegis.models.registry import ModelRegistry
from aegis.runtime import ensure_token, write_runtime
from aegis.secrets import SecretError, delete_key, resolve_api_key, store_key
from aegis.server import Gateway
from aegis.voice.stt import Transcriber
from aegis.voice.tts import Speech


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(prog="aegis", description="A.E.G.I.S. executive guidance system")
    parser.add_argument("--version", action="version", version=f"A.E.G.I.S. {__version__}")
    sub = parser.add_subparsers(dest="command", required=True)

    sub.add_parser("serve", help="Run the local brain")
    sub.add_parser("doctor", help="Check the local setup")
    sub.add_parser("mcp", help="MCP server on stdin/stdout")
    sub.add_parser("demo", help="Speak a dry-run status line with no model call")

    once = sub.add_parser("once", help="Handle one request and exit")
    once.add_argument("text")
    once.add_argument("--yes", action="store_true", help="Approve confirmation gates (still blocks passwords)")

    say = sub.add_parser("say", help="Speak text with the configured voice")
    say.add_argument("text")

    keys = sub.add_parser("keys", help="Store or remove an API key in the macOS Keychain")
    keys_sub = keys.add_subparsers(dest="keys_command", required=True)
    set_key = keys_sub.add_parser("set")
    set_key.add_argument("name")
    keys_sub.add_parser("path")
    delete = keys_sub.add_parser("delete")
    delete.add_argument("name")

    args = parser.parse_args(argv)
    logging.basicConfig(level=os.environ.get("AEGIS_LOG", "INFO"), format="%(levelname)s %(message)s")
    try:
        if args.command == "serve":
            return asyncio.run(_serve())
        if args.command == "doctor":
            return _doctor()
        if args.command == "mcp":
            return asyncio.run(serve_stdio(build_default()))
        if args.command == "demo":
            return asyncio.run(_demo())
        if args.command == "once":
            return asyncio.run(_once(args.text, assume_yes=args.yes))
        if args.command == "say":
            return asyncio.run(_say(args.text))
        if args.command == "keys":
            return _keys(args)
    except KeyboardInterrupt:
        return 130
    except (SecretError, ModelError, FileNotFoundError, ValueError) as exc:
        print(exc, file=sys.stderr)
        return 1
    return 0


async def _serve() -> int:
    settings, hub, loop = _stack()
    token = ensure_token(settings)
    write_runtime(settings, token)
    gateway = Gateway(settings, loop, hub, Transcriber(settings))
    http = HttpApi(settings, loop, hub)
    await gateway.start()
    await http.start()
    print(f"A.E.G.I.S. {__version__}  mode={hub.mode}", file=sys.stderr)
    print(f"websocket  {settings.host}:{settings.port}", file=sys.stderr)
    print(f"http       {settings.host}:{settings.port + 1}", file=sys.stderr)
    print(f"token      {token}", file=sys.stderr)
    print("No telemetry. Ctrl-C stops the brain.", file=sys.stderr)
    try:
        await asyncio.Future()
    finally:
        gateway.close()
    return 0


async def _once(text: str, *, assume_yes: bool) -> int:
    _settings, hub, loop = _stack()

    async def confirm(summary: str) -> bool:
        if assume_yes:
            print(f"Approved: {summary}", file=sys.stderr)
            return True
        answer = input(f"Allow — {summary} [y/N] ")
        return answer.strip().lower() in {"y", "yes"}

    loop.confirmer = confirm
    reply = await loop.handle_text(text)
    if reply:
        print(reply)
    return 0


async def _say(text: str) -> int:
    settings = _settings_only()
    await Speech(settings).speak(text)
    return 0


async def _demo() -> int:
    settings = _settings_only()
    hub = Hub()
    hub.mode = "dry_run"
    speech = Speech(settings)
    await speech.speak("A.E.G.I.S. is standing by in dry run. No model was called.")
    print(f"mode={hub.mode} config={settings.path}")
    return 0


def _doctor() -> int:
    settings = _settings_only()
    print(f"A.E.G.I.S. {__version__}")
    print(f"python     {sys.version.split()[0]}")
    print(f"config     {settings.path}")
    print(f"mode       {settings.mode}")
    print(f"planner    {settings.planner}")
    print(f"fast       {settings.fast}")
    print(f"server     {settings.host}:{settings.port}")
    failures = 0
    for name in [settings.planner, settings.fast, *settings.fallback]:
        if name not in settings.models:
            print(f"model      {name}: MISSING from config")
            failures += 1
            continue
        profile = settings.models[name]
        present = _key_present(profile.api_key_env) if profile.api_key_env else False
        if profile.api_key_optional:
            label = "present" if present else "not required"
        else:
            label = "present" if present else "MISSING"
            if not present:
                failures += 1
        print(f"key        {profile.api_key_env or '-'} for {name}: {label}")
    for tool in ("say", "screencapture", "osascript", "swift"):
        found = shutil.which(tool)
        print(f"tool       {tool}: {'yes' if found else 'no'}")
        if tool != "swift" and not found and sys.platform == "darwin":
            failures += 1
    if sys.platform != "darwin":
        print(f"platform   {sys.platform}: screen control is preview-only")
    print("telemetry  off")
    if failures:
        print(f"{failures} check(s) need attention. Chat still starts once a key is present.")
        return 1
    print("ready")
    return 0


def _key_present(env_name: str) -> bool:
    if os.environ.get(env_name):
        return True
    try:
        return bool(resolve_api_key(env_name, optional=True))
    except SecretError:
        return False


def _keys(args) -> int:
    if args.keys_command == "path":
        print(USER_CONFIG)
        return 0
    if args.keys_command == "delete":
        delete_key(args.name)
        print(f"Removed {args.name} from the Keychain.")
        return 0
    value = getpass.getpass(f"{args.name}: ")
    store_key(args.name, value.strip())
    print(f"Stored {args.name} in the Keychain. It was not written to config.")
    return 0


def _settings_only() -> Settings:
    ensure_user_config()
    return load_settings()


def _stack() -> tuple[Settings, Hub, AgentLoop]:
    settings = _settings_only()
    ensure_token(settings)
    hub = Hub()
    hub.mode = settings.mode
    hub.speak_replies = settings.speak_replies
    registry = ModelRegistry(settings)
    loop = AgentLoop(settings, registry, hub, Speech(settings))
    return settings, hub, loop
