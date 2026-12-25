#!/bin/bash
# What macOS does with an app that comes from the internet: bash tests/mac_probe.sh <LabTwin-macos.zip> <folder for the pictures>
set -u
[ "${GITHUB_ACTIONS:-}" = true ] || { echo 'Only for a Mac that is thrown away afterwards.'; exit 1; }
here=$(cd "$(dirname "$0")" && pwd); zip=$1; mkdir -p "$2"; out=$(cd "$2" && pwd); app="$HOME/Downloads/LabTwin.app"
say(){ printf '\n== %s\n' "$*"; }
look(){ osascript -l JavaScript "$here/mac_look.js" "$@" 2>&1; }
flag(){ xattr -w com.apple.quarantine "$1;$(printf %x "$(date +%s)");Safari;$(uuidgen)" "$app"; }
sw_vers; rm -rf "$app"; ditto -x -k "$zip" "$HOME/Downloads"
say "tools"; security help 2>&1 | grep -i transloc; spctl --status; spctl --assess -vv "$app"
for f in none 0081 0083 00c1 00c3 01c1; do
  say "flag $f"; xattr -d com.apple.quarantine "$app" 2>/dev/null; [ $f = none ] || flag $f
  security translocate-policy-check "$app"; security translocate-create "$app"; echo "code $?"
  open "$app"; sleep 6; pgrep -fl 'LabTwin.app/Contents/MacOS/LabTwin'; look front | head -4
  p=$(pgrep -f 'LabTwin.app/Contents/MacOS/LabTwin' | head -1)
  if [ -n "$p" ]; then place=$(ps -o comm= -p "$p"); echo "place: $place"; security translocate-original-path "${place%/Contents/MacOS/LabTwin}"; echo "code $?"; fi
  screencapture -x "$out/$f.png"; pkill -f 'LabTwin.app/Contents/MacOS/LabTwin'; sleep 1
  osascript -e 'tell application "System Events" to tell process "CoreServicesUIAgent" to click button "Done" of window 1' >/dev/null 2>&1
done
say "as root"; flag 0081; sudo security translocate-create "$app"; echo "code $?"
exit 0
