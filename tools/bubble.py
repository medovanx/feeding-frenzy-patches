"""Draw a main-menu bubble button in the game's own style.

Everything comes from the player's copy of the game: the empty bubble is lifted
from the New Game bubble (its label painted out), and the label is set in the
game's menu font (Fink Roman), narrowed and shaded like the original labels.
Nothing from the game is stored in this repo.
"""

from __future__ import annotations

import io
import re

import numpy as np
from PIL import Image, ImageFilter

# Colours measured from mainNewNormal.png / mainNewHigh.png.
FILL_NORMAL = ((150, 208, 205), (104, 150, 152))  # top, bottom of the letters
FILL_HIGH = ((236, 240, 190), (180, 186, 150))
SHADOW = (40, 46, 62)


def _rgba(png: bytes) -> np.ndarray:
    return np.array(Image.open(io.BytesIO(png)).convert("RGBA")).astype(np.float32)


def bubble_geometry(png: bytes) -> tuple[float, float, float]:
    """Centre and radius of a bubble without glow (the normal state image)."""
    a = _rgba(png)
    ys, xs = np.nonzero(a[..., 3] > 8)
    return (xs.min() + xs.max()) / 2, (ys.min() + ys.max()) / 2, (xs.max() - xs.min()) / 2


def empty_bubble(png: bytes, cx: float, cy: float, radius: float) -> np.ndarray:
    """The bubble with its label removed.

    Inside the rim the bubble is a plain tint that only changes with distance
    from the centre, so the inside is rebuilt from a smoothed ring profile
    (the label covers too little of each ring to sway it). The rim and any
    glow outside it stay exactly as drawn.
    """
    a = _rgba(png)
    h, w, _ = a.shape
    yy, xx = np.mgrid[:h, :w]
    dist = np.hypot(yy - cy, xx - cx)
    ring = dist.round().astype(int)

    n = int(radius) + 1
    profile = np.zeros((n, 4), np.float32)
    for r in range(n):
        px = a[ring == r]
        calm = px[px[:, 3] <= np.percentile(px[:, 3], 35)]
        profile[r] = np.median(calm, axis=0)
    # Near the centre the label covers most of each ring; the tint there is flat,
    # so carry the value from just outside the label area inwards.
    flat = int(radius * 0.8)
    profile[:flat] = profile[flat]
    kernel = np.exp(-0.5 * (np.arange(-4, 5) / 2.0) ** 2)
    kernel /= kernel.sum()
    padded = np.pad(profile, ((4, 4), (0, 0)), mode="edge")
    profile = np.stack([np.convolve(padded[:, c], kernel, mode="valid") for c in range(4)], axis=1)

    d = np.clip(dist, 0, n - 1.001)
    lo = d.astype(int)
    frac = (d - lo)[..., None]
    rebuilt = profile[lo] * (1 - frac) + profile[np.minimum(lo + 1, n - 1)] * frac

    # Full rebuild well inside the rim, fading back to the original over 3 px.
    weight = np.clip((radius - 6 - dist) / 3, 0, 1)[..., None]
    return rebuilt * weight + a * (1 - weight)


class Font:
    """The game's bitmap font: glyph cells are packed per row, b + 2 pixels wide, rows 41 high."""

    def __init__(self, xml: bytes, png: bytes):
        text = xml.decode("latin-1")
        self.height = int(re.search(r'height="(\d+)"', text).group(1))
        self.sheet = _rgba(png)
        self.glyphs: dict[str, tuple[int, int, int, np.ndarray]] = {}
        for row, block in enumerate(re.split(r"<!-- row \d+ -->", text)[1:]):
            x = 0
            for ch, a, b, c in re.findall(r'char="(\d+)" a="(-?\d+)" b="(\d+)" c="(-?\d+)"', block):
                a, b, c = int(a), int(b), int(c)
                cell = self.sheet[row * 41 : row * 41 + 41, x : x + b + 2]
                self.glyphs[chr(int(ch))] = (a, b, c, cell)
                x += b + 2

    def render(self, line: str) -> np.ndarray:
        """White letters with the font's dark outline, as in the sheet."""
        width = sum(self.glyphs[ch][0] + self.glyphs[ch][1] + self.glyphs[ch][2] for ch in line) + 4
        img = np.zeros((41, width, 4), np.float32)
        pen = 1
        for ch in line:
            a, b, c, cell = self.glyphs[ch]
            x0 = pen + a - 1
            dst = img[:, x0 : x0 + cell.shape[1]]
            alpha = cell[..., 3:4] / 255
            dst[..., :3] = dst[..., :3] * (1 - alpha) + cell[..., :3] * alpha
            dst[..., 3:4] = np.maximum(dst[..., 3:4], cell[..., 3:4])
            pen += a + b + c
        return img


