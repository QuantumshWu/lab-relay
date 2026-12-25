#!/bin/bash
# Uses the built app like a person and takes pictures: bash tests/mac_look.sh LabTwin-macos.zip <folder for the pictures>
# Runs on a Mac of GitHub, without Docker, Feishu or any account. Look at the pictures and at log.txt afterwards.
set -u
[ "${GITHUB_ACTIONS:-}" = true ] || { echo 'Only for a Mac that is thrown away afterwards: this changes the shell profile and opens programs.'; exit 1; }
here=$(cd "$(dirname "$0")" && pwd); zip=$1; mkdir -p "$2"; out=$(cd "$2" && pwd); app="$HOME/Applications/LabTwin.app"; own="$HOME/own tools"
exec > >(tee "$out/log.txt") 2>&1
bad=0
say(){ printf '\n== %s\n' "$*"; }
within(){ perl -e 'alarm shift; exec @ARGV or exit 127' "$@"; }
try(){ local name=$1; shift; "$@"; local code=$?; echo "$([ $code = 0 ] && echo PASS || echo FAIL) ($code): $name"; [ $code = 0 ] || bad=1; }
look(){ within 90 osascript -l JavaScript "$here/mac_look.js" "$@" 2>&1; }
shot(){ sleep "${2:-1}"; local b; b=$(look bounds); case "$b" in *,*,*,*) screencapture -x -R "$b" "$out/$1.png";; *) screencapture -x "$out/$1.png";; esac; echo "picture $1 ($b)"; }
alive(){ pgrep -fl 'LabTwin.app/Contents/MacOS/LabTwin' | head -3 || true; }

say "this Mac"; sw_vers; uname -m; spctl --status
mkdir -p "$HOME/Applications"; rm -rf "$app"; ditto -x -k "$zip" "$HOME/Applications"
say "the app"; codesign -dv "$app" 2>&1 | head -12; codesign --verify --strict "$app" && echo signature fits; lipo -archs "$app/Contents/MacOS/LabTwin"; du -sh "$app"

say "clients of the person, known only to the login shell"
npm install --silent --global --prefix "$own" @openai/codex @anthropic-ai/claude-code 2>&1 | tail -3
export LABTWIN_TEST_PATH="$own/bin:$(dirname "$(command -v node)")"
printf '\necho "Welcome to this shell"\nexport PATH="%s:$PATH"\nexport no_proxy=example.org\n' "$own/bin" >> "$HOME/.zshrc"
PATH="$LABTWIN_TEST_PATH:$PATH" "$own/bin/codex" --version; "$own/bin/claude" --version

say "the program by itself"; bin="$app/Contents/MacOS/LabTwin"; cd "$here/.."
try "page, its connection to the program, two robots' files, going back, backup" within 60 "$bin" --self-test
try "pipe between the assistant and the window" within 100 python3 -B tests/bridge_e2e.py --exe "$bin"
try "Codex and Claude Code answer as the robot's model" env LABRELAY_CLAUDE_TEST="$own/bin/claude" perl -e 'alarm shift; exec @ARGV' 170 python3 -B tests/model_client.py "$bin"
try "Codex as the assistant: plan, command, question, report" within 100 python3 -B tests/local_codex.py "$bin"
try "Claude Code as the assistant, from the folder of the desktop app" within 130 python3 -B tests/local_claude.py "$bin" "$own/bin/claude"

look deny; say "as the Finder starts it, with next to nothing"
start(){ env -i HOME="$HOME" USER="$USER" LOGNAME="$USER" SHELL=/bin/zsh TMPDIR="$TMPDIR" PATH=/usr/bin:/bin:/usr/sbin:/sbin "$@"; }
time start "$bin" --list-agents
time start open "$app"
for n in $(seq 40); do case "$(look bounds)" in *,*) break;; esac; sleep 0.5; done
shot 01-first 4; look tree | head -60
screencapture -x "$out/02-desktop.png"
say "title bar"; look drag 60 40; look double; shot 02-large 1; look double
minimized(){ osascript -e 'tell application "System Events" to get value of attribute "AXMinimized" of window 1 of process "LabTwin"'; }
look bar maximize; shot 02-maximized 1; look bar maximize; look bar over; shot 02-over 0
look bar minimize; sleep 2; echo "minimized: $(minimized)"; open "$app"; sleep 2; echo "after opening again: $(minimized)"
say "menu"; osascript -e 'tell application "System Events" to tell process "LabTwin" to get name of every menu item of every menu of (menu bar items 2 thru -1 of menu bar 1)'

for page in 配置助手 机器人模型 管理 选择记忆与技能; do
  say "$page"; look click "$page"; shot "03-$page" 4; look tree | head -70; look close; sleep 1
done
say "a list"; look click 机器人模型; sleep 3; look click 模型; shot 03-list 1; look tree | sed -n "/PopUpButton  模型/,\$p" | head -24; look click 模型; look close; sleep 1
say "检查更新"; look click 管理; look click 检查更新; shot 03-update 8; look tree | grep -E "GitHub|版本|更新"; look close; sleep 1
say "部署"; look click 部署; shot 04-deploy 6; look tree | head -80; look close; sleep 1

say "typing, copying and pasting with Command"
look click 对话; printf 'pasted 温度 12 uK' | pbcopy; look key v command; look type " typed"; shot 05-paste 1; look key a command; look key c command; sleep 1; pbpaste; echo

say "ends: the button of the title bar, Command+M, the Dock, Command+Q"
look bar close; shot 05-bar-close 1; look close; sleep 1; echo "after the answer no: $(alive)"
look key m command; sleep 2; echo "minimized: $(minimized)"
start open "$app"; sleep 2; echo "minimized after opening again: $(minimized)"
shot 06-again 1; look key q command; sleep 3; echo "after Command+Q, with words not sent: $(alive)"
shot 07-question 1; look click 关闭; sleep 3; echo "after the answer: $(alive)"
pkill -f 'LabTwin.app/Contents/MacOS/LabTwin'; sleep 1

say "first opening of a downloaded copy"
mkdir -p "$HOME/Downloads/new"; ditto -x -k "$zip" "$HOME/Downloads/new"
xattr -w com.apple.quarantine "0081;$(printf %x "$(date +%s)");Safari;$(uuidgen)" "$HOME/Downloads/new/LabTwin.app"
open "$HOME/Downloads/new/LabTwin.app" & sleep 10; screencapture -x "$out/08-first-opening.png"
look front; open "x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?Security" & sleep 8; screencapture -x "$out/09-settings.png"
pkill -f 'LabTwin.app/Contents/MacOS/LabTwin'; kill %1 %2 2>/dev/null

say "files it made"; find "$HOME/Library/Application Support/LabTwin" "$HOME/LabTwin" -maxdepth 3 2>/dev/null | grep -v ChatUI/ | head -30
say "crashes"; ls "$HOME/Library/Logs/DiagnosticReports" 2>/dev/null; for f in "$HOME/Library/Logs/DiagnosticReports"/LabTwin*; do [ -f "$f" ] && head -c 6000 "$f"; done
echo "done, $bad"; exit $bad
