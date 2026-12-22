set -eu
umask 077
export HOME=/tmp TEXMFVAR=/tmp/texmf-var TEXMFCONFIG=/tmp/texmf-config
export openin_any=p openout_any=p shell_escape=f
work=$(mktemp -d /tmp/report.XXXXXXXX)
cd "$work"
cp /opt/hermes/plugins/lab_shell/labtwin.sty ./labtwin.sty
cp /opt/hermes/plugins/lab_shell/labtwin-plot.tex ./labtwin-plot.tex
head -c 150001 > main.tex
test -s main.tex && test "$(wc -c <main.tex)" -le 150000 || { echo 'Invalid source size' >&2;exit 5; }
for pass in 1 2 3; do
  if ! timeout -k 2 40 xelatex -no-shell-escape -file-line-error -halt-on-error -interaction=nonstopmode main.tex </dev/null >build.log 2>&1; then
    grep -m 2 -E '(^!|^(\./)?main\.tex:[0-9]+:|[Ee]rror:)' build.log |cut -c1-180 >&2
    exit 2
  fi
done
if grep -Eq 'There were undefined references|There were undefined citations|Missing character: There is no' main.log; then
  echo 'Undefined references or missing glyphs. Check equation labels and font coverage.' >&2
  exit 3
fi
test -s main.pdf && test "$(wc -c <main.pdf)" -le 16000000 || { echo 'PDF exceeds 16 MB' >&2;exit 4; }
base64 -w0 main.pdf
