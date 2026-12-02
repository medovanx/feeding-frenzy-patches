"""Make the patcher's icon (crates/ffpatch/icon.ico, and icon.png for the README): the game
folder's icon with a MOD badge.

    python bin/icon/make_icon.py "O:/Games/Feeding Frenzy 1/folderico-p14088.ico"
"""

import os
import sys

from PIL import Image, ImageDraw, ImageFont

OUT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "crates", "ffpatch", "icon.ico")

src = Image.open(sys.argv[1])
src.size = max(src.info["sizes"])
img = src.convert("RGBA").resize((256, 256), Image.LANCZOS)
d = ImageDraw.Draw(img)
x0, y0, x1, y1 = 136, 188, 252, 246
d.rounded_rectangle((x0 + 3, y0 + 4, x1 + 3, y1 + 4), radius=16, fill=(0, 0, 0, 90))
d.rounded_rectangle((x0, y0, x1, y1), radius=16, fill=(32, 160, 72, 255), outline=(255, 255, 255, 255), width=5)
font = ImageFont.truetype("arialbd.ttf", 40)
d.text(((x0 + x1) / 2 - d.textlength("MOD", font=font) / 2, (y0 + y1) / 2 - 24), "MOD", font=font, fill="white")
sizes = [256, 128, 64, 48, 32, 24, 16]
imgs = [img.resize((n, n), Image.LANCZOS) for n in sizes]
imgs[0].save(OUT, sizes=[(n, n) for n in sizes], append_images=imgs[1:])
imgs[1].save(os.path.join(os.path.dirname(OUT), "icon.png"))
print("wrote", os.path.normpath(OUT))
