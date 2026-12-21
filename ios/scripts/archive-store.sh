#!/bin/bash
# Archive selected store apps, or all seven by default. The App Store export requires
# IOS_TEAM_ID and IOS_PROFILES_DIR containing <App>.mobileprovision per app.
set -euo pipefail
cd "$(dirname "$0")/../.."
out=${IOS_STORE_OUTPUT:-build/store-ios}
project=${IOS_XCODE_PROJECT:-ios/OFF42.xcodeproj}
derived=${IOS_DERIVED_DATA:-"$out/dd"}
mkdir -p "$out/archives" "$out/logs" "$derived"
if [ "$#" -eq 0 ]; then set -- DOC42 XLS42 PPT42 PDF42 IMG42 SCN42 LBL42; fi
for app in "$@"; do
  case "$app" in DOC42|XLS42|PPT42|PDF42|IMG42|SCN42|LBL42|COM42) ;; *) echo "Unknown store app: $app" >&2; exit 1 ;; esac
  id="cc.off42.$(echo "$app" | tr '[:upper:]' '[:lower:]')"
  archive="$out/archives/$app.xcarchive"
  options="$out/$app-export.plist"
  signing=(CODE_SIGNING_ALLOWED=NO CODE_SIGNING_REQUIRED=NO CODE_SIGN_IDENTITY=)
  if [[ -n "${IOS_TEAM_ID:-}" || -n "${IOS_PROFILES_DIR:-}" ]]; then
    : "${IOS_TEAM_ID:?Provide the team owning the distribution certificate}"
    : "${IOS_PROFILES_DIR:?Provide a directory containing the registered app profiles}"
    profile="$IOS_PROFILES_DIR/$app.mobileprovision"
    plist=$(security cms -D -i "$profile")
    actual=$(plutil -extract Entitlements.application-identifier raw -o - - <<<"$plist")
    [[ "$actual" == "$IOS_TEAM_ID.$id" ]] || { echo "$app: provisioning profile belongs to $actual" >&2; exit 1; }
    uuid=$(plutil -extract UUID raw -o - - <<<"$plist")
    profile_name=$(plutil -extract Name raw -o - - <<<"$plist")
    profiles="$HOME/Library/Developer/Xcode/UserData/Provisioning Profiles"
    mkdir -p "$profiles"
    if [ -f "$profiles/$uuid.mobileprovision" ]; then
      cmp -s "$profile" "$profiles/$uuid.mobileprovision" || { echo "$app: installed profile UUID conflicts" >&2; exit 1; }
    else
      install -m 600 "$profile" "$profiles/$uuid.mobileprovision"
    fi
    signing=(CODE_SIGN_STYLE=Manual DEVELOPMENT_TEAM="$IOS_TEAM_ID" "CODE_SIGN_IDENTITY=Apple Distribution" PROVISIONING_PROFILE_SPECIFIER="$profile_name")
    cp ios/ExportOptions.plist "$options"
    plutil -replace teamID -string "$IOS_TEAM_ID" "$options"
    /usr/libexec/PlistBuddy -c "Delete :provisioningProfiles:cc.off42.office" "$options"
    /usr/libexec/PlistBuddy -c "Add :provisioningProfiles:$id string $uuid" "$options"
  fi
  version=(-jobs "${OFF42_BUILD_JOBS:-4}")
  if [ -n "${IOS_BUILD_NUMBER:-}" ]; then version+=(CURRENT_PROJECT_VERSION="$IOS_BUILD_NUMBER"); fi
  echo "Archiving $app"
  xcodebuild -project "$project" -scheme "$app" -configuration Release \
    -destination generic/platform=iOS -derivedDataPath "$derived" -archivePath "$archive" \
    "${version[@]}" "${signing[@]}" archive > "$out/logs/$app.log" 2>&1 \
    || { tail -n 55 "$out/logs/$app.log"; exit 1; }
  bundle="$archive/Products/Applications/$app.app"
  sh ios/scripts/check-app-bundle.sh "$bundle"
  if [ -n "${IOS_TEAM_ID:-}" ]; then
    codesign --verify --strict "$bundle"
    xcodebuild -exportArchive -archivePath "$archive" -exportOptionsPlist "$options" -exportPath "$out/ipa/$app"
    bash ios/scripts/check-store-ipa.sh "$out/ipa/$app/$app.ipa" "$app" "$IOS_TEAM_ID"
  fi
done
