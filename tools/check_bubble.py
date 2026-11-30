"""Check the bubble tools against the game's own art.

Takes the Game Options bubble apart the way bubble.py does (letters cut out,
label painted out), sets "Game" and "Options" back with the artist's spacing,
and compares the result with the game's file pixel by pixel. Any change to
bubble.py that breaks how letters are cut or put back shows up here.

Usage: python tools/check_bubble.py [game folder]
"""

from __future__ import annotations

import os
import sys

import numpy as np

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import bubble  # noqa: E402
import saf  # noqa: E402

# Gaps between the letters' fill in the game's own label.
GAME = (["G", "a", "m", "e"], (26 + 72) / 2, bubble.BASE_GAME, [1, 3, 2])
OPTIONS = (["O", "p", "t", "i:Options", "o", "n:Options", "s"], (18 + 80) / 2, bubble.BASE_OPTIONS, [2, 3, 3, 3, 2, 1])


def on_sea(img: np.ndarray) -> np.ndarray:
    """The image as seen on the menu, over the sea colour."""
    a = img[..., 3:4] / 255
    return img[..., :3] * a + np.array([30, 70, 160]) * (1 - a)


def main(folder: str) -> int:
    archive_path = os.path.join(folder, "FFArchive.saf.orig")
    if not os.path.exists(archive_path):
        archive_path = os.path.join(folder, "FFArchive.saf")
    archive = saf.Archive.load(archive_path)
    worst = 0
    for state in ("normal", "high"):
        original = bubble._rgba(archive.get(bubble.OPTIONS.format(state)))
        b = bubble.Bubble(archive, state)
        lib = bubble.letters(archive, state)
        out = b.empty
        for spelling, centre, base, gaps in (GAME, OPTIONS):
            out = bubble._compose(out, bubble.word(lib, spelling), centre, base, gaps)
        rebuilt = bubble._rgba(b.finish(out))
        diff = np.abs(on_sea(rebuilt) - on_sea(original)).max(axis=2)
        off = int((diff > 2).sum())
        worst = max(worst, off)
        print(f"{state}: {off} of {diff.size} pixels differ by more than 2 (largest {diff.max():.1f})")
    return 0 if worst == 0 else 1


if __name__ == "__main__":
    here = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
    sys.exit(main(sys.argv[1] if len(sys.argv) > 1 else here))
