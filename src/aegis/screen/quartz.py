"""CoreGraphics input. Loaded only on macOS, and only when an action actually runs."""

from __future__ import annotations

import ctypes
import sys

_CG = None
_CF = None


class _CGPoint(ctypes.Structure):
    _fields_ = [("x", ctypes.c_double), ("y", ctypes.c_double)]


def _libs():
    global _CG, _CF
    if sys.platform != "darwin":
        raise RuntimeError("CoreGraphics is only available on macOS.")
    if _CG is None:
        _CG = ctypes.CDLL("/System/Library/Frameworks/CoreGraphics.framework/CoreGraphics")
        _CF = ctypes.CDLL("/System/Library/Frameworks/CoreFoundation.framework/CoreFoundation")
        _CG.CGEventCreateMouseEvent.argtypes = [
            ctypes.c_void_p,
            ctypes.c_uint32,
            _CGPoint,
            ctypes.c_uint32,
        ]
        _CG.CGEventCreateMouseEvent.restype = ctypes.c_void_p
        _CG.CGEventPost.argtypes = [ctypes.c_uint32, ctypes.c_void_p]
        _CG.CGEventSetIntegerValueField.argtypes = [ctypes.c_void_p, ctypes.c_uint32, ctypes.c_int64]
        _CF.CFRelease.argtypes = [ctypes.c_void_p]
        _CG.CGEventCreateScrollWheelEvent.restype = ctypes.c_void_p
        _CG.CGEventCreateScrollWheelEvent.argtypes = [
            ctypes.c_void_p,
            ctypes.c_uint32,
            ctypes.c_uint32,
            ctypes.c_int32,
            ctypes.c_int32,
        ]
        _CG.CGWarpMouseCursorPosition.argtypes = [_CGPoint]
        _CG.CGWarpMouseCursorPosition.restype = ctypes.c_int
    return _CG, _CF


def _post(event) -> None:
    cg, cf = _libs()
    if not event:
        raise RuntimeError("CoreGraphics did not create an event.")
    cg.CGEventPost(0, event)  # kCGHIDEventTap
    cf.CFRelease(event)


def move(x: int, y: int) -> None:
    cg, _cf = _libs()
    result = cg.CGWarpMouseCursorPosition(_CGPoint(float(x), float(y)))
    if result != 0:
        raise RuntimeError(f"Could not move the pointer ({result}).")


def click(x: int, y: int, button: str = "left", clicks: int = 1) -> None:
    cg, _cf = _libs()
    point = _CGPoint(float(x), float(y))
    if button == "right":
        down, up, cg_button = 3, 4, 1
    else:
        down, up, cg_button = 1, 2, 0
    for index in range(max(1, clicks)):
        for event_type in (down, up):
            event = cg.CGEventCreateMouseEvent(None, event_type, point, cg_button)
            if not event:
                raise RuntimeError("CoreGraphics did not create a mouse event.")
            if clicks > 1:
                cg.CGEventSetIntegerValueField(event, 1, index + 1)  # kCGMouseEventClickState
            _post(event)


def scroll(dx: int, dy: int) -> None:
    """Line scrolls. Positive dy moves content up, matching the action schema."""

    cg, _cf = _libs()
    event = cg.CGEventCreateScrollWheelEvent(None, 1, 2, int(dy), int(dx))
    _post(event)
