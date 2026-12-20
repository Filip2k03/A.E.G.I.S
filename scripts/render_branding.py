#!/usr/bin/env python3
"""Draw the A.E.G.I.S. icon, wordmark, and disk-image background.

The mark is a shield monogram in deep navy and Egyptian blue. Strokes are
vectors rasterized with Pillow so the 16 px menu glyph and the 1024 px
master stay the same shape.
"""

from __future__ import annotations

import subprocess
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "apps" / "macos" / "Resources"

NAVY = (8, 22, 48)
NAVY_DEEP = (5, 14, 32)
EGYPT = (16, 52, 166)
EGYPT_DEEP = (10, 32, 112)
ICE = (244, 247, 252)
ICE_DIM = (198, 214, 236)
FONT = "/System/Library/Fonts/Avenir Next.ttc"


def cubic(p0, p1, p2, p3, steps: int = 18) -> list[tuple[float, float]]:
    points: list[tuple[float, float]] = []
    for i in range(steps + 1):
        t = i / steps
        u = 1 - t
        x = u**3 * p0[0] + 3 * u**2 * t * p1[0] + 3 * u * t**2 * p2[0] + t**3 * p3[0]
        y = u**3 * p0[1] + 3 * u**2 * t * p1[1] + 3 * u * t**2 * p2[1] + t**3 * p3[1]
        points.append((x, y))
    return points


def shield_points(cx: float, top: float, width: float, height: float) -> list[tuple[float, float]]:
    left = cx - width / 2
    right = cx + width / 2
    corner = width * 0.08
    shoulder = top + height * 0.56
    tip = top + height
    points = cubic((left, top + corner), (left, top), (left + corner * 0.2, top), (left + corner, top), 8)
    points.extend(cubic((right - corner, top), (right, top), (right, top), (right, top + corner), 8)[1:])
    points.append((right, shoulder))
    points.extend(cubic((right, shoulder), (right, top + height * 0.84), (cx + width * 0.16, tip), (cx, tip))[1:])
    points.extend(cubic((cx, tip), (cx - width * 0.16, tip), (left, top + height * 0.84), (left, shoulder))[1:])
    points.append((left, top + corner))
    return points


def vertical_gradient(size: int, top: tuple[int, int, int], bottom: tuple[int, int, int]) -> Image.Image:
    image = Image.new("RGBA", (size, size))
    draw_px = image.load()
    for y in range(size):
        blend = y / (size - 1)
        color = tuple(int(top[channel] + (bottom[channel] - top[channel]) * blend) for channel in range(3))
        for x in range(size):
            draw_px[x, y] = color + (255,)
    return image


def rounded_mask(size: int, radius: int) -> Image.Image:
    mask = Image.new("L", (size, size), 0)
    ImageDraw.Draw(mask).rounded_rectangle((0, 0, size - 1, size - 1), radius=radius, fill=255)
    return mask


def _add(a: tuple[float, float], b: tuple[float, float]) -> tuple[float, float]:
    return (a[0] + b[0], a[1] + b[1])


def _sub(a: tuple[float, float], b: tuple[float, float]) -> tuple[float, float]:
    return (a[0] - b[0], a[1] - b[1])


def _mul(a: tuple[float, float], scale: float) -> tuple[float, float]:
    return (a[0] * scale, a[1] * scale)


def _norm(vector: tuple[float, float]) -> tuple[float, float]:
    length = (vector[0] ** 2 + vector[1] ** 2) ** 0.5
    return (vector[0] / length, vector[1] / length)


def _inward(start: tuple[float, float], end: tuple[float, float], toward: tuple[float, float]) -> tuple[float, float]:
    direction = _norm(_sub(end, start))
    left = (-direction[1], direction[0])
    right = (direction[1], -direction[0])
    midpoint = _mul(_add(start, end), 0.5)
    if (toward[0] - midpoint[0]) * left[0] + (toward[1] - midpoint[1]) * left[1] > 0:
        return left
    return right


def _hit_y(start: tuple[float, float], end: tuple[float, float], y: float) -> tuple[float, float]:
    span = end[1] - start[1]
    t = 0 if span == 0 else (y - start[1]) / span
    return (start[0] + (end[0] - start[0]) * t, y)


