"""Patch Feeding Frenzy: widescreen, and online play (the Online bubble, screen and ffmod.dll).

Usage: python tools/patch.py [game folder]   (default: the folder above Patches)
       python tools/patch.py --restore [game folder]

The first run copies FFArchive.saf and FeedingFrenzy.exe to .orig backups.
Every run builds the patched files from those untouched copies, so running it
again is safe.
"""

from __future__ import annotations

import os
import shutil
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import bubble  # noqa: E402
import saf  # noqa: E402
import online  # noqa: E402
import widescreen  # noqa: E402

ACTION = "online"
# Menu coordinates are the game's 640 x 480 screen; the bubble's centre goes here.
POSITION = (125, 268)

NORMAL_PNG = "resources/menus/mainOnlineNormal.png"
HIGH_PNG = "resources/menus/mainOnlineHigh.png"
MAIN_MENU = "config/mainmenu.xml"
FILES = ("FFArchive.saf", "FeedingFrenzy.exe")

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


def add_online_bubble(archive: saf.Archive) -> None:
    normal, high = bubble.make(archive)
    archive.put(NORMAL_PNG, normal)
    archive.put(HIGH_PNG, high)
    menu = archive.get(MAIN_MENU).decode("latin-1")
    anchor = '\t</group>\n\t\n\t<group name="newGameHelper">'
    anchor = anchor.replace("\n", "\r\n") if "\r\n" in menu else anchor
    if anchor not in menu:
        raise SystemExit("mainmenu.xml is not the version this patch expects")
    button = BUTTON.replace("\n", "\r\n") if "\r\n" in menu else BUTTON
    archive.put(MAIN_MENU, menu.replace(anchor, button + anchor, 1).encode("latin-1"))


def _write(path: str, data: bytes) -> None:
    tmp = path + ".tmp"
    with open(tmp, "wb") as f:
        f.write(data)
    try:
        os.replace(tmp, path)
    except PermissionError:
        os.remove(tmp)
        raise SystemExit(f"{os.path.basename(path)} is in use: close Feeding Frenzy and run this again")


def patch(folder: str) -> None:
    for name in FILES:
        live = os.path.join(folder, name)
        if not os.path.exists(live + ".orig"):
            shutil.copyfile(live, live + ".orig")
            print(f"Backed up {name} to {name}.orig")

    archive = saf.Archive.load(os.path.join(folder, "FFArchive.saf.orig"))
    add_online_bubble(archive)
    online.add_screen(archive)
    widescreen.patch_archive(archive)
    tmp = os.path.join(folder, "FFArchive.saf.build")
    archive.save(tmp)
    with open(tmp, "rb") as f:
        built = f.read()
    os.remove(tmp)
    _write(os.path.join(folder, "FFArchive.saf"), built)

    with open(os.path.join(folder, "FeedingFrenzy.exe.orig"), "rb") as f:
        exe = online.add_loader(widescreen.patch_exe(f.read()))
    _write(os.path.join(folder, "FeedingFrenzy.exe"), exe)
    repo = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
    if not online.install_dll(repo, folder):
        print("Warning: ffmod.dll not found (build it with mod/build.bat); online play will not work")
    print("Patched: widescreen 854 x 480, online play")


def restore(folder: str) -> None:
    for name in FILES:
        live = os.path.join(folder, name)
        if os.path.exists(live + ".orig"):
            _write(live, open(live + ".orig", "rb").read())
            print(f"{name} restored")


if __name__ == "__main__":
    argv = sys.argv[1:]
    if argv and argv[0] == "--restore":
        restore(game_dir(argv[1:]))
    else:
        patch(game_dir(argv))
