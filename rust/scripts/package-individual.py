#!/usr/bin/env python3
"""Package each desktop editor from the same staged binaries used for the suite archive."""
import argparse
import hashlib
from pathlib import Path
import tarfile
import zipfile

APPS = ("DOC42", "XLS42", "PPT42", "PDF42", "IMG42", "SCN42", "LBL42")


def app_files(stage, platform, app):
    windows = platform == "windows"
    required = [f"{app}.exe" if windows else app, "licenses/off42-LICENSE"]
    if app == "PDF42":
        required.append("pdfium.dll" if windows else "libpdfium.so")
    if windows and app in {"PDF42", "IMG42", "SCN42"}:
        required.extend(("ocr/tessdata/eng.traineddata", "licenses/ocr/tessdata-fast-LICENSE"))
    if not windows:
        required.extend(("install.sh", f"icons/{app.lower()}.png"))
    for name in required:
        if not (stage / name).is_file():
            raise FileNotFoundError(stage / name)
    files = {stage / item for item in required}
    files.update(p for p in (stage / "licenses").rglob("*") if p.is_file())
    if windows and app in {"PDF42", "IMG42", "SCN42"}:
        files.update(p for p in (stage / "ocr").rglob("*") if p.is_file())
    if (stage / "BUILD-IDENTITY.txt").is_file():
        files.add(stage / "BUILD-IDENTITY.txt")
    return sorted(files)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("platform", choices=("windows", "linux"))
    parser.add_argument("--app", choices=(*APPS, "COM42"), help="Package a single staged application")
    parser.add_argument("stage", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=True)
    suffix = "windows-x64.zip" if args.platform == "windows" else "linux-x86_64.tar.gz"
    checksums = []
    for app in ([args.app] if args.app else APPS):
        paths = app_files(args.stage, args.platform, app)
        target = args.output / f"{app}-{suffix}"
        if args.platform == "windows":
            with zipfile.ZipFile(target, "w", compression=zipfile.ZIP_DEFLATED) as archive:
                for p in paths:
                    archive.write(p, (Path(app) / p.relative_to(args.stage)).as_posix())
        else:
            with tarfile.open(target, "w:gz") as archive:
                for p in paths:
                    archive.add(p, arcname=(Path(app) / p.relative_to(args.stage)).as_posix())
        with target.open("rb") as stream:
            checksum = hashlib.sha256()
            for block in iter(lambda: stream.read(1024 * 1024), b""):
                checksum.update(block)
            digest = checksum.hexdigest()
        checksums.append(f"{digest}  {target.name}\n")
    (args.output / "SHA256SUMS").write_text("".join(checksums), encoding="ascii")


if __name__ == "__main__":
    main()
