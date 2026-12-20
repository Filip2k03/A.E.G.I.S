"""Shared data types. JSON at the process boundary uses the same field names."""

from __future__ import annotations

from dataclasses import asdict, dataclass, field
from typing import Any


MODES = ("dry_run", "guide", "background", "drive")
STATUSES = (
    "idle",
    "listening",
    "thinking",
    "working",
    "speaking",
    "awaiting_confirmation",
    "stopped",
    "error",
)


@dataclass
class ChatMessage:
    role: str
    text: str
    image_png: bytes | None = None

    def without_image(self) -> ChatMessage:
        return ChatMessage(role=self.role, text=self.text)


@dataclass
class Completion:
    text: str
    model: str
    provider: str
    profile: str


@dataclass
class Action:
    kind: str
    x: int | None = None
    y: int | None = None
    text: str | None = None
    key: str | None = None
    modifiers: list[str] = field(default_factory=list)
    app: str | None = None
    dx: int = 0
    dy: int = 0
    reason: str = ""
    secret: bool = False
    seconds: float = 0.0

    def to_dict(self) -> dict[str, Any]:
        data = asdict(self)
        return data

    @classmethod
    def from_dict(cls, raw: dict[str, Any]) -> Action:
        mods = raw.get("modifiers") or []
        if isinstance(mods, str):
            mods = [part.strip() for part in mods.split("+") if part.strip()]
        return cls(
            kind=str(raw.get("kind") or raw.get("type") or "").strip().lower(),
            x=_int_or_none(raw.get("x")),
            y=_int_or_none(raw.get("y")),
            text=_str_or_none(raw.get("text")),
            key=_str_or_none(raw.get("key")),
            modifiers=[str(m).lower() for m in mods],
            app=_str_or_none(raw.get("app")),
            dx=int(raw.get("dx") or 0),
            dy=int(raw.get("dy") or 0),
            reason=str(raw.get("reason") or ""),
            secret=bool(raw.get("secret") or False),
            seconds=float(raw.get("seconds") or 0),
        )


@dataclass
class Risk:
    level: str  # safe | confirm | blocked
    reason: str


@dataclass
class Plan:
    say: str = ""
    actions: list[Action] = field(default_factory=list)
    done: bool = True
    route: str = "reply"
    delegate: str | None = None
    complexity: str = "fast"


@dataclass
class ActionResult:
    ok: bool
    executed: bool
    detail: str
    action: Action


def _int_or_none(value: Any) -> int | None:
    if value is None or value == "":
        return None
    return int(value)


def _str_or_none(value: Any) -> str | None:
    if value is None:
        return None
    text = str(value)
    return text if text != "" else None
