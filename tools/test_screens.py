"""Look at the widescreen patch on every kind of stage.

Usage: python tools/test_screens.py [game folder]   (run tools/patch.py first)

For each backdrop the game has, makes a windowed copy of the patched game in
%TEMP%\\ffmod-screens whose first stage is a stage with that backdrop (only the copy's
archive is changed), starts it with FFMOD_AUTO=tour, and saves screenshots of the
stage start screen, the stage being played and the pause screen. One run also starts
Time Attack. It checks that the stage fills the screen: no black columns at the sides.
"""

from __future__ import annotations

import os
import re
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import saf  # noqa: E402
import test_online as t  # noqa: E402

STAGES = [
    ("Barracuda", "tour"),          # BigRidge, 1280 x 960
    ("MeltingPot", "tour"),         # DeepSea
    ("DuckAndCover", "tour"),       # LostCity
    ("Boom", "tour"),               # PotteryCave
    ("BubbleBubble", "tour"),       # StarFish
    ("SmallFishSmallPond", "timetour"),  # SunkenTreasure, Time Attack
]


def first_stage(archive_path: str, path: str) -> None:
    a = saf.Archive.load(archive_path)
    name = "config/stages/stagemanifest.xml"
    text = a.get(name).decode("latin-1")
    text = re.sub(r'(path=")SmallFishSmallPond(")', lambda m: m.group(1) + path + m.group(2), text, count=1)
    a.put(name, text.encode("latin-1"))
    a.save(archive_path)


def black_sides(png: str) -> bool:
    from PIL import Image

    im = Image.open(png).convert("L")
    w, h = im.size
    # Black bars are pure black; a dark backdrop (DeepSea) is not. Look at each side.
    for x in (2, w - 3):
        band = [im.getpixel((x, y)) for y in range(h // 4, h - 60, 8)]
        if sum(1 for v in band if v <= 1) > len(band) * 0.9:
            return True
    return False


def main(folder: str) -> int:
    base = os.path.join(os.environ.get("TEMP", "."), "ffmod-screens")
    t.close_leftovers(base)
    bad = []
    for path, mode in STAGES:
        d = os.path.join(base, path)
        t.make_copy(folder, d, 0, 40)
        first_stage(os.path.join(d, "FFArchive.saf"), path)
        p = t.start(d, mode, "Tour")
        log = lambda: t.read_log(d)
        try:
            ok = t.wait_for(lambda: "tour: stage start screen" in log(), 30)
            time.sleep(3)
            t.screenshot(p.pid, os.path.join(base, f"{path}-1-start.png"))
            ok = ok and t.wait_for(lambda: "tour: playing" in log(), 30)
            shot = os.path.join(base, f"{path}-2-playing.png")
            t.screenshot(p.pid, shot)
            ok = ok and t.wait_for(lambda: "tour: paused" in log(), 15)
            time.sleep(2)
            t.screenshot(p.pid, os.path.join(base, f"{path}-3-paused.png"))
            fills = ok and not black_sides(shot)
            print(("PASS " if fills else "FAIL ") + f"{path} ({mode}) fills the screen", flush=True)
            if not fills:
                bad.append(path)
        finally:
            p.kill()
            time.sleep(1)
    print("screenshots in", base)
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main(t.game_dir(sys.argv[1:])))
