# A LaTeX document from the standard input becomes a PDF in base64. tex.rs runs this in a container of its own.
set -eu
umask 077
export HOME=/tmp TEXMFVAR=/tmp/texmf-var TEXMFCONFIG=/tmp/texmf-config
export openin_any=p openout_any=p shell_escape=f
work=$(mktemp -d /tmp/report.XXXXXXXX)
cd "$work"
head -c 150001 > main.tex
test -s main.tex && test "$(wc -c <main.tex)" -le 150000 || { echo 'Invalid source size' >&2;exit 5; }
# What a pass leaves for the next one: labels, contents, positions. Without the lines that every document writes.
left() {
  find . -type f ! -name '*.tex' ! -name '*.log' ! -name '*.pdf' -exec cat {} + |
    grep -vE '^\\(relax|providecommand|gdef \\@abspage@last|HyPL@Entry\{0<</S/D>>\}|ttl@finishall|@writefile)' | cksum
}
known=$(left)
# The number of pages is among those lines. Only this command shows the one of the pass before, and LaTeX gives no warning.
! grep -q PreviousTotalPages main.tex || known=
for pass in 1 2 3; do
  if ! timeout -k 2 40 xelatex -no-shell-escape -file-line-error -halt-on-error -interaction=nonstopmode main.tex </dev/null >build.log 2>&1; then
    grep -m 2 -E '(^!|^(\./)?main\.tex:[0-9]+:|[Ee]rror:)' build.log |cut -c1-180 >&2
    exit 2
  fi
  # The PDF is final when the pass has read what it leaves.
  now=$(left)
  test "$now" != "$known" || break
  known=$now
done
if grep -Eq 'There were undefined references|There were undefined citations|Missing character: There is no' main.log; then
  echo 'Undefined references or missing glyphs. Check equation labels and font coverage.' >&2
  exit 3
fi
test -s main.pdf && test "$(wc -c <main.pdf)" -le 16000000 || { echo 'PDF exceeds 16 MB' >&2;exit 4; }
base64 -w0 main.pdf
