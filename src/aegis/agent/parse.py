"""Turn model text into a plan. Heuristics cover the no-key path."""

from __future__ import annotations

import json
import re

from aegis.types import Action, Plan

_FENCE = re.compile(r"^```(?:json)?\s*|\s*```$", re.IGNORECASE)

_SCREEN_HINTS = (
    "click",
    "double-click",
    "double click",
    "right-click",
    "scroll",
    "open ",
    "launch ",
    "switch to",
    "type ",
    "press ",
    "on screen",
    "on the screen",
    "the button",
    "the menu",
)


def extract_json(text: str) -> dict | None:
    stripped = _FENCE.sub("", text.strip())
    try:
        data = json.loads(stripped)
    except json.JSONDecodeError:
        data = None
    if isinstance(data, dict):
        return data
    start = stripped.find("{")
    end = stripped.rfind("}")
    if start < 0 or end <= start:
        return None
    try:
        data = json.loads(stripped[start : end + 1])
    except json.JSONDecodeError:
        return None
    return data if isinstance(data, dict) else None


def plan_from_model(text: str, *, expect: str) -> Plan:
    """Parse a model reply.

    expect is "route" for the fast decision call and "act" for a screen step.
    Prose with no JSON becomes a spoken reply when expect is "route" or "reply".
    """

    data = extract_json(text)
    if data is None:
        if expect == "act":
            return Plan(say=text.strip(), actions=[], done=True, route="screen")
        return Plan(say=text.strip(), done=True, route="reply")
    if expect == "route":
        route = str(data.get("route") or "reply").lower()
        if route not in {"reply", "screen", "delegate"}:
            route = "reply"
        delegate = data.get("delegate")
        complexity = str(data.get("complexity") or "fast")
        if complexity not in {"fast", "planner"}:
            complexity = "fast"
        return Plan(
            say=str(data.get("say") or ""),
            done=route == "reply",
            route=route,
            delegate=str(delegate) if delegate else None,
            complexity=complexity,
        )
    actions = []
    for raw in data.get("actions") or []:
        if isinstance(raw, dict):
            action = Action.from_dict(raw)
            if action.kind and action.kind != "done":
                actions.append(action)
    return Plan(
        say=str(data.get("say") or ""),
        actions=actions,
        done=bool(data.get("done", not actions)),
        route="screen",
    )


def heuristic_route(text: str) -> Plan:
    lowered = " ".join(text.lower().split())
    if lowered.startswith("ask grok") or lowered.startswith("use grok"):
        return Plan(route="delegate", delegate="grok", complexity="planner")
    if "chatgpt desktop" in lowered or "chatgpt app" in lowered:
        return Plan(route="delegate", delegate="chatgpt_desktop", complexity="fast")
    if lowered.startswith("ask chatgpt") or lowered.startswith("ask openai") or lowered.startswith("use chatgpt"):
        return Plan(route="delegate", delegate="chatgpt", complexity="planner")
    if lowered.startswith("ask codex") or lowered.startswith("use codex"):
        return Plan(route="delegate", delegate="codex", complexity="planner")
    if any(hint in lowered for hint in _SCREEN_HINTS):
        return Plan(route="screen", complexity="planner")
    return Plan(route="reply", complexity="fast")


def take_sentence(buffer: str) -> tuple[str | None, str]:
    """Pop one speakable sentence so talk-back can start before the model finishes."""

    for mark in (". ", "? ", "! ", "\n"):
        index = buffer.find(mark)
        if index == -1:
            continue
        sentence = buffer[: index + 1].strip()
        rest = buffer[index + len(mark) :]
        if sentence:
            return sentence, rest
    return None, buffer
