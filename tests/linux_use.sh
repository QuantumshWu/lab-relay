#!/bin/bash
# Installs the built archive as docs/linux.md says and uses it as a browser does: bash tests/linux_use.sh LabTwin-linux-x64.tar.gz
# Runs on a server of GitHub with its real Docker Engine, without Feishu or any account.
set -euo pipefail
[ "${GITHUB_ACTIONS:-}" = true ] || { echo 'Only for a server that is thrown away afterwards: this makes an account and a service.'; exit 1; }
pack=$(realpath "$1"); exe=/opt/labtwin/LabTwin; page=http://127.0.0.1:8737; jar=$(mktemp)
trap 'code=$?; [ $code = 0 ] || { systemctl status labtwin --no-pager || true; sudo journalctl -u labtwin --no-pager -n 50 || true; }' EXIT
say(){ printf '\n== %s\n' "$*"; }
code(){ curl -sS -o /dev/null -w '%{http_code}' "$@"; }
is(){ [ "$2" = "$3" ] || { echo "FAIL: $1: $2, not $3"; exit 1; }; echo "PASS: $1"; }
up(){ for _ in $(seq 60); do [ "$(code "$page/" 2>/dev/null || true)" = 403 ] && return; sleep 1; done; echo 'FAIL: it does not answer'; exit 1; }
ask(){ curl -sS -b "$jar" -H "Origin: $page" -H 'Content-Type: application/json' -d "$1" "$page/ipc"; }

say "another account, and one that may not use Docker"
sudo useradd --uid 10000 --create-home --shell /bin/bash labtwin
sudo install -d -o labtwin -g labtwin /opt/labtwin
sudo -u labtwin tar -xzf - -C /opt/labtwin < "$pack"
ldd $exe
if $exe; then echo 'FAIL: it runs for everybody'; exit 1; fi
{ sudo -Hu labtwin timeout 20 $exe 2>&1 || true; } | grep "没有权限使用 Docker"

say "the service"
sudo usermod -aG docker labtwin
sudo install -m 644 /opt/labtwin/labtwin.service /etc/systemd/system/
sudo systemctl daemon-reload; sudo systemctl enable --now labtwin; up
is "only this computer reaches it" "$(ss -Hltn 'sport = :8737' | awk '{print $4}')" 127.0.0.1:8737
is "its files are its own" "$(sudo stat -c %a:%U /home/labtwin/.local/share/LabTwin)" 700:labtwin

say "a browser"
url=$(sudo -Hu labtwin $exe --address | grep -o "$page/enter?[0-9a-f]*")
is "another name for this computer" "$(code -H 'Host: evil.example' "$url")" 403
is "let in" "$(code -c "$jar" "$url")" 303
is "only once" "$(code "$url")" 403
is "the page" "$(code -b "$jar" "$page/")" 200
is "another page asks" "$(code -b "$jar" -H 'Origin: http://127.0.0.1:1' -d '{"op":"list","seq":1}' "$page/ipc")" 403
ask '{"op":"list","seq":1,"args":{}}' | jq -e '.reply.seq==1 and .reply.value==[]'
ask '{"op":"probe","seq":2,"args":{}}' | tee /dev/stderr | jq -e '.reply.value|.engine and .compose and .docker=="Docker Engine"'
if sudo journalctl -u labtwin --no-pager | grep -E '[0-9a-f]{64}'; then echo 'FAIL: a key in the log'; exit 1; fi

say "the image and Claude Code"
sudo -Hu labtwin $exe --prepare-image --confirmed
ask '{"op":"brains.status","seq":3,"args":{}}'; echo

say "it comes back by itself, and the browser is still known"
sudo systemctl kill --kill-who=main --signal=KILL labtwin; sleep 2; up
is "the page" "$(code -b "$jar" "$page/")" 200
