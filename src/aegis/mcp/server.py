"""Model Context Protocol over stdio, so another agent can observe or task A.E.G.I.S.

Safety is unchanged: the default mode is dry-run, and irreversible actions need a
confirmation the stdio channel cannot grant. They are denied.
"""

from __future__ import annotations

import asyncio
import json
import sys
from typing import Any

from aegis.agent.loop import AgentLoop
from aegis.config import Settings, load_settings, ensure_user_config
from aegis.hub import Hub
from aegis.models.registry import ModelRegistry
from aegis.runtime import ensure_token
from aegis.voice.tts import Speech

PROTOCOL = "2024-11-05"


def tools() -> list[dict[str, Any]]:
    return [
        {
            "name": "aegis_status",
            "description": "Read A.E.G.I.S. mode, speech, and the last reply.",
            "inputSchema": {"type": "object", "properties": {}},
        },
        {
            "name": "aegis_set_mode",
            "description": "Set dry_run, guide, background, or drive. Drive still confirms irreversible actions.",
            "inputSchema": {
                "type": "object",
                "properties": {"mode": {"type": "string"}},
                "required": ["mode"],
            },
        },
        {
            "name": "aegis_submit",
            "description": "Send a spoken or typed request through the normal safety loop.",
            "inputSchema": {
                "type": "object",
                "properties": {"text": {"type": "string"}},
                "required": ["text"],
            },
        },
        {
            "name": "aegis_stop",
            "description": "Emergency-stop the current turn.",
            "inputSchema": {"type": "object", "properties": {}},
        },
    ]


class McpServer:
    def __init__(self, loop: AgentLoop, hub: Hub) -> None:
        self.loop = loop
        self.hub = hub

    async def call(self, name: str, arguments: dict[str, Any]) -> str:
        if name == "aegis_status":
            return json.dumps(
                {
                    "mode": self.hub.mode,
                    "speak": self.hub.speak_replies,
                    "stopped": self.hub.stopped.is_set(),
                    "last_reply": self.loop.last_reply,
                }
            )
        if name == "aegis_set_mode":
            mode = str(arguments.get("mode") or "")
            if mode not in {"dry_run", "guide", "background", "drive"}:
                raise ValueError("Unknown mode.")
            self.hub.mode = mode
            return json.dumps({"mode": mode})
        if name == "aegis_submit":
            reply = await self.loop.handle_text(str(arguments.get("text") or ""))
            return reply or "(no reply)"
        if name == "aegis_stop":
            self.loop.interrupt()
            self.hub.stop()
            return "stopped"
        raise ValueError(f"Unknown tool {name}")


async def handle_message(server: McpServer, message: dict) -> dict | None:
    method = message.get("method")
    ident = message.get("id")
    if method == "notifications/initialized" or method == "initialized":
        return None
    if ident is None and method and str(method).startswith("notifications/"):
        return None
    try:
        result = await _dispatch(server, method, message.get("params") or {})
        if ident is None:
            return None
        return {"jsonrpc": "2.0", "id": ident, "result": result}
    except Exception as exc:
        if ident is None:
            return None
        return {
            "jsonrpc": "2.0",
            "id": ident,
            "error": {"code": -32000, "message": str(exc)},
        }


async def _dispatch(server: McpServer, method: str, params: dict) -> Any:
    if method == "initialize":
        return {
            "protocolVersion": PROTOCOL,
            "capabilities": {"tools": {}},
            "serverInfo": {"name": "aegis", "version": "0.1.0"},
        }
    if method == "ping":
        return {}
    if method == "tools/list":
        return {"tools": tools()}
    if method == "tools/call":
        name = str(params.get("name") or "")
        arguments = params.get("arguments") or {}
        text = await server.call(name, arguments)
        return {"content": [{"type": "text", "text": text}], "isError": False}
    raise ValueError(f"Unsupported method {method}")


def read_message(stream) -> dict | None:
    """Read one LSP-framed or one newline-delimited JSON-RPC message."""

    header = b""
    while True:
        char = stream.read(1)
        if not char:
            return None
        header += char
        if header.endswith(b"\r\n\r\n"):
            break
        if char == b"\n" and b"content-length" not in header.lower() and header.strip().startswith(b"{"):
            return json.loads(header.decode("utf-8"))
        if len(header) > 1_000_000:
            raise ValueError("MCP header is too large.")
    length = 0
    for line in header.decode("utf-8", "replace").split("\r\n"):
        if line.lower().startswith("content-length:"):
            length = int(line.split(":", 1)[1].strip())
    if length <= 0 or length > 2_000_000:
        raise ValueError("Missing Content-Length.")
    body = stream.read(length)
    return json.loads(body.decode("utf-8"))


def write_message(stream, payload: dict) -> None:
    raw = json.dumps(payload).encode("utf-8")
    stream.write(f"Content-Length: {len(raw)}\r\n\r\n".encode("ascii") + raw)
    stream.flush()


async def serve_stdio(server: McpServer) -> None:
    loop = asyncio.get_running_loop()
    reader = sys.stdin.buffer
    while True:
        message = await loop.run_in_executor(None, read_message, reader)
        if message is None:
            return
        response = await handle_message(server, message)
        if response is not None:
            await loop.run_in_executor(None, write_message, sys.stdout.buffer, response)


def build_default() -> McpServer:
    ensure_user_config()
    settings = load_settings()
    ensure_token(settings)
    hub = Hub()
    hub.mode = settings.mode
    hub.speak_replies = False
    registry = ModelRegistry(settings)
    loop = AgentLoop(settings, registry, hub, Speech(settings))
    return McpServer(loop, hub)
