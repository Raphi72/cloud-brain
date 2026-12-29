"""Génère les icônes Android à partir de l'icône de l'app."""
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parents[1]
src = Image.open(ROOT / "desktop" / "assets" / "icon.png")
for density, size in {"mdpi": 48, "hdpi": 72, "xhdpi": 96, "xxhdpi": 144, "xxxhdpi": 192}.items():
    out = ROOT / "android" / "app" / "src" / "main" / "res" / f"mipmap-{density}"
    out.mkdir(parents=True, exist_ok=True)
    src.resize((size, size), Image.LANCZOS).save(out / "ic_launcher.png")
print("icônes Android générées")
