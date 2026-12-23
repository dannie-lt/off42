#!/bin/zsh
# DEVELOPER_ID='Developer ID Application: Name (TEAMID)' NOTARY_PROFILE=suite42 VERSION=1.0 scripts/sign_and_notarize.sh
# Defaults to all eleven direct-distribution apps. An optional list selects a subset.
# scripts/sign_and_notarize.sh --preview builds a local, explicitly labelled DMG without Apple credentials.
# --sign-only signs local DMG and per-app archives while notarization credentials are being set up.
# Files bearing -pending-notarization must complete Apple notarization before website release.
# RELEASE_DIR=build/dist selects the output directory. SKIP_BUILD=1 takes apps from APP_SOURCE_DIR (defaults to build).
# DMG=0 creates individual notarized and stapled app ZIPs. STAPLE_APPS=0 skips individual app tickets in DMG mode.
set -euo pipefail
cd "$(dirname "$0")/.."
ALL=(PDF42 DOC42 XLS42 IMG42 PPT42 SCN42 LBL42 EML42 COM42 CAL42 NOT42)
PREVIEW=0
SIGN_ONLY=0
case ${1:-} in
  --preview) PREVIEW=1; shift ;;
  --sign-only) SIGN_ONLY=1; shift ;;
esac
NOTARIZE=$(( ! PREVIEW && ! SIGN_ONLY ))
APPS=("$@")
(( $# )) || APPS=("${ALL[@]}")
for name in "${APPS[@]}"; do
  (( ${ALL[(Ie)$name]} )) || { print -u2 "Unknown app: $name"; exit 2; }
done
APPS=("${(@u)APPS}")
PROFILE=${NOTARY_PROFILE:-off42-notary}
MAKE_DMG=${DMG:-1}
APP_TICKETS=${STAPLE_APPS:-1}
DIST=${RELEASE_DIR:-build/dist}
VERSION=${VERSION:-$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' Resources/PDF42/Info.plist)}
[[ "$VERSION" == [0-9]* && "$VERSION" != *[^A-Za-z0-9._-]* ]] || { print -u2 'Invalid VERSION'; exit 2; }
if (( PREVIEW )); then
  [[ "$MAKE_DMG" == 1 ]] || { print -u2 '--preview requires DMG=1'; exit 2; }
else
  : "${DEVELOPER_ID:?Set DEVELOPER_ID to the full Developer ID Application certificate name in Keychain}"
  [[ "$DEVELOPER_ID" == 'Developer ID Application: '* ]] || { print -u2 'A Developer ID Application identity is required.'; exit 2; }
  security find-identity -v -p codesigning | grep -F -- "\"$DEVELOPER_ID\"" >/dev/null || {
    print -u2 'The selected Developer ID Application identity and private key are unavailable.'; exit 1; }
fi
mkdir -p "$DIST"
DIST=${DIST:A}
WORK=$(mktemp -d "$DIST/.off42-XXXXXXXX")
MOUNT="$WORK/mounted"
MOUNTED=0
cleanup() {
  if (( MOUNTED )); then hdiutil detach "$MOUNT" >/dev/null || { print -u2 "Still mounted: $MOUNT"; return 1; }; fi
  rm -rf "$WORK"
}
trap cleanup EXIT
STAGE="$WORK/image"
mkdir "$STAGE" "$MOUNT" "$WORK/output"
if [[ ${SKIP_BUILD:-} == 1 ]]; then
  source_dir=${APP_SOURCE_DIR:-build}
  for name in "${APPS[@]}"; do ditto "$source_dir/$name.app" "$STAGE/$name.app"; done
else
  if (( ${#APPS} == ${#ALL} )); then
    SUITE42_APP_STORE=0 SUITE42_BUILD_DIR="$STAGE" ./build.sh
  else
    for name in "${APPS[@]}"; do SUITE42_APP_STORE=0 SUITE42_BUILD_DIR="$STAGE" ./build.sh "$name"; done
  fi
fi
ARCH=$(lipo -archs "$STAGE/${APPS[1]}.app/Contents/MacOS/${APPS[1]}")
[[ "$ARCH" == arm64 || "$ARCH" == x86_64 ]] || { print -u2 "Unsupported release architecture: $ARCH"; exit 1; }
IMAGE_NAME="off42-$VERSION-$ARCH"
SUFFIX=""
if (( PREVIEW )); then SUFFIX="-unsigned-preview"; elif (( SIGN_ONLY )); then SUFFIX="-pending-notarization"; fi
IMAGE_NAME+="$SUFFIX"
new_output() {
  [[ ! -e "$DIST/$1" ]] || { print -u2 "File already exists: $DIST/$1. Use a fresh RELEASE_DIR."; exit 1; }
}
if [[ "$MAKE_DMG" == 1 ]]; then
  new_output "$IMAGE_NAME.dmg"
  CLI_NAME="off42-cli-$VERSION-macos-$ARCH"
  CLI_NAME+="$SUFFIX"
  CLI_ARCHIVE="$CLI_NAME.tar.gz"
  new_output "$CLI_ARCHIVE"
  CLI_TARGET=${OFF42_MAC_CARGO_TARGET_DIR:-rust/target}
  if [[ ${SKIP_BUILD:-} != 1 ]]; then
    cargo build --locked --release --manifest-path rust/Cargo.toml --target-dir "$CLI_TARGET" -p off42-cli
  fi
  cp "$CLI_TARGET/release/off42" "$STAGE/off42"
  lipo "$STAGE/off42" -verify_arch "$ARCH"
fi
typeset -A ZIP_NAMES
if (( ! PREVIEW )) && [[ "$MAKE_DMG" != 1 || "$APP_TICKETS" == 1 || "$SIGN_ONLY" == 1 ]]; then
  for name in "${APPS[@]}"; do
    zip_name="$name-$VERSION-$ARCH$SUFFIX.zip"
    if [[ "$MAKE_DMG" != 1 && "$NOTARIZE" == 1 ]]; then zip_name="$name.zip"; fi
    ZIP_NAMES[$name]="$zip_name"
    new_output "$zip_name"
  done
fi
SUMS="$IMAGE_NAME.sha256"
if [[ "$MAKE_DMG" != 1 ]] && (( ${#APPS} == 1 )); then
  SUMS="${APPS[1]}-$VERSION-$ARCH$SUFFIX.sha256"
fi
new_output "$SUMS"
notarize() {
  local report decision
  report=$(mktemp "$DIST/notary-$2-XXXXXXXX")
  xcrun notarytool submit "$1" --keychain-profile "$PROFILE" --wait --output-format json >"$report"
  decision=$(plutil -extract status raw -o - "$report")
  [[ "$decision" == Accepted ]] || { print -u2 "Notarization returned $decision. See $report"; return 1; }
}
sign() {
  local args=(--force --options runtime --timestamp --sign "$DEVELOPER_ID")
  [[ -n ${2:-} ]] && args+=(--entitlements "$2")
  codesign "${args[@]}" "$1"
}
for name in "${APPS[@]}"; do
  bundle="$STAGE/$name.app"
  [[ $(lipo -archs "$bundle/Contents/MacOS/$name") == "$ARCH" ]]
  expected=$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "Resources/$name/Info.plist")
  [[ $(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$bundle/Contents/Info.plist") == "$expected" ]]
  if (( ! PREVIEW )); then
    for framework in "$bundle"/Contents/Frameworks/*.framework(N); do sign "$framework"; done
    for helper in "$bundle"/Contents/Helpers/*(N); do sign "$helper" Resources/DeveloperID/P11Bridge42.entitlements; done
    for extension in "$bundle"/Contents/PlugIns/*.appex(N); do sign "$extension" Resources/QuickLook/Extension.entitlements; done
    entitlement="Resources/DeveloperID/$name.entitlements"
    if [[ -f "$entitlement" ]]; then sign "$bundle" "$entitlement"; else sign "$bundle"; fi
  fi
  codesign --verify --deep --strict "$bundle"
done
if [[ "$MAKE_DMG" == 1 ]] && (( ! PREVIEW )); then sign "$STAGE/off42"; fi
# Submit the signed products together. Staple and verify each ticket before
# creating the individual ZIPs and signing the final disk image.
if (( NOTARIZE )) && [[ "$MAKE_DMG" != 1 || "$APP_TICKETS" == 1 ]]; then
  ditto -c -k "$STAGE" "$WORK/off42-$VERSION-apps.zip"
  notarize "$WORK/off42-$VERSION-apps.zip" apps
fi
for name in "${APPS[@]}"; do
  bundle="$STAGE/$name.app"
  if (( NOTARIZE )) && [[ "$MAKE_DMG" != 1 || "$APP_TICKETS" == 1 ]]; then
    xcrun stapler staple "$bundle"
    xcrun stapler validate "$bundle"
    spctl --assess --type execute --verbose "$bundle"
  fi
  if [[ -n ${ZIP_NAMES[$name]:-} ]]; then
    archive="$WORK/output/${ZIP_NAMES[$name]}"
    ditto -c -k --keepParent "$bundle" "$archive"
    ditto -x -k "$archive" "$WORK/check-zip"
    codesign --verify --deep --strict "$WORK/check-zip/$name.app"
    if (( NOTARIZE )); then xcrun stapler validate "$WORK/check-zip/$name.app"; fi
  fi
done
if [[ "$MAKE_DMG" == 1 ]]; then
  ln -s /Applications "$STAGE/Applications"
  codesign --verify --strict "$STAGE/off42"
  image="$WORK/output/$IMAGE_NAME.dmg"
  hdiutil create -volname OFF42 -srcfolder "$STAGE" -fs HFS+ -format UDZO "$image"
  if (( ! PREVIEW )); then
    codesign --timestamp --sign "$DEVELOPER_ID" --identifier com.sfzorin.off42.dmg "$image"
    codesign --verify --strict "$image"
  fi
  if (( NOTARIZE )); then
    notarize "$image" dmg
    xcrun stapler staple "$image"
    xcrun stapler validate "$image"
    codesign --verify --strict "$image"
    spctl --assess --type open --context context:primary-signature --verbose "$image"
  fi
  hdiutil verify "$image"
  hdiutil attach -readonly -nobrowse -mountpoint "$MOUNT" "$image"
  MOUNTED=1
  for name in "${APPS[@]}"; do
    bundle="$MOUNT/$name.app"
    codesign --verify --deep --strict "$bundle"
    if (( NOTARIZE )); then
      if [[ "$APP_TICKETS" == 1 ]]; then xcrun stapler validate "$bundle"; fi
      spctl --assess --type execute --verbose "$bundle"
      if [[ "$APP_TICKETS" == 1 ]]; then syspolicy_check distribution "$bundle"; fi
    fi
  done
  [[ $(readlink "$MOUNT/Applications") == /Applications ]]
  cmp "$MOUNT/off42" "$STAGE/off42"
  codesign --verify --strict "$MOUNT/off42"
  "$MOUNT/off42" --help >/dev/null
  COPYFILE_DISABLE=1 tar -czf "$WORK/output/$CLI_ARCHIVE" -C "$MOUNT" off42
  hdiutil detach "$MOUNT"
  MOUNTED=0
fi
(cd "$WORK/output" && shasum -a 256 -- *(.) >"$WORK/$SUMS" && shasum -a 256 -c "$WORK/$SUMS")
# Hard-link only completed artifacts. link(2) never overwrites another build's file.
for artifact in "$WORK"/output/*(.); do ln "$artifact" "$DIST/${artifact:t}"; done
ln "$WORK/$SUMS" "$DIST/$SUMS"
print "Verified artifacts listed in $DIST/$SUMS"