def _intersect(a0, a1, b0, b1) -> tuple[float, float]:
    denominator = (a0[0] - a1[0]) * (b0[1] - b1[1]) - (a0[1] - a1[1]) * (b0[0] - b1[0])
    if abs(denominator) < 1e-6:
        return _mul(_add(a0, b0), 0.5)
    t = ((a0[0] - b0[0]) * (b0[1] - b1[1]) - (a0[1] - b0[1]) * (b0[0] - b1[0])) / denominator
    return (a0[0] + t * (a1[0] - a0[0]), a0[1] + t * (a1[1] - a0[1]))


def monogram_mask(size: tuple[int, int], cx: float, top: float, width: float, height: float) -> Image.Image:
    """Bold geometric A with a sharp apex, thick legs, and an open base."""
    mask = Image.new("L", size, 0)
    apex = (cx, top + height * 0.12)
    foot_y = top + height * 0.84
    left_foot = (cx - width * 0.34, foot_y)
    right_foot = (cx + width * 0.34, foot_y)
    center = (cx, top + height * 0.5)
    thickness = width * 0.115
    left_normal = _inward(apex, left_foot, center)
    right_normal = _inward(apex, right_foot, center)
    left_inner = (_add(apex, _mul(left_normal, thickness)), _add(left_foot, _mul(left_normal, thickness)))
    right_inner = (_add(apex, _mul(right_normal, thickness)), _add(right_foot, _mul(right_normal, thickness)))
    inner_apex = _intersect(left_inner[0], left_inner[1], right_inner[0], right_inner[1])
    bar_top = top + height * 0.50
    bar_bottom = top + height * 0.60
    right_bar_top = _hit_y(right_inner[0], right_inner[1], bar_top)
    left_bar_top = _hit_y(left_inner[0], left_inner[1], bar_top)
    right_bar_bottom = _hit_y(right_inner[0], right_inner[1], bar_bottom)
    left_bar_bottom = _hit_y(left_inner[0], left_inner[1], bar_bottom)
    right_sole = _hit_y(right_inner[0], right_inner[1], foot_y)
    left_sole = _hit_y(left_inner[0], left_inner[1], foot_y)
    pen = ImageDraw.Draw(mask)
    pen.polygon(
        [
            apex,
            right_foot,
            right_sole,
            right_bar_bottom,
            left_bar_bottom,
            left_sole,
            left_foot,
        ],
        fill=255,
    )
    pen.polygon([inner_apex, right_bar_top, left_bar_top], fill=0)
    return mask


def paint_monogram(canvas: Image.Image, cx: float, top: float, width: float, height: float, fill) -> None:
    mask = monogram_mask(canvas.size, cx, top, width, height)
    plate = Image.new("RGBA", canvas.size, fill)
    canvas.paste(plate, (0, 0), mask)


def app_icon(size: int = 1024) -> Image.Image:
    scale = size / 1024
    base = vertical_gradient(size, (14, 36, 74), NAVY_DEEP)
    base.putalpha(rounded_mask(size, int(228 * scale)))

    shield = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    pen = ImageDraw.Draw(shield)
    outer = shield_points(size / 2, 168 * scale, 560 * scale, 700 * scale)
    inner = shield_points(size / 2, 196 * scale, 492 * scale, 640 * scale)
    pen.polygon(outer, fill=EGYPT_DEEP + (255,))
    pen.polygon(inner, fill=EGYPT + (255,))
    paint_monogram(shield, size / 2, 196 * scale, 492 * scale, 640 * scale, ICE + (255,))
    base.alpha_composite(shield)
    return base


def menu_icon(size: int = 54) -> Image.Image:
    margin = size * 0.08
    top = margin
    width = size - margin * 2
    height = size - margin * 1.35
    points = shield_points(size / 2, top, width, height)
    # Draw large and scale down so the counter stays open at menu-bar size.
    plate = Image.new("RGBA", (size * 4, size * 4), (0, 0, 0, 0))
    big = ImageDraw.Draw(plate)
    big.polygon([(x * 4, y * 4) for x, y in points], fill=(0, 0, 0, 255))
    knockout = monogram_mask((size * 4, size * 4), size * 2, top * 4, width * 4, height * 4)
    alpha = plate.getchannel("A")
    alpha.paste(0, mask=knockout)
    plate.putalpha(alpha)
    return plate.resize((size, size), Image.Resampling.LANCZOS)


def font(size: int, weight: str) -> ImageFont.FreeTypeFont:
    index = {"demi": 2, "medium": 5, "regular": 7, "bold": 0}[weight]
    return ImageFont.truetype(FONT, size, index=index)


