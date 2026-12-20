"""In-process bus between the loop, the menu-bar app, and the phone."""

from __future__ import annotations

import asyncio
import contextlib
from dataclasses import dataclass, field
from typing import Any

from aegis.types import Action


@dataclass
class Client:
    socket: Any
    kind: str = "unknown"
    speaks: bool = False
    captures: bool = False
    inputs: bool = False
    remote: str = ""


class Hub:
    def __init__(self) -> None:
        self.clients: dict[int, Client] = {}
        self.mode = "dry_run"
        self.speak_replies = True
        self.stopped = asyncio.Event()
        self._confirm: dict[str, asyncio.Future] = {}
        self._pending: dict[str, asyncio.Future] = {}
        self._lock = asyncio.Lock()

    def add(self, client: Client) -> None:
        self.clients[id(client.socket)] = client

    def discard(self, socket: Any) -> None:
        self.clients.pop(id(socket), None)

    @property
    def client_speaks(self) -> bool:
        return any(client.speaks for client in self.clients.values())

    @property
    def has_capture(self) -> bool:
        return any(client.captures for client in self.clients.values())

    @property
    def has_input(self) -> bool:
        return any(client.inputs for client in self.clients.values())

    def stop(self) -> None:
        self.stopped.set()
        for future in list(self._confirm.values()):
            if not future.done():
                future.set_result(False)
        for future in list(self._pending.values()):
            if not future.done():
                future.set_result({"ok": False, "detail": "stopped", "stopped": True})
        self._confirm.clear()

    def clear_stop(self) -> None:
        self.stopped.clear()

    async def broadcast(self, message: dict[str, Any]) -> None:
        raw = __import__("json").dumps(message)
        dead: list[Any] = []
        for client in list(self.clients.values()):
            try:
                await client.socket.send(raw)
            except Exception:
                dead.append(client.socket)
        for socket in dead:
            self.discard(socket)

    async def status(self, state: str, detail: str = "") -> None:
        await self.broadcast({"type": "status", "state": state, "detail": detail})

    async def preview(self, action: Action, risk: str, reason: str) -> None:
        await self.broadcast(
            {
                "type": "action_preview",
                "action": action.to_dict(),
                "risk": risk,
                "reason": reason,
                "x": action.x,
                "y": action.y,
            }
        )

    async def confirm(self, summary: str, *, timeout: float = 90) -> bool:
        token = __import__("secrets").token_hex(8)
        loop = asyncio.get_running_loop()
        future: asyncio.Future = loop.create_future()
        self._confirm[token] = future
        await self.status("awaiting_confirmation", summary)
        await self.broadcast(
            {"type": "confirm_request", "id": token, "summary": summary, "risk": "confirm"}
        )
        try:
            return bool(await asyncio.wait_for(future, timeout))
        except asyncio.TimeoutError:
            return False
        finally:
            self._confirm.pop(token, None)

    def resolve_confirm(self, token: str, approved: bool) -> None:
        future = self._confirm.get(token)
        if future and not future.done():
            future.set_result(approved)

    async def request(self, kind: str, payload: dict, *, timeout: float = 8) -> dict:
        token = __import__("secrets").token_hex(6)
        loop = asyncio.get_running_loop()
        future: asyncio.Future = loop.create_future()
        self._pending[token] = future
        await self.broadcast({"type": kind, "id": token, **payload})
        try:
            return await asyncio.wait_for(future, timeout)
        finally:
            self._pending.pop(token, None)

    def resolve_request(self, token: str, payload: dict) -> None:
        future = self._pending.get(token)
        if future and not future.done():
            future.set_result(payload)

    async def close(self) -> None:
        for client in list(self.clients.values()):
            with contextlib.suppress(Exception):
                await client.socket.close()
        self.clients.clear()
