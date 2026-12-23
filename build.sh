#!/bin/zsh
# Builds Suite42 apps into build/<App>.app.
#   ./build.sh                 # all apps
#   ./build.sh PDF42           # one app
#   ./build.sh PDF42 install   # and copy to /Applications
#   ./build.sh icons           # only redraw Resources/*/AppIcon.icns
# SUITE42_SWIFT_PRODUCTS_DIR repackages existing direct-distribution SwiftPM products without another Swift build.
# SUITE42_APP_STORE=1 compiles the sandboxed Mac App Store variant (Swift condition APP_STORE) in its own build
# folder, without the P11Bridge42 helper; scripts/build-app-store.sh sets it and finishes the bundles. Without it,
# every command below is the same as for the DMG.
set -euo pipefail
cd "$(dirname "$0")"

# The Mac App Store variant ships the seven editors only; mail, calendar, notes and calls are direct-distribution.
SUITE=(PDF42 DOC42 XLS42 IMG42 PPT42 SCN42 LBL42)
[[ "${SUITE42_APP_STORE:-}" == "1" ]] || SUITE+=(EML42 CAL42 NOT42 COM42)
ALL=($(for a in $SUITE; do [[ -d Sources/$a ]] && echo $a; done))

# App icons are drawn in code (scripts/make_icon.swift) and committed; redrawn when the script changes.
make_icon() {
  local RES="Resources/$1"
  if [[ ! -f "$RES/AppIcon.icns" || scripts/make_icon.swift -nt "$RES/AppIcon.icns" || "${2:-}" == "force" ]]; then
    swift scripts/make_icon.swift "$RES" "$1"
    iconutil -c icns "$RES/AppIcon.iconset" -o "$RES/AppIcon.icns"
    rm -rf "$RES/AppIcon.iconset"
    echo "Drew $RES/AppIcon.icns"
  fi
}
if [[ "${1:-}" == "icons" ]]; then
  for a in $ALL; do make_icon $a force; done
  exit 0
fi

APPS=(${1:-})
[[ -z "${1:-}" ]] && APPS=($ALL)
INSTALL=${2:-}
OUTPUT_DIR=${SUITE42_BUILD_DIR:-build}

# Quick Look extensions hosted by each app: "<kind> <content types…>" (kind: preview | thumbnail).
# Only formats macOS itself shows as plain text or not at all.
typeset -A QL_TYPES
QL_TYPES=(
  DOC42 "net.daringfireball.markdown"
  XLS42 "org.oasis-open.opendocument.spreadsheet org.oasis-open.opendocument.spreadsheet-template public.tab-separated-values-text"
)

if [[ "${SUITE42_APP_STORE:-}" == "1" ]]; then
  [[ "$INSTALL" == "install" ]] && { echo "The App Store variant is not installed by build.sh" >&2; exit 1; }
  store_scratch=${OFF42_STORE_SCRATCH:-.build/app-store}
  PRODUCTS="$store_scratch/release"
  store_jobs=()
  if [[ -n "${OFF42_BUILD_JOBS:-}" ]]; then
    store_jobs=(-j "$OFF42_BUILD_JOBS" -Xswiftc "-j$OFF42_BUILD_JOBS")
  fi
  store_sdk=$(xcrun --sdk macosx --show-sdk-version)
  store_minimum=$(/usr/libexec/PlistBuddy -c "Print :LSMinimumSystemVersion" Resources/DOC42/Info.plist)
  # SwiftPM otherwise records the deployment target as the SDK version in LC_BUILD_VERSION.
  sh scripts/build-mac.sh -c release --scratch-path "$store_scratch" "${store_jobs[@]}" -Xswiftc -DAPP_STORE \
    -Xswiftc -file-prefix-map -Xswiftc "$(pwd -P)/Sources=/off42/Sources" \
    -Xlinker -platform_version -Xlinker macos -Xlinker "$store_minimum" -Xlinker "$store_sdk"
