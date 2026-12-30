"""Рисует значки. Запуск: uv run --with pillow assets/make_icon.py"""
from pathlib import Path
from PIL import Image, ImageDraw

here = Path(__file__).parent


def draw(bg, fg):
    """Мазок-круг и клинок наискосок."""
    im = Image.new("RGBA", (1024, 1024), (0, 0, 0, 0))
    d = ImageDraw.Draw(im)
    d.rounded_rectangle((20, 20, 1004, 1004), 200, fill=bg)
    d.arc((170, 170, 854, 854), -30, 285, fill=fg, width=70)
    d.polygon([(870, 110), (900, 190), (400, 690), (335, 625)], fill=fg)
    d.line([(300, 570), (455, 725)], fill=fg, width=50)
    d.line([(345, 680), (215, 810)], fill=fg, width=74)
    return im


idle, rec = draw("#0d0d0e", "#ececea"), draw("#ececea", "#0d0d0e")
idle.resize((256, 256), Image.LANCZOS).save(here / "icon.ico", sizes=[(s, s) for s in (16, 24, 32, 48, 64, 256)])
idle.resize((180, 180), Image.LANCZOS).save(here.parent / "site" / "icon.png")
for name, im in (("tray", idle), ("tray_rec", rec)):
    (here / f"{name}.rgba").write_bytes(im.resize((32, 32), Image.LANCZOS).tobytes())
