"""Small HTTP API for Shortcuts and App Intents. WebSocket remains the live channel."""

from __future__ import annotations

import asyncio
import json
from typing import Any

from aegis.agent.loop import AgentLoop
from aegis.config import Settings
from aegis.hub import Hub


class HttpApi:
    def __init__(self, settings: Settings, loop: AgentLoop, hub: Hub) -> None:
        self.settings = settings
        self.loop = loop
        self.hub = hub
        self._server: asyncio.AbstractServer | None = None

    async def start(self) -> None:
        self._server = await asyncio.start_server(
            self._client,
            self.settings.host,
            self.settings.port + 1,
        )

    async def _client(self, reader: asyncio.StreamReader, writer: asyncio.StreamWriter) -> None:
        try:
            request = await _read_request(reader)
            if request is None:
                _write(writer, 400, {"error": "Bad request"})
            else:
                status, body = await self.handle(request)
                _write(writer, status, body)
        except Exception as exc:
            _write(writer, 500, {"error": str(exc)})
        try:
            await writer.drain()
        except Exception:
            pass
        writer.close()

    async def handle(self, request: dict[str, Any]) -> tuple[int, dict]:
        if not _authorized(request, self.settings.pairing_token):
            return 401, {"error": "Unauthorized"}
        path = request["path"]
        method = request["method"]
        if method == "GET" and path in {"/health", "/v1/status"}:
            return 200, {
                "ok": True,
                "mode": self.hub.mode,
                "speak": self.hub.speak_replies,
                "stopped": self.hub.stopped.is_set(),
            }
        if method == "POST" and path == "/v1/utterance":
            text = str((request.get("json") or {}).get("text") or "")
            reply = await self.loop.handle_text(text)
            return 200, {"reply": reply, "mode": self.hub.mode}
        if method == "POST" and path == "/v1/confirm":
            body = request.get("json") or {}
            self.hub.resolve_confirm(str(body.get("id") or ""), bool(body.get("approved")))
            return 200, {"ok": True}
        if method == "POST" and path == "/v1/stop":
            self.loop.interrupt()
            self.hub.stop()
            return 200, {"ok": True}
        if method == "POST" and path == "/v1/mode":
            mode = str((request.get("json") or {}).get("mode") or "")
            if mode not in {"dry_run", "guide", "background", "drive"}:
                return 400, {"error": "Unknown mode"}
            self.hub.mode = mode
            await self.hub.broadcast({"type": "mode", "mode": mode})
            return 200, {"mode": mode}
        return 404, {"error": "Not found"}


def _authorized(request: dict, token: str) -> bool:
    if not token:
        return False
    header = request.get("headers", {}).get("authorization", "")
    supplied = header[7:].strip() if header.lower().startswith("bearer ") else ""
    if not supplied:
        supplied = str((request.get("json") or {}).get("token") or "")
    return supplied == token


async def _read_request(reader: asyncio.StreamReader) -> dict | None:
    try:
        head = await asyncio.wait_for(reader.readuntil(b"\r\n\r\n"), timeout=10)
    except (asyncio.TimeoutError, asyncio.LimitOverrunError, asyncio.IncompleteReadError):
        return None
    text = head.decode("utf-8", "replace")
    lines = text.split("\r\n")
    parts = lines[0].split(" ")
    if len(parts) < 2:
        return None
    headers: dict[str, str] = {}
    for line in lines[1:]:
        if ":" in line:
            key, value = line.split(":", 1)
            headers[key.strip().lower()] = value.strip()
    length = int(headers.get("content-length") or "0")
    if length > 1_000_000:
        return None
    body = await reader.readexactly(length) if length else b""
    payload = None
    if body:
        try:
            payload = json.loads(body.decode("utf-8"))
        except json.JSONDecodeError:
            payload = {}
    path = parts[1].split("?", 1)[0]
    return {"method": parts[0].upper(), "path": path, "headers": headers, "json": payload}


def _write(writer: asyncio.StreamWriter, status: int, body: dict) -> None:
    raw = json.dumps(body).encode("utf-8")
    reason = {200: "OK", 400: "Bad Request", 401: "Unauthorized", 404: "Not Found", 500: "Error"}.get(
        status, "OK"
    )
    head = (
        f"HTTP/1.1 {status} {reason}\r\n"
        "Content-Type: application/json\r\n"
        f"Content-Length: {len(raw)}\r\n"
        "Connection: close\r\n\r\n"
    )
    writer.write(head.encode("ascii") + raw)