else
  PRODUCTS=${SUITE42_SWIFT_PRODUCTS_DIR:-.build/release}
  if [[ -z ${SUITE42_SWIFT_PRODUCTS_DIR:-} ]]; then
    sh scripts/build-mac.sh -c release
  fi
fi

# P11Bridge42 hosts the user's smart-card PKCS#11 module out of process. It is universal so that an Intel-only module
# (e.g. AKİS builds without arm64) can run under Rosetta beside the Apple-silicon apps.
typeset -A P11_HOSTS
if [[ "${SUITE42_APP_STORE:-}" != "1" ]]; then
  P11_HOSTS=(DOC42 1 XLS42 1 PDF42 1)
  P11_DIR=$(mktemp -d)
  trap 'rm -rf "$P11_DIR"' EXIT
  for ARCH in arm64 x86_64; do
    swiftc -O -target $ARCH-apple-macos14 Sources/P11Bridge42/main.swift -o "$P11_DIR/P11Bridge42-$ARCH"
  done
  lipo -create "$P11_DIR/P11Bridge42-arm64" "$P11_DIR/P11Bridge42-x86_64" -output "$P11_DIR/P11Bridge42"
fi

# Strip the linker debug map only from the packaged copy, keeping symbols outside the app.
copy_executable() {
  local name="$1" dest="$2/$1"
  cp "$PRODUCTS/$name" "$dest"
  if [[ "${SUITE42_APP_STORE:-}" == 1 ]]; then
    xcrun strip -S "$dest"
  fi
}

# make_appex <App.app> <host> <kind: preview|thumbnail>
make_appex() {
  local APP=$1 HOST=$2 KIND=$3
  local BIN NAME POINT PRINCIPAL EXTRA
  if [[ $KIND == preview ]]; then
    BIN=QLPreview42; NAME="$HOST Preview"; POINT=com.apple.quicklook.preview; PRINCIPAL=PreviewProvider
    EXTRA="<key>QLIsDataBasedPreview</key><true/><key>QLSupportsSearchableItems</key><false/>"
  else
    BIN=QLThumbnail42; NAME="$HOST Thumbnail"; POINT=com.apple.quicklook.thumbnail; PRINCIPAL=ThumbnailProvider
    EXTRA="<key>QLThumbnailMinimumDimension</key><integer>0</integer>"
  fi
  local HOST_ID=$(/usr/libexec/PlistBuddy -c "Print :CFBundleIdentifier" "Resources/$HOST/Info.plist")
  local VERSION=$(/usr/libexec/PlistBuddy -c "Print :CFBundleShortVersionString" "Resources/$HOST/Info.plist")
  local BUILD=$(/usr/libexec/PlistBuddy -c "Print :CFBundleVersion" "Resources/$HOST/Info.plist")
  local COPYRIGHT=$(/usr/libexec/PlistBuddy -c "Print :NSHumanReadableCopyright" "Resources/$HOST/Info.plist")
  local TYPES=""
  for t in ${=QL_TYPES[$HOST]}; do TYPES+="<string>$t</string>"; done
  # Keep the extension's declared languages identical to its host app.
  local LOCALIZATIONS=$(/usr/libexec/PlistBuddy -x -c "Print :CFBundleLocalizations" "Resources/$HOST/Info.plist" | sed -n '/<array>/,/<\/array>/p')
  local X="$APP/Contents/PlugIns/$BIN.appex"
  mkdir -p "$X/Contents/MacOS" "$X/Contents/Resources"
  copy_executable "$BIN" "$X/Contents/MacOS"
  cp -R "$PRODUCTS/Suite42_Shared.bundle" "$X/Contents/Resources/"
  cat > "$X/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>CFBundleDevelopmentRegion</key><string>en</string>
	<key>CFBundleLocalizations</key>$LOCALIZATIONS
	<key>CFBundleDisplayName</key><string>$NAME</string>
	<key>CFBundleExecutable</key><string>$BIN</string>
	<key>CFBundleIdentifier</key><string>$HOST_ID.$KIND</string>
	<key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
	<key>CFBundleName</key><string>$NAME</string>
	<key>CFBundlePackageType</key><string>XPC!</string>
	<key>CFBundleShortVersionString</key><string>$VERSION</string>
	<key>CFBundleVersion</key><string>$BUILD</string>
	<key>CFBundleSupportedPlatforms</key><array><string>MacOSX</string></array>
	<key>LSMinimumSystemVersion</key><string>14.0</string>
	<key>NSHumanReadableCopyright</key><string>$COPYRIGHT</string>
	<key>NSExtension</key>
	<dict>
		<key>NSExtensionAttributes</key>
		<dict><key>QLSupportedContentTypes</key><array>$TYPES</array>$EXTRA</dict>
		<key>NSExtensionPointIdentifier</key><string>$POINT</string>
		<key>NSExtensionPrincipalClass</key><string>$PRINCIPAL</string>
	</dict>
</dict>
</plist>
PLIST
  plutil -lint -s "$X/Contents/Info.plist"
  # Extensions must be sandboxed or Quick Look ignores them.
  codesign --force -s - --entitlements Resources/QuickLook/Extension.entitlements "$X"
}

