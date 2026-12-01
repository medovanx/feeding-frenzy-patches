r"""Play a full online room on this PC and check that it works.

Usage: python tools/test_online.py [game folder]   (run tools/patch.py first)

Makes six windowed copies of the patched game in %TEMP%\ffmod-test, starts them with
FFMOD_AUTO set so they drive their own menus (one creates a room, the others look for
rooms and join it), and checks, from their logs and screenshots of their windows, that:

  - every player finds the room in the rooms list and joins it, and clicks Ok
  - the host sees all five players ready; a sixth player is told the room is full
  - the host starts the race and every game follows, into the stage too
  - each game draws the other four fish, each in its player's colour, and shows all five scores
  - everyone sees the host's fish move when the host swims around (the mouse is moved)
  - everyone notices when a player leaves, and when the host closes the room
  - the host's game closes cleanly

Screenshots are saved next to the copies. Exit code 0 when every check passes.
"""

from __future__ import annotations

import ctypes
import ctypes.wintypes as W
import os
import shutil
import subprocess
import sys
import time

COPY = ["FeedingFrenzy.exe", "FFArchive.saf", "GDF.dll", "ffmod.dll", "ddraw.dll", "resources", "Shaders"]
DDRAW_INI = """[ddraw]
width=854
height=480
fullscreen=false
windowed=true
maintas=true
border=true
renderer=auto
nonexclusive=false
adjmouse=true
devmode=true
posX={x}
posY={y}
savesettings=0
"""


def game_dir(args: list[str]) -> str:
    if args:
        return args[0]
    return os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))


def make_copy(src: str, dst: str, x: int, y: int) -> None:
    os.makedirs(dst, exist_ok=True)
    for name in COPY:
        s, d = os.path.join(src, name), os.path.join(dst, name)
        if not os.path.exists(s):
            continue
        if os.path.isdir(s):
            if not os.path.exists(d):
                shutil.copytree(s, d)
        else:
            shutil.copyfile(s, d)
    with open(os.path.join(dst, "ddraw.ini"), "w") as f:
        f.write(DDRAW_INI.format(x=x, y=y))
    for name in ("ffmod.log", "ffmod.ini"):   # a fresh log, and no saved race from an earlier test
        if os.path.exists(os.path.join(dst, name)):
            os.remove(os.path.join(dst, name))


def start(folder: str, role: str, name: str, players: int = 2, how: str = "onlineGoNew", color: int | None = None) -> subprocess.Popen:
    env = dict(os.environ, FFMOD_AUTO=role, FFMOD_NAME=name, FFMOD_PLAYERS=str(players), FFMOD_START=how)
    if color is not None:
        env["FFMOD_COLOR"] = str(color)
    if role == "join":
        env["FFMOD_HOST"] = ""  # find the host on the network, as a player would
    return subprocess.Popen([os.path.join(folder, "FeedingFrenzy.exe")], cwd=folder, env=env)


def read_log(folder: str) -> str:
    try:
        with open(os.path.join(folder, "ffmod.log"), encoding="latin-1") as f:
            return f.read()
    except OSError:
        return ""


user32 = ctypes.WinDLL("user32")
gdi32 = ctypes.WinDLL("gdi32")


def window_of(pid: int) -> int:
    found = []

    @ctypes.WINFUNCTYPE(W.BOOL, W.HWND, W.LPARAM)
    def cb(hwnd, _):
        p = W.DWORD()
        user32.GetWindowThreadProcessId(hwnd, ctypes.byref(p))
        if p.value == pid and user32.IsWindowVisible(hwnd):
            found.append(hwnd)
        return True

    user32.EnumWindows(cb, 0)
    return found[0] if found else 0


