"""Play both sides of an online game on this PC and check that it works.

Usage: python tools/test_online.py [game folder]   (run tools/patch.py first)

Makes two windowed copies of the patched game in %TEMP%\\ffmod-test (host and guest),
starts both with FFMOD_AUTO set so they drive their own menus, and checks, from their
logs and screenshots of their windows, that:

  1. both load ffmod.dll and hook the game
  2. the guest finds the host on the network and they connect
  3. the host starts a new game and the guest's game follows
  4. both enter the stage
  5. each draws the other player's fish and shows their score
  6. the guest sees the host's fish move when the host swims around (the mouse is moved)
  7. the host notices when the guest closes their game
  8. the host's game then closes cleanly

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
    log = os.path.join(dst, "ffmod.log")
    if os.path.exists(log):
        os.remove(log)


def start(folder: str, role: str, name: str) -> subprocess.Popen:
    env = dict(os.environ, FFMOD_AUTO=role, FFMOD_NAME=name)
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


def main(folder: str) -> int:
    base = os.path.join(os.environ.get("TEMP", "."), "ffmod-test")
    close_leftovers(base)
    host_dir, guest_dir = os.path.join(base, "host"), os.path.join(base, "guest")
    for d, x in ((host_dir, 0), (guest_dir, 870)):
        make_copy(folder, d, x, 40)

    host = start(host_dir, "host", "Host")
    time.sleep(3)
    guest = start(guest_dir, "join", "Guest")
    results = []

    def check(name: str, ok: bool) -> None:
        results.append((name, ok))
        print(("PASS " if ok else "FAIL ") + name, flush=True)

    try:
        hl = lambda: read_log(host_dir)
        gl = lambda: read_log(guest_dir)
        check("both games load ffmod.dll and hook the game",
              wait_for(lambda: "hooks in place" in hl() and "hooks in place" in gl(), 30))
        check("the guest finds the host and they connect",
              wait_for(lambda: "Connected to Guest" in hl() and "Connected to Host" in gl(), 40))
        time.sleep(0.5)
        screenshot(host.pid, os.path.join(base, "online-host.png"))
        screenshot(guest.pid, os.path.join(base, "online-guest.png"))
        check("the host starts a new game and the guest follows",
              wait_for(lambda: "action: newGame (from the other player)" in gl(), 30))
        check("the host continues into the stage and the guest follows",
              wait_for(lambda: "stage action: stageStart (from the other player)" in gl(), 30))
        check("both stages are running",
              wait_for(lambda: "playing: " in hl() and "playing: " in gl(), 30))
        check("each game shows the other player's score",
              wait_for(lambda: "scores: mine" in hl() and "scores: mine" in gl(), 30))
        check("each game draws the other player's fish",
              wait_for(lambda: "drawing the other player's fish" in hl() and "drawing the other player's fish" in gl(), 30))
        # Swim the host's fish around with the mouse; the guest must see it move.
        import math
        hwnd = window_of(host.pid)
        pt = W.POINT(0, 0)
        user32.ClientToScreen(hwnd, ctypes.byref(pt))
        before = [l for l in gl().splitlines() if "other fish at" in l]
        t0 = time.time()
        while time.time() - t0 < 8:
            s = time.time() - t0
            user32.SetCursorPos(pt.x + 427 + int(300 * math.sin(s * 1.3)), pt.y + 280 + int(120 * math.sin(s * 2.1)))
            time.sleep(0.05)
        after = [l.split("other fish at ")[1] for l in gl().splitlines() if "other fish at" in l][len(before):]
        check("the guest sees the host's fish swim around", len(set(after)) >= 2)
        time.sleep(1)
        screenshot(host.pid, os.path.join(base, "host.png"))
        screenshot(guest.pid, os.path.join(base, "guest.png"))
        print("screenshots:", os.path.join(base, "host.png"), os.path.join(base, "guest.png"))
        guest.kill()
        check("the host notices when the guest leaves",
              wait_for(lambda: "Guest left the game" in hl(), 15))
        user32.PostMessageW(window_of(host.pid), 0x0010, 0, 0)  # WM_CLOSE: close the window
        try:
            code = host.wait(15)
        except subprocess.TimeoutExpired:
            code = None
        check("the host's game closes cleanly", code == 0)
    finally:
        if "--keep" not in sys.argv:
            for p in (host, guest):
                p.kill()
    failed = [n for n, ok in results if not ok]
    if failed:
        print("\nhost log:\n" + read_log(host_dir)[-3000:])
        print("\nguest log:\n" + read_log(guest_dir)[-3000:])
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main(game_dir([a for a in sys.argv[1:] if not a.startswith("--")])))
