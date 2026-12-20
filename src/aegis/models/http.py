"""Shared HTTP helpers. Response bodies are truncated before they surface."""

from __future__ import annotations

import base64
import re

import httpx

from aegis.models.base import ModelError

_KEY_RE = re.compile(r"(sk-|xai-|or-|AIza)[A-Za-z0-9_\-]{8,}")


def redact(text: str) -> str:
    return _KEY_RE.sub("[redacted]", text)


def png_data_url(png: bytes) -> str:
    return "data:image/png;base64," + base64.b64encode(png).decode("ascii")


def raise_for_status(response: httpx.Response, provider: str) -> None:
    if response.status_code < 400:
        return
    body = redact(response.text[:400].replace("\n", " "))
    raise ModelError(f"{provider} HTTP {response.status_code}: {body}")


def client() -> httpx.AsyncClient:
    return httpx.AsyncClient(timeout=httpx.Timeout(90.0, connect=10.0))
