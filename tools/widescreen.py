"""Widescreen: the game draws 854 x 480 (16:9) instead of 640 x 480.

The game keeps its screen size in one place and has one more 640 x 480
rectangle that marks out the play area for the mouse; both are patched in the
exe. Everything else is in the archive:

- Stages whose world is 800 x 600 are scaled up as a whole by 854/800 (their
  backdrop art, the props on it, the bubble streams and the world size), so
  the world is as wide as the screen. Nothing is stretched out of shape.
  Stages of 1280 x 960 are already wider than the screen.
- The menu scene is the SunkenTreasure ocean, of which the old 640 x 480 menu
  background is a crop; it now shows that ocean across the whole width.
- Screens laid out for 640 pixels (menus, pop-ups, the HUD) are moved to the
  middle of the wider screen.
"""

from __future__ import annotations

import re
import struct

WIDTH = 854
OLD_WIDTH = 640
SHIFT = (WIDTH - OLD_WIDTH) // 2  # 107
SCALE = WIDTH / 800

# (file offset, bytes expected there, bytes to write)
EXE_PATCHES = [
    # Settings constructor: screen width 640 -> 854.
    (0x2B8F3, struct.pack("<I", 640), struct.pack("<I", WIDTH)),
    # The play area for the mouse: 640.0 -> 854.0 (otherwise leaving it pauses the game).
    (0x30508, struct.pack("<f", 640.0), struct.pack("<f", float(WIDTH))),
    # The screen's middle, 320.0 -> 427.0: the camera aims a stage's middle here, the
    # stage messages are centred on it, and fish starting right of it swim left.
    (0x9E570, struct.pack("<f", 320.0), struct.pack("<f", WIDTH / 2)),
    # The player fish keeps the screen size for the camera that follows it: 640.0 -> 854.0.
    (0xA7540, struct.pack("<f", 640.0), struct.pack("<f", float(WIDTH))),
    # The HUD's meters are placed by code, not by gamehud.xml: move them with the rest of the HUD.
    (0xA6824, struct.pack("<f", 73.0), struct.pack("<f", 73.0 + SHIFT)),  # growth markers
    (0xA68F4, struct.pack("<f", 79.0), struct.pack("<f", 79.0 + SHIFT)),  # growth meter
    (0xA68DC, struct.pack("<f", 435.0), struct.pack("<f", 435.0 + SHIFT)),  # ability meter
    # The logo the game draws over its screens is placed by code at x 320 (it slides in
    # from 320,-80 to 320,50, and sits at 320,158 or 320,150 on some screens).
    (0x31060, struct.pack("<f", 320.0), struct.pack("<f", WIDTH / 2)),
    (0x310FF, struct.pack("<f", 320.0), struct.pack("<f", WIDTH / 2)),
    (0x2CBCC, struct.pack("<f", 320.0), struct.pack("<f", WIDTH / 2)),
    (0x2CDBC, struct.pack("<f", 320.0), struct.pack("<f", WIDTH / 2)),
    # Where a stage's fixed props go when their file gives no position: the middle of the screen.
    (0x25D41, struct.pack("<f", 320.0), struct.pack("<f", WIDTH / 2)),
]

WIDE_BACKDROPS = ["DeepSea", "LostCity", "PotteryCave", "StarFish", "SunkenTreasure"]

# The menu background is SunkenTreasure/bgImg.jpg cropped at (156, 20).
MENU_CROP = (156, 20)


def patch_exe(data: bytes) -> bytes:
    out = bytearray(data)
    for offset, old, new in EXE_PATCHES:
        if out[offset : offset + len(old)] != old:
            raise SystemExit(f"FeedingFrenzy.exe is not the version this patch expects (offset {offset:#x})")
        out[offset : offset + len(new)] = new
    return bytes(out)


def _num(v: float) -> str:
    return f"{v:.4f}".rstrip("0").rstrip(".")


def _attr(tag: str, name: str) -> float | None:
    m = re.search(rf'\b{name}\s*=\s*"(-?[\d.]+)"', tag)
    return float(m.group(1)) if m else None


def _set(tag: str, name: str, value: float) -> str:
    if re.search(rf'\b{name}\s*=\s*"', tag):
        return re.sub(rf'(\b{name}\s*=\s*")-?[\d.]+(")', lambda m: m.group(1) + _num(value) + m.group(2), tag)
    end = tag.rfind("/>") if tag.rstrip().endswith("/>") else tag.rfind(">")
    return tag[:end].rstrip() + f' {name}="{_num(value)}" ' + tag[end:]


