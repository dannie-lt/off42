#!/usr/bin/env python3
"""Prepare copy and artwork from OFF42's actual window renders and per-product device captures."""
import argparse
import json
from pathlib import Path
from PIL import Image, ImageDraw, ImageFont, ImageOps
from translated import catalogs

ROOT = Path(__file__).resolve().parents[2]
HERE = Path(__file__).resolve().parent
MAC_SHOTS = {"DOC42": "doc-letter", "XLS42": "xls-budget", "PPT42": "ppt-deck", "PDF42": "pdf-contract",
             "IMG42": "img-markup", "SCN42": "scn-scan", "LBL42": "codes-labels"}
IOS_SIZES = {"iphone": {(1320, 2868), (1290, 2796), (1260, 2736)},
             "ipad": {(2064, 2752), (2048, 2732)}}


def read(path):
    return json.loads(path.read_text(encoding="utf-8"))


def save(image, path):
    path.parent.mkdir(parents=True, exist_ok=True)
    image.convert("RGB").save(path)


def matte(source):
    rgba = source.convert("RGBA")
    base = Image.new("RGB", rgba.size, "white")
    base.paste(rgba, mask=rgba.getchannel("A"))
    return base


def font(size, bold=False):
    name = "inter-bold.ttf" if bold else "inter-regular.ttf"
    return ImageFont.truetype(str(ROOT / "rust/crates/label42/fonts" / name), size)


def wrap(draw, text, face, width):
    lines = [""]
    for word in text.split():
        joined = (lines[-1] + " " + word).strip()
        if lines[-1] and draw.textlength(joined, font=face) > width:
            lines.append(word)
        else:
            lines[-1] = joined
    return lines


def feature(app, copy, color, icon):
    image = Image.new("RGB", (1024, 500), "#f7f6f2")
    draw = ImageDraw.Draw(image)
    draw.rectangle((758, 0, 1024, 500), fill=color)
    artwork = icon.resize((296, 296), Image.Resampling.LANCZOS)
    image.paste(artwork, (662, 102), artwork)
    draw.text((65, 109), app, fill=color, font=font(90, True), anchor="lt")
    y = 238
    for line in wrap(draw, copy["headline"], font(40), 560):
        draw.text((69, y), line, fill="#20282a", font=font(40), anchor="lt")
        y += 52
    return image


