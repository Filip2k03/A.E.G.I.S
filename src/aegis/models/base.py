"""Provider interface."""

from __future__ import annotations

from typing import Protocol

from aegis.config import ModelProfile
from aegis.types import ChatMessage, Completion


class ModelError(RuntimeError):
    """A provider failed. The message is safe to show; it never includes a key."""


class ModelAdapter(Protocol):
    async def complete(
        self,
        profile: ModelProfile,
        messages: list[ChatMessage],
        *,
        max_tokens: int = 1200,
    ) -> Completion: ...

    async def stream(
        self,
        profile: ModelProfile,
        messages: list[ChatMessage],
        *,
        max_tokens: int = 1200,
    ): ...
