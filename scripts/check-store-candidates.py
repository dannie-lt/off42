#!/usr/bin/env python3
"""Check seven local store products without launching an editor, simulator or installer."""
import argparse
import hashlib
import json
import mmap
from pathlib import Path
import plistlib
import re
import subprocess
import sys
import tempfile
import xml.etree.ElementTree as ET
import zipfile

ROOT = Path(__file__).resolve().parents[1]
APPS = ("DOC42", "XLS42", "PPT42", "PDF42", "IMG42", "SCN42", "LBL42")
ABIS = ("arm64-v8a", "armeabi-v7a", "x86_64")


def require(ok, message):
    if not ok:
        raise ValueError(message)


def digest(path):
    result = hashlib.sha256()
    with path.open("rb") as src:
        for data in iter(lambda: src.read(1 << 20), b""):
            result.update(data)
    return result.hexdigest()


def plist(path):
    return plistlib.loads(path.read_bytes())


def command(*args):
    result = subprocess.run(args, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=180)
    require(result.returncode == 0, result.stdout.decode(errors="replace")[-1600:])
    return result.stdout


def binary_check(binary):
    with binary.open("rb") as src, mmap.mmap(src.fileno(), 0, access=mmap.ACCESS_READ) as data:
        for path in (b"/Users/", b"/private/var/folders/", b"/var/folders/"):
            require(data.find(path) < 0, f"{binary.name} contains a local build path ({path.decode()})")


def uuid(binary):
    found = re.findall(rb"UUID: ([0-9A-Fa-f-]+) ", command("xcrun", "dwarfdump", "--uuid", binary))
    require(found, f"Missing Mach-O UUID in {binary.name}")
    return sorted(found)


def apple_identity(info, app, build):
    require(info["CFBundleIdentifier"] == "cc.off42." + app.lower(), "Wrong application identifier")
    require(info["CFBundleExecutable"] == app, "Wrong executable")
    require(info["CFBundleVersion"] == str(build), "Wrong build number")


def check_mac(directory, app, build):
    bundle = directory / (app + ".app")
    pkg = directory / (app + ".pkg")
    expected = {"QLPreview42", "QLThumbnail42"} if app in ("DOC42", "XLS42") else set()
    plugins = list((bundle / "Contents/PlugIns").glob("*.appex"))
    require({p.stem for p in plugins} == expected, "Unexpected Quick Look extensions")
    require(not (bundle / "Contents/Helpers").exists(), "Unexpected helper")
    info = plist(bundle / "Contents/Info.plist")
    apple_identity(info, app, build)
    resources = bundle / "Contents/Resources"
    require(plist(resources / "PrivacyInfo.xcprivacy") == plist(ROOT / "Resources" / app / "PrivacyInfo.xcprivacy"),
            "Privacy manifest differs from source")
    for part in [bundle] + plugins:
        component = plist(part / "Contents/Info.plist")
        identifier = info["CFBundleIdentifier"]
        if part != bundle:
            identifier += "." + part.stem[2:-2].lower()
        require(component["CFBundleIdentifier"] == identifier and component["CFBundleVersion"] == str(build),
                "Incorrect extension identity or version")
        require(component["CFBundleExecutable"] == part.stem, "Incorrect component executable")
        command("codesign", "--verify", "--strict", "--test-requirement",
                f'=identifier "{identifier}" and entitlement["com.apple.security.app-sandbox"]', part)
        binary_check(part / "Contents/MacOS" / part.stem)
        assets = part / "Contents/Resources/Suite42_Shared.bundle/Contents/Resources"
        for group in ("Translations", "Technical", "Labels"):
            source = ROOT / "Sources/Shared/Resources" / group
            for item in source.rglob("*"):
                if item.is_file() and not item.name.startswith("."):
                    target = assets / group / item.relative_to(source)
                    require(digest(item) == digest(target), f"Wrong resource {item.name}")
    command("codesign", "--verify", "--deep", "--strict", bundle)
    with tempfile.TemporaryDirectory() as temp:
        expanded = Path(temp) / "package"
        command("pkgutil", "--expand-full", pkg, expanded)
        matches = list(expanded.rglob(app + ".app"))
        require(len(matches) == 1, "Installer must contain one matching app")
        command("codesign", "--verify", "--deep", "--strict", matches[0])
        payload = matches[0]

        def files(root):
            return {p.relative_to(root) for p in root.rglob("*") if p.is_file() or p.is_symlink()}

        paths = files(bundle)
        require(paths == files(payload), "Installer file list differs from staged app")
        for path in paths:
            source, installed = bundle / path, payload / path
            require(not installed.is_symlink() and not source.is_symlink(), f"Unexpected symlink {path}")
            require((source.stat().st_mode & 0o111) == (installed.stat().st_mode & 0o111),
                    f"Installer executable mode differs for {path}")
            require(digest(source) == digest(installed), f"Installer content differs for {path}")
    return pkg, info["CFBundleShortVersionString"]


