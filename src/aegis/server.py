"""Local WebSocket server. The menu bar and the phone are clients. Nothing leaves the machine except model calls."""

from __future__ import annotations

import asyncio
import base64
import json
import logging
from typing import Any

import websockets

from aegis.agent.loop import AgentLoop
from aegis.config import Settings
from aegis.hub import Client, Hub
from aegis.voice.realtime import LiveError, LiveSession
from aegis.voice.stt import Transcriber, TranscriptionError

log = logging.getLogger("aegis")


class Gateway:
    def __init__(self, settings: Settings, loop: AgentLoop, hub: Hub, transcriber: Transcriber) -> None:
        self.settings = settings
        self.loop = loop
        self.hub = hub
        self.transcriber = transcriber
        self.live: LiveSession | None = None
        self._server = None

    async def start(self) -> None:
        self._server = await websockets.serve(
            self.handler,
            self.settings.host,
            self.settings.port,
            process_request=self._http_upgrade_note,
            max_size=8_000_000,
        )
        log.info("websocket %s:%s", self.settings.host, self.settings.port)

    async def serve_forever(self) -> None:
        await self.start()
        await asyncio.Future()

    def close(self) -> None:
        if self._server is not None:
            self._server.close()

    async def handler(self, websocket) -> None:
        client = Client(socket=websocket, remote=str(getattr(websocket, "remote_address", "")))
        self.hub.add(client)
        try:
            async for raw in websocket:
                if isinstance(raw, bytes):
                    raw = raw.decode("utf-8", "replace")
                try:
                    message = json.loads(raw)
                except json.JSONDecodeError:
                    await websocket.send(json.dumps({"type": "error", "message": "Expected JSON."}))
                    continue
                if not isinstance(message, dict):
                    continue
                await self.dispatch(client, message)
        except websockets.ConnectionClosed:
            pass
        finally:
            self.hub.discard(websocket)

    async def dispatch(self, client: Client, message: dict[str, Any]) -> None:
        kind = str(message.get("type") or "")
        if kind == "hello":
            if not self._authorized(message):
                await client.socket.send(json.dumps({"type": "error", "message": "Pairing token rejected."}))
                await client.socket.close()
                return
            client.kind = str(message.get("client") or "unknown")
            client.speaks = bool(message.get("speaks"))
            client.captures = bool(message.get("captures"))
            client.inputs = bool(message.get("inputs"))
            await client.socket.send(
                json.dumps(
                    {
                        "type": "hello",
                        "mode": self.hub.mode,
                        "speak": self.hub.speak_replies,
                        "version": "0.1.0",
                    }
                )
            )
            await self.hub.status("idle")
            return
        if not self._trusted(client, message):
            await client.socket.send(json.dumps({"type": "error", "message": "Client has not paired."}))
            return
        if kind == "utterance":
            text = str(message.get("text") or "")
            await self.hub.broadcast({"type": "transcript", "role": "user", "text": text, "final": True})
            await self.loop.handle_text(text)
            return
        if kind == "audio":
            await self._audio(message)
            return
        if kind == "set_mode":
            mode = str(message.get("mode") or "")
            if mode in {"dry_run", "guide", "background", "drive"}:
                self.hub.mode = mode
                await self.hub.broadcast({"type": "mode", "mode": mode})
            return
        if kind == "set_speak":
            self.hub.speak_replies = bool(message.get("enabled"))
            await self.hub.broadcast({"type": "speak", "enabled": self.hub.speak_replies})
            return
        if kind == "confirm":
            self.hub.resolve_confirm(str(message.get("id") or ""), bool(message.get("approved")))
            return
        if kind == "interrupt_local":
            self.loop.interrupt()
            return
        if kind == "emergency_stop":
            self.loop.interrupt()
            self.hub.stop()
            await self.hub.status("stopped", "Emergency stop.")
            return
        if kind == "resume":
            self.hub.clear_stop()
            await self.hub.status("idle")
            return
        if kind in {"capture_result", "action_result", "focus_result", "pointer_result"}:
            self.hub.resolve_request(str(message.get("id") or ""), message)
            return
        if kind == "live_start":
            await self._live_start()
            return
        if kind == "live_audio":
            await self._live_audio(str(message.get("pcm16_b64") or ""))
            return
        if kind == "live_commit":
            await self._live_commit()
            return
        if kind == "ping":
            await client.socket.send(json.dumps({"type": "pong"}))

    async def _audio(self, message: dict) -> None:
        raw = message.get("wav_b64") or message.get("audio_b64") or ""
        try:
            audio = base64.b64decode(raw)
            text = await self.transcriber.transcribe(audio, filename=str(message.get("filename") or "speech.wav"))
        except (TranscriptionError, ValueError) as exc:
            await self.hub.broadcast({"type": "error", "message": str(exc)})
            return
        await self.hub.broadcast({"type": "transcript", "role": "user", "text": text, "final": True})
        await self.loop.handle_text(text)

    async def _live_start(self) -> None:
        if not self.settings.live:
            await self.hub.broadcast({"type": "error", "message": "Live mode is off in config."})
            return
        try:
            self.live = LiveSession(self.settings)
            await self.live.connect()
        except (LiveError, OSError) as exc:
            self.live = None
            await self.hub.broadcast(
                {"type": "error", "message": f"Live session failed. Push-to-talk still works. {exc}"}
            )
            return
        await self.hub.status("listening", "Live")

    async def _live_audio(self, payload: str) -> None:
        if self.live is None:
            return
        try:
            await self.live.send_audio(payload)
        except Exception as exc:
            await self.hub.broadcast({"type": "error", "message": str(exc)})

    async def _live_commit(self) -> None:
        if self.live is None:
            return
        try:
            await self.live.commit()
            async for event in self.live.events():
                if event.get("type") == "transcript" and event.get("text"):
                    await self.hub.broadcast(
                        {"type": "transcript", "role": "assistant", "text": event["text"], "final": False}
                    )
                    if self.hub.speak_replies:
                        await self.hub.broadcast({"type": "speech", "text": event["text"]})
                elif event.get("type") == "audio" and event.get("b64"):
                    await self.hub.broadcast({"type": "speech_audio", "b64": event["b64"], "mime": "audio/pcm"})
                elif event.get("type") == "error":
                    await self.hub.broadcast({"type": "error", "message": event.get("message") or "Live error"})
                    break
                name = event.get("name") or ""
                if name in {"response.done", "error"}:
                    break
        except Exception as exc:
            await self.hub.broadcast({"type": "error", "message": str(exc)})
        await self.hub.status("idle")

    def _authorized(self, message: dict) -> bool:
        expected = self.settings.pairing_token
        if not expected:
            return True
        return str(message.get("token") or "") == expected

    def _trusted(self, client: Client, message: dict) -> bool:
        if client.kind != "unknown":
            return True
        return self._authorized(message)

    async def _http_upgrade_note(self, *args):
        """Leave non-WebSocket traffic to the HTTP port. Returning None continues the handshake."""

        return None
