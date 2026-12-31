"""Makes docs/unlock.gif and docs/social.png from frames Segue's own shaders drew. Nothing is recorded from a screen.

    set FILM=Harbour
    cargo test --profile quick --bin segue gfx::tests::film -- --ignored --exact
    python tools/readme_pictures.py        (needs Pillow, NumPy and ffmpeg)

The clock, the date and the taskbar are drawn in here, so that one can tell the lock screen from the desktop.
"""
import subprocess
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw, ImageFont

ROOT = Path(__file__).resolve().parent.parent
RAW = ROOT / "out/samples/unlock.raw"
W, H, LOCK, PER_LOOK = 960, 540, 25, 210  # as written by the test
SIZE = (640, 360)
FPS = 20  # GIFs count in hundredths of a second
FONTS = Path("C:/Windows/Fonts")

frames = np.memmap(RAW, np.uint8, "r").reshape(-1, H, W, 4)
looks = 1  # one palette of 256 colours is not enough for more


def font(name, size):
    return ImageFont.truetype(str(FONTS / name), size)


def lock_layer():
    im = Image.new("RGBA", (W, H))
    d = ImageDraw.Draw(im)
    for dy, colour in ((2, (0, 0, 0, 70)), (0, (255, 255, 255, 255))):
        d.text((W / 2, 128 + dy), "9:41", colour, font("seguisb.ttf", 104), "mm")
        d.text((W / 2, 206 + dy), "Friday, 1 January", colour, font("seguisb.ttf", 24), "mm")
    return im


def desktop_layer():
    im = Image.new("RGBA", (W, H))
    d = ImageDraw.Draw(im)
    d.rectangle((0, H - 38, W, H), (20, 20, 24, 200))
    for i in range(5):
        x = W / 2 - 78 + i * 34
        d.rounded_rectangle((x, H - 29, x + 20, H - 9), 5, (235, 235, 240, 210))
    d.text((W - 16, H - 19), "9:41", (240, 240, 245, 255), font("segoeui.ttf", 15), "rm")
    return im


def faded(layer, a):
    layer = layer.copy()
    layer.putalpha(layer.getchannel("A").point(lambda v: round(v * min(max(a, 0), 1))))
    return layer


def picture(n):
    return Image.fromarray(np.asarray(frames[n])[:, :, 2::-1]).convert("RGBA")


def film():
    clock, bar = lock_layer(), desktop_layer()
    for look in range(looks):
        for i in range(0, PER_LOOK, 60 // FPS):
            im = picture(look * PER_LOOK + i)
            since = (i - LOCK) / 60  # seconds since the unlock
            im.alpha_composite(faded(clock, 1 - since / 0.3))
            im.alpha_composite(faded(bar, (since - 1.2) / 0.5))
            im = im.convert("RGB").resize(SIZE, Image.LANCZOS)
            hold = 8 if i == 0 else 14 if i + 60 // FPS >= PER_LOOK else 1  # rest on both ends
            for _ in range(hold):
                yield im.tobytes()


def gif(to):
    p = subprocess.Popen(
        ["ffmpeg", "-y", "-loglevel", "error", "-f", "rawvideo", "-pix_fmt", "rgb24", "-s", f"{SIZE[0]}x{SIZE[1]}", "-r", str(FPS), "-i", "-",
         "-lavfi", "split[a][b];[a]palettegen=stats_mode=diff:max_colors=256[p];[b][p]paletteuse=dither=bayer:bayer_scale=3:diff_mode=rectangle",
         "-map_metadata", "-1", str(to)], stdin=subprocess.PIPE)
    for f in film():
        p.stdin.write(f)
    p.stdin.close()
    assert p.wait() == 0
    print(to, f"{to.stat().st_size / 1e6:.1f} MB")


def social(to):
    w, h = 1280, 640
    im = picture(PER_LOOK - 1).convert("RGB")
    im = im.resize((w, w * H // W), Image.LANCZOS).crop((0, 80, w, 80 + h)).convert("RGBA")
    shade = Image.new("RGBA", (w, h))
    d = ImageDraw.Draw(shade)
    for x in range(w):
        d.line((x, 0, x, h), (6, 8, 20, round(150 * max(0, 1 - abs(x - 860) / 700))))
    im.alpha_composite(shade)
    d = ImageDraw.Draw(im)
    d.text((620, 150), "Segue", (255, 255, 255), font("seguisb.ttf", 120), "lm")
    d.text((626, 250), "Your lock screen flows into your desktop.", (225, 228, 238), font("segoeui.ttf", 31), "lm")
    im.convert("RGB").save(to, optimize=True)
    print(to, f"{to.stat().st_size / 1e6:.1f} MB")


(ROOT / "docs").mkdir(exist_ok=True)
gif(ROOT / "docs/unlock.gif")
social(ROOT / "docs/social.png")
