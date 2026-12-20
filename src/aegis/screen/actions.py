"""Input execution. Dry-run never touches the pointer. macOS is the supported path."""

from __future__ import annotations

import asyncio
import sys
from typing import Protocol

from aegis.types import Action, ActionResult


class Executor(Protocol):
    async def execute(self, action: Action) -> ActionResult: ...


class DryRunExecutor:
    """Records the action and does not inject input."""

    def __init__(self) -> None:
        self.previewed: list[Action] = []

    async def execute(self, action: Action) -> ActionResult:
        self.previewed.append(action)
        return ActionResult(
            ok=True,
            executed=False,
            detail=f"preview {action.kind}",
            action=action,
        )


class MacExecutor:
    """System Events for clicks, typing, and apps. Scroll uses CoreGraphics when it loads."""

    async def execute(self, action: Action) -> ActionResult:
        if sys.platform != "darwin":
            return ActionResult(
                ok=False,
                executed=False,
                detail=f"{sys.platform} input is preview-only in this build. Use dry-run, or run the macOS app.",
                action=action,
            )
        try:
            if action.kind in {"click", "double_click", "right_click", "move"}:
                await _click(action)
            elif action.kind == "type":
                await _type(action.text or "")
            elif action.kind == "key":
                await _key(action)
            elif action.kind == "scroll":
                await _scroll(action.dx, action.dy)
            elif action.kind == "open_app":
                await _open_app(action.app or "")
            elif action.kind == "wait":
                await asyncio.sleep(max(0.0, min(action.seconds, 5.0)))
            else:
                return ActionResult(ok=False, executed=False, detail=f"unsupported {action.kind}", action=action)
        except Exception as exc:
            return ActionResult(ok=False, executed=False, detail=str(exc), action=action)
        return ActionResult(ok=True, executed=True, detail=action.kind, action=action)


async def focused_is_secure() -> bool | None:
    """True, False, or None when Accessibility will not answer."""

    if sys.platform != "darwin":
        return None
    script = r'''
tell application "System Events"
  set frontApp to first application process whose frontmost is true
  try
    set focusedElem to value of attribute "AXFocusedUIElement" of frontApp
    set roleName to ""
    set subName to ""
    set descName to ""
    set placeholderName to ""
    try
      set roleName to role of focusedElem
    end try
    try
      set subName to subrole of focusedElem
    end try
    try
      set descName to description of focusedElem
    end try
    try
      set placeholderName to value of attribute "AXPlaceholderValue" of focusedElem
    end try
    return roleName & "|" & subName & "|" & descName & "|" & placeholderName
  on error
    return "unknown|"
  end try
end tell
'''
    code, out, _err = await _osascript(script)
    if code != 0:
        return None
    text = out.lower()
    if "unknown|" in text and "|" in text and text.strip().endswith("|"):
        return None
    if "secure" in text or "password" in text or "passwd" in text or "passcode" in text:
        return True
    if "|" in text and text.strip() not in {"", "|"}:
        return False
    return None


def apple_string(value: str) -> str:
    return value.replace("\\", "\\\\").replace('"', '\\"')


def validate_app_name(name: str) -> str:
    cleaned = name.strip()
    if not cleaned or len(cleaned) > 80:
        raise ValueError("Application name is missing or too long.")
    if any(ord(ch) < 32 for ch in cleaned):
        raise ValueError("Application name contains a control character.")
    return cleaned


async def _click(action: Action) -> None:
    if action.x is None or action.y is None:
        raise ValueError("Click needs x and y.")
    x, y = int(action.x), int(action.y)
    if action.kind == "move":
        from aegis.screen.quartz import move

        await asyncio.to_thread(move, x, y)
        return
    button = "right" if action.kind == "right_click" else "left"
    clicks = 2 if action.kind == "double_click" else 1
    from aegis.screen.quartz import click

    try:
        await asyncio.to_thread(click, x, y, button, clicks)
        return
    except Exception:
        pass
    script = f'tell application "System Events" to click at {{{x}, {y}}}'
    code, _out, err = await _osascript(script)
    if code != 0:
        raise RuntimeError(err.strip() or "click failed")


async def _type(text: str) -> None:
    if not text:
        return
    script = f'tell application "System Events" to keystroke "{apple_string(text)}"'
    code, _out, err = await _osascript(script)
    if code != 0:
        raise RuntimeError(err.strip() or "typing failed")


async def _key(action: Action) -> None:
    key = (action.key or "").lower()
    mods = _modifiers(action.modifiers)
    using = f" using {{{mods}}}" if mods else ""
    code_map = {
        "return": 36,
        "enter": 36,
        "escape": 53,
        "tab": 48,
        "space": 49,
        "delete": 51,
        "forwarddelete": 117,
        "up": 126,
        "down": 125,
        "left": 123,
        "right": 124,
        "home": 115,
        "end": 119,
        "pageup": 116,
        "pagedown": 121,
    }
    if key in code_map:
        script = f'tell application "System Events" to key code {code_map[key]}{using}'
    elif len(key) == 1:
        script = f'tell application "System Events" to keystroke "{apple_string(key)}"{using}'
    else:
        raise ValueError(f"Unsupported key '{key}'.")
    code, _out, err = await _osascript(script)
    if code != 0:
        raise RuntimeError(err.strip() or "key failed")


def _modifiers(modifiers: list[str]) -> str:
    mapping = {
        "command": "command down",
        "cmd": "command down",
        "shift": "shift down",
        "option": "option down",
        "alt": "option down",
        "control": "control down",
        "ctrl": "control down",
    }
    parts = [mapping[item] for item in modifiers if item in mapping]
    return ", ".join(parts)


async def _scroll(dx: int, dy: int) -> None:
    from aegis.screen.quartz import scroll

    await asyncio.to_thread(scroll, dx, dy)


async def _open_app(name: str) -> None:
    cleaned = validate_app_name(name)
    script = f'tell application "{apple_string(cleaned)}" to activate'
    code, _out, err = await _osascript(script)
    if code != 0:
        raise RuntimeError(err.strip() or f"Could not open {cleaned}")


async def _osascript(script: str) -> tuple[int, str, str]:
    proc = await asyncio.create_subprocess_exec(
        "osascript",
        "-e",
        script,
        stdout=asyncio.subprocess.PIPE,
        stderr=asyncio.subprocess.PIPE,
    )
    out, err = await proc.communicate()
    return proc.returncode or 0, out.decode("utf-8", "replace"), err.decode("utf-8", "replace")
