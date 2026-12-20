#!/usr/bin/env python3
"""Writes the 1024 × 1024 App Store / home screen icons. The combined app gets the OFF42 group mark drawn by
scripts/make_icon.swift (`--bleed`: a full square, since iOS applies its own corner mask; the same file is also
written by scripts/export-suite-icon.py with the other platforms). Needs Pillow.

    python3 ios/scripts/make-icon.py      (combined editor icon)
    python3 ios/scripts/make-icon.py --editors  (the seven store icons from Resources/<App>/AppIcon.icns)
"""
import pathlib
import shutil
import subprocess
import sys
import tempfile

from PIL import Image

ROOT = pathlib.Path(__file__).resolve().parents[2]
OUT = ROOT / "ios" / "OFF42" / "Assets.xcassets" / "AppIcon.appiconset" / "icon-1024.png"

SIZE = 1024


def main():
    if sys.argv[1:2] == ["--editors"]:
        # Pass app names after --editors to write only those (e.g. --editors EML42 COM42 CAL42 NOT42).
        for app in sys.argv[2:] or ("DOC42", "XLS42", "PPT42", "PDF42", "IMG42", "SCN42", "LBL42", "EML42", "COM42", "CAL42", "NOT42"):
            folder = OUT.parent.parent / f"{app}.appiconset"
            folder.mkdir(exist_ok=True)
            with Image.open(ROOT / "Resources" / app / "AppIcon.icns") as original:
                image = original.convert("RGBA")
            # iOS supplies its own corner mask. Keep the instrument and its gradient, inside the Mac icon's margins.
            left, top = round(.147 * image.width), round(.147 * image.height)
            right, bottom = round(.853 * image.width), round(.853 * image.height)
            image = image.crop((left, top, right, bottom)).resize((SIZE, SIZE), Image.Resampling.LANCZOS)
            tile = Image.new("RGB", image.size, image.convert("RGB").getpixel((SIZE // 2, 0)))
            tile.paste(image, mask=image.getchannel("A"))
            tile.save(folder / "icon-1024.png", optimize=True)
            shutil.copyfile(OUT.parent / "Contents.json", folder / "Contents.json")
        return
    with tempfile.TemporaryDirectory() as tmp:
        bleed = pathlib.Path(tmp) / "bleed.png"
        subprocess.run(["swift", str(ROOT / "scripts" / "make_icon.swift"), "--bleed", str(bleed), "OFF42"], check=True)
        with Image.open(bleed) as drawn:
            image = drawn.convert("RGB")
    OUT.parent.mkdir(parents=True, exist_ok=True)
    image.save(OUT, optimize=True)
    print(f"Wrote {OUT.relative_to(ROOT)}")


if __name__ == "__main__":
    main()