def tracked_text(draw: ImageDraw.ImageDraw, text: str, face: ImageFont.FreeTypeFont, origin: tuple[float, float], fill, tracking: float) -> float:
    x, y = origin
    for character in text:
        draw.text((x, y), character, font=face, fill=fill)
        x += face.getlength(character) + tracking
    return x


def text_width(text: str, face: ImageFont.FreeTypeFont, tracking: float) -> float:
    width = sum(face.getlength(character) for character in text)
    if len(text) > 1:
        width += tracking * (len(text) - 1)
    return width


def wordmark(scale: int = 2) -> Image.Image:
    text = "A.E.G.I.S."
    face = font(64 * scale, "demi")
    tracking = 6 * scale
    width = int(text_width(text, face, tracking) + 8 * scale)
    height = 88 * scale
    image = Image.new("RGBA", (width, height), (0, 0, 0, 0))
    draw = ImageDraw.Draw(image)
    tracked_text(draw, text, face, (0, 8 * scale), NAVY + (255,), tracking)
    return image


def wordmark_light(scale: int = 2) -> Image.Image:
    mark = wordmark(scale)
    pixels = mark.load()
    for y in range(mark.height):
        for x in range(mark.width):
            red, green, blue, alpha = pixels[x, y]
            if alpha:
                pixels[x, y] = ICE + (alpha,)
    return mark


def lockup() -> Image.Image:
    icon = app_icon(512)
    mark = wordmark(3)
    gap = 48
    height = 512
    width = 512 + gap + mark.width + 24
    image = Image.new("RGBA", (width, height), (0, 0, 0, 0))
    image.alpha_composite(icon, (0, 0))
    y = (height - mark.height) // 2 + 8
    image.alpha_composite(mark, (512 + gap, y))
    return image


def dmg_background() -> Image.Image:
    width, height = 720, 440
    image = Image.new("RGBA", (width, height))
    pixels = image.load()
    for y in range(height):
        blend = y / (height - 1)
        color = tuple(int(NAVY[channel] + (NAVY_DEEP[channel] - NAVY[channel]) * blend) for channel in range(3))
        for x in range(width):
            pixels[x, y] = color + (255,)
    ghost = wordmark_light(3)
    max_width = width - 96
    if ghost.width > max_width:
        ratio = max_width / ghost.width
        ghost = ghost.resize((int(ghost.width * ratio), max(1, int(ghost.height * ratio))), Image.Resampling.LANCZOS)
    ghost.putalpha(ghost.getchannel("A").point(lambda value: int(value * 0.16)))
    image.alpha_composite(ghost, ((width - ghost.width) // 2, 118))
    caption = "Drag A.E.G.I.S. into Applications"
    face = font(22, "medium")
    draw = ImageDraw.Draw(image)
    caption_width = text_width(caption, face, 0.6)
    tracked_text(draw, caption, face, ((width - caption_width) / 2, 36), ICE_DIM + (255,), 0.6)
    return image


def write_iconset(master: Image.Image, iconset: Path) -> None:
    iconset.mkdir(parents=True, exist_ok=True)
    specs = [
        ("icon_16x16.png", 16),
        ("icon_16x16@2x.png", 32),
        ("icon_32x32.png", 32),
        ("icon_32x32@2x.png", 64),
        ("icon_128x128.png", 128),
        ("icon_128x128@2x.png", 256),
        ("icon_256x256.png", 256),
        ("icon_256x256@2x.png", 512),
        ("icon_512x512.png", 512),
        ("icon_512x512@2x.png", 1024),
    ]
    for name, edge in specs:
        master.resize((edge, edge), Image.Resampling.LANCZOS).save(iconset / name, "PNG")


def main() -> None:
    OUT.mkdir(parents=True, exist_ok=True)
    master = app_icon(1024)
    master.save(OUT / "AppIcon-1024.png", "PNG")
    iconset = OUT / "AppIcon.iconset"
    write_iconset(master, iconset)
    subprocess.run(["iconutil", "-c", "icns", str(iconset), "-o", str(OUT / "AppIcon.icns")], check=True)
    menu_icon().save(OUT / "MenuBarIcon.png", "PNG")
    wordmark().save(OUT / "Wordmark.png", "PNG")
    wordmark_light().save(OUT / "WordmarkLight.png", "PNG")
    lockup().save(OUT / "Logo.png", "PNG")
    dmg_background().convert("RGB").save(OUT / "DMGBackground.png", "PNG")
    print(f"Wrote branding assets to {OUT}")


if __name__ == "__main__":
    main()
