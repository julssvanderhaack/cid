#!/bin/sh
# Mide Cid con ficheros grandes. Un proceso por caso y de uno en uno, para que
# ni el tiempo ni la memoria de uno estropeen los de otro.
#
#   pruebas/grandes.sh [ejecutable de pruebas] [caso...]
#
# Sin ejecutable, lo compila. Los casos son clase:MB (codigo, idiomas, latin1,
# largas, una). Los ficheros se quedan en target/medidas (se pueden borrar).
set -u
cd "$(dirname "$0")/.." || exit 1
case "${1:-}" in
  */*) bin=$1; shift ;;
  *) bin=$(CARGO_PROFILE_RELEASE_LTO=off cargo test --release --locked --no-run --message-format=json 2>/dev/null |
        sed -n 's/.*"executable":"\([^"]*\)".*/\1/p' | tail -1) ;;
esac
[ -x "$bin" ] || { echo "no se ha podido compilar" >&2; exit 1; }
[ $# -gt 0 ] || set -- codigo:1 idiomas:1 latin1:1 una:1 codigo:10 idiomas:10 latin1:10 largas:10 una:10 codigo:100 idiomas:100 largas:100 una:100 codigo:500
bad=0
for c in "$@"; do
  echo "== $c"
  # Con tope de memoria y de tiempo: un caso que no cabe no se lleva el equipo.
  ( ulimit -v 6000000; CID_GRANDE=$c timeout 60 "$bin" grandes::medir --exact --ignored --nocapture 2>&1 ) |
    grep -E '^(MEDIDA|DATO)|memory|panicked|test result: ok' || bad=1
done
exit $bad
