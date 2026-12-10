#!/usr/bin/env bash
# Build cc-moss.app, put it in /Applications and start it. Notifications
# only work for an app that lives in an Applications folder, and tools that
# drive apps on screen (computer use) only find apps in /Applications (see
# .sdd/archive/20261017-002-menubar/notes/probes.md), so testing from build/ is not enough.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
root="$(cd "$here/../.." && pwd)"
cli_bin="${CC_MOSS_CLI_BIN:-}"
bundle_args=()
while [[ $# -gt 0 ]]; do
  case "$1" in
    --arch)
      [[ $# -ge 2 ]] || { echo "dev-install.sh: --arch requires a value" >&2; exit 2; }
      bundle_args+=(--arch "$2"); shift 2 ;;
    --cli)
      [[ $# -ge 2 ]] || { echo "dev-install.sh: --cli requires a path" >&2; exit 2; }
      cli_bin="$2"; shift 2 ;;
    *) echo "dev-install.sh: unknown argument $1" >&2; exit 2 ;;
  esac
done
if [[ -z "$cli_bin" && -f "$root/target/release/cc-moss" && -x "$root/target/release/cc-moss" ]]; then
  cli_bin="$root/target/release/cc-moss"
fi
if [[ -n "$cli_bin" ]]; then
  bundle_args+=(--cli "$cli_bin")
fi
app="$("$here/scripts/bundle.sh" "${bundle_args[@]}" | tail -1)"
dest="/Applications/cc-moss.app"
# Quit the running copy and wait for it to go: opening while it is still
# shutting down fails with LaunchServices error -609. (Never `pkill cc-moss`:
# that name is also the CLI the hooks run.)
osascript -e 'tell application id "io.github.larrykoo711.cc-moss" to quit' >/dev/null 2>&1 || true
for _ in $(seq 1 50); do
  pgrep -f "/cc-moss\.app/Contents/MacOS/cc-moss($| )" >/dev/null || break
  sleep 0.1
done
# An older dev install lived in ~/Applications: one copy only.
rm -rf "$HOME/Applications/cc-moss.app"
rm -rf "$dest"
cp -R "$app" "$dest"
open "$dest"
echo "started $dest"
