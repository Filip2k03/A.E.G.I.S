"""Local runtime file the menu-bar app and the phone read. Mode 0600. No telemetry."""

from __future__ import annotations

import json
import os
import re
import secrets

from aegis.config import USER_CONFIG, USER_DIR, RUNTIME_JSON, Settings


def ensure_token(settings: Settings) -> str:
    token = settings.pairing_token.strip() or secrets.token_urlsafe(24)
    if token != settings.pairing_token:
        settings.pairing_token = token
        _write_token(settings.path if settings.path.exists() else USER_CONFIG, token)
    return token


def write_runtime(settings: Settings, token: str) -> None:
    USER_DIR.mkdir(parents=True, exist_ok=True)
    payload = {
        "host": settings.host,
        "port": settings.port,
        "http_port": settings.port + 1,
        "token": token,
        "mode": settings.mode,
        "push_to_talk": settings.push_to_talk,
    }
    temporary = RUNTIME_JSON.with_suffix(".json.tmp")
    temporary.write_text(json.dumps(payload, indent=2), encoding="utf-8")
    os.chmod(temporary, 0o600)
    temporary.replace(RUNTIME_JSON)


def _write_token(path, token: str) -> None:
    if not path.exists():
        return
    text = path.read_text(encoding="utf-8")
    replacement = f'pairing_token = "{token}"'
    updated, count = re.subn(r'pairing_token\s*=\s*"[^"]*"', replacement, text, count=1)
    if count == 0:
        updated = text.rstrip() + f'\npairing_token = "{token}"\n'
    path.write_text(updated, encoding="utf-8")
    try:
        os.chmod(path, 0o600)
    except OSError:
        pass
