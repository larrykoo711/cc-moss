#!/usr/bin/env bash
# Check a built cc-moss.app before it ships: its version is the Cargo
# workspace's (the CLI and the app always match), it stays out of the Dock,
# it carries its icon and the changelog, and its signature (Developer ID or
# ad-hoc) holds.
#
#   scripts/check-bundle.sh [--require-cli] [--require-developer-id] [--require-stapled] [path/to/cc-moss.app]
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
root="$(cd "$here/../.." && pwd)"
require_cli="${CC_MOSS_REQUIRE_CLI:-0}"
require_dev_id="${CC_MOSS_REQUIRE_DEVELOPER_ID:-0}"
require_stapled="${CC_MOSS_REQUIRE_STAPLED:-0}"
app=""
while [[ $# -gt 0 ]]; do
  case "$1" in
    --require-cli) require_cli=1; shift ;;
    --require-developer-id) require_dev_id=1; shift ;;
    --require-stapled) require_stapled=1; shift ;;
    -*) echo "check-bundle: unknown flag $1" >&2; exit 2 ;;
    *)
      [[ -z "$app" ]] || { echo "check-bundle: unexpected argument $1" >&2; exit 2; }
      app="$1"
      shift
      ;;
  esac
done
app="${app:-$here/build/cc-moss.app}"
plist="$app/Contents/Info.plist"
fail() { echo "check-bundle: $*" >&2; exit 1; }

[[ -f "$plist" ]] || fail "no $plist (run scripts/bundle.sh first)"
read_key() { /usr/libexec/PlistBuddy -c "Print :$1" "$plist" 2>/dev/null || true; }

cargo="$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -1)"
[[ -n "$cargo" ]] || fail "no version in $root/Cargo.toml"
# The short version is the whole version (0.2.0-rc.1); CFBundleVersion must
# be plain numbers, so it is the part before any pre-release suffix (0.2.0).
have="$(read_key CFBundleShortVersionString)"
[[ "$have" == "$cargo" ]] || fail "CFBundleShortVersionString is '$have' but Cargo.toml says $cargo"
build="${cargo%%-*}"
have="$(read_key CFBundleVersion)"
[[ "$have" == "$build" ]] || fail "CFBundleVersion is '$have' but should be $build (Cargo.toml says $cargo)"
[[ "$have" =~ ^[0-9]+(\.[0-9]+)*$ ]] || fail "CFBundleVersion '$have' is not plain numbers"
[[ "$(read_key CFBundleIdentifier)" == "io.github.larrykoo711.cc-moss" ]] || fail "unexpected CFBundleIdentifier"
[[ "$(read_key LSUIElement)" == "true" ]] || fail "LSUIElement is not true: the app would show in the Dock"
icon="$(read_key CFBundleIconFile)"
[[ -n "$icon" ]] || fail "no CFBundleIconFile"
[[ -s "$app/Contents/Resources/$icon.icns" || -s "$app/Contents/Resources/$icon" ]] || fail "icon $icon is not in Contents/Resources"
[[ -x "$app/Contents/MacOS/cc-moss" ]] || fail "no executable at Contents/MacOS/cc-moss"
changelog="$app/Contents/Resources/changelog.json"
[[ -s "$changelog" ]] || fail "no changelog.json in Contents/Resources (the \"what's new\" card reads it)"
grep -q '"versions"' "$changelog" || fail "changelog.json has no versions"
codesign --verify --deep --strict "$app" || fail "the signature does not verify"
# Captured first: `grep -q` quitting early would fail the pipe under pipefail.
signature="$(codesign -dvvv "$app" 2>&1)"
if [[ "$require_dev_id" == "1" ]]; then
  [[ "$signature" == *"Authority=Developer ID Application:"* ]] || fail "expected Developer ID Application signature"
  [[ "$signature" != *"Signature=adhoc"* ]] || fail "unexpected ad-hoc signature"
  [[ "$signature" == *"flags=0x10000(runtime)"* ]] || fail "Hardened Runtime flag missing"
  [[ "$signature" == *"Timestamp="* ]] || fail "secure timestamp missing"
  entitlements="$(codesign -d --entitlements - --xml "$app" 2>/dev/null || true)"
  [[ "$entitlements" == *"com.apple.security.automation.apple-events"* ]] || fail "AppleEvents entitlement missing"
  sig_mode="Developer ID"
else
  if [[ "$signature" == *"Authority=Developer ID Application:"* ]]; then
    sig_mode="Developer ID"
  elif [[ "$signature" == *"Signature=adhoc"* ]]; then
    sig_mode="ad-hoc"
  else
    fail "not Developer ID or ad-hoc signed"
  fi
fi
if [[ "$require_stapled" == "1" ]]; then
  xcrun stapler validate "$app" >/dev/null || fail "notarization ticket not stapled"
  spctl --assess --type execute --verbose=2 "$app" >/dev/null 2>&1 || fail "Gatekeeper assessment failed"
  sig_mode="$sig_mode + notarized"
fi
cli="$app/Contents/MacOS/cc-moss-cli"
cli_note=""
if [[ "$require_cli" == "1" ]]; then
  [[ -e "$cli" ]] || fail "no bundled CLI at Contents/MacOS/cc-moss-cli"
fi
if [[ -e "$cli" || -L "$cli" ]]; then
  [[ -f "$cli" && ! -L "$cli" && -x "$cli" ]] || fail "Contents/MacOS/cc-moss-cli is not an executable file"
  codesign --verify --strict "$cli" || fail "bundled CLI signature does not verify"
  cli_sig="$(codesign -dvvv "$cli" 2>&1)"
  grep -qx 'Identifier=io.github.larrykoo711.cc-moss' <<<"$cli_sig" \
    || fail "bundled CLI missing expected Identifier=io.github.larrykoo711.cc-moss"
  if [[ "$require_dev_id" == "1" ]]; then
    [[ "$cli_sig" == *"Authority=Developer ID Application:"* ]] || fail "bundled CLI expected Developer ID Application signature"
    [[ "$cli_sig" != *"Signature=adhoc"* ]] || fail "bundled CLI unexpected ad-hoc signature"
    [[ "$cli_sig" == *"flags=0x10000(runtime)"* ]] || fail "bundled CLI Hardened Runtime flag missing"
    [[ "$cli_sig" == *"Timestamp="* ]] || fail "bundled CLI secure timestamp missing"
    cli_entitlements="$(codesign -d --entitlements - --xml "$cli" 2>/dev/null || true)"
    [[ "$cli_entitlements" == *"com.apple.security.automation.apple-events"* ]] || fail "bundled CLI AppleEvents entitlement missing"
  elif [[ "$cli_sig" != *"Authority=Developer ID Application:"* && "$cli_sig" != *"Signature=adhoc"* ]]; then
    fail "bundled CLI not Developer ID or ad-hoc signed"
  fi
  cli_note=", +cli"
fi
echo "check-bundle: ok ($cargo, $(lipo -archs "$app/Contents/MacOS/cc-moss"), $sig_mode$cli_note)"
