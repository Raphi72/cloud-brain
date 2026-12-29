"""Génère les icônes de l'app (Windows .ico, PNG pour Android et l'interface)."""
from pathlib import Path

from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parents[1]
ACCENT = (200, 240, 74, 255)
INK = (16, 17, 19, 255)


def draw(size: int = 1024) -> Image.Image:
    img = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)
    s = size / 32
    d.rounded_rectangle([1 * s, 1 * s, 31 * s, 31 * s], radius=9 * s, fill=ACCENT)
    # nuage plein
    d.ellipse([5.5 * s, 13.5 * s, 13.5 * s, 21.5 * s], fill=INK)
    d.ellipse([9.5 * s, 7.5 * s, 20.5 * s, 18.5 * s], fill=INK)
    d.ellipse([16 * s, 11 * s, 26.5 * s, 21.5 * s], fill=INK)
    d.rounded_rectangle([9.5 * s, 15 * s, 22.5 * s, 21.5 * s], radius=1 * s, fill=INK)
    # barres claires dans le nuage (les connaissances qui s'accumulent)
    w = 2.0 * s
    for x, top in ((12.4, 15.2), (16, 12.2), (19.6, 14.2)):
        d.rounded_rectangle([x * s - w / 2, top * s, x * s + w / 2, 19.2 * s], radius=w / 2, fill=ACCENT)
    return img


if __name__ == "__main__":
    big = draw()
    assets = ROOT / "desktop" / "assets"
    assets.mkdir(parents=True, exist_ok=True)
    big.resize((256, 256), Image.LANCZOS).save(assets / "icon.ico", sizes=[(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)])
    big.resize((512, 512), Image.LANCZOS).save(assets / "icon.png")
    big.resize((192, 192), Image.LANCZOS).save(ROOT / "web" / "icon.png")
    print("icônes générées dans", assets)
