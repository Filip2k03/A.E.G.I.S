"""API keys from the environment or the macOS Keychain. Never logged."""

from __future__ import annotations

import os
import shutil
import subprocess
import sys

SERVICE = "AEGIS"


class SecretError(RuntimeError):
    pass


def resolve_api_key(env_name: str, *, optional: bool = False) -> str | None:
    if not env_name:
        if optional:
            return None
        raise SecretError("Model profile has no api_key_env.")
    value = os.environ.get(env_name, "").strip()
    if value:
        return value
    if sys.platform == "darwin":
        stored = _keychain_get(env_name)
        if stored:
            return stored
    if optional:
        return None
    raise SecretError(
        f"Missing {env_name}. Export it or store it with "
        f"`aegis keys set {env_name}`."
    )


def store_key(env_name: str, value: str) -> None:
    if sys.platform != "darwin" or shutil.which("security") is None:
        raise SecretError("Keychain storage is available on macOS. Export the variable instead.")
    if not value:
        raise SecretError("Refusing to store an empty key.")
    _run(
        [
            "security",
            "add-generic-password",
            "-U",
            "-s",
            SERVICE,
            "-a",
            env_name,
            "-w",
            value,
        ]
    )


def delete_key(env_name: str) -> None:
    if sys.platform != "darwin" or shutil.which("security") is None:
        raise SecretError("Keychain is available on macOS.")
    _run(["security", "delete-generic-password", "-s", SERVICE, "-a", env_name])


def _keychain_get(account: str) -> str | None:
    if shutil.which("security") is None:
        return None
    try:
        result = subprocess.run(
            ["security", "find-generic-password", "-s", SERVICE, "-a", account, "-w"],
            check=False,
            capture_output=True,
            text=True,
        )
    except OSError:
        return None
    if result.returncode != 0:
        return None
    secret = result.stdout.strip()
    return secret or None


def _run(argv: list[str]) -> None:
    result = subprocess.run(argv, check=False, capture_output=True, text=True)
    if result.returncode != 0:
        detail = (result.stderr or result.stdout or "security command failed").strip()
        raise SecretError(detail)
