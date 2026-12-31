"""Puts the frames of the test `blend_sheets` on one sheet.
blend_sheet.py out.png WIDTH_OF_A_FRAME pair,pair turn,turn [index,index] [--by-turn]"""
import sys
from pathlib import Path
import numpy as np
from PIL import Image, ImageDraw, ImageFont

RAW = Path("out/blend/raw")
args = [a for a in sys.argv[1:] if a != "--by-turn"]
out, w, pairs, turns = args[0], int(args[1]), args[2].split(","), args[3].split(",")
pick = [int(i) for i in args[4].split(",")] if len(args) > 4 else None
h, pad = w * 9 // 16, 118
font = ImageFont.truetype("segoeui.ttf", 15)
rows = [(p, t) for t in turns for p in pairs] if "--by-turn" in sys.argv else [(p, t) for p in pairs for t in turns]
sheet = None
for n, (p, t) in enumerate(rows):
    f = RAW / f"{p}-{t}.raw"
    px = np.fromfile(f, np.uint8).reshape(-1, 540, 960, 4)
    px = px[pick] if pick else px
    if sheet is None:
        sheet = Image.new("RGB", (pad + w * len(px), len(rows) * (h + 3)), (24, 24, 26))
        draw = ImageDraw.Draw(sheet)
    for i, q in enumerate(px):
        sheet.paste(Image.fromarray(q[..., 2::-1].copy()).resize((w, h), Image.BOX if 960 % w == 0 else Image.LANCZOS), (pad + i * w, n * (h + 3)))
    auto = (RAW / f"{p}.txt").read_text().split("\n")[0] == t
    draw.text((8, n * (h + 3) + 8), f"{t}\n{p}" + ("\nAuto" if auto else ""), font=font, fill="white")
sheet.save(out)
