"""Google Gemini generateContent API."""

from __future__ import annotations

import base64
from collections.abc import AsyncIterator

from aegis.config import ModelProfile
from aegis.models.base import ModelError
from aegis.models.http import client, raise_for_status
from aegis.secrets import SecretError, resolve_api_key
from aegis.types import ChatMessage, Completion


class GeminiAdapter:
    def __init__(self, key_resolver=resolve_api_key) -> None:
        self._keys = key_resolver

    async def complete(
        self,
        profile: ModelProfile,
        messages: list[ChatMessage],
        *,
        max_tokens: int = 1200,
    ) -> Completion:
        text = await self._generate(profile, messages, max_tokens=max_tokens)
        return Completion(text=text, model=profile.model, provider="gemini", profile=profile.name)

    async def stream(
        self,
        profile: ModelProfile,
        messages: list[ChatMessage],
        *,
        max_tokens: int = 1200,
    ) -> AsyncIterator[str]:
        yield await self._generate(profile, messages, max_tokens=max_tokens)

    async def _generate(
        self,
        profile: ModelProfile,
        messages: list[ChatMessage],
        *,
        max_tokens: int,
    ) -> str:
        try:
            key = self._keys(profile.api_key_env or "GEMINI_API_KEY", optional=profile.api_key_optional)
        except SecretError as exc:
            raise ModelError(str(exc)) from exc
        if not key:
            raise ModelError(f"Missing {profile.api_key_env or 'GEMINI_API_KEY'}.")
        system, contents = _contents(messages)
        payload: dict = {
            "contents": contents,
            "generationConfig": {"maxOutputTokens": max_tokens},
        }
        if system:
            payload["systemInstruction"] = {"parts": [{"text": system}]}
        url = (
            f"{profile.base_url.rstrip('/')}/models/{profile.model}:generateContent"
        )
        async with client() as http:
            response = await http.post(url, params={"key": key}, json=payload)
        raise_for_status(response, "gemini")
        data = response.json()
        texts: list[str] = []
        for candidate in data.get("candidates") or []:
            content = (candidate or {}).get("content") or {}
            for part in content.get("parts") or []:
                if isinstance(part, dict) and isinstance(part.get("text"), str):
                    texts.append(part["text"])
        text = "".join(texts).strip()
        if not text:
            raise ModelError("Gemini returned an empty response.")
        return text


def _contents(messages: list[ChatMessage]) -> tuple[str, list[dict]]:
    system: list[str] = []
    contents: list[dict] = []
    for message in messages:
        if message.role == "system":
            system.append(message.text)
            continue
        parts: list[dict] = [{"text": message.text}]
        if message.image_png:
            parts.append(
                {
                    "inline_data": {
                        "mime_type": "image/png",
                        "data": base64.b64encode(message.image_png).decode("ascii"),
                    }
                }
            )
        role = "model" if message.role == "assistant" else "user"
        contents.append({"role": role, "parts": parts})
    if not contents:
        contents.append({"role": "user", "parts": [{"text": ""}]})
    return "\n".join(system), contents