def frame(source, size, background="#eeeef0", margin=0):
    screenshot = matte(source)
    content = ImageOps.contain(screenshot, (size[0]-2*margin, size[1]-2*margin), Image.Resampling.LANCZOS)
    canvas = Image.new("RGB", size, background)
    canvas.paste(content, ((size[0]-content.width)//2, (size[1]-content.height)//2))
    return canvas


def write_fields(target, data):
    target.mkdir(parents=True, exist_ok=True)
    for key, value in data.items():
        (target / (key + ".txt")).write_text(value + "\n", encoding="utf-8")


def build(app, options, locales, missing):
    target = options.output / app
    write_fields(target / "google-play", {"contact-email": "info@dnn.cc"})
    for store in ("app-store", "mac-app-store"):
        write_fields(target / store, {"copyright": "2026 UAB DANNIE LT"})
    icon = Image.open(ROOT / "Resources" / app / "AppIcon.icns").convert("RGBA")
    save(matte(icon.resize((512, 512), Image.Resampling.LANCZOS)), target / "google-play/icon-512.png")
    for lang, catalog in locales.items():
        fields = catalog[app]
        for key, limit in (("name",30),("subtitle",30),("short",80),("description",4000),("keywords",100)):
            value = fields[key]
            if not value.strip() or (len(value.encode()) if key == "keywords" else len(value)) > limit:
                raise ValueError(f"{app}/{lang}: {key}")
        play = target / "google-play" / lang
        write_fields(play, {"title":fields["name"], "short_description":fields["short"], "full_description":fields["description"]})
        if lang in ("en-US", "ru-RU"):
            save(feature(app, fields, locales["en-US"][app]["color"], icon), play / "feature-1024x500.png")
        site_lang, apple_lang = options.languages[lang]
        if not apple_lang:
            continue
        apple = target / "app-store" / apple_lang
        write_fields(apple, {"name": fields["name"], "subtitle": fields["subtitle"], "description": fields["description"],
                             "keywords": fields["keywords"], "support-url": f"https://off42.cc/{site_lang}/support/",
                             "marketing-url": f"https://off42.cc/{site_lang}/",
                             "privacy-policy-url": f"https://off42.cc/{site_lang}/privacy/"})

    for listing in sorted((ROOT / "appstore/mac/listings").glob("*.json")):
        mac = read(listing)
        if not mac["appStoreLocale"] or app not in mac["apps"]:
            continue
        locale = mac["appStoreLocale"]
        lang = mac["siteLanguage"]
        folder = target / "mac-app-store" / locale
        entry = dict(mac["apps"][app])
        # Name and subtitle live on the Apple product record shared by iOS and macOS.
        for mobile_locale, (_, apple_locale) in options.languages.items():
            if apple_locale == locale:
                mobile = locales[mobile_locale][app]
                entry.update(name=mobile["name"], subtitle=mobile["subtitle"])
                break
        mac_fields = {k:v for k,v in entry.items() if isinstance(v, str)}
        mac_fields.update({"support-url": mac["supportURL"], "marketing-url": mac["marketingURL"],
                           "privacy-policy-url": mac["privacyPolicyURL"]})
        write_fields(folder, mac_fields)
        shot = ROOT / "appstore/mac/fallback-shots" / f"{MAC_SHOTS[app]}-{lang}-1600.webp"
        fresh = options.mac / app / f"{lang}.png"
        if fresh.is_file():
            shot = fresh
        if not shot.is_file():
            # App Store Connect can inherit screenshots from the primary listing.
            continue
        destination = folder / "01-editor.png"
        if not destination.exists() or destination.stat().st_mtime < shot.stat().st_mtime:
            with Image.open(shot) as original:
                save(frame(original, (1440, 900), margin=12), destination)
        gallery = options.mac / app / f"{lang}-gallery.png"
        if gallery.is_file():
            with Image.open(gallery) as original:
                save(frame(original, (1440, 900), margin=12), folder / "02-templates.png")

    for device, size in (("phone", (1080,1920)), ("tablet", (2560,1440))):
        sources = sorted((options.android / app / "screenshots" / device).glob("*.png"))
        if len(sources) < 2:
            missing.append(f"{app}/Google Play/{device}")
            continue
        for i, path in enumerate(sources[:8], 1):
            with Image.open(path) as source:
                oriented = size if (source.width > source.height) == (size[0] > size[1]) else size[::-1]
                dest = target / "google-play/en-US" / device / f"{i:02d}.png"
                save(frame(source, oriented, "#f4f5f6"), dest)
                if dest.stat().st_size > 8_000_000:
                    raise ValueError(f"Google Play screenshot too large: {dest}")

    for device, valid_sizes in IOS_SIZES.items():
        shots = sorted((options.ios / app / device).glob("*.png"))
        # Lead the scanner listing with the finished two-page scan, then show the capture options.
        if app == "SCN42" and len(shots) >= 2:
            shots[:2] = [shots[1], shots[0]]
        if len(shots) < 2:
            missing.append(f"{app}/App Store/{device}")
        for i, path in enumerate(shots[:10], 1):
            with Image.open(path) as original:
                if original.size not in valid_sizes and original.size[::-1] not in valid_sizes:
                    raise ValueError(f"{path}: unsupported App Store dimensions {original.size}")
                save(matte(original), target / "app-store/en-US" / device / f"{i:02d}.png")
                if device == "iphone":
                    # App Store Connect lists the medium Dynamic Island display as required.
                    size = (1206, 2622) if original.height > original.width else (2622, 1206)
                    background = matte(original).getpixel((0, 0))
                    save(frame(original, size, background), target / "app-store/en-US/iphone-medium" / f"{i:02d}.png")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output",type=Path,default=ROOT / "build/store-publication/materials")
    parser.add_argument("--ios",type=Path,default=ROOT / "build/store-ios/gallery")
    parser.add_argument("--android",type=Path,default=ROOT / "build/store-publication/android")
    parser.add_argument("--mac",type=Path,default=ROOT / "build/store-publication/mac-screens")
    parser.add_argument("--app",choices=MAC_SHOTS)
    parser.add_argument("--require-captures",action="store_true")
    opts = parser.parse_args()
    locales = {lang:read(HERE / f"{lang}.json") for lang in ("en-US", "ru-RU")}
    opts.languages = {"en-US": ("en","en-US"), "ru-RU": ("ru","ru")}
    for lang, catalog in catalogs().items():
        locales[lang] = catalog["apps"]
        opts.languages[lang] = (catalog["siteLanguage"], catalog["appStoreLocale"])
    missing = []
    for app in [opts.app] if opts.app else MAC_SHOTS:
        build(app, opts, locales, missing)
    if missing:
        print("Device captures still needed: " + ", ".join(missing))
        if opts.require_captures:
            raise SystemExit(1)


if __name__ == "__main__":
    main()
