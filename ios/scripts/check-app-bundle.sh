#!/bin/sh
# Checks a built OFF42 iOS app (CI): privacy manifest and Info.plist keys present, that the binary references none of
# Apple's required-reason APIs that PrivacyInfo.xcprivacy does not declare, and that the app's network use matches
# its privacy declarations. The edition is the bundle's executable name:
#   - DOC42, XLS42, PPT42, PDF42, IMG42, SCN42, LBL42 and NOT42 make no network connections and collect nothing:
#     no networking API may be referenced and none of the mail, calls or calendar code may be compiled in.
#   - EML42 (the user's own IMAP/SMTP servers) and CAL42 (calendar subscriptions the user adds) connect only to
#     servers the user chooses and collect nothing; COM42 and the combined OFF42 talk to the publisher's relay
#     (com.off42.cc) and Dannie ID (login.dannie.cc) and must declare exactly COM42's collected data types
#     (ios/PrivacyInfo/<edition>/PrivacyInfo.xcprivacy, appstore/ios/README.md).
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
# Which suite apps are compiled in (project.yml adds Views/Suite per edition), by their root screens' type names.
suite=""
for root in EmlRoot ComRoot CalRoot NotRoot; do
  if strings -a "$binary" | grep -qx "$root"; then suite="$suite $root"; fi
done
suite=${suite# }
case "$executable" in
  OFF42) expected_suite="EmlRoot ComRoot CalRoot NotRoot" ;;
  EML42) expected_suite=EmlRoot ;;
  COM42) expected_suite=ComRoot ;;
  CAL42) expected_suite=CalRoot ;;
  NOT42) expected_suite=NotRoot ;;
  *) expected_suite="" ;;
esac
echo "Suite apps compiled in: ${suite:-none}"
[ "$suite" = "$expected_suite" ] || { echo "  $executable should contain: ${expected_suite:-none}"; status=1; }

# Networking APIs the binary references: C sockets, CFNetwork, Network.framework, URLSession, web sign-in.
# Imported symbols, by name: C functions, Objective-C classes and mangled Swift names (Foundation.URLSession,
# Network.NWConnection) alike.
net=$( { echo "$symbols" | grep -E '^_(socket|connect|getaddrinfo|CFSocket|CFStreamCreatePairWithSocket|nw_|SCNetworkReachability)' || true
         echo "$symbols" \
           | grep -oE 'NSURLSession|10URLSessionC|URLSessionDataTask|URLSessionWebSocketTask|12NWConnectionC|10NWListenerC|ASWebAuthenticationSession' || true
       } | sed -E 's/^10URLSessionC$/URLSession/; s/^12NWConnectionC$/NWConnection/; s/^10NWListenerC$/NWListener/' \
         | sort -u | tr '\n' ' ')
# The publisher's own services, named only by the calls code.
publisher=$(strings -a "$binary" | grep -oE 'login\.dannie\.cc|/api/room/|/api/users/' | sort -u | tr '\n' ' ' || true)
# Data the publisher receives (COM42's relay and Dannie ID): each collected type linked to the user, not used for
# tracking, for App Functionality only. EML42 and CAL42 reach only servers the user enters; the rest nothing.
com_types="AudioData EmailAddress EmailsOrTextMessages Name OtherUserContent PhoneNumber PhotosorVideos UserID"
case "$executable" in
  OFF42|COM42) collected=$com_types; networked=yes ;;
  EML42|CAL42) collected=""; networked=yes ;;
  *) collected=""; networked=no ;;
esac
python3 - "$app/PrivacyInfo.xcprivacy" "$collected" "$app/Info.plist" "$executable" <<'EOF' || status=1
import pathlib, plistlib, sys
manifest = plistlib.loads(pathlib.Path(sys.argv[1]).read_bytes())
expected = set(sys.argv[2].split())
info, name = plistlib.loads(pathlib.Path(sys.argv[3]).read_bytes()), sys.argv[4]
if manifest.get("NSPrivacyTracking") is not False or manifest.get("NSPrivacyTrackingDomains"):
    sys.exit("PrivacyInfo.xcprivacy: the apps do not track and have no tracking domains")
key = "NSPrivacyCollectedDataType"
found = set()
for item in manifest.get(key + "s", []):
    found.add(item[key].removeprefix(key))
    if item.get(key + "Tracking") is not False or item.get(key + "Linked") is not True \
            or item.get(key + "Purposes") != [key + "PurposeAppFunctionality"]:
        sys.exit(f"PrivacyInfo.xcprivacy: {item[key]} must be linked, not tracking, for App Functionality only")
if found != expected:
    sys.exit(f"PrivacyInfo.xcprivacy declares {sorted(found) or 'no data'}, {name} sends {sorted(expected) or 'nothing'}")
print("Collected data types: " + (", ".join(sorted(found)) or "none"))
# Links each edition opens: COM42 joins com42:// calls, CAL42 subscribes to webcal(s):// calendars.
schemes = {s for t in info.get("CFBundleURLTypes", []) for s in t.get("CFBundleURLSchemes", [])}
links = {"OFF42": {"com42", "webcal", "webcals"}, "COM42": {"com42"}, "CAL42": {"webcal", "webcals"}}.get(name, set())
if schemes != links:
    sys.exit(f"{name}: URL schemes {sorted(schemes)} differ from the links its code opens {sorted(links)}")
EOF
if [ "$networked" = no ]; then
  # WKWebView here loads only in-memory pages (WebPage, file previews).
  if [ -n "$net$publisher" ]; then
    echo "Networking referenced, but $executable makes no network connections: $net$publisher"
    status=1
  else
    echo "No networking APIs referenced"
  fi
else
  echo "Networking (expected for $executable): $net"
  [ -n "$net" ] || { echo "  no networking API found: list $executable with the offline editions"; status=1; }
  case "$executable" in
    OFF42|COM42) [ -n "$publisher" ] || { echo "  the relay and Dannie ID addresses are missing"; status=1; } ;;
    *) [ -z "$publisher" ] || { echo "  $executable must not reach the publisher's relay or Dannie ID: $publisher"; status=1; } ;;
  esac
fi
[ $status -eq 0 ] && echo "App bundle checks passed"
exit $status