def screenshot(pid: int, path: str) -> bool:
    from PIL import Image

    hwnd = window_of(pid)
    if not hwnd:
        return False
    r = W.RECT()
    user32.GetClientRect(hwnd, ctypes.byref(r))
    w, h = r.right, r.bottom
    if w <= 0 or h <= 0:
        return False
    hdc = user32.GetDC(hwnd)
    mem = gdi32.CreateCompatibleDC(hdc)
    bmp = gdi32.CreateCompatibleBitmap(hdc, w, h)
    gdi32.SelectObject(mem, bmp)
    user32.PrintWindow(hwnd, mem, 3)
    buf = ctypes.create_string_buffer(w * h * 4)

    class BIH(ctypes.Structure):
        _fields_ = [("biSize", W.DWORD), ("biWidth", W.LONG), ("biHeight", W.LONG), ("biPlanes", W.WORD),
                    ("biBitCount", W.WORD), ("biCompression", W.DWORD), ("biSizeImage", W.DWORD),
                    ("biXPelsPerMeter", W.LONG), ("biYPelsPerMeter", W.LONG), ("biClrUsed", W.DWORD),
                    ("biClrImportant", W.DWORD)]

    bih = BIH(ctypes.sizeof(BIH), w, -h, 1, 32, 0, 0, 0, 0, 0, 0)
    gdi32.GetDIBits(mem, bmp, 0, h, buf, ctypes.byref(bih), 0)
    gdi32.DeleteObject(bmp)
    gdi32.DeleteDC(mem)
    user32.ReleaseDC(hwnd, hdc)
    Image.frombuffer("RGBA", (w, h), buf, "raw", "BGRA", 0, 1).convert("RGB").save(path)
    return True


def wait_for(cond, timeout: float) -> bool:
    end = time.time() + timeout
    while time.time() < end:
        if cond():
            return True
        time.sleep(0.5)
    return False


def close_leftovers(base: str) -> None:
    """Close games still running from an earlier test (only those started from base)."""
    subprocess.run(
        ["powershell", "-NoProfile", "-Command",
         f"Get-Process FeedingFrenzy -ErrorAction SilentlyContinue | Where-Object {{ $_.Path -like '{base}*' }} | Stop-Process -Force"],
        check=False,
    )
    time.sleep(1)


PLAYERS = ["Host", "Ann", "Ben", "Cat", "Dan"]   # a full room; "Eve" then finds it full
COLORS = {"Host": 6, "Ann": 1, "Ben": 0, "Cat": 4, "Dan": 8}   # fish colours (Ben keeps the fish as drawn)
COLOR_NAMES = ["As drawn", "Red", "Orange", "Yellow", "Green", "Teal", "Blue", "Purple", "Pink"]


