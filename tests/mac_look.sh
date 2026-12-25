#!/bin/bash
# Uses the built app like a person and takes pictures: bash tests/mac_look.sh LabTwin-macos.zip <folder for the pictures>
# Runs on a Mac of GitHub, without Docker, Feishu or any account. It does not decide anything. Look at the pictures and at log.txt.
set -u
[ "${GITHUB_ACTIONS:-}" = true ] || { echo 'Only for a Mac that is thrown away afterwards: this changes the shell profile and opens programs.'; exit 1; }
here=$(cd "$(dirname "$0")" && pwd); zip=$1; mkdir -p "$2"; out=$(cd "$2" && pwd); app="$HOME/Applications/LabTwin.app"
exec > >(tee "$out/log.txt") 2>&1
say(){ printf '\n== %s\n' "$*"; }
look(){ osascript -l JavaScript "$here/mac_look.js" "$@" 2>&1; }
shot(){ sleep "${2:-1}"; b=$(look bounds); screencapture -x ${b:+-R "$b"} "$out/$1.png"; echo "picture $1 ($b)"; }
alive(){ pgrep -fl 'LabTwin.app/Contents/MacOS/LabTwin' | head -3 || true; }

say "this Mac"; sw_vers; uname -m; spctl --status; csrutil status
mkdir -p "$HOME/Applications"; rm -rf "$app"; ditto -x -k "$zip" "$HOME/Applications"
say "the app"; codesign -dv "$app" 2>&1 | head -12; spctl -a -vv "$app"; lipo -archs "$app/Contents/MacOS/LabTwin"; du -sh "$app"
plutil -lint "$app/Contents/Info.plist"

say "clients of the person, known only to the login shell"
npm install --silent --global --prefix "$HOME/own tools" @openai/codex @anthropic-ai/claude-code 2>&1 | tail -3
printf '\necho "Welcome to this shell"\nexport PATH="$HOME/own tools/bin:$PATH"\nexport no_proxy=example.org\n' >> "$HOME/.zshrc"
"$HOME/own tools/bin/codex" --version; "$HOME/own tools/bin/claude" --version

say "as the Finder starts it, with next to nothing"
start(){ env -i HOME="$HOME" USER="$USER" LOGNAME="$USER" SHELL=/bin/zsh TMPDIR="$TMPDIR" PATH=/usr/bin:/bin:/usr/sbin:/sbin "$@"; }
time start "$app/Contents/MacOS/LabTwin" --check-host
time open "$app"
for n in $(seq 40); do [ -n "$(look bounds)" ] && break; sleep 0.5; done
shot 01-first 4; look tree | head -80
screencapture -x "$out/02-desktop.png"
say "menu"; osascript -e 'tell application "System Events" to tell process "LabTwin" to get name of every menu item of every menu of every menu bar item of menu bar 1'
say "the program sees"; ps -Eww -o command= -p "$(pgrep -f 'LabTwin.app/Contents/MacOS/LabTwin' | head -1)" | tr ' ' '\n' | grep -E '^(PATH|no_proxy|NO_PROXY|LABTWIN)' | head

for page in 详情 管理 选择记忆与技能; do
  say "$page"; look click "$page"; shot "03-$page" 3; look tree | head -60; look key $'\e'; sleep 1
done
say "settings of this Mac for the page"; osascript -e 'tell application "LabTwin" to activate'
look click 部署; shot 04-deploy 4; look tree | head -80

say "typing, copying and pasting with Command"
printf 'pasted 温度 12 uK' | pbcopy; look key v command; shot 05-paste 1; look key a command; look key c command; sleep 1; pbpaste; echo

say "ends: the red button's question, Command+Q, the Dock"
look key m command; sleep 2; echo "windows after minimizing: $(osascript -e 'tell application "System Events" to get value of attribute "AXMinimized" of window 1 of process "LabTwin"')"
open "$app"; sleep 2; echo "minimized after opening again: $(osascript -e 'tell application "System Events" to get value of attribute "AXMinimized" of window 1 of process "LabTwin"')"
shot 06-again 1
look key q command; sleep 2; echo "after Command+Q: $(alive)"; shot 07-quit 1
osascript -e 'tell application "LabTwin" to quit' & sleep 4; echo "after quit: $(alive)"; kill %1 2>/dev/null
pkill -f 'LabTwin.app/Contents/MacOS/LabTwin'; sleep 1

say "first opening of a downloaded copy"
mkdir -p "$HOME/Downloads/new"; ditto -x -k "$zip" "$HOME/Downloads/new"
xattr -w com.apple.quarantine "0081;$(printf %x "$(date +%s)");Safari;$(uuidgen)" "$HOME/Downloads/new/LabTwin.app"
open "$HOME/Downloads/new/LabTwin.app"; sleep 8; screencapture -x "$out/08-first-opening.png"
osascript -e 'tell application "System Events" to get name of every process whose visible is true'
pkill -f 'LabTwin.app/Contents/MacOS/LabTwin'

say "files it made"; find "$HOME/Library/Application Support/LabTwin" "$HOME/LabTwin" -maxdepth 3 2>/dev/null | grep -v ChatUI/ | head -30
say "crashes"; ls "$HOME/Library/Logs/DiagnosticReports" 2>/dev/null; for f in "$HOME/Library/Logs/DiagnosticReports"/LabTwin*; do [ -f "$f" ] && head -c 6000 "$f"; done
echo done
