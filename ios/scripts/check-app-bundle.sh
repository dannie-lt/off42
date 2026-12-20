#!/bin/sh
# Checks a built OFF42.app (CI): privacy manifest and Info.plist keys present, and that the binary references none
# of Apple's required-reason APIs that PrivacyInfo.xcprivacy does not declare, nor any networking
# or tracking API.
#   sh ios/scripts/check-app-bundle.sh build/OFF42.xcarchive/Products/Applications/OFF42.app
set -eu
app=$1
executable=$(plutil -extract CFBundleExecutable raw -o - "$app/Info.plist")
binary="$app/$executable"
status=0

test -f "$app/PrivacyInfo.xcprivacy" || { echo "PrivacyInfo.xcprivacy missing"; status=1; }
plutil -lint "$app/PrivacyInfo.xcprivacy"
keys=LSSupportsOpeningDocumentsInPlace
case "$executable" in
  LBL42) ;;
  OFF42) keys="$keys CFBundleDocumentTypes UTImportedTypeDeclarations ITSAppUsesNonExemptEncryption" ;;
  *) keys="$keys CFBundleDocumentTypes" ;;
esac
for key in $keys; do
  plutil -extract "$key" raw -o - "$app/Info.plist" > /dev/null 2>&1 || plutil -extract "$key" xml1 -o - "$app/Info.plist" > /dev/null \
    || { echo "Info.plist: $key missing"; status=1; }
done
echo "Bundle id: $(plutil -extract CFBundleIdentifier raw -o - "$app/Info.plist")"
if [ "$executable" != "OFF42" ]; then
  python3 - "$app/Info.plist" "$executable" <<'PY'
import pathlib, plistlib, sys
info = plistlib.loads(pathlib.Path(sys.argv[1]).read_bytes())
name = sys.argv[2]
if info["CFBundleIdentifier"] != f"cc.off42.{name.lower()}" or info["CFBundleDisplayName"] != name:
    sys.exit(f"{name}: bundle identity mismatch")
# The camera: SCN42 scans pages, COM42 shows the caller's video (prepare-store-targets.py).
if not info.get("OFF42Sections") or bool(info.get("NSCameraUsageDescription")) != (name in ("SCN42", "COM42")):
    sys.exit(f"{name}: wrong editor or camera configuration")
usage = {"COM42": {"NSCameraUsageDescription", "NSMicrophoneUsageDescription", "NSContactsUsageDescription"},
         "EML42": {"NSContactsUsageDescription"}, "CAL42": {"NSCalendarsFullAccessUsageDescription"},
         "SCN42": {"NSCameraUsageDescription"}}.get(name, set())
if {k for k in info if k.endswith("UsageDescription")} != usage:
    sys.exit(f"{name}: privacy texts differ from the access its code asks for")
if "signatures" in info["OFF42Sections"]:
    sys.exit(f"{name}: signatures and stamps belong in the open PDF editor")
PY
fi
echo "Localizations: $(ls -d "$app"/*.lproj | xargs -n1 basename | tr '\n' ' ')"

# C functions of the required-reason categories; each category must be declared in the privacy manifest.
symbols=$(xcrun nm -u "$binary" | sed 's/^ *//')
if [ "$executable" != "OFF42" ]; then
  if echo "$symbols" | grep -q 'OBJC_CLASS_\$_VNDocumentCameraViewController'; then
    [ "$executable" = "SCN42" ] || { echo "$executable unexpectedly links the document camera"; status=1; }
  elif [ "$executable" = "SCN42" ]; then
    echo "SCN42 does not link the document camera"; status=1
  fi
fi
declared() { plutil -convert xml1 -o - "$app/PrivacyInfo.xcprivacy" | grep -q "$1"; }
check_category() { # category, symbol pattern
  found=$(echo "$symbols" | grep -E "^_($2)(\\\$.*)?$" || true)
  if [ -n "$found" ]; then
    echo "$1: $(echo $found)"
    declared "$1" || { echo "  not declared in PrivacyInfo.xcprivacy"; status=1; }
  elif declared "$1"; then
    echo "$1 declared but no such symbol is referenced (remove it from PrivacyInfo.xcprivacy?)"
  fi
}
check_category NSPrivacyAccessedAPICategoryFileTimestamp 'stat|fstat|fstatat|lstat|getattrlist|getattrlistbulk|fgetattrlist|getattrlistat'
check_category NSPrivacyAccessedAPICategorySystemBootTime 'mach_absolute_time'
check_category NSPrivacyAccessedAPICategoryDiskSpace 'statfs|fstatfs|statvfs|fstatvfs'
# Foundation/UIKit APIs of those categories, user defaults and keyboards, by name.
defaults_api=$(strings -a "$binary" | grep -E 'NSUserDefaults|UserDefaults' | sort -u || true)
if [ -n "$defaults_api" ]; then
  echo "NSPrivacyAccessedAPICategoryUserDefaults: $(echo $defaults_api)"
  declared NSPrivacyAccessedAPICategoryUserDefaults || { echo "  not declared in PrivacyInfo.xcprivacy"; status=1; }
fi
timestamp_api=$(strings -a "$binary" | grep -E 'creationDate|contentModificationDate|fileModificationDate' | sort -u || true)
if [ -n "$timestamp_api" ]; then
  echo "NSPrivacyAccessedAPICategoryFileTimestamp (Foundation): $(echo $timestamp_api)"
  declared NSPrivacyAccessedAPICategoryFileTimestamp || { echo "  not declared in PrivacyInfo.xcprivacy"; status=1; }
fi
api=$(strings -a "$binary" | grep -E 'systemUptime|activeInputModes|volumeAvailableCapacity' | sort -u || true)
if [ -n "$api" ]; then
  echo "Required-reason Foundation APIs named in the binary:"
  echo "$api"
  status=1
fi
# No networking: the app makes no connections (WKWebView loads only the in-memory page, see WebPage).
net=$(xcrun nm -u "$binary" | sed 's/^ *//' | grep -E '^_(socket|connect|getaddrinfo|CFSocket|nw_connection|SCNetworkReachability)' || true)
if [ -n "$net" ] || strings -a "$binary" | grep -qE 'NSURLSession|URLSessionDataTask'; then
  echo "Networking APIs referenced: $net"
  status=1
fi
[ $status -eq 0 ] && echo "App bundle checks passed"
exit $status