def transform_layout(xml: str, fn) -> str:
    """Apply fn(x, y, sx, sy) -> (x, y, sx, sy) to every image and particle system."""

    def one(m: re.Match) -> str:
        tag = m.group(0)
        x, y = _attr(tag, "x") or 0.0, _attr(tag, "y") or 0.0
        sx, sy = _attr(tag, "scaleX"), _attr(tag, "scaleY")
        is_image = tag.lstrip("<").startswith("image")
        nx, ny, nsx, nsy = fn(x, y, sx if sx is not None else 1.0, sy if sy is not None else 1.0)
        tag = _set(tag, "x", nx)
        tag = _set(tag, "y", ny)
        if is_image:
            tag = _set(tag, "scaleX", nsx)
            tag = _set(tag, "scaleY", nsy)
        return tag

    return re.sub(r'<(?:image|particleSystem)\b(?:[^>"]|"[^"]*")*>', one, xml)


def scale_layout(xml: str, k: float) -> str:
    return transform_layout(xml, lambda x, y, sx, sy: (x * k, y * k, sx * k, sy * k))


PLACED = ("image", "group", "text", "imageButton", "textButton", "particleSystem", "checkButton", "slider")


def shift_screen(xml: str, dx: int) -> str:
    """Move a 640-wide screen right by dx.

    Every element placed directly on the screen gets dx added to its x (children
    of a group are placed relative to the group, so they move with it). Includes
    are left alone: the included file is shifted on its own, so nothing moves twice.
    """
    out, depth, pos = [], 0, 0
    for m in re.finditer(r'<!--.*?-->|<(/?)(\w+)\b(?:[^>"]|"[^"]*")*?(/?)>', xml, re.S):
        out.append(xml[pos : m.start()])
        tag = m.group(0)
        pos = m.end()
        if tag.startswith("<!--"):
            out.append(tag)
            continue
        closing, name, selfclosing = m.group(1), m.group(2), m.group(3)
        if closing:
            depth -= 1
            out.append(tag)
            continue
        if depth == 1 and name in PLACED:
            x = _attr(tag, "x") or 0.0
            tag = _set(tag, "x", x + dx)
        out.append(tag)
        if not selfclosing:
            depth += 1
    out.append(xml[pos:])
    return "".join(out)


def _text(archive, name: str) -> str:
    return archive.get(name).decode("latin-1")


def _put(archive, name: str, text: str) -> None:
    archive.put(name, text.encode("latin-1"))


def patch_archive(archive) -> None:
    # 800 x 600 worlds -> 854 x 641.
    for name in WIDE_BACKDROPS:
        for layer in ("bgLayout", "mgLayout", "fgLayout"):
            path = f"resources/backdrops/{name}/{layer}.xml"
            if archive.has(path):
                _put(archive, path, scale_layout(_text(archive, path), SCALE))
    for e in archive.entries:
        if not (e.name.startswith("config/stages/") and e.name.endswith("/stage.xml")):
            continue
        text = e.data.decode("latin-1")
        if re.search(r'stageWidth="800"', text) and re.search(r'stageHeight="600"', text):
            text = text.replace('stageWidth="800"', f'stageWidth="{WIDTH}"')
            text = text.replace('stageHeight="600"', f'stageHeight="{round(600 * SCALE)}"')
            e.data = text.encode("latin-1")

    # The menu scene: the SunkenTreasure ocean, scaled like the stages, its props kept on the same rocks.
    stage = "config/stages/menustage/stage.xml"
    _put(archive, stage, _text(archive, stage).replace('stageWidth="640"', f'stageWidth="{WIDTH}"'))
    cx, cy = MENU_CROP
    top = round(cy * SCALE)  # keep the old view's top edge

    def menu_point(x, y, sx, sy):
        return ((x + cx) * SCALE, (y + cy) * SCALE - top, sx * SCALE, sy * SCALE)

    bg = "config/stages/menustage/bglayout.xml"
    _put(
        archive,
        bg,
        _text(archive, bg).replace(
            'file="resources\\menus\\mainBg.jpg" scaleX="1" scaleY="1"',
            f'file="resources/backdrops/SunkenTreasure/bgImg.jpg" x="0" y="{-top}" '
            f'scaleX="{_num(SCALE)}" scaleY="{_num(SCALE)}"',
        ),
    )
    for layer in ("mglayout", "fglayout"):
        path = f"config/stages/menustage/{layer}.xml"
        _put(archive, path, transform_layout(_text(archive, path), menu_point))

    # 640-wide screens to the middle. The stage start and end screens include a shared
    # base screen; only the screen that includes it is moved, so nothing moves twice.
    screens = [f"config/{n}.xml" for n in SCREENS]
    screens += ["config/stages/stagestartbase.xml", "config/stages/stagecompletebase.xml"]
    screens += [
        e.name
        for e in archive.entries
        if e.name.startswith("config/stages/") and e.name.endswith(("/startscreen.xml", "/completescreen.xml"))
    ]
    for path in screens:
        if archive.has(path):
            _put(archive, path, shift_screen(_text(archive, path), SHIFT))

    # The HUD: its bar widened with its own pattern, everything on it to the middle.
    archive.put(HUD_WIDE, widen_hud(archive.get("resources/hud/hudbg.jpg")))
    hud = "config/gamehud.xml"
    text = shift_screen(_text(archive, hud), SHIFT)
    text, n = re.subn(
        r'<image name="bg" file="resources\\hud\\hudBg\.jpg"[^>]*/>',
        f'<image name="bg" file="{HUD_WIDE}" x="0" y="0" />',
        text,
    )
    if n != 1:
        raise SystemExit("gamehud.xml is not the version this patch expects")
    _put(archive, hud, text)

