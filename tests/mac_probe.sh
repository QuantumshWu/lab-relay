#!/bin/bash
# What macOS does with an app that comes from the internet: bash tests/mac_probe.sh <LabTwin-macos.zip> <folder for the pictures>
set -u
[ "${GITHUB_ACTIONS:-}" = true ] || { echo 'Only for a Mac that is thrown away afterwards.'; exit 1; }
here=$(cd "$(dirname "$0")" && pwd); zip=$1; mkdir -p "$2"; out=$(cd "$2" && pwd); app="$HOME/Downloads/LabTwin.app"
say(){ printf '\n== %s\n' "$*"; }
within(){ perl -e 'alarm shift; exec @ARGV or exit 127' "$@"; }
look(){ within 40 osascript -l JavaScript "$here/mac_look.js" "$@" 2>&1; }
flag(){ xattr -w com.apple.quarantine "$1;$(printf %x "$(date +%s)");Safari;$(uuidgen)" "$app"; }
opened(){
  within 25 open "$app" & sleep 9; pgrep -fl 'LabTwin.app/Contents/MacOS/LabTwin'; look front | head -6; screencapture -x "$out/$1.png"
  p=$(pgrep -f 'LabTwin.app/Contents/MacOS/LabTwin' | head -1)
  if [ -n "$p" ]; then place=$(ps -o comm= -p "$p"); echo "place: $place"; security translocate-original-path "${place%/Contents/MacOS/LabTwin}"; echo "code $?"; fi
  pkill -f 'LabTwin.app/Contents/MacOS/LabTwin'
  within 10 osascript -e 'tell application "System Events" to tell process "CoreServicesUIAgent" to click button "Done" of window 1' 2>&1 | head -1; sleep 1; kill %1 2>/dev/null; wait 2>/dev/null
}
sw_vers; rm -rf "$app"; ditto -x -k "$zip" "$HOME/Downloads"
for f in 00c1 00c3; do say "flag $f"; flag $f; security translocate-policy-check "$app"; opened $f; xattr -p com.apple.quarantine "$app"; done
say "allowed by a rule"; flag 0081
sudo spctl --add --label LabTwinTest "$app" 2>&1 | head -3; opened rule
say "without the gate"; flag 0081; sudo spctl --global-disable 2>&1 | head -3; spctl --status; opened gate
say "the way of a person"; flag 0081; within 25 open "$app" & sleep 6
within 10 osascript -e 'tell application "System Events" to tell process "CoreServicesUIAgent" to click button "Done" of window 1' 2>&1 | head -1
sudo dscl . -passwd "/Users/$USER" probe-only 2>&1 | head -2
open "x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?Security"; sleep 9; screencapture -x "$out/settings1.png"
within 60 osascript -l JavaScript - <<'JS' 2>&1 | head -60
const events=Application("System Events"),p=events.processes.byName("System Settings")
const get=(e,k)=>{try{const v=e[k]();return v==null?"":String(v)}catch{return ""}}
let list=[];try{list=p.windows[0].entireContents()}catch(e){console.log(e)}
let hit=null;for(const e of list){const t=[get(e,"title"),get(e,"description"),get(e,"value")].filter(Boolean).join(" | ");if(/LabTwin|Open Anyway|Allow/.test(t))console.log(get(e,"role")+"  "+t);if(/Open Anyway/.test(t)&&/Button/.test(get(e,"role")))hit=e}
if(hit){hit.click();"clicked"}else "no button, "+list.length
JS
sleep 4; screencapture -x "$out/settings2.png"; look front
exit 0
