"""Optional hands-free sessions. Failure falls back to push-to-talk."""

from __future__ import annotations

import json
from collections.abc import AsyncIterator

from aegis.config import Settings
from aegis.secrets import SecretError, resolve_api_key

try:
    import websockets
except ImportError:  # pragma: no cover
    websockets = None


class LiveError(RuntimeError):
    pass


class LiveSession:
    """One realtime socket. Text deltas are yielded; audio deltas are forwarded as bytes events."""

    def __init__(self, settings: Settings) -> None:
        self.settings = settings
        self._ws = None

    async def connect(self):
        if websockets is None:
            raise LiveError("The websockets package is not installed.")
        provider = self.settings.live_provider
        if provider == "openai":
            key = _key("OPENAI_API_KEY")
            url = f"wss://api.openai.com/v1/realtime?model={self.settings.realtime_model}"
            self._ws = await websockets.connect(
                url,
                additional_headers={"Authorization": f"Bearer {key}"},
                max_size=8_000_000,
            )
            await self._ws.send(
                json.dumps(
                    {
                        "type": "session.update",
                        "session": {
                            "modalities": ["text", "audio"],
                            "instructions": "You are A.E.G.I.S. Be brief, professional, and do not request secrets.",
                            "voice": "marin",
                        },
                    }
                )
            )
            return
        if provider == "gemini":
            key = _key("GEMINI_API_KEY") or _key("GOOGLE_API_KEY")
            model = self.settings.gemini_live_model
            url = (
                "wss://generativelanguage.googleapis.com/ws/"
                "google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent"
                f"?key={key}"
            )
            self._ws = await websockets.connect(url, max_size=8_000_000)
            await self._ws.send(
                json.dumps(
                    {
                        "setup": {
                            "model": f"models/{model}",
                            "generationConfig": {"responseModalities": ["AUDIO", "TEXT"]},
                        }
                    }
                )
            )
            return
        raise LiveError("Set voice.live_provider to openai or gemini.")

    async def send_audio(self, pcm16_b64: str) -> None:
        if self._ws is None:
            raise LiveError("Live session is not connected.")
        if self.settings.live_provider == "openai":
            await self._ws.send(json.dumps({"type": "input_audio_buffer.append", "audio": pcm16_b64}))
        else:
            await self._ws.send(
                json.dumps(
                    {
                        "realtimeInput": {
                            "audio": {"data": pcm16_b64, "mimeType": "audio/pcm;rate=16000"}
                        }
                    }
                )
            )

    async def commit(self) -> None:
        if self._ws is None or self.settings.live_provider != "openai":
            return
        await self._ws.send(json.dumps({"type": "input_audio_buffer.commit"}))
        await self._ws.send(json.dumps({"type": "response.create"}))

    async def events(self) -> AsyncIterator[dict]:
        if self._ws is None:
            raise LiveError("Live session is not connected.")
        async for raw in self._ws:
            if isinstance(raw, bytes):
                continue
            try:
                payload = json.loads(raw)
            except json.JSONDecodeError:
                continue
            yield _normalize(payload, self.settings.live_provider)

    async def close(self) -> None:
        if self._ws is not None:
            await self._ws.close()
            self._ws = None


def _key(name: str) -> str:
    try:
        value = resolve_api_key(name)
    except SecretError as exc:
        raise LiveError(str(exc)) from exc
    if not value:
        raise LiveError(f"Missing {name}.")
    return value


def _normalize(payload: dict, provider: str) -> dict:
    if provider == "openai":
        kind = payload.get("type") or ""
        if kind in {"response.audio_transcript.delta", "response.output_audio_transcript.delta"}:
            return {"type": "transcript", "text": payload.get("delta") or "", "final": False}
        if kind in {"response.audio.delta", "response.output_audio.delta"}:
            return {"type": "audio", "b64": payload.get("delta") or ""}
        if kind in {"error"}:
            error = payload.get("error") or {}
            return {"type": "error", "message": str(error.get("message") or payload)}
        return {"type": "event", "name": kind}
    # Gemini server content
    server = payload.get("serverContent") or {}
    parts = ((server.get("modelTurn") or {}).get("parts")) or []
    texts = [part.get("text") for part in parts if isinstance(part, dict) and part.get("text")]
    if texts:
        return {"type": "transcript", "text": "".join(texts), "final": bool(server.get("turnComplete"))}
    if payload.get("error"):
        return {"type": "error", "message": str(payload.get("error"))}
    return {"type": "event", "name": "gemini"}
