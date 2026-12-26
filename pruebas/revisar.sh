#!/usr/bin/env bash
# Lo que se mira además de compilar y pasar las pruebas. Es lo mismo que hace
# el CI, así que si aquí pasa, allí también.
#
#   pruebas/revisar.sh              todo
#   pruebas/revisar.sh formato      cargo fmt (y la lista de los que faltan)
#   pruebas/revisar.sh clippy       ni un aviso
#   pruebas/revisar.sh variantes    que compile con cada característica: con
#                                   ninguna, con cada una sola y con todas
#
# El formato va poco a poco: `pruebas/sin-formato.txt` son los ficheros que aún
# no lo siguen, y solo puede menguar. Un fichero nuevo nace con formato, y uno
# de la lista que ya lo tenga se quita (aquí se quita solo; el CI lo pide).

set -euo pipefail
cd "$(dirname "$0")/.."

formato() {
    echo "── Formato"
    local list=pruebas/sin-formato.txt now fail=0
    now=$(cargo fmt -- --check -l 2>/dev/null | tr -d '\r' | sed "s#^$PWD/##" | LC_ALL=C sort -u || true)
    local fresh done
    fresh=$(LC_ALL=C comm -13 "$list" <(printf '%s\n' "$now") | sed '/^$/d')
    done=$(LC_ALL=C comm -23 "$list" <(printf '%s\n' "$now") | sed '/^$/d')
    if [ -n "$fresh" ]; then
        echo "Sin formato (se arregla con: rustfmt --edition 2021 <fichero>):"
        echo "$fresh" | sed 's/^/   /'
        fail=1
    fi
    if [ -n "$done" ]; then
        if [ -n "${CI:-}" ]; then
            echo "Ya tienen formato: hay que quitarlos de $list (lo hace pruebas/revisar.sh formato):"
            fail=1
        else
            echo "Ya tienen formato, se quitan de $list:"
            LC_ALL=C comm -12 "$list" <(printf '%s\n' "$now") > "$list.nuevo"
            mv "$list.nuevo" "$list"
        fi
        echo "$done" | sed 's/^/   /'
    fi
    [ $fail = 0 ] && echo "   bien (faltan $(wc -l < "$list") por pasar)"
    return $fail
}

clippy() {
    echo "── Clippy"
    cargo clippy --locked --all-targets -- -D warnings
}

variantes() {
    local all f
    all=$(awk '/^\[/ { on = ($0 == "[features]") } on && /^[a-z0-9_-]+ *=/ { print $1 }' Cargo.toml | grep -vx default)
    # En Windows solo que compile: lo que Clippy dice de su parte del código no
    # se puede mirar desde Linux.
    local what=(clippy) strict=(-- -D warnings)
    if [ "$(uname -s)" != Linux ]; then what=(check); strict=(); fi
    while IFS= read -r f; do
        echo "── Características: ${f:-ninguna}"
        cargo "${what[@]}" --locked --all-targets --no-default-features --features "$f" "${strict[@]}"
    done < <(echo; echo "$all"; echo $all)
}

case "${1:-todo}" in
    formato) formato ;;
    clippy) clippy ;;
    variantes) variantes ;;
    todo) formato; clippy; variantes ;;
    *) sed -n '2,15p' "$0" | sed 's/^# \{0,1\}//'; exit 2 ;;
esac