def _label(font: Font, lines: list[str], fill: tuple, box_w: int, box_h: int) -> Image.Image:
    rendered = [font.render(t) for t in lines]
    line_h = 41
    w = max(r.shape[1] for r in rendered)
    sheet = np.zeros((line_h * len(lines), w, 4), np.float32)
    for i, r in enumerate(rendered):
        x = (w - r.shape[1]) // 2
        sheet[i * line_h : (i + 1) * line_h, x : x + r.shape[1]] = r
    ys, xs = np.nonzero(sheet[..., 3] > 10)
    sheet = sheet[ys.min() : ys.max() + 1, xs.min() : xs.max() + 1]

    # The original labels are a flat bright fill (a little darker at the bottom) with
    # only a thin dark edge, so push the font sheet's grey interior up to full fill
    # and keep its dark outline to the outermost pixel.
    h = sheet.shape[0]
    t = np.linspace(0, 1, h)[:, None, None] ** 1.5
    top, bottom = np.array(fill[0], np.float32), np.array(fill[1], np.float32)
    colour = top * (1 - t) + bottom * t
    grey = sheet[..., :3].mean(axis=2, keepdims=True)
    light = np.clip((grey - 40) / 90, 0, 1)
    rgb = np.array(SHADOW, np.float32) * (1 - light) + colour * light
    alpha = sheet[..., 3:4] * np.clip(0.55 + light, 0, 1)
    img = Image.fromarray(np.concatenate([rgb, alpha], axis=2).clip(0, 255).astype(np.uint8))

    # Tall and narrow like the original labels, fitted to the box.
    scale_h = box_h / img.height
    scale_w = min(scale_h * 0.70, box_w / img.width)
    return img.resize((max(1, round(img.width * scale_w)), round(img.height * scale_h)), Image.LANCZOS)


def _shadow(label: Image.Image) -> Image.Image:
    alpha = label.getchannel("A").filter(ImageFilter.GaussianBlur(1.2))
    sh = Image.new("RGBA", label.size, SHADOW + (0,))
    sh.putalpha(alpha.point(lambda v: v * 0.35))
    return sh


def _glint(size: tuple[int, int], cx: float, cy: float, r: float) -> Image.Image:
    """The soft white highlight every bubble has on its lower right."""
    w, h = size
    yy, xx = np.mgrid[:h, :w]
    gx, gy = cx + r * 0.50, cy + r * 0.40
    d = np.hypot((xx - gx) / (r * 0.13), (yy - gy) / (r * 0.30))
    a = np.clip(1 - d, 0, 1) ** 1.3 * 175
    out = np.zeros((h, w, 4), np.uint8)
    out[..., :3] = 255
    out[..., 3] = a.astype(np.uint8)
    return Image.fromarray(out)


def make(archive, lines: list[str]) -> tuple[bytes, bytes]:
    """Return (normal, highlighted) PNG bytes for a bubble labelled with the given lines."""
    font = Font(archive.get("resources/menus/menufont.xml"), archive.get("resources/menus/menufont.png"))
    out = []
    cx, cy, r = bubble_geometry(archive.get("resources/menus/mainnewnormal.png"))
    # A one-line label fills about 0.84 of the radius (Exit), two lines about 1.3 (New Game).
    box_h = round(r * (0.84 if len(lines) == 1 else min(1.42, 0.65 * len(lines))))
    for source, fill in (("mainnewnormal", FILL_NORMAL), ("mainnewhigh", FILL_HIGH)):
        bubble = empty_bubble(archive.get(f"resources/menus/{source}.png"), cx, cy, r)
        base = Image.fromarray(bubble.clip(0, 255).astype(np.uint8))

        label = _label(font, lines, fill, box_w=round(r * 1.50), box_h=box_h)
        # The originals sit a little up and to the left of the bubble's centre.
        x = round(cx - r * 0.05 - label.width / 2)
        y = round(cy - r * 0.07 - label.height / 2)
        base.alpha_composite(_shadow(label), (x + 1, y + 2))
        base.alpha_composite(label, (x, y))
        base.alpha_composite(_glint(base.size, cx, cy, r))

        buf = io.BytesIO()
        base.save(buf, "PNG")
        out.append(buf.getvalue())
    return out[0], out[1]
