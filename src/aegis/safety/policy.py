"""Pure safety policy. The executor never bypasses this."""

from __future__ import annotations

import re
import time

from aegis.types import Action, Risk

# Substrings matched against reason + typed text + app + key.
_CONFIRM_TERMS = (
    "send",
    "submit",
    "delete",
    "remove",
    "erase",
    "trash",
    "pay",
    "purchase",
    "buy",
    "checkout",
    "transfer",
    "wire",
    "authorize",
    "sign in",
    "log in",
    "login",
    "password",
    "passwd",
    "format",
    "empty trash",
    "permanently",
    "unsubscribe",
)

_SECRET_MARKERS = (
    "api_key",
    "api key",
    "secret",
    "token",
    "begin private key",
    "begin rsa",
    "password=",
    "passwd=",
)

_CARD = re.compile(r"\b(?:\d[ -]*?){13,19}\b")
_PEM = re.compile(r"-----BEGIN [A-Z ]*PRIVATE KEY-----")


def assess(action: Action, *, focused_secure: bool | None) -> Risk:
    """Classify one proposed action.

    focused_secure is True when the focused control is a password field,
    False when it is known not to be, and None when the platform could not tell.
    """

    kind = action.kind
    if kind not in {
        "click",
        "double_click",
        "right_click",
        "move",
        "type",
        "key",
        "scroll",
        "open_app",
        "wait",
        "done",
    }:
        return Risk("blocked", f"Unknown action kind '{kind}'.")

    if action.secret or _looks_like_secret(action.text or ""):
        return Risk("blocked", "Refusing to type or submit a password, key, or card number.")

    if kind in {"type", "key"} and focused_secure is True:
        return Risk("blocked", "The focused control is a secure password field.")

    if _is_paste(action) and focused_secure is not False:
        return Risk("blocked", "Refusing to paste into a field that may be a password.")

    if kind == "type" and focused_secure is None and _mentions_password(action):
        return Risk(
            "blocked",
            "Refusing to type into a field that may be a password. The secure-field check was inconclusive.",
        )

    if kind == "key" and _destructive_shortcut(action):
        return Risk("confirm", "This shortcut can delete or send.")

    blob = _blob(action)
    if any(term in blob for term in _CONFIRM_TERMS):
        return Risk("confirm", "This may send, delete, pay, sign in, or discard data.")

    if kind == "type" and focused_secure is None:
        return Risk("confirm", "Could not verify that the focused field is not a password field.")

    return Risk("safe", "")


def esc_triggered(timestamps: list[float], *, now: float | None = None, window: float = 0.6) -> bool:
    """True when Escape was pressed twice inside the window."""

    current = time.monotonic() if now is None else now
    recent = [stamp for stamp in timestamps if current - stamp <= window]
    return len(recent) >= 2


def private_capture_allows(profile_is_local: bool, *, private: bool, need_vision: bool) -> bool:
    if not private or not need_vision:
        return True
    return profile_is_local


def _blob(action: Action) -> str:
    parts = [action.reason, action.text or "", action.app or "", action.key or "", action.kind]
    return " ".join(parts).lower()


def _mentions_password(action: Action) -> bool:
    blob = _blob(action)
    return "password" in blob or "passwd" in blob


def _looks_like_secret(text: str) -> bool:
    lowered = text.lower()
    if any(marker in lowered for marker in _SECRET_MARKERS):
        return True
    if _PEM.search(text):
        return True
    compact = re.sub(r"[ -]", "", text)
    if compact.isdigit() and 13 <= len(compact) <= 19:
        return True
    if _CARD.search(text) and sum(ch.isdigit() for ch in text) >= 13:
        return True
    return False


def _is_paste(action: Action) -> bool:
    if action.kind != "key" or (action.key or "").lower() != "v":
        return False
    mods = {item.lower() for item in action.modifiers}
    return bool(mods & {"command", "cmd", "control", "ctrl"})


def _destructive_shortcut(action: Action) -> bool:
    key = (action.key or "").lower()
    mods = set(action.modifiers)
    if key in {"delete", "forwarddelete"} and "command" in mods:
        return True
    if key in {"return", "enter"} and "command" in mods:
        return True
    return False
