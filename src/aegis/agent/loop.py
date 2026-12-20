"""One turn: route, speak, or step through the screen with the safety gate in front."""

from __future__ import annotations

import asyncio
import base64
import logging
from collections.abc import Awaitable, Callable

from aegis.agent import collaborators
from aegis.agent.parse import heuristic_route, plan_from_model, take_sentence
from aegis.agent.prompts import REPLY, ROUTER, SCREEN
from aegis.config import Settings
from aegis.hub import Hub
from aegis.models.base import ModelError
from aegis.models.registry import ModelRegistry
from aegis.safety.policy import assess
from aegis.screen.actions import DryRunExecutor, Executor, MacExecutor, focused_is_secure
from aegis.screen.capture import CaptureError, capture_png
from aegis.types import Action, ActionResult, ChatMessage, Plan
from aegis.voice.tts import Speech

log = logging.getLogger("aegis")
Confirmer = Callable[[str], Awaitable[bool]]


class AgentLoop:
    def __init__(
        self,
        settings: Settings,
        registry: ModelRegistry,
        hub: Hub,
        speech: Speech,
        *,
        executor: Executor | None = None,
        confirmer: Confirmer | None = None,
    ) -> None:
        self.settings = settings
        self.registry = registry
        self.hub = hub
        self.speech = speech
        self.executor = executor or MacExecutor()
        self.preview = DryRunExecutor()
        self.confirmer = confirmer
        self.history: list[ChatMessage] = []
        self.last_reply = ""
        self._speech_gen = 0
        self._busy = asyncio.Lock()

    def interrupt(self) -> None:
        self._speech_gen += 1
        self.speech.interrupt()
        try:
            loop = asyncio.get_running_loop()
        except RuntimeError:
            return
        loop.create_task(self.hub.broadcast({"type": "speech_stop"}))

    async def handle_text(self, text: str) -> str:
        cleaned = text.strip()
        if not cleaned:
            return ""
        async with self._busy:
            self.interrupt()
            self.hub.clear_stop()
            self.last_reply = ""
            await self.hub.status("thinking")
            try:
                route = await self._route(cleaned)
                if route.route == "screen":
                    await self._screen(cleaned, route)
                elif route.route == "delegate":
                    await self._delegate(cleaned, route)
                else:
                    await self._reply(cleaned, route.complexity)
            except asyncio.CancelledError:
                await self.hub.status("stopped", "Stopped.")
                raise
            except ModelError as exc:
                log.warning("model error: %s", exc)
                await self._say(str(exc))
                await self.hub.broadcast({"type": "error", "message": str(exc)})
            except Exception as exc:
                log.exception("turn failed")
                message = f"A.E.G.I.S. stopped this turn: {exc}"
                await self._say(message)
                await self.hub.broadcast({"type": "error", "message": message})
            if not self.hub.stopped.is_set():
                await self.hub.status("idle")
            return self.last_reply

    async def _route(self, text: str) -> Plan:
        fallback = heuristic_route(text)
        messages = [
            ChatMessage("system", ROUTER),
            *self._recent(),
            ChatMessage("user", text),
        ]
        try:
            completion = await self.registry.complete(
                self.settings.fast, messages, max_tokens=300
            )
        except ModelError:
            if fallback.route == "reply":
                raise
            return fallback
        plan = plan_from_model(completion.text, expect="route")
        if fallback.route == "delegate" and plan.route == "reply":
            return fallback
        return plan

    async def _reply(self, text: str, complexity: str) -> None:
        profile = self.settings.planner if complexity == "planner" else self.settings.fast
        messages = [ChatMessage("system", REPLY), *self._recent(), ChatMessage("user", text)]
        spoken = await self._stream_reply(profile, messages)
        self._remember(text, spoken)

    async def _stream_reply(self, profile: str, messages: list[ChatMessage]) -> str:
        buffer = ""
        spoken: list[str] = []
        try:
            async for piece in self.registry.stream(profile, messages, max_tokens=800):
                if self.hub.stopped.is_set():
                    break
                buffer += piece
                sentence, buffer = take_sentence(buffer)
                while sentence:
                    await self._say(sentence)
                    spoken.append(sentence)
                    sentence, buffer = take_sentence(buffer)
        except ModelError:
            if spoken:
                raise
            completion = await self.registry.complete(profile, messages, max_tokens=800)
            await self._say(completion.text)
            return completion.text
        if buffer.strip() and not self.hub.stopped.is_set():
            await self._say(buffer.strip())
            spoken.append(buffer.strip())
        return " ".join(spoken).strip()

    async def _delegate(self, text: str, route: Plan) -> None:
        target = (route.delegate or "").lower()
        task = _strip_prefix(text)
        if target == "chatgpt_desktop":
            if not self.settings.chatgpt_desktop_enabled:
                await self._say("ChatGPT desktop handoff is off. Enable collaborators.chatgpt_desktop in config.")
                return
            await self._say("I will open ChatGPT and stop before anything is sent until you confirm.")
            for action in collaborators.chatgpt_desktop_actions(task):
                if not await self._perform(action):
                    return
            return
        if target == "codex":
            if not self.settings.codex_enabled:
                await self._say("Codex is off. Set collaborators.codex to true after you trust this machine.")
                return
            approved = await self._approved("Run the Codex CLI on this task.")
            if not approved:
                await self._say("Codex was not run.")
                return
            result = await collaborators.run_command(["codex", "exec", "--skip-git-repo-check", task])
            await self._say(result[:500])
            self._remember(text, result)
            return
        if target == "grok" and self.settings.grok_cli_command:
            approved = await self._approved("Run the configured Grok command.")
            if not approved:
                await self._say("The Grok command was not run.")
                return
            result = await collaborators.run_command([*self.settings.grok_cli_command, task])
            await self._say(result[:500])
            self._remember(text, result)
            return
        if target not in {"grok", "chatgpt"}:
            target = "grok"
        await self.hub.status("thinking", f"Asking {target}")
        answer = await collaborators.delegate_model(target, task, self.settings, self.registry)
        await self._say(answer)
        self._remember(text, answer)

    async def _screen(self, text: str, route: Plan) -> None:
        goal = text
        profile = self.settings.planner if route.complexity == "planner" else self.settings.fast
        notes = ""
        for step in range(max(1, self.settings.max_steps)):
            if self.hub.stopped.is_set():
                await self.hub.status("stopped", "Emergency stop.")
                return
            await self.hub.status("working", f"Step {step + 1}")
            image = await self._capture()
            if image is None:
                return
            prompt = f"Goal: {goal}"
            if notes:
                prompt += f"\nAlready done: {notes}"
            messages = [
                ChatMessage("system", SCREEN),
                ChatMessage("user", prompt, image_png=image),
            ]
            completion = await self.registry.complete(
                profile, messages, max_tokens=900, need_vision=image is not None
            )
            plan = plan_from_model(completion.text, expect="act")
            if plan.say:
                await self._say(plan.say)
            if not plan.actions:
                self._remember(text, plan.say or "Done.")
                return
            for action in plan.actions:
                if not await self._perform(action):
                    return
                notes += f" {action.kind} {action.reason}".strip()
            if plan.done:
                self._remember(text, plan.say or notes)
                return
        await self._say("Stopped at the maximum number of steps.")

    async def _perform(self, action: Action) -> bool:
        if self.hub.stopped.is_set():
            await self.hub.status("stopped", "Emergency stop.")
            return False
        secure = None
        if action.kind in {"type", "key"}:
            secure = await self._focused_secure()
        risk = assess(action, focused_secure=secure)
        await self.hub.preview(action, risk.level, risk.reason or action.reason)
        mode = self.hub.mode
        if risk.level == "blocked":
            await self._say(risk.reason)
            return False
        if mode in {"dry_run", "guide"}:
            if mode == "guide" and action.reason:
                await self._say(action.reason)
            result = await self.preview.execute(action)
            await self.hub.broadcast({"type": "action_result", "executed": False, "detail": result.detail})
            return True
        if risk.level == "confirm":
            approved = await self._approved(risk.reason or action.reason or action.kind)
            if not approved or self.hub.stopped.is_set():
                await self._say("Cancelled.")
                return False
        executor = self._live_executor()
        await self.hub.status("working", action.reason or action.kind)
        result = await executor.execute(action)
        await self.hub.broadcast(
            {"type": "action_result", "executed": result.executed, "ok": result.ok, "detail": result.detail}
        )
        if not result.ok:
            await self._say(result.detail)
            return False
        if self.hub.mode == "background":
            await self._restore_pointer()
        return True

    def _live_executor(self) -> Executor:
        if self.hub.has_input:
            return NativeExecutor(self.hub)
        return self.executor

    async def _approved(self, summary: str) -> bool:
        if self.confirmer is not None:
            return await self.confirmer(summary)
        if self.hub.clients:
            return await self.hub.confirm(summary)
        await self.hub.broadcast({"type": "error", "message": f"Confirmation required: {summary}"})
        return False

    async def _capture(self) -> bytes | None:
        if self.hub.has_capture:
            try:
                payload = await self.hub.request(
                    "capture_request",
                    {"scope": self.settings.capture_scope},
                    timeout=8,
                )
                raw = payload.get("png_b64") or ""
                if raw:
                    return base64.b64decode(raw)
            except (asyncio.TimeoutError, asyncio.CancelledError):
                log.info("menu bar capture timed out; using screencapture")
        try:
            return await capture_png(scope=self.settings.capture_scope)
        except CaptureError as exc:
            await self._say(str(exc))
            return None

    async def _focused_secure(self) -> bool | None:
        if self.hub.has_input:
            try:
                payload = await self.hub.request("query_focus", {}, timeout=2)
                value = payload.get("secure")
                if isinstance(value, bool):
                    return value
            except (asyncio.TimeoutError, asyncio.CancelledError):
                pass
        return await focused_is_secure()

    async def _restore_pointer(self) -> None:
        if not self.hub.has_input:
            return
        try:
            await self.hub.request("restore_pointer", {}, timeout=2)
        except (asyncio.TimeoutError, asyncio.CancelledError):
            return

    async def _say(self, text: str) -> None:
        cleaned = " ".join(text.split()).strip()
        if not cleaned:
            return
        generation = self._speech_gen
        self.last_reply = (self.last_reply + " " + cleaned).strip()
        await self.hub.broadcast({"type": "transcript", "role": "assistant", "text": cleaned, "final": True})
        if not self.hub.speak_replies:
            return
        if generation != self._speech_gen or self.hub.stopped.is_set():
            return
        await self.hub.status("speaking", cleaned)
        await self.hub.broadcast({"type": "speech", "text": cleaned})
        if not self.hub.client_speaks:
            await self.speech.speak(cleaned)

    def _remember(self, user: str, assistant: str) -> None:
        self.history.append(ChatMessage("user", user))
        self.history.append(ChatMessage("assistant", assistant))
        self.history = self.history[-12:]

    def _recent(self) -> list[ChatMessage]:
        return list(self.history[-8:])


class NativeExecutor:
    def __init__(self, hub: Hub) -> None:
        self.hub = hub

    async def execute(self, action: Action) -> ActionResult:
        try:
            payload = await self.hub.request(
                "perform_action",
                {"action": action.to_dict(), "restore_pointer": self.hub.mode == "background"},
                timeout=20,
            )
        except asyncio.TimeoutError:
            return ActionResult(False, False, "The macOS app did not perform the action in time.", action)
        return ActionResult(
            ok=bool(payload.get("ok", True)),
            executed=bool(payload.get("executed", True)),
            detail=str(payload.get("detail") or action.kind),
            action=action,
        )


def _strip_prefix(text: str) -> str:
    lowered = text.lower()
    for prefix in ("ask grok", "use grok", "ask chatgpt", "ask openai", "use chatgpt", "ask codex", "use codex"):
        if lowered.startswith(prefix):
            return text[len(prefix) :].lstrip(" :,-")
    return text
