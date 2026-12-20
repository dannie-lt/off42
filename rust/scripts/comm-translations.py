#!/usr/bin/env python3
"""Catalogs of the communication apps on Windows and Linux (EML42, COM42, CAL42, NOT42).

Collects every English source string the app passes to its `t("…")`/`tf("…")` helpers (rust/apps/<app>/src/**/*.rs)
and writes rust/crates/suite42-app/resources/apps/<app>.json ({language: {English: translation}}), merged by
`suite42_app::localization` with the suite catalogs.

Translations are taken, in order, from the file itself (hand-written entries are kept), the Mac apps (Sources/<APP>/
Strings.swift for ru/tr, Sources/Shared/Resources/Translations for the other languages), the iPhone/iPad catalog
(ios/OFF42/Localizable.xcstrings, matched by the English value) and the suite's existing Rust catalogs.

  python3 rust/scripts/comm-translations.py            update the four catalogs and list what is missing
  python3 rust/scripts/comm-translations.py --check    fail when a used string lacks a translation in any language
"""
import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
RUST = ROOT / "rust"
OUT = RUST / "crates/suite42-app/resources/apps"
LANGS = ["zh-Hans", "zh-Hant", "es", "ar", "fr", "pt", "id", "ru", "de", "ja", "vi", "tr", "fil", "ko", "th", "it",
         "pl", "ms", "hu"]
APPS = {"eml42": ["EML42", "SharedContacts"], "com42": ["COM42", "SharedContacts"], "cal42": ["CAL42"],
        "not42": ["NOT42"], "contacts": ["SharedContacts"]}
CALL = re.compile(r'\b(?:t|tf|tc)\(\s*"((?:[^"\\]|\\.)*)"')
SWIFT_ROW = re.compile(r'\[\s*"((?:[^"\\]|\\.)*)"\s*,\s*"((?:[^"\\]|\\.)*)"\s*,\s*"((?:[^"\\]|\\.)*)"\s*\]')


def unescape(s):
    return s.encode().decode("unicode_escape").encode("latin-1").decode("utf-8")


def used(app):
    keys = []
    src = RUST / "apps" / app / "src"
    if app == "contacts":
        src = RUST / "crates" / "contacts42-ui" / "src"
    for path in sorted(src.rglob("*.rs")) if src.exists() else []:
        for m in CALL.finditer(path.read_text()):
            key = unescape(m.group(1))
            if key not in keys:
                keys.append(key)
    return keys


def sources(mac_apps):
    table = {lang: {} for lang in LANGS}
    for app in mac_apps + ["Shared"]:
        f = ROOT / "Sources" / app / "Strings.swift"
        if f.exists():
            for en, ru, tr in SWIFT_ROW.findall(f.read_text()):
                en, ru, tr = unescape(en), unescape(ru), unescape(tr)
                table["ru"].setdefault(en, ru)
                table["tr"].setdefault(en, tr)
    shared = ROOT / "Sources/Shared/Resources/Translations"
    for lang in LANGS:
        f = shared / f"{lang}.json"
        if f.exists():
            for k, v in json.loads(f.read_text()).items():
                table[lang].setdefault(k, v)
    xc = ROOT / "ios/OFF42/Localizable.xcstrings"
    if xc.exists():
        for entry in json.loads(xc.read_text())["strings"].values():
            loc = entry.get("localizations", {})
            en = loc.get("en", {}).get("stringUnit", {}).get("value")
            if not en:
                continue
            for lang in LANGS:
                v = loc.get(lang, {}).get("stringUnit", {}).get("value")
                if v:
                    table[lang].setdefault(en, v)
    rust = RUST / "crates/suite42-app/resources"
    for lang in LANGS:
        f = rust / "translations" / f"{lang}.json"
        if f.exists():
            for k, v in json.loads(f.read_text()).items():
                table[lang].setdefault(k, v)
    return table


def main():
    check = "--check" in sys.argv
    OUT.mkdir(parents=True, exist_ok=True)
    failed = False
    for app, mac in APPS.items():
        keys = used(app)
        path = OUT / f"{app}.json"
        current = json.loads(path.read_text()) if path.exists() else {}
        table = sources(mac)
        result, missing = {}, {}
        for lang in LANGS:
            have = current.get(lang, {})
            result[lang] = {}
            for key in keys:
                value = have.get(key) or table[lang].get(key)
                if value:
                    result[lang][key] = value
                else:
                    missing.setdefault(lang, []).append(key)
        if not check:
            path.write_text(json.dumps(result, ensure_ascii=False, indent=1, sort_keys=True) + "\n")
        count = sum(len(v) for v in missing.values())
        print(f"{app}: {len(keys)} strings, {count} missing translations")
        for lang, items in missing.items():
            print(f"  {lang}: {len(items)} missing, e.g. {items[:5]}")
        failed |= count > 0
    if check and failed:
        sys.exit(1)


if __name__ == "__main__":
    main()
