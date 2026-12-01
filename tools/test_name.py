r"""Change the online name and fish colour on the Online screen, on this PC.

Usage: python tools/test_name.py [game folder]   (run tools/patch.py first)

Makes a windowed copy of the patched game in %TEMP%\ffmod-name, opens Online, clicks the
name box, types a new name as key presses to the game's window, presses Enter and picks a
colour. It checks that the name and colour are kept in ffmod.ini, that the typing did not
reach the game, and that a restarted game reads them back. A screenshot is saved next to
the copy. Exit code 0 when every check passes.
"""

from __future__ import annotations

import configparser
import os
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import test_online as t  # noqa: E402

NAME, PICK = "Captain Fin", 7


def main(folder: str) -> int:
    base = os.path.join(os.environ.get("TEMP", "."), "ffmod-name")
    t.close_leftovers(base)
    d = os.path.join(base, "player")
    t.make_copy(folder, d, 0, 40)
    with open(os.path.join(d, "ffmod.ini"), "w") as f:
        f.write("[online]\nname=Old Name\n")
    results = []

    def check(name: str, ok: bool) -> None:
        results.append((name, ok))
        print(("PASS " if ok else "FAIL ") + name, flush=True)

    os.environ.update(FFMOD_TYPE=NAME, FFMOD_PICK=str(PICK))
    p = t.start(d, "name", "")   # no FFMOD_NAME: the name comes from ffmod.ini
    try:
        check("the game starts with the saved name", t.wait_for(lambda: "ffmod loaded: name=Old Name color=0" in t.read_log(d), 30))
        check("typing a name and picking a colour is kept",
              t.wait_for(lambda: "auto: name and colour set" in t.read_log(d), 30)
              and f"name: {NAME}" in t.read_log(d) and f"color: {PICK} (Purple)" in t.read_log(d))
        time.sleep(1)
        t.screenshot(p.pid, os.path.join(base, "online.png"))
        ini = configparser.ConfigParser()
        ini.read(os.path.join(d, "ffmod.ini"))
        check("ffmod.ini has the new name and colour",
              ini.get("online", "name", fallback="") == NAME and ini.get("online", "color", fallback="") == str(PICK))
        check("typing the name sets off nothing else in the game",
              "action:" not in t.read_log(d).split("action: onlineName")[1].split("action: onlineColor")[0])
    finally:
        p.kill()
        p.wait()
    os.remove(os.path.join(d, "ffmod.log"))
    p = t.start(d, "none", "")
    try:
        check("a restarted game reads them back",
              t.wait_for(lambda: f"ffmod loaded: name={NAME} color={PICK}" in t.read_log(d), 30))
    finally:
        p.kill()
        p.wait()
    print("screenshot in", base)
    return 0 if all(ok for _, ok in results) else 1


if __name__ == "__main__":
    sys.exit(main(t.game_dir(sys.argv[1:])))
