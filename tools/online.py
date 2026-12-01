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

SCREEN_XML = """<screen name="OnlineScreen">
	<group name="popUp" x="92" y="50">
		<image name="background" file="resources\\menus\\popupBG.jpg" />
		<text string="Play Online" font="resources/menus/menuFont.xml" xAlign="center" yAlign="top" x="228" y="3" />
		<text string="Play with a friend on your network, or over a VPN." font="resources/menus/infoText14.xml" xAlign="center" yAlign="top" x="228" y="44" />

		<group x="88" y="62">
			<imageButton upImg="resources\\menus\\genericButtonNormal.png" overImg="resources\\menus\\genericButtonHigh.png" x="70" y="15" action="onlineHost" overSound="resources/sounds/mouseOver.wav" activeSound="resources/sounds/mouseDown.wav" />
			<text string="Create" font="resources/HUD/buttonFont.xml" xAlign="center" yAlign="top" x="140" y="30" />
		</group>

		<group x="88" y="132">
			<imageButton upImg="resources\\menus\\genericButtonNormal.png" overImg="resources\\menus\\genericButtonHigh.png" x="70" y="15" action="onlineJoin" overSound="resources/sounds/mouseOver.wav" activeSound="resources/sounds/mouseDown.wav" />
			<text string="Connect" font="resources/HUD/buttonFont.xml" xAlign="center" yAlign="top" x="140" y="30" />
		</group>

		<group x="40" y="314">
			<imageButton upImg="resources\\menus\\smallgenericButtonNormal.png" overImg="resources\\menus\\smallgenericButtonHigh.png" x="50" y="18" action="onlineLeave" overSound="resources/sounds/mouseOver.wav" activeSound="resources/sounds/mouseDown.wav" />
			<text string="End" font="resources/hud/buttonFont.xml" xAlign="center" x="99" y="24" />
		</group>

		<group x="220" y="314">
			<imageButton upImg="resources\\menus\\smallgenericButtonNormal.png" overImg="resources\\menus\\smallgenericButtonHigh.png" x="50" y="18" action="onlineBack" overSound="resources/sounds/mouseOver.wav" activeSound="resources/sounds/mouseDown.wav" />
			<text string="Back" font="resources/hud/buttonFont.xml" xAlign="center" x="99" y="24" />
		</group>
	</group>
</screen>
"""


def add_screen(archive) -> None:
    archive.put(ONLINE_SCREEN, SCREEN_XML.replace("\n", "\r\n").encode("latin-1"))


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
