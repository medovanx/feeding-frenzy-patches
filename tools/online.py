"""Online play: load ffmod.dll at start-up, and the Online screen.

FeedingFrenzy.exe gets a few bytes of code in the unused space at the end of its
code section: they load ffmod.dll and then jump to the game's own entry point.
The DLL does the rest (see mod/src/dllmain.cpp).
"""

from __future__ import annotations

import os
import shutil
import struct

# Unused space at the end of .text (the section's data is 0x9d000 bytes, its code 0x9ca6e).
STUB_RVA = 0x9DA70
STUB_FILE = 0x9DA70
OLD_ENTRY_RVA = 0x63289
LOADLIBRARYA_IAT = 0x49E0A4
IMAGE_BASE = 0x400000
DLL_NAME = b"ffmod.dll\0"

ONLINE_SCREEN = "config/onlinescreen.xml"

# Where things sit inside the pop-up (457 x 394; the screens place it at 92, 50 and the
# widescreen patch moves it right by 107). mod/src/dllmain.cpp draws the room list and
# the players over these, so it uses the same numbers.
ROW_X, ROW_Y, ROW_W, ROW_H, ROW_STEP, ROWS = 38, 78, 380, 40, 44, 5
ROW_NORMAL = "resources/menus/onlineRowNormal.png"
ROW_HIGH = "resources/menus/onlineRowHigh.png"

# The Online screen's name box and fish colours (the DLL draws the name, the caret and
# the chosen colour's ring). Colour 0 is the fish as the game draws it; the others tint
# it. COLORS must match kColors in mod/src/dllmain.cpp.
NAME_X, NAME_Y, NAME_W, NAME_H = 128, 216, 270, 36
NAME_NORMAL = "resources/menus/onlineNameNormal.png"
NAME_HIGH = "resources/menus/onlineNameHigh.png"
SWATCH, SWATCH_STEP, SWATCH_Y = 34, 40, 262
COLORS = [None, (235, 64, 52), (255, 150, 40), (250, 222, 60), (90, 210, 80),
          (40, 205, 200), (60, 125, 255), (165, 95, 240), (255, 110, 190)]
SWATCH_X = (457 - (len(COLORS) * SWATCH_STEP - (SWATCH_STEP - SWATCH))) // 2


def swatch_files(i: int) -> tuple[str, str]:
    return f"resources/menus/onlineColor{i}Normal.png", f"resources/menus/onlineColor{i}High.png"

BUTTON = ('<imageButton upImg="resources\\menus\\{img}Normal.png" overImg="resources\\menus\\{img}High.png" '
          'x="{x}" y="{y}" action="{action}" overSound="resources/sounds/mouseOver.wav" '
          'activeSound="resources/sounds/mouseDown.wav" />')


def _big(y: int, label: str, action: str) -> str:
    return (f'\t\t<group x="88" y="{y}">\n\t\t\t' + BUTTON.format(img="genericButton", x=70, y=15, action=action)
            + f'\n\t\t\t<text string="{label}" font="resources/HUD/buttonFont.xml" xAlign="center" yAlign="top" x="140" y="30" />\n\t\t</group>\n')


def _small(cx: int, y: int, label: str, action: str) -> str:
    # A small button (98 x 41) centred on cx, its label as the game places them.
    return ('\t\t' + BUTTON.format(img="smallgenericButton", x=cx - 49, y=y, action=action)
            + f'\n\t\t<text string="{label}" font="resources/hud/buttonFont.xml" xAlign="center" x="{cx}" y="{y + 6}" />\n')


def _info(x: int, y: int, text: str) -> str:
    return f'\t\t<text string="{text}" font="resources/menus/infoText14.xml" xAlign="center" yAlign="top" x="{x}" y="{y}" />\n'


def _button(img: str, x: int, y: int, action: str) -> str:
    return "\t\t" + BUTTON.format(img=img, x=x, y=y, action=action) + "\n"


def _label(right: int, y: int, text: str) -> str:
    return f'\t\t<text string="{text}" font="resources/menus/infoText14.xml" xAlign="right" yAlign="top" x="{right}" y="{y}" />\n'


def _screen(name: str, title: str, body: str) -> str:
    return (f'<screen name="{name}">\n\t<group name="popUp" x="92" y="50">\n'
            '\t\t<image name="background" file="resources\\menus\\popupBG.jpg" />\n'
            f'\t\t<text string="{title}" font="resources/menus/menuFont.xml" xAlign="center" yAlign="top" x="228" y="3" />\n'
            + body + '\t</group>\n</screen>\n')


