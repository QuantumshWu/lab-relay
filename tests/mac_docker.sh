#!/bin/bash
# Robots on a Mac with a real Linux engine: bash tests/mac_docker.sh LabTwin-macos.zip <folder for the log> <folder with a kept engine>
# bash tests/mac_docker.sh keep <folder>: puts the engine with the image of the robots there, for the next trial.
# A Mac of GitHub has no Docker Desktop. Colima, which is free, stands in for it at the places where Docker Desktop is.
set -u
[ "${GITHUB_ACTIONS:-}" = true ] || { echo 'Only for a Mac that is thrown away afterwards.'; exit 1; }
if [ "$1" = keep ]; then
  export PATH="$HOME/engine/bin:$PATH" DOCKER_HOST="unix://$HOME/.colima/default/docker.sock"; docker images --format '{{.Repository}}:{{.Tag}} {{.Size}}'; docker images -q | grep -q . || exit 0
  docker ps -aq | xargs docker rm -f >/dev/null 2>&1; docker volume prune -af; docker network prune -f; colima stop; mkdir -p "$2"
  time tar -C "$HOME" --exclude '*.sock' -cf - engine .docker .colima | zstd -T0 -3 -q -o "$2/engine.tar.zst"; ls -la "$2"; exit 0
fi
here=$(cd "$(dirname "$0")" && pwd); kept=${3:-/nowhere}/engine.tar.zst; zip=$1; mkdir -p "$2"; out=$(cd "$2" && pwd); app="$HOME/Applications/LabTwin.app"; bin="$app/Contents/MacOS/LabTwin"
exec > >(tee "$out/log.txt") 2>&1
say(){ printf '\n== %s\n' "$*"; }
cd "$here/.."; mkdir -p "$HOME/Applications"; ditto -x -k "$zip" "$HOME/Applications"
say "without Docker"; "$bin" --check-host
if [ -f "$kept" ]; then
  say "engine of an earlier trial"; time zstd -dc "$kept" | tar -C "$HOME" -xSf -; export PATH="$HOME/engine/bin:$PATH"; time colima start 2>&1 | tail -5
else
say "engine"
# Ready-made programs. Homebrew compiles them on this Mac for a quarter of an hour.
mkdir -p "$HOME/engine/bin" "$HOME/.docker/cli-plugins"
get(){ curl -fsSL --retry 3 -o "$HOME/engine/$1" "$2" && echo "$3  $HOME/engine/$1" | shasum -a 256 -c -; }
time { get colima https://github.com/abiosoft/colima/releases/download/v0.10.3/colima-Darwin-x86_64 3082737fe8a98afda11cba7d9a20b6e56fe80c6153464beda04bec630758770b
  get lima.tgz https://github.com/lima-vm/lima/releases/download/v2.3.1/lima-2.3.1-Darwin-x86_64.tar.gz 56a2c9f6a78267d333ebd48da3e254898dc5dce81eb16757e8908404de909baf
  get compose https://github.com/docker/compose/releases/download/v5.8.1/docker-compose-darwin-x86_64 59ddcb7f6a077b2b11b361fca4c62a1de20fd44054ec6c98188c9bb993db4fbb
  curl -fsSL --retry 3 https://download.docker.com/mac/static/stable/x86_64/docker-29.10.2.tgz | tar -xz -C "$HOME/engine"; }
tar -xzf "$HOME/engine/lima.tgz" -C "$HOME/engine"
install -m 755 "$HOME/engine/colima" "$HOME/engine/docker/docker" "$HOME/engine/bin"; install -m 755 "$HOME/engine/compose" "$HOME/.docker/cli-plugins/docker-compose"
export PATH="$HOME/engine/bin:$PATH"
sysctl -n kern.hv_support hw.ncpu hw.memsize
time colima start --cpu 3 --memory 8 --disk 40 --mount-type virtiofs --vm-type vz 2>&1 | tail -20
fi
# This Linux is a virtual machine in another one. When it changes from one program to the next, old addresses stay in the cache
# there, and a program can read the memory of another one and crash. Without this kind of cache it cannot.
colima ssh -- grep -q nopcid /proc/cmdline || { say "one program at a time"
  colima ssh -- sudo sh -c 'echo "GRUB_CMDLINE_LINUX_DEFAULT=\"\$GRUB_CMDLINE_LINUX_DEFAULT nopcid\"" > /etc/default/grub.d/99-nopcid.cfg; update-grub >/dev/null 2>&1'
  colima stop 2>&1 | tail -1; colima start 2>&1 | tail -1; colima ssh -- cat /proc/cmdline; }
say "whose files"
# With Docker Desktop every program in a container is the owner of the files that this Mac shares, and so it is here.
colima ssh -- sudo sh -c 'command -v bindfs || { apt-get update && apt-get install -y bindfs; } >/dev/null 2>&1
systemd-run --quiet --unit=whose bindfs -f --mirror="0:10000:$(seq -s : 20000 20031)" --chown-ignore --chgrp-ignore "$1" "$1"
for i in $(seq 30); do findmnt -n -o FSTYPE "$1" | grep fuse && break; sleep 1; done; findmnt "$1"' sh "$HOME"
docker info 2>&1 | head -40 | grep -E "Server Version|Operating|Architecture|CPUs|Total Memory|ERROR|rror"
docker info >/dev/null 2>&1 || { echo "no engine here"; exit 3; }
say "where Docker Desktop has them"
# LabTwin only takes the engine of Docker Desktop, so the stand-in gives that name. Everything else is the real program.
sudo mkdir -p /Applications/Docker.app/Contents/Resources/bin /Applications/Docker.app/Contents/MacOS
printf '#!/bin/bash\nif [[ " $* " == *" info --format "* ]]; then "%s" "$@" | sed "s/|.*/|Docker Desktop/"; exit "${PIPESTATUS[0]}"; fi\nexec "%s" "$@"\n' "$(command -v docker)" "$(command -v docker)" | sudo tee /Applications/Docker.app/Contents/Resources/bin/docker >/dev/null
sudo chmod 755 /Applications/Docker.app/Contents/Resources/bin/docker
# Docker Desktop is open: LabTwin waits for an open one that takes its time.
printf '#!/bin/bash\nwhile sleep 60; do :; done\n' | sudo tee /Applications/Docker.app/Contents/MacOS/Docker >/dev/null; sudo chmod 755 /Applications/Docker.app/Contents/MacOS/Docker
/Applications/Docker.app/Contents/MacOS/Docker >/dev/null 2>&1 &
mkdir -p "$HOME/.docker/run"
ln -sf "$(docker context inspect --format '{{.Endpoints.docker.Host}}' | sed 's#^unix://##')" "$HOME/.docker/run/docker.sock"; ls -la "$HOME/.docker/run"
docker context use default >/dev/null
time "$bin" --check-host; uptime
say "a question on its whole way"; npm install --silent --global --prefix "$HOME/own tools" @openai/codex @anthropic-ai/claude-code 2>&1 | tail -3
python3 -B tests/mac_robot.py "$app" "$out" "$HOME/own tools/bin"; code=$?
uptime; say "two robots"; python3 -B tests/windows_runtime.py "$bin" || code=1
say "programs that crashed"; colima ssh -- sudo dmesg --ctime | grep -iE "segfault|general protection|trap |killed process" | cut -c1-260 | tail -20
echo "done, $code"; exit $code