def main(folder: str) -> int:
    base = os.path.join(os.environ.get("TEMP", "."), "ffmod-test")
    close_leftovers(base)
    names = PLAYERS + ["Eve"]
    dirs = {n: os.path.join(base, n.lower()) for n in names}
    for i, n in enumerate(names):
        make_copy(folder, dirs[n], 0 if i == 0 else 700 + 60 * i, 40 + 50 * i)
    logs = {n: (lambda d=dirs[n]: read_log(d)) for n in names}
    guests = PLAYERS[1:]

    procs = {"Host": start(dirs["Host"], "host", "Host", players=len(PLAYERS), color=COLORS["Host"])}
    time.sleep(3)
    for n in guests:
        procs[n] = start(dirs[n], "join", n, color=COLORS[n])
        time.sleep(1)
    results = []

    def check(name: str, ok: bool) -> None:
        results.append((name, ok))
        print(("PASS " if ok else "FAIL ") + name, flush=True)

    def every(cond, who, timeout: float) -> bool:
        return wait_for(lambda: all(cond(logs[n]()) for n in who), timeout)

    def shot(name: str, file: str) -> None:
        screenshot(procs[name].pid, os.path.join(base, file))

    try:
        check("all five games load ffmod.dll and hook the game",
              every(lambda l: "hooks in place" in l, PLAYERS, 40))
        check("every player finds the host's room in the rooms list",
              every(lambda l: "rooms listed: 1" in l, guests, 40))
        check("all four players join the room",
              every(lambda l: "net: In Host's room" in l, guests, 30)
              and wait_for(lambda: all(f"{n} joined the room" in logs["Host"]() for n in guests), 10))
        check("everyone clicks Ok and the host sees them all ready",
              wait_for(lambda: "auto: everyone is ready (5 players)" in logs["Host"](), 30))
        shot("Host", "lobby-host.png")
        shot("Ann", "lobby-guest.png")

        procs["Eve"] = start(dirs["Eve"], "join", "Eve")
        if wait_for(lambda: "rooms listed: 1" in logs["Eve"](), 40):
            time.sleep(0.7)
            shot("Eve", "rooms.png")
        check("a sixth player is turned away: the room is full",
              wait_for(lambda: "The room is full" in logs["Eve"](), 30))
        procs["Eve"].kill()

        check("the host starts the race and every game follows",
              every(lambda l: "action: newGame (from another player)" in l, guests, 30))
        check("the host continues into the stage and every game follows",
              every(lambda l: "stage action: stageStart (from another player)" in l, guests, 45))
        check("all five stages are running", every(lambda l: "playing: " in l, PLAYERS, 30))
        check("every player's game saves the race as the stage begins",
              every(lambda l: "saved race: mode 0, stage 0" in l, PLAYERS, 15))
        check("each game shows all five players' scores",
              every(lambda l: "scores: mine" in l and "(5 players)" in l, PLAYERS, 30))
        check("each game draws the other four players' fish",
              every(lambda l: sum(1 for x in l.splitlines() if "drawing " in x and "'s fish" in x) >= 4, PLAYERS, 30))

        def drawn_colour(log: str, other: str) -> str:
            line = next((x for x in log.splitlines() if f"drawing {other}'s fish" in x), "")
            return line.rsplit("colour ", 1)[-1].rstrip(")") if "colour " in line else ""

        check("every game draws each fish in its player's colour, and tints its own",
              all(drawn_colour(logs[n](), o) == str(COLORS[o]) for n in PLAYERS for o in PLAYERS if o != n)
              and all(("your fish: " + COLOR_NAMES[COLORS[n]] in logs[n]()) == (COLORS[n] > 0) for n in PLAYERS))

        # Swim the host's fish around with the mouse; the others must see it move.
        import math
        hwnd = window_of(procs["Host"].pid)
        user32.SetForegroundWindow(hwnd)
        pt = W.POINT(0, 0)
        user32.ClientToScreen(hwnd, ctypes.byref(pt))
        before = {n: len([l for l in logs[n]().splitlines() if "fish of Host at" in l]) for n in guests}
        t0 = time.time()
        while time.time() - t0 < 8:
            s = time.time() - t0
            user32.SetCursorPos(pt.x + 427 + int(300 * math.sin(s * 1.3)), pt.y + 280 + int(120 * math.sin(s * 2.1)))
            time.sleep(0.05)
        moved = all(len(set([l.split(" at ")[1] for l in logs[n]().splitlines() if "fish of Host at" in l][before[n]:])) >= 2
                    for n in guests)
        check("every player sees the host's fish swim around", moved)
        time.sleep(1)
        for n in ("Host", "Ann"):
            shot(n, f"race-{n.lower()}.png")

        procs["Dan"].kill()
        check("the host and the others notice when a player leaves",
              wait_for(lambda: "Dan left the room" in logs["Host"]() and "Dan left the room" in logs["Ann"](), 15))
        user32.PostMessageW(window_of(procs["Host"].pid), 0x0010, 0, 0)  # WM_CLOSE: close the window
        try:
            code = procs["Host"].wait(15)
        except subprocess.TimeoutExpired:
            code = None
        check("the host's game closes cleanly", code == 0)
        check("the players still there notice the host closed the room",
              every(lambda l: "Host closed the room" in l, ["Ann", "Ben", "Cat"], 15))
        print("screenshots in", base)
    finally:
        if "--keep" not in sys.argv:
            for p in procs.values():
                p.kill()
    failed = [n for n, ok in results if not ok]
    if failed:
        for n in names:
            print(f"\n{n} log:\n" + read_log(dirs[n])[-2500:])
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main(game_dir([a for a in sys.argv[1:] if not a.startswith("--")])))