for APP_NAME in $APPS; do
  RES="Resources/$APP_NAME"
  make_icon $APP_NAME

  APP="$OUTPUT_DIR/$APP_NAME.app"
  rm -rf "$APP"
  mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
  copy_executable "$APP_NAME" "$APP/Contents/MacOS"
  cp "$RES/Info.plist" "$APP/Contents/"
  cp -R Resources/DesktopAbout/. "$APP/Contents/Resources/"
  cp "$RES/AppIcon.icns" "$APP/Contents/Resources/"
  # Pages an app serves itself (COM42's guest call page).
  for extra in "$RES"/*.html(N); do cp "$extra" "$APP/Contents/Resources/"; done
  cp -R "$PRODUCTS/Suite42_Shared.bundle" "$APP/Contents/Resources/"
  [[ -d $PRODUCTS/Suite42_$APP_NAME.bundle ]] && cp -R "$PRODUCTS/Suite42_$APP_NAME.bundle" "$APP/Contents/Resources/"
  if [[ $APP_NAME == COM42 ]]; then
    # The speech engine, without its headers.
    cp "$RES/SpeechLicenses.txt" "$APP/Contents/Resources/"
    mkdir -p "$APP/Contents/Frameworks"
    ditto "$PRODUCTS/CTranscribe.framework" "$APP/Contents/Frameworks/CTranscribe.framework"
    rm -rf "$APP/Contents/Frameworks/CTranscribe.framework"/{Headers,Modules,Versions/A/Headers,Versions/A/Modules}
    codesign --force -s - "$APP/Contents/Frameworks/CTranscribe.framework"
  fi
  if [[ -n "${P11_HOSTS[$APP_NAME]:-}" ]]; then
    mkdir -p "$APP/Contents/Helpers"
    cp "$P11_DIR/P11Bridge42" "$APP/Contents/Helpers/"
    codesign --force -s - "$APP/Contents/Helpers/P11Bridge42"
  fi
  if [[ -n "${QL_TYPES[$APP_NAME]:-}" ]]; then
    make_appex "$APP" $APP_NAME preview
    make_appex "$APP" $APP_NAME thumbnail
  fi
  # Not --deep: that would re-sign the extensions without their sandbox entitlements.
  if [[ -f "$RES/$APP_NAME.entitlements" ]]; then
    codesign --force -s - --entitlements "$RES/$APP_NAME.entitlements" "$APP"
  else
    codesign --force -s - "$APP"
  fi
  echo "Built $APP"

  if [[ "$INSTALL" == "install" ]]; then
    rm -rf /Applications/$APP_NAME.app
    cp -R "$APP" /Applications/
    /System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -f /Applications/$APP_NAME.app
    # Quick Look picks up the extensions of the registered copy.
    [[ -d /Applications/$APP_NAME.app/Contents/PlugIns ]] && pluginkit -a /Applications/$APP_NAME.app/Contents/PlugIns/*.appex 2>/dev/null || true
    echo "Installed /Applications/$APP_NAME.app"
  fi
done
