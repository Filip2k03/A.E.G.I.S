"""OpenAI-compatible chat and the Responses API (xAI, OpenAI, local servers)."""

from __future__ import annotations

import json
from collections.abc import AsyncIterator, Callable

from aegis.config import ModelProfile
from aegis.models.base import ModelError
from aegis.models.http import client, png_data_url, raise_for_status
from aegis.secrets import SecretError, resolve_api_key
from aegis.types import ChatMessage, Completion

KeyResolver = Callable[..., str | None]


class OpenAICompatibleAdapter:
    def __init__(self, key_resolver: KeyResolver = resolve_api_key) -> None:
        self._keys = key_resolver

    async def complete(
        self,
        profile: ModelProfile,
        messages: list[ChatMessage],
        *,
        max_tokens: int = 1200,
    ) -> Completion:
        if profile.api_style == "responses":
            text = await self._responses(profile, messages, max_tokens=max_tokens)
        else:
            parts = [piece async for piece in self._chat_stream(profile, messages, max_tokens=max_tokens)]
            text = "".join(parts)
        if not text.strip():
            raise ModelError(f"{profile.provider} returned an empty response.")
        return Completion(text=text, model=profile.model, provider=profile.provider, profile=profile.name)

    async def stream(
        self,
        profile: ModelProfile,
        messages: list[ChatMessage],
        *,
        max_tokens: int = 1200,
    ) -> AsyncIterator[str]:
        if profile.api_style == "responses":
            yield await self._responses(profile, messages, max_tokens=max_tokens)
            return
        async for piece in self._chat_stream(profile, messages, max_tokens=max_tokens):
            yield piece

    async def _chat_stream(
        self,
        profile: ModelProfile,
        messages: list[ChatMessage],
        *,
        max_tokens: int,
    ) -> AsyncIterator[str]:
        payload = {
            "model": profile.model,
            "messages": [chat_message(message) for message in messages],
            "max_tokens": max_tokens,
            "stream": True,
        }
        headers = self._headers(profile)
        url = profile.base_url.rstrip("/") + "/chat/completions"
        async with client() as http:
            async with http.stream("POST", url, headers=headers, json=payload) as response:
                if response.status_code >= 400:
                    body = await response.aread()
                    response._content = body
                    raise_for_status(response, profile.provider)
                async for line in response.aiter_lines():
                    piece = sse_text(line)
                    if piece:
                        yield piece

    async def _responses(
        self,
        profile: ModelProfile,
        messages: list[ChatMessage],
        *,
        max_tokens: int,
    ) -> str:
        payload = {
            "model": profile.model,
            "input": [responses_message(message) for message in messages],
            "max_output_tokens": max_tokens,
        }
        url = profile.base_url.rstrip("/") + "/responses"
        async with client() as http:
            response = await http.post(url, headers=self._headers(profile), json=payload)
        raise_for_status(response, profile.provider)
        try:
            data = response.json()
        except json.JSONDecodeError as exc:
            raise ModelError(f"{profile.provider} returned non-JSON.") from exc
        text = parse_responses_body(data)
        if not text.strip():
            raise ModelError(f"{profile.provider} returned an empty response.")
        return text

    def _headers(self, profile: ModelProfile) -> dict[str, str]:
        headers = {"Content-Type": "application/json"}
        try:
            key = self._keys(profile.api_key_env, optional=profile.api_key_optional)
        except SecretError as exc:
            raise ModelError(str(exc)) from exc
        if key:
            headers["Authorization"] = f"Bearer {key}"
        if profile.bot_id:
            headers["x-grok-bot-id"] = profile.bot_id
        if profile.provider == "openrouter":
            headers["HTTP-Referer"] = "https://localhost/aegis"
            headers["X-Title"] = "A.E.G.I.S."
        return headers


def chat_message(message: ChatMessage) -> dict:
    if message.image_png and message.role == "user":
        content: list | str = [
            {"type": "text", "text": message.text},
            {"type": "image_url", "image_url": {"url": png_data_url(message.image_png)}},
        ]
    else:
        content = message.text
    return {"role": message.role, "content": content}


def responses_message(message: ChatMessage) -> dict:
    parts: list[dict] = [{"type": "input_text", "text": message.text}]
    if message.image_png:
        parts.append({"type": "input_image", "image_url": png_data_url(message.image_png)})
    role = message.role if message.role in {"user", "assistant", "system"} else "user"
    return {"role": role, "content": parts}


def sse_text(line: str) -> str:
    line = line.strip()
    if not line.startswith("data:"):
        return ""
    data = line[5:].strip()
    if not data or data == "[DONE]":
        return ""
    try:
        payload = json.loads(data)
    except json.JSONDecodeError:
        return ""
    choices = payload.get("choices") or []
    if not choices:
        return ""
    delta = (choices[0] or {}).get("delta") or {}
    text = delta.get("content") or ""
    return text if isinstance(text, str) else ""


def parse_responses_body(data: dict) -> str:
    direct = data.get("output_text")
    if isinstance(direct, str) and direct.strip():
        return direct
    texts: list[str] = []
    for item in data.get("output") or []:
        if not isinstance(item, dict):
            continue
        content = item.get("content")
        if isinstance(content, str):
            texts.append(content)
        elif isinstance(content, list):
            for part in content:
                if isinstance(part, dict) and isinstance(part.get("text"), str):
                    texts.append(part["text"])
        elif isinstance(item.get("text"), str):
            texts.append(item["text"])
    return "".join(texts)
