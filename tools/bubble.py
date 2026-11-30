"""Draw the Online bubble for the main menu from the game's own bubble art.

The labels on the menu bubbles were drawn by the game's artists in a typeface
that ships nowhere else, so the Online label is assembled from letters cut out
of the existing bubbles, in the player's copy of the game:

    O        the O of "Options"            (Game Options bubble)
    n        the h of "High", its tall stem cut down to letter height and
             topped with the stem's own top serif
    l        the stem of the h of "High"
    i        the i of "Options"
    e        the e of "Game"                (Game Options bubble)

The empty bubble is the Game Options bubble with its label painted out, so the
letters keep their size: every pixel the old label did not touch is the game's
own, and the hole is filled from the pixels around it. The glint the game
paints over the "ns" of Options is why the n and the e are not taken from
there. check_bubble.py rebuilds the Game Options bubble this way and compares
it with the game's file. Nothing from the game is stored in this repo.
"""

from __future__ import annotations

import io

import numpy as np
from PIL import Image

OPTIONS = "resources/menus/mainoptions{}.png"
HIGH_SCORES = "resources/menus/mainhighscore{}.png"

# Baselines of the source lines (bottom of the letters without descenders).
BASE_GAME = 49  # "Game" in the Options bubble
BASE_OPTIONS = 74  # "Options"
BASE_HIGH = 48  # "High"

GAP = 2  # pixels between letters, as in "Options"


def _rgba(png: bytes) -> np.ndarray:
    return np.array(Image.open(io.BytesIO(png)).convert("RGBA")).astype(np.float32)


def bubble_geometry(img: np.ndarray) -> tuple[float, float, float]:
    """Centre and radius of a bubble without glow (a normal state image)."""
    ys, xs = np.nonzero(img[..., 3] > 8)
    return (xs.min() + xs.max()) / 2, (ys.min() + ys.max()) / 2, (xs.max() - xs.min()) / 2


def ring_profile(img: np.ndarray, cx: float, cy: float, radius: float) -> np.ndarray:
    """The bubble's colour at each distance from the centre, with the label left out."""
    h, w, _ = img.shape
    yy, xx = np.mgrid[:h, :w]
    ring = np.hypot(yy - cy, xx - cx).round().astype(int)
    n = int(radius) + 1
    profile = np.zeros((n, 4), np.float32)
    for r in range(n):
        px = img[ring == r]
        if len(px) == 0:
            continue
        calm = px[px[:, 3] <= np.percentile(px[:, 3], 35)]
        profile[r] = np.median(calm, axis=0)
    # Near the centre the label covers most of each ring; the tint there is flat.
    flat = int(radius * 0.8)
    profile[:flat] = profile[flat]
    kernel = np.exp(-0.5 * (np.arange(-4, 5) / 2.0) ** 2)
    kernel /= kernel.sum()
    padded = np.pad(profile, ((4, 4), (0, 0)), mode="edge")
    return np.stack([np.convolve(padded[:, c], kernel, mode="valid") for c in range(4)], axis=1)


def _ink(img: np.ndarray, profile: np.ndarray, cx: float, cy: float) -> np.ndarray:
    """1 where a pixel is part of the label (letters, their dark edge and shadow), else 0.

    A pixel belongs to the label when it differs from the bare bubble at its
    distance from the centre by more than the bubble's own grain. The mask is
    hard on purpose: a letter is then moved with every pixel that makes it up,
    shadow tail included, and put back exactly as it was drawn.
    """
    h, w, _ = img.shape
    yy, xx = np.mgrid[:h, :w]
    dist = np.hypot(yy - cy, xx - cx)
    ring = np.clip(dist.round().astype(int), 0, len(profile) - 1)
    diff = np.abs(img - profile[ring]).max(axis=2)
    mask = diff > 6
    grown = mask.copy()
    for dy, dx in ((1, 0), (-1, 0), (0, 1), (0, -1)):
        grown |= np.roll(np.roll(mask, dy, axis=0), dx, axis=1)
    # The rim's reflection is not part of any letter.
    return (grown & (dist < len(profile) - 7)).astype(np.float32)


