#!/usr/bin/env bash
# Build cc-moss.app: a release build of the CCMoss target wrapped in an app
# bundle. Signed with CC_MOSS_SIGN_IDENTITY (Hardened Runtime + timestamp +
# AppleEvents entitlement) when set, or ad-hoc signed locally / in PR CI. The
# version is the Cargo workspace's, so the app and the CLI always match.
#
#   scripts/bundle.sh [--arch arm64|x86_64|universal] [--cli path/to/cc-moss]   → build/cc-moss.app
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
root="$(cd "$here/../.." && pwd)"
arch="native"
cli_bin="${CC_MOSS_CLI_BIN:-}"
while [[ $# -gt 0 ]]; do
  case "$1" in
    --arch)
      [[ $# -ge 2 ]] || { echo "bundle.sh: --arch requires a value" >&2; exit 2; }
      arch="$2"; shift 2 ;;
    --cli)
      [[ $# -ge 2 ]] || { echo "bundle.sh: --cli requires a path" >&2; exit 2; }
      cli_bin="$2"; shift 2 ;;
    *) echo "bundle.sh: unknown argument $1" >&2; exit 2 ;;
  esac
done

if [[ -n "$cli_bin" && ( ! -f "$cli_bin" || ! -x "$cli_bin" ) ]]; then
  echo "bundle.sh: --cli binary not found or not executable: $cli_bin" >&2
  exit 1
fi

version="$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -1)"
[[ -n "$version" ]] || { echo "bundle.sh: no version in Cargo.toml" >&2; exit 1; }
# CFBundleVersion takes only numbers: a pre-release (0.2.0-rc.1) is 0.2.0
# there, while CFBundleShortVersionString shows the whole version.
build_version="${version%%-*}"

build_args=(build -c release --product CCMoss)
case "$arch" in
  native) ;;
  arm64) build_args+=(--arch arm64) ;;
  x86_64) build_args+=(--arch x86_64) ;;
  universal) build_args+=(--arch arm64 --arch x86_64) ;;
  *) echo "bundle.sh: --arch must be arm64, x86_64 or universal" >&2; exit 2 ;;
esac
# CC_MOSS_BUILD_SYSTEM=native: SwiftPM's older build system, for a machine
# where the default one stalls (its SDK stat cache waits on FSEvents).
if [[ -n "${CC_MOSS_BUILD_SYSTEM:-}" ]]; then build_args+=(--build-system "$CC_MOSS_BUILD_SYSTEM"); fi
"$here/scripts/swift.sh" "${build_args[@]}"
bin_dir="$("$here/scripts/swift.sh" "${build_args[@]}" --show-bin-path)"

# Shown by macOS the first time cc-moss opens a session in a terminal.
automation_en="cc-moss opens your sessions in the terminal you picked, in a new window."
automation_zh="cc-moss 要在你选的终端里新开一个窗口，打开你的会话。"

app="$here/build/cc-moss.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$bin_dir/CCMoss" "$app/Contents/MacOS/cc-moss"
bundled_cli="$app/Contents/MacOS/cc-moss-cli"
if [[ -n "$cli_bin" ]]; then
  cp "$cli_bin" "$bundled_cli"
  chmod 755 "$bundled_cli"
fi
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleIdentifier</key><string>io.github.larrykoo711.cc-moss</string>
  <key>CFBundleName</key><string>cc-moss</string>
  <key>CFBundleDisplayName</key><string>cc-moss</string>
  <key>CFBundleURLTypes</key>
  <array><dict>
    <key>CFBundleURLName</key><string>io.github.larrykoo711.cc-moss</string>
    <key>CFBundleURLSchemes</key><array><string>cc-moss</string></array>
  </dict></array>
  <key>CFBundleExecutable</key><string>cc-moss</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleIconFile</key><string>AppIcon</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$build_version</string>
  <key>LSMinimumSystemVersion</key><string>14.0</string>
  <key>LSUIElement</key><true/>
  <key>LSApplicationCategoryType</key><string>public.app-category.developer-tools</string>
  <key>NSHumanReadableCopyright</key><string>MIT License</string>
  <key>CFBundleDevelopmentRegion</key><string>en</string>
  <key>CFBundleLocalizations</key><array><string>en</string><string>zh-Hans</string></array>
  <key>NSAppleEventsUsageDescription</key><string>$automation_en</string>
</dict>
</plist>
PLIST
# Finder, the notification banners and System Settings show this icon
# (scripts/make-icon.sh renders it from docs/assets/icon.svg).
cp "$here/Resources/AppIcon.icns" "$app/Contents/Resources/AppIcon.icns"
# The Automation prompt in the user's language.
mkdir -p "$app/Contents/Resources/en.lproj" "$app/Contents/Resources/zh-Hans.lproj"
printf '"NSAppleEventsUsageDescription" = "%s";\n' "$automation_en" > "$app/Contents/Resources/en.lproj/InfoPlist.strings"
printf '"NSAppleEventsUsageDescription" = "%s";\n' "$automation_zh" > "$app/Contents/Resources/zh-Hans.lproj/InfoPlist.strings"
# The site's changelog: the "what's new" card after an upgrade reads this version's entry.
cp "$root/site/src/changelog.json" "$app/Contents/Resources/changelog.json"
# Welcome onboarding bespoke transparent artwork assets.
if [[ -d "$here/Resources/welcome-art" ]]; then
  cp -R "$here/Resources/welcome-art" "$app/Contents/Resources/welcome-art"
fi
bundle_id="io.github.larrykoo711.cc-moss"
sign_identity="${CC_MOSS_SIGN_IDENTITY:--}"
entitlements="$here/Resources/entitlements.plist"
# Inside-out signing (Apple TN3161): sign any nested executable first with the
# app's bundle identifier so the app and bundled CLI share one TCC identity,
# then seal the outer bundle.
if [[ "$sign_identity" == "-" || -z "$sign_identity" ]]; then
  if [[ -f "$bundled_cli" ]]; then
    codesign --force --identifier "$bundle_id" --sign - --timestamp=none "$bundled_cli"
  fi
  codesign --force --sign - --timestamp=none "$app"
else
  sign_args=(
    --force
    --options runtime
    --timestamp
    --entitlements "$entitlements"
    --sign "$sign_identity"
  )
  if [[ -n "${CC_MOSS_KEYCHAIN:-}" ]]; then
    sign_args+=(--keychain "$CC_MOSS_KEYCHAIN")
  fi
  if [[ -f "$bundled_cli" ]]; then
    codesign "${sign_args[@]}" --identifier "$bundle_id" "$bundled_cli"
  fi
  codesign "${sign_args[@]}" "$app"
fi
echo "$app"