BACK = _small(319, 332, "Back", "{back}")

SCREENS = {
    # Create a room or look for one.
    ONLINE_SCREEN: _screen("OnlineScreen", "Play Online",
        _info(228, 44, "Race up to 4 friends on your network, or over a VPN.")
        + _big(62, "Create", "onlineHost") + _big(132, "Connect", "onlineJoin")
        + _label(NAME_X - 12, NAME_Y + 9, "Name")
        + _button("onlineName", NAME_X, NAME_Y, "onlineName")
        + "".join(_button(f"onlineColor{i}", SWATCH_X + i * SWATCH_STEP, SWATCH_Y, f"onlineColor{i}") for i in range(len(COLORS)))
        + BACK.format(back="onlineBack")),
    # The rooms that answered: one row each (drawn by the DLL), click one to join it.
    "config/onlinerooms.xml": _screen("OnlineRooms", "Find a Room",
        _info(228, 44, "Click a room to join it.")
        + "".join('\t\t<imageButton upImg="{n}" overImg="{h}" x="{x}" y="{y}" action="onlineRoom{i}" '
                  'overSound="resources/sounds/mouseOver.wav" activeSound="resources/sounds/mouseDown.wav" />\n'
                  .format(n=ROW_NORMAL.replace("/", "\\"), h=ROW_HIGH.replace("/", "\\"), x=ROW_X, y=ROW_Y + i * ROW_STEP, i=i)
                  for i in range(ROWS))
        + BACK.format(back="onlineLeave")),
    # The host's room: who is in it, and the two races to start.
    "config/onlinelobbyhost.xml": _screen("OnlineLobbyHost", "Room",
        _info(124, 238, "New Game") + _info(332, 238, "Time Attack")
        + _small(124, 258, "Go", "onlineGoNew") + _small(332, 258, "Go", "onlineGoTime")
        + BACK.format(back="onlineLeave")),
    # The same, when the host has a saved race: it can carry on from it.
    "config/onlinelobbyhostsaved.xml": _screen("OnlineLobbyHostSaved", "Room",
        _info(84, 238, "New Game") + _info(228, 238, "Saved Race") + _info(372, 238, "Time Attack")
        + _small(84, 258, "Go", "onlineGoNew") + _small(228, 258, "Go", "onlineGoSaved")
        + _small(372, 258, "Go", "onlineGoTime")
        + BACK.format(back="onlineLeave")),
    # A player's view of the room before they are ready, and after.
    "config/onlinelobbyguest.xml": _screen("OnlineLobbyGuest", "Room",
        _small(139, 332, "Ok", "onlineReady") + BACK.format(back="onlineLeave")),
    "config/onlinelobbyready.xml": _screen("OnlineLobbyReady", "Room", BACK.format(back="onlineLeave")),
}


def _rows() -> tuple[bytes, bytes]:
    """The room rows' backgrounds: almost invisible, and a soft light bar under the mouse."""
    import io

    from PIL import Image, ImageDraw

    def bar(fill: tuple, outline: tuple | None) -> bytes:
        im = Image.new("RGBA", (ROW_W, ROW_H), (0, 0, 0, 0))
        ImageDraw.Draw(im).rounded_rectangle((0, 0, ROW_W - 1, ROW_H - 1), radius=12, fill=fill, outline=outline, width=2)
        out = io.BytesIO()
        im.save(out, "PNG")
        return out.getvalue()

    return bar((255, 255, 255, 10), (255, 255, 255, 40)), bar((255, 255, 255, 60), (255, 255, 255, 150))


def _png(im) -> bytes:
    import io

    out = io.BytesIO()
    im.save(out, "PNG")
    return out.getvalue()


def _name_box() -> tuple[bytes, bytes]:
    """The name box: a dark rounded field, lit under the mouse."""
    from PIL import Image, ImageDraw

    def box(outline: tuple) -> bytes:
        im = Image.new("RGBA", (NAME_W, NAME_H), (0, 0, 0, 0))
        ImageDraw.Draw(im).rounded_rectangle((0, 0, NAME_W - 1, NAME_H - 1), radius=10, fill=(0, 20, 60, 110), outline=outline, width=2)
        return _png(im)

    return box((255, 255, 255, 110)), box((255, 255, 255, 220))