def _fill_components(img: np.ndarray) -> np.ndarray:
    """Label each letter's bright fill (8-connected)."""
    lum = img[..., :3].mean(axis=2)
    fill = (img[..., 3] > 240) & (lum > 120)
    h, w = fill.shape
    labels = np.zeros((h, w), int)
    k = 0
    for y in range(h):
        for x in range(w):
            if fill[y, x] and not labels[y, x]:
                k += 1
                stack = [(y, x)]
                labels[y, x] = k
                while stack:
                    py, px = stack.pop()
                    for dy in (-1, 0, 1):
                        for dx in (-1, 0, 1):
                            qy, qx = py + dy, px + dx
                            if 0 <= qy < h and 0 <= qx < w and fill[qy, qx] and not labels[qy, qx]:
                                labels[qy, qx] = k
                                stack.append((qy, qx))
    return labels


def _grow(labels: np.ndarray, steps: int) -> np.ndarray:
    """Spread each label outwards so it owns its letter's dark edge and shadow."""
    out = labels.copy()
    for _ in range(steps):
        grown = out.copy()
        for dy, dx in ((1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (-1, -1), (1, -1), (-1, 1)):
            shifted = np.roll(np.roll(out, dy, axis=0), dx, axis=1)
            take = (grown == 0) & (shifted > 0)
            grown[take] = shifted[take]
        out = grown
    return out


class Source:
    """One bubble image, with its letters separated."""

    def __init__(self, png: bytes, normal_png: bytes):
        # The normal and highlighted images have the same layout, but in the
        # highlighted one the glint joins neighbouring letters, so the letters are
        # found in the normal image and the pixels taken from the one asked for.
        normal = _rgba(normal_png)
        self.img = _rgba(png)
        cx, cy, r = bubble_geometry(normal)
        self.profile = ring_profile(self.img, cx, cy, r)
        self.ink = _ink(self.img, self.profile, cx, cy)
        self.fill = _fill_components(normal)
        self.owner = _grow(self.fill, 4)

    def letter_at(self, x: int, y: int) -> int:
        """The fill component nearest to (x, y)."""
        ys, xs = np.nonzero(self.fill)
        i = np.argmin((xs - x) ** 2 + (ys - y) ** 2)
        return int(self.fill[ys[i], xs[i]])

    def cut(self, ids: list[int]) -> tuple[np.ndarray, np.ndarray]:
        """(pixels, weight) of the given letters, cropped to them."""
        mask = np.isin(self.owner, ids)
        weight = self.ink * mask
        ys, xs = np.nonzero(weight > 0.02)
        y0, y1, x0, x1 = ys.min(), ys.max() + 1, xs.min(), xs.max() + 1
        return self.img[y0:y1, x0:x1].copy(), weight[y0:y1, x0:x1].copy(), (x0, y0)


class Glyph:
    """A cut-out letter: pixels, how much of each is letter, where its fill and baseline are."""

    def __init__(self, pixels, weight, origin, fill_x0, fill_x1, baseline):
        self.pixels, self.weight = pixels, weight
        self.ox, self.oy = origin
        self.fill_x0, self.fill_x1 = fill_x0, fill_x1
        self.baseline = baseline


def _glyph(src: Source, ids: list[int], baseline: int) -> Glyph:
    pixels, weight, origin = src.cut(ids)
    xs = np.nonzero(np.isin(src.fill, ids))[1]
    return Glyph(pixels, weight, origin, xs.min(), xs.max(), baseline)


def _h_parts(src: Source, h_id: int) -> tuple[Glyph, Glyph]:
    """Make an l and an n out of the h of "High"."""
    pixels, weight, (ox, oy) = src.cut([h_id])
    fill = src.fill[oy : oy + pixels.shape[0], ox : ox + pixels.shape[1]] == h_id
    # Below "High" lies "Scores"; keep only the h's own edge and shadow (3 rows under it).
    weight[np.nonzero(fill.any(axis=1))[0].max() + 4 :] = 0
    top = np.nonzero(fill.any(axis=1))[0][0]
    stem_cols = np.nonzero(fill[top : top + 3].any(axis=0))[0]
    stem_r = stem_cols.max()
    arch = fill[:, stem_r + 2 :]
    arch_top = np.nonzero(arch.any(axis=1))[0][0]
    fx0, fx1 = np.nonzero(fill.any(axis=0))[0][[0, -1]]
    height, width = weight.shape

    # l: the left stem. Above the shoulder take everything left of the arch; from the
    # shoulder down take only up to the stem's right edge, and give that edge the
    # stem's own dark outline, copied from below the shoulder.
    lw = weight.copy()
    shoulder_end = arch_top + 7
    lw[:, stem_r + 3 :] = 0
    lw[arch_top - 1 : shoulder_end, stem_r + 1 :] = 0
    bottom_serif = height - 6
    lw[bottom_serif:, stem_r + 3 :] = 0
    edge_row = shoulder_end + 2
    lp = pixels.copy()
    for col in (stem_r + 1, stem_r + 2):
        lp[arch_top - 1 : shoulder_end, col] = pixels[edge_row, col]
        lw[arch_top - 1 : shoulder_end, col] = weight[edge_row, col]
    # Space the l by its stem, not by the top serif that reaches out to the left.
    stem_l = np.nonzero(fill[top + 4 : arch_top + 8].any(axis=0))[0].min()
    l_glyph = Glyph(lp, lw, (ox, oy), ox + stem_l, ox + stem_r, BASE_HIGH)

    # n: drop the ascender and put the stem's top (serif and outline) back at letter height.
    drop = arch_top - top
    np_ = pixels.copy()
    nw = weight.copy()
    cap = slice(0, top + 3)
    cols = slice(0, stem_r + 2)
    np_[:, cols] = 0
    nw[:, cols] = 0
    np_[drop : top + 3 + drop, cols] = pixels[cap, cols]
    nw[drop : top + 3 + drop, cols] = weight[cap, cols]
    np_[top + 3 + drop :, cols] = pixels[top + 3 + drop :, cols]
    nw[top + 3 + drop :, cols] = weight[top + 3 + drop :, cols]
    n_glyph = Glyph(np_[drop:], nw[drop:], (ox, oy + drop), ox + fx0, ox + fx1, BASE_HIGH)
    return l_glyph, n_glyph


def letters(archive, state: str) -> dict[str, Glyph]:
    """Every letter we can take from the Game Options and High Scores bubbles.

    Keys are the letter, with the source word where one letter has two sources
    ("i:High", "i:Options").
    """
    # None of the letters used sat under a glint, so they are cut as drawn.
    options = Source(archive.get(OPTIONS.format(state)), archive.get(OPTIONS.format("normal")))
    high = Source(archive.get(HIGH_SCORES.format(state)), archive.get(HIGH_SCORES.format("normal")))

    def one(src, x, y, base):
        return _glyph(src, [src.letter_at(x, y)], base)

    def with_dot(src, x, y, base, dot_box):
        stem = src.letter_at(x, y)
        y0, y1, x0, x1 = dot_box
        dots = [k for k in np.unique(src.fill[y0:y1, x0:x1]) if k and k != stem]
        return _glyph(src, [stem] + dots, base)

    lib = {
        "G": one(options, 31, 40, BASE_GAME),
        "a": one(options, 41, 42, BASE_GAME),
        "m": one(options, 55, 40, BASE_GAME),
        "e": one(options, 68, 40, BASE_GAME),
        "O": one(options, 22, 64, BASE_OPTIONS),
        "p": one(options, 34, 66, BASE_OPTIONS),
        "t": one(options, 43, 64, BASE_OPTIONS),
        "i:Options": with_dot(options, 49, 66, BASE_OPTIONS, (50, 57, 46, 53)),
        "o": one(options, 57, 66, BASE_OPTIONS),
        "n:Options": one(options, 68, 66, BASE_OPTIONS),
        "s": one(options, 77, 65, BASE_OPTIONS),
        "i:High": with_dot(high, 46, 40, BASE_HIGH, (24, 30, 45, 50)),
    }
    lib["l"], lib["n"] = _h_parts(high, high.letter_at(64, 35))
    return lib


def word(lib: dict[str, Glyph], spelling: list[str]) -> list[Glyph]:
    return [lib[k] for k in spelling]


ONLINE = ["O", "n", "l", "i:Options", "n", "e"]


def _compose(base: np.ndarray, glyphs: list[Glyph], centre_x: float, baseline: int, gaps=None) -> np.ndarray:
    widths = [g.fill_x1 - g.fill_x0 + 1 for g in glyphs]
    gaps = list(gaps) if gaps is not None else [GAP] * (len(glyphs) - 1)
    total = sum(widths) + sum(gaps)
    pen = round(centre_x - total / 2)
    out = base.copy()
    for g, w in zip(glyphs, widths):
        dx = pen - g.fill_x0
        dy = baseline - g.baseline
        x0, y0 = g.ox + dx, g.oy + dy
        h, wd = g.weight.shape
        region = out[y0 : y0 + h, x0 : x0 + wd]
        wgt = g.weight[..., None]
        region[:] = g.pixels * wgt + region * (1 - wgt)
        pen += w + (gaps.pop(0) if gaps else 0)
    return out


def _inpaint(img: np.ndarray, hole: np.ndarray, start: np.ndarray, rounds: int = 400) -> np.ndarray:
    """Fill the hole by spreading the colours around it inwards (no seam at its edge)."""
    out = img.copy()
    out[hole] = start[hole]
    for _ in range(rounds):
        avg = (
            np.roll(out, 1, axis=0) + np.roll(out, -1, axis=0) + np.roll(out, 1, axis=1) + np.roll(out, -1, axis=1)
        ) / 4
        out[hole] = avg[hole]
    return out


class Bubble:
    """The Game Options bubble with its label taken out.

    Every pixel the label did not touch is kept exactly as the game has it, the
    glint included. The pixels the label covered are filled by spreading the
    colours around them inwards, so the bubble's shading and the glint carry on
    across the hole without a seam. The new label is set above the glint, as it
    never has to lie over a letter.
    """

    def __init__(self, archive, state: str, path: str = OPTIONS):
        self.src = Source(archive.get(path.format(state)), archive.get(path.format("normal")))
        img = self.src.img
        h, w, _ = img.shape
        cx, cy, r = bubble_geometry(_rgba(archive.get(path.format("normal"))))
        self.cx, self.cy, self.r = cx, cy, r
        yy, xx = np.mgrid[:h, :w]
        ring = np.clip(np.hypot(yy - cy, xx - cx).round().astype(int), 0, len(self.src.profile) - 1)
        label = (self.src.ink * (self.src.owner > 0)) > 0.5
        self.empty = _inpaint(img, label, self.src.profile[ring])

    @staticmethod
    def finish(labelled: np.ndarray) -> bytes:
        buf = io.BytesIO()
        Image.fromarray(labelled.clip(0, 255).round().astype(np.uint8)).save(buf, "PNG")
        return buf.getvalue()


def make(archive) -> tuple[bytes, bytes]:
    """Return (normal, highlighted) PNG bytes for the Online bubble."""
    out = []
    for state in ("normal", "high"):
        b = Bubble(archive, state)
        # One line, centred where the two-line labels are centred.
        labelled = _compose(b.empty, word(letters(archive, state), ONLINE), b.cx - 2, round(b.cy + 7))
        out.append(b.finish(labelled))
    return out[0], out[1]
