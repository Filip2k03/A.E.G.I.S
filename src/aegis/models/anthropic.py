"""Anthropic Messages API."""

from __future__ import annotations

import json
from collections.abc import AsyncIterator

from aegis.config import ModelProfile
from aegis.models.base import ModelError
from aegis.models.http import client, raise_for_status
from aegis.secrets import SecretError, resolve_api_key
from aegis.types import ChatMessage, Completion


class AnthropicAdapter:
    def __init__(self, key_resolver=resolve_api_key) -> None:
        self._keys = key_resolver

    async def complete(
        self,
        profile: ModelProfile,
        messages: list[ChatMessage],
        *,
        max_tokens: int = 1200,
    ) -> Completion:
        parts = [piece async for piece in self.stream(profile, messages, max_tokens=max_tokens)]
        text = "".join(parts).strip()
        if not text:
            raise ModelError("Anthropic returned an empty response.")
        return Completion(text=text, model=profile.model, provider="anthropic", profile=profile.name)

    async def stream(
        self,
        profile: ModelProfile,
        messages: list[ChatMessage],
        *,
        max_tokens: int = 1200,
    ) -> AsyncIterator[str]:
        system, conversation = _split(messages)
        payload: dict = {
            "model": profile.model,
            "max_tokens": max_tokens,
            "messages": conversation,
            "stream": True,
        }
        if system:
            payload["system"] = system
        try:
            key = self._keys(profile.api_key_env or "ANTHROPIC_API_KEY", optional=profile.api_key_optional)
        except SecretError as exc:
            raise ModelError(str(exc)) from exc
        headers = {
            "content-type": "application/json",
            "anthropic-version": "2023-06-01",
        }
        if key:
            headers["x-api-key"] = key
        url = profile.base_url.rstrip("/") + "/v1/messages"
        async with client() as http:
            async with http.stream("POST", url, headers=headers, json=payload) as response:
                if response.status_code >= 400:
                    response._content = await response.aread()
                    raise_for_status(response, "anthropic")
                async for line in response.aiter_lines():
                    piece = _event_text(line)
                    if piece:
                        yield piece


def _split(messages: list[ChatMessage]) -> tuple[str, list[dict]]:
    system_parts: list[str] = []
    conversation: list[dict] = []
    for message in messages:
        if message.role == "system":
            system_parts.append(message.text)
            continue
        role = "assistant" if message.role == "assistant" else "user"
        content: list[dict] = [{"type": "text", "text": message.text}]
        if message.image_png and role == "user":
            import base64

            content.append(
                {
                    "type": "image",
                    "source": {
                        "type": "base64",
                        "media_type": "image/png",
                        "data": base64.b64encode(message.image_png).decode("ascii"),
                    },
                }
            )
        conversation.append({"role": role, "content": content})
    if not conversation:
        conversation.append({"role": "user", "content": [{"type": "text", "text": ""}]})
    return "\n".join(system_parts), conversation


def _event_text(line: str) -> str:
    line = line.strip()
    if not line.startswith("data:"):
        return ""
    raw = line[5:].strip()
    if not raw:
        return ""
    try:
        payload = json.loads(raw)
    except json.JSONDecodeError:
        return ""
    if payload.get("type") != "content_block_delta":
        return ""
    delta = payload.get("delta") or {}
    text = delta.get("text") or ""
    return text if isinstance(text, str) else ""
