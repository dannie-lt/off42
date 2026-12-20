#!/usr/bin/env python3
"""Generate each editor's Info.plist before XcodeGen reads the project."""
from pathlib import Path
import plistlib

IOS = Path(__file__).resolve().parents[1]
TEMPLATE = plistlib.loads((IOS / "OFF42/Info.plist").read_bytes())
# These names refer to the file associations declared by the combined app.
EDITIONS = {
    "DOC42": (["documents"], ["Word document", "OpenDocument text", "Rich text", "Word 97 document", "EPUB book",
                         "Markdown", "HTML", "Plain text", "Source code"]),
    "XLS42": (["spreadsheets"], ["Excel workbook", "OpenDocument spreadsheet", "CSV"]),
    "PPT42": (["presentations"], ["PowerPoint presentation", "OpenDocument presentation"]),
    "PDF42": (["pdf"], ["PDF"]),
    # IMG42 also plays and edits videos (AVFoundation formats; 2026-12-20).
    "IMG42": (["images"], ["Raster image", "Video"]),
    "SCN42": (["pdf"], ["PDF"]),
    "LBL42": (["labels"], []),
    # The communication and productivity apps (Apple system, 2026-12-20): the files their screens import
    # (EmlState.importMailFiles, ComAppState.handleIncoming, CalStore.importICS, NotState.importNotes).
    "EML42": (["mail"], ["Mail message"]),
    "COM42": (["com"], ["Contact card", "Calendar"]),
    "CAL42": (["calendar"], ["Calendar"]),
    "NOT42": (["notes"], ["Markdown", "Plain text"]),
}
# Privacy texts and URL schemes of the combined app, kept per edition only where its code asks for that access or
# handles that link. The texts are localized by InfoPlist/InfoPlist.xcstrings (SCN42: SCN42/InfoPlist.xcstrings).
USAGE = {
    "COM42": ["NSCameraUsageDescription", "NSMicrophoneUsageDescription", "NSContactsUsageDescription"],
    "EML42": ["NSContactsUsageDescription"],
    "CAL42": ["NSCalendarsFullAccessUsageDescription"],
}
URL_SCHEMES = {"COM42": ["com42"], "CAL42": ["webcal"]}
USAGE_KEYS = ["NSCameraUsageDescription", "NSMicrophoneUsageDescription", "NSContactsUsageDescription",
              "NSCalendarsFullAccessUsageDescription"]


def main():
    output = IOS / "build/editions"
    output.mkdir(parents=True, exist_ok=True)
    for app, (sections, formats) in EDITIONS.items():
        info = dict(TEMPLATE, CFBundleDisplayName=app, OFF42Sections=sections)
        # A separate store record owns each export questionnaire.
        info.pop("ITSAppUsesNonExemptEncryption", None)
        # Background audio (Picture in Picture, playback with the screen locked) only where an app plays media.
        info.pop("UIBackgroundModes", None)
        if app == "IMG42":
            info["UIBackgroundModes"] = ["audio"]
        types = [dict(item, CFBundleTypeRole="Editor") for item in TEMPLATE["CFBundleDocumentTypes"]
                 if item["CFBundleTypeName"] in formats]
        if len(types) != len(formats):
            raise ValueError(f"{app}: file associations changed in OFF42/Info.plist")
        if app == "XLS42":
            workbook = next(item for item in types if item["CFBundleTypeName"] == "Excel workbook")
            old_type = "com.microsoft.excel.xls"
            workbook["LSItemContentTypes"] = [t for t in workbook["LSItemContentTypes"] if t != old_type]
            types.append(dict(workbook, CFBundleTypeName="Legacy XLS workbook", CFBundleTypeRole="Viewer",
                              LSItemContentTypes=[old_type]))
        ids = {identifier for item in types for identifier in item["LSItemContentTypes"]}
        imports = [item for item in TEMPLATE["UTImportedTypeDeclarations"] if item["UTTypeIdentifier"] in ids]
        for key, entries in [("CFBundleDocumentTypes", types), ("UTImportedTypeDeclarations", imports)]:
            if entries:
                info[key] = entries
            else:
                info.pop(key)
        for key in USAGE_KEYS:
            if key not in USAGE.get(app, []):
                info.pop(key, None)
        # URL types: CAL42 subscribes to webcal(s):// links, COM42 joins com42:// call links.
        prefixes = URL_SCHEMES.get(app, [])
        url_types = [item for item in TEMPLATE["CFBundleURLTypes"]
                     if any(s.startswith(p) for s in item["CFBundleURLSchemes"] for p in prefixes)]
        if url_types:
            info["CFBundleURLTypes"] = url_types
        else:
            info.pop("CFBundleURLTypes", None)
        if app == "SCN42":
            info["NSCameraUsageDescription"] = "Scan paper documents into a PDF on this device."
        if app == "COM42":
            info["UIBackgroundModes"] = ["audio", "voip"]
        (output / f"{app}.plist").write_bytes(plistlib.dumps(info, sort_keys=False))


if __name__ == "__main__":
    main()
