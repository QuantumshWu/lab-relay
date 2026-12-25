#!/bin/bash
# Robots on a Mac with a real Linux engine: bash tests/mac_docker.sh LabTwin-macos.zip <folder for the log>
# A Mac of GitHub has no Docker Desktop. Colima, which is free, stands in for it at the places where Docker Desktop is.
set -u
[ "${GITHUB_ACTIONS:-}" = true ] || { echo 'Only for a Mac that is thrown away afterwards.'; exit 1; }
here=$(cd "$(dirname "$0")" && pwd); zip=$1; mkdir -p "$2"; out=$(cd "$2" && pwd); app="$HOME/Applications/LabTwin.app"; bin="$app/Contents/MacOS/LabTwin"
exec > >(tee "$out/log.txt") 2>&1
say(){ printf '\n== %s\n' "$*"; }
cd "$here/.."; mkdir -p "$HOME/Applications"; ditto -x -k "$zip" "$HOME/Applications"
say "without Docker"; "$bin" --check-host
say "engine"; export HOMEBREW_NO_AUTO_UPDATE=1 HOMEBREW_NO_INSTALL_CLEANUP=1 HOMEBREW_NO_INSTALLED_DEPENDENTS_CHECK=1
time brew install --quiet colima docker docker-compose 2>&1 | tail -5
sysctl -n kern.hv_support hw.ncpu hw.memsize
time colima start --cpu 4 --memory 8 --disk 40 --mount-type sshfs --vm-type vz 2>&1 | tail -20
if ! docker info >/dev/null 2>&1; then
  colima delete --force 2>&1 | tail -2; brew install --quiet qemu lima-additional-guestagents 2>&1 | tail -3
  time colima start --cpu 4 --memory 8 --disk 40 --mount-type sshfs --vm-type qemu 2>&1 | tail -20
fi
docker info 2>&1 | head -40 | grep -E "Server Version|Operating|Architecture|CPUs|Total Memory|ERROR|rror"
docker info >/dev/null 2>&1 || { echo "no engine here"; exit 3; }
say "where Docker Desktop has them"
sudo mkdir -p /Applications/Docker.app/Contents/Resources/bin; sudo ln -sf "$(command -v docker)" /Applications/Docker.app/Contents/Resources/bin/docker
mkdir -p "$HOME/.docker/run" "$HOME/.docker/cli-plugins"; ln -sf "$(brew --prefix docker-compose)/bin/docker-compose" "$HOME/.docker/cli-plugins/docker-compose"
ln -sf "$(docker context inspect --format '{{.Endpoints.docker.Host}}' | sed 's#^unix://##')" "$HOME/.docker/run/docker.sock"; ls -la "$HOME/.docker/run"
docker context use default >/dev/null
"$bin" --check-host
say "image"; time "$bin" --prepare-image --confirmed
say "two robots"; python3 -B tests/windows_runtime.py "$bin"; code=$?
say "a question on its whole way"; npm install --silent --global --prefix "$HOME/own tools" @openai/codex @anthropic-ai/claude-code 2>&1 | tail -3
python3 -B tests/mac_robot.py "$app" "$out" "$HOME/own tools/bin" || code=1
echo "done, $code"; exit $code
