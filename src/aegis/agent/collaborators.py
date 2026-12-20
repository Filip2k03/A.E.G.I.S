"""Hand a subtask to Grok, ChatGPT, the Codex CLI, or the ChatGPT desktop app."""

from __future__ import annotations

import asyncio
import shutil

from aegis.agent.prompts import PERSONA
from aegis.config import Settings
from aegis.models.base import ModelError
from aegis.models.registry import ModelRegistry
from aegis.types import Action, ChatMessage


async def delegate_model(name: str, task: str, settings: Settings, registry: ModelRegistry) -> str:
    profile_name = settings.collaborator_models.get(name)
    if not profile_name:
        raise ModelError(f"No collaborator model configured for {name}.")
    messages = [
        ChatMessage("system", PERSONA + "\nAnswer the delegated task. Be concise and concrete."),
        ChatMessage("user", task),
    ]
    completion = await registry.complete(profile_name, messages, max_tokens=1600)
    return completion.text.strip()


def chatgpt_desktop_actions(task: str) -> list[Action]:
    return [
        Action(kind="open_app", app="ChatGPT", reason="Open the ChatGPT app for a delegated task."),
        Action(kind="type", text=task, reason="Enter the delegated task."),
        Action(kind="key", key="return", reason="Submit the prompt in ChatGPT."),
    ]


async def run_command(argv: list[str], *, timeout: float = 120) -> str:
    if not argv or shutil.which(argv[0]) is None:
        raise ModelError(f"Command not found: {argv[0] if argv else '(empty)'}")
    proc = await asyncio.create_subprocess_exec(
        *argv,
        stdout=asyncio.subprocess.PIPE,
        stderr=asyncio.subprocess.PIPE,
    )
    try:
        out, err = await asyncio.wait_for(proc.communicate(), timeout=timeout)
    except asyncio.TimeoutError as exc:
        proc.kill()
        raise ModelError(f"{argv[0]} timed out.") from exc
    text = out.decode("utf-8", "replace").strip()
    if proc.returncode != 0:
        detail = err.decode("utf-8", "replace").strip() or text or f"exit {proc.returncode}"
        raise ModelError(detail[:500])
    return text or "(no output)"
