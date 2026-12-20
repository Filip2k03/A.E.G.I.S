"""Screenshots. The menu-bar app is preferred; screencapture is the fallback."""

from __future__ import annotations

import asyncio
import sys
import tempfile
from pathlib import Path


class CaptureError(RuntimeError):
    pass


async def capture_png(*, scope: str = "full") -> bytes:
    if sys.platform != "darwin":
        raise CaptureError(
            f"Screen capture is not implemented for {sys.platform}. Connect the macOS app, or stay in guide mode."
        )
    with tempfile.TemporaryDirectory(prefix="aegis-") as directory:
        path = Path(directory) / "screen.png"
        command = ["screencapture", "-x", "-t", "png", str(path)]
        proc = await asyncio.create_subprocess_exec(
            *command,
            stdout=asyncio.subprocess.PIPE,
            stderr=asyncio.subprocess.PIPE,
        )
        _out, err = await proc.communicate()
        if proc.returncode != 0 or not path.exists():
            detail = err.decode("utf-8", "replace").strip()
            raise CaptureError(detail or "screencapture failed. Grant Screen Recording to your terminal or A.E.G.I.S.")
        data = path.read_bytes()
    if scope == "front_app":
        # Full-display fallback. The menu-bar app crops to the front app with ScreenCaptureKit.
        return data
    return data