def _swatches() -> list[tuple[bytes, bytes]]:
    """A round, lit bead per colour; colour 0 (the fish as drawn) is split gold and orange."""
    from PIL import Image, ImageChops, ImageDraw, ImageFilter

    big = SWATCH * 4   # drawn large, then scaled down for smooth edges
    out = []
    for c in COLORS:
        def bead(lit: bool) -> bytes:
            im = Image.new("RGBA", (big, big), (0, 0, 0, 0))
            d = ImageDraw.Draw(im)
            pad = 10
            if c is None:
                d.pieslice((pad, pad, big - pad, big - pad), 135, 315, fill=(255, 200, 60, 255))
                d.pieslice((pad, pad, big - pad, big - pad), 315, 135, fill=(240, 110, 40, 255))
            else:
                d.ellipse((pad, pad, big - pad, big - pad), fill=c + (255,))
            # A soft highlight at the top left, as on the game's bubbles.
            shine = Image.new("L", (big, big), 0)
            ImageDraw.Draw(shine).ellipse((big * 0.22, big * 0.16, big * 0.55, big * 0.42), fill=150 if lit else 110)
            shine = shine.filter(ImageFilter.GaussianBlur(big * 0.05))
            white = Image.new("RGBA", (big, big), (255, 255, 255, 0))
            white.putalpha(ImageChops.multiply(shine, im.getchannel("A")))
            im = Image.alpha_composite(im, white)
            ImageDraw.Draw(im).ellipse((pad, pad, big - pad, big - pad), outline=(255, 255, 255, 235 if lit else 150), width=8 if lit else 6)
            return _png(im.resize((SWATCH, SWATCH), Image.LANCZOS))
        out.append((bead(False), bead(True)))
    return out


def add_screen(archive) -> None:
    for name, xml in SCREENS.items():
        archive.put(name, xml.replace("\n", "\r\n").encode("latin-1"))
    normal, high = _rows()
    archive.put(ROW_NORMAL.lower(), normal)
    archive.put(ROW_HIGH.lower(), high)
    normal, high = _name_box()
    archive.put(NAME_NORMAL.lower(), normal)
    archive.put(NAME_HIGH.lower(), high)
    for i, (normal, high) in enumerate(_swatches()):
        n, h = swatch_files(i)
        archive.put(n.lower(), normal)
        archive.put(h.lower(), high)


def add_loader(exe: bytes) -> bytes:
    """Make the exe load ffmod.dll before it starts."""
    out = bytearray(exe)
    pe = struct.unpack_from("<I", out, 0x3C)[0]
    opt = pe + 24
    entry = struct.unpack_from("<I", out, opt + 16)[0]
    if entry != OLD_ENTRY_RVA:
        raise SystemExit("FeedingFrenzy.exe is not the version this patch expects (entry point)")
    if any(out[STUB_FILE : STUB_FILE + 32]):
        raise SystemExit("FeedingFrenzy.exe is not the version this patch expects (no room for the loader)")

    stub_va = IMAGE_BASE + STUB_RVA
    code_len = 5 + 6 + 5
    name_va = stub_va + code_len
    jmp_from = stub_va + 5 + 6 + 5
    code = (
        b"\x68" + struct.pack("<I", name_va)                     # push "ffmod.dll"
        + b"\xFF\x15" + struct.pack("<I", LOADLIBRARYA_IAT)      # call [LoadLibraryA]
        + b"\xE9" + struct.pack("<i", IMAGE_BASE + OLD_ENTRY_RVA - jmp_from)  # jmp game entry
    )
    blob = code + DLL_NAME
    out[STUB_FILE : STUB_FILE + len(blob)] = blob
    struct.pack_into("<I", out, opt + 16, STUB_RVA)

    # Let the loader map the bytes past the old end of the code.
    sections = opt + struct.unpack_from("<H", out, pe + 20)[0]
    vsize_off = sections + 8  # .text is the first section
    vsize = struct.unpack_from("<I", out, vsize_off)[0]
    need = STUB_RVA - 0x1000 + len(blob)
    if vsize < need:
        struct.pack_into("<I", out, vsize_off, need)
    return bytes(out)


def install_dll(repo: str, folder: str) -> str | None:
    """Copy ffmod.dll next to the game: a fresh build if there is one, else the one in bin/."""
    for src in (os.path.join(repo, "mod", "build", "ffmod.dll"), os.path.join(repo, "bin", "ffmod.dll")):
        if os.path.exists(src):
            dst = os.path.join(folder, "ffmod.dll")
            try:
                shutil.copyfile(src, dst)
            except PermissionError:
                raise SystemExit("ffmod.dll is in use: close Feeding Frenzy and run this again")
            return src
    return None