def check_ios(directory, app, build):
    archive = directory / (app + ".xcarchive")
    bundle = archive / "Products/Applications" / (app + ".app")
    info = plist(bundle / "Info.plist")
    apple_identity(info, app, build)
    props = plist(archive / "Info.plist")["ApplicationProperties"]
    for key in ("CFBundleIdentifier", "CFBundleVersion", "CFBundleShortVersionString"):
        require(info[key] == props[key], f"Archive disagrees on {key}")
    command("sh", ROOT / "ios/scripts/check-app-bundle.sh", bundle)
    # Each app's own privacy manifest (ios/project.yml); the editors and NOT42 share the offline one.
    manifest = app if app in ("OFF42", "EML42", "COM42", "CAL42") else "Editors"
    require(plist(bundle / "PrivacyInfo.xcprivacy") == plist(ROOT / "ios/PrivacyInfo" / manifest / "PrivacyInfo.xcprivacy"),
            "Privacy manifest differs from source")
    catalog = json.loads((ROOT / "ios/OFF42/Localizable.xcstrings").read_text())
    languages = {lang for entry in catalog["strings"].values() for lang in entry.get("localizations", {})}
    languages.add(catalog["sourceLanguage"])
    require({p.stem for p in bundle.glob("*.lproj")} == languages, "Localizations differ from source")
    binary_check(bundle / app)
    symbols = archive / "dSYMs" / (app + ".app.dSYM")
    require(uuid(bundle / app) == uuid(symbols), "Mismatched dSYM")
    return bundle / app, info["CFBundleShortVersionString"]


def check_android(directory, app, build):
    product = app.lower()
    variant = product + "Release"
    manifest = (directory / "intermediates/merged_manifests" / variant /
                ("process" + product.capitalize() + "ReleaseManifest") / "AndroidManifest.xml")
    bundle = directory / "outputs/bundle" / variant / ("app-" + product + "-release.aab")
    info = ET.parse(manifest).getroot()
    android = "{http://schemas.android.com/apk/res/android}"
    require(info.get(android + "versionCode") == str(build), "Wrong version code")
    command(sys.executable, ROOT / "android/scripts/check-product.py", product, manifest, bundle)
    bindings = directory.parent / "rust-out/kotlin/cc/off42/mobile/off42_mobile.kt"
    methods = set(re.findall(rb"\b(uniffi_off42_mobile_(?:fn|checksum)_\w+)\b", bindings.read_bytes()))
    for name in ("editsession_save_document_with_preview", "editsession_use_file_history",
                 "presentationsession_use_file_history"):
        require(("uniffi_off42_mobile_fn_method_" + name).encode() in methods, f"Stale Kotlin binding for {name}")
    with zipfile.ZipFile(bundle) as archive:
        names = archive.namelist()
        require(len(set(names)) == len(names), "Duplicate AAB members")
        require({name.split("/")[2] for name in names if name.endswith("/liboff42_mobile.so")} == set(ABIS),
                "Wrong set of engine architectures")
        for abi in ABIS:
            data = archive.read(f"base/lib/{abi}/liboff42_mobile.so")
            exports = set(re.findall(rb"\b(uniffi_off42_mobile_(?:fn|checksum)_\w+)\x00", data))
            require(methods <= exports, f"{abi} missing bindings {sorted(methods - exports)[:3]}")
            require(b"/Users/" not in data, f"{abi} contains a developer path")
    return bundle, info.attrib[android + "versionName"]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("platform", choices=("macos", "ios", "android"))
    parser.add_argument("directory", type=Path, help="Mac package folder, iOS archives folder, or Android app/build")
    parser.add_argument("--build", type=int, required=True)
    parser.add_argument("--version", help="Expected marketing version shared by all products")
    parser.add_argument("--report", type=Path)
    args = parser.parse_args()
    check = {"macos": check_mac, "ios": check_ios, "android": check_android}[args.platform]
    report = dict(platform=args.platform, build=args.build, scope="local structure only", passed={}, failed={})
    for app in APPS:
        try:
            path, version = check(args.directory.resolve(), app, args.build)
            require(version and (args.version is None or version == args.version), f"Unexpected version {version}")
            report["passed"][app] = dict(version=version, file=path.name, sha256=digest(path), bytes=path.stat().st_size)
            print("PASS", app, flush=True)
        except (ValueError, OSError, KeyError, plistlib.InvalidFileException, ET.ParseError,
                zipfile.BadZipFile, subprocess.TimeoutExpired) as error:
            report["failed"][app] = str(error)
            print("FAIL", app, error, flush=True)
    if args.report:
        args.report.write_text(json.dumps(report, indent=2) + "\n")
    return int(bool(report["failed"]))


if __name__ == "__main__":
    sys.exit(main())
