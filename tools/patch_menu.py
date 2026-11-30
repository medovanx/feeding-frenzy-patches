"""Add the Online bubble to Feeding Frenzy's main menu.

Usage: python tools/patch_menu.py [game folder]   (default: the folder above Patches)
       python tools/patch_menu.py --restore [game folder]

The first run copies FFArchive.saf to FFArchive.saf.orig. Every run builds the
patched archive from that untouched copy, so running it again is safe.
"""

from __future__ import annotations

import os
import shutil
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import bubble  # noqa: E402
import saf  # noqa: E402

LABEL = ["Online"]
ACTION = "online"
# Menu coordinates are the game's 640 x 480 screen; the bubble's centre goes here.
POSITION = (125, 268)

NORMAL_PNG = "resources/menus/mainOnlineNormal.png"
HIGH_PNG = "resources/menus/mainOnlineHigh.png"
MAIN_MENU = "config/mainmenu.xml"

BUTTON = f"""
		<imageButton name="onlineBtnImg"
					upImg="{NORMAL_PNG.replace('/', chr(92))}"
					overImg="{HIGH_PNG.replace('/', chr(92))}"
					pivot="center"
					x="{POSITION[0]}" y="{POSITION[1]}" action="{ACTION}"
					overSound="resources/sounds/mouseOver.wav"
					activeSound="resources/sounds/mouseDown.wav"
		/>
"""


def game_dir(args: list[str]) -> str:
    if args:
        return args[0]
    return os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))


def patch(folder: str) -> None:
    live = os.path.join(folder, "FFArchive.saf")
    orig = live + ".orig"
    if not os.path.exists(orig):
        shutil.copyfile(live, orig)
        print(f"Backed up the original archive to {orig}")

    archive = saf.Archive.load(orig)
    normal, high = bubble.make(archive, LABEL)
    archive.put(NORMAL_PNG, normal)
    archive.put(HIGH_PNG, high)

    menu = archive.get(MAIN_MENU).decode("latin-1")
    anchor = '\t</group>\n\t\n\t<group name="newGameHelper">'
    anchor = anchor.replace("\n", "\r\n") if "\r\n" in menu else anchor
    if anchor not in menu:
        raise SystemExit("mainmenu.xml is not the version this patch expects")
    button = BUTTON.replace("\n", "\r\n") if "\r\n" in menu else BUTTON
    menu = menu.replace(anchor, button + anchor, 1)
    archive.put(MAIN_MENU, menu.encode("latin-1"))

    tmp = live + ".tmp"
    archive.save(tmp)
    try:
        os.replace(tmp, live)
    except PermissionError:
        os.remove(tmp)
        raise SystemExit("FFArchive.saf is in use: close Feeding Frenzy and run this again")
    print("Online bubble added to the main menu")


def restore(folder: str) -> None:
    live = os.path.join(folder, "FFArchive.saf")
    orig = live + ".orig"
    if not os.path.exists(orig):
        raise SystemExit("No backup found; the archive was never patched")
    shutil.copyfile(orig, live)
    print("Original archive restored")


if __name__ == "__main__":
    argv = sys.argv[1:]
    if argv and argv[0] == "--restore":
        restore(game_dir(argv[1:]))
    else:
        patch(game_dir(argv))