SCREENS = [
    "mainmenu", "credits", "gameover", "gameovercontinue", "gamewon", "highscore", "highscoreentry",
    "loadscreen", "maplayout", "optionscreen", "pausescreen", "ssunlock", "stagechooser",
    "missingadpcm", "missingbothcodecs", "missingmp3", "onlinescreen",
    "onlinerooms", "onlinelobbyhost", "onlinelobbyhostsaved", "onlinelobbyguest", "onlinelobbyready",
]
HUD_WIDE = "resources/hud/hudBgWide.png"


def widen_hud(jpg: bytes) -> bytes:
    """The HUD bar, 107 pixels wider on each side, continued with its own pattern.

    The bar's background is a soft diamond pattern that repeats every 79 pixels.
    One clean repeat is rebuilt from the bar itself (for each pixel, the median of
    that pixel in every repeat that has no label or meter over it), laid out on
    both sides, and the original faded into it over a few pixels.
    """
    import io

    import numpy as np
    from PIL import Image, ImageFilter

    a = np.array(Image.open(io.BytesIO(jpg)).convert("RGB")).astype(float)
    h, w, _ = a.shape
    period, fade = 79, 24
    r, g, b = a[..., 0], a[..., 1], a[..., 2]
    lum = a.mean(axis=2)
    pattern = (lum > 60) & (g > r + 15) & ~((r > 150) & (g > 150) & (b < 140))
    near_other = np.array(Image.fromarray((~pattern * 255).astype(np.uint8)).filter(ImageFilter.MaxFilter(9))) > 0
    clean = ~near_other
    border = ((lum < 60).mean(axis=1) > 0.9)[:, None].repeat(w, axis=1)
    tile = np.full((h, period, 3), np.nan)
    for ph in range(period):
        cols = np.arange(ph, w, period)
        for y in range(h):
            if border[y, cols].mean() > 0.5:
                tile[y, ph] = np.median(a[y, cols], axis=0)
                continue
            sel = [c for c in cols if clean[y, c]]
            if len(sel) >= 4:
                tile[y, ph] = np.median(a[y, sel], axis=0)
    for ph in range(period):
        col = tile[:, ph]
        known = np.nonzero(~np.isnan(col[:, 0]))[0]
        for y in np.nonzero(np.isnan(col[:, 0]))[0]:
            lo, hi = known[known < y], known[known > y]
            if len(lo) and len(hi):
                t = (y - lo[-1]) / (hi[0] - lo[-1])
                col[y] = col[lo[-1]] * (1 - t) + col[hi[0]] * t
            else:
                col[y] = col[lo[-1]] if len(lo) else col[hi[0]]
    out = np.zeros((h, w + 2 * SHIFT, 3))
    for x in range(w + 2 * SHIFT):
        out[:, x] = tile[:, (x - SHIFT) % period]
    for x in range(w):
        k = min(1, (x + 1) / fade, (w - x) / fade)
        out[:, SHIFT + x] = a[:, x] * k + out[:, SHIFT + x] * (1 - k)
    buf = io.BytesIO()
    Image.fromarray(out.round().clip(0, 255).astype(np.uint8)).save(buf, "PNG")
    return buf.getvalue()
