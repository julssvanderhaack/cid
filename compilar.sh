#!/usr/bin/env bash
# Compila Cid para Linux, para Windows o para los dos, del mismo código, y
# deja los paquetes en dist/.
#
#   ./compilar.sh            para Linux (lo mismo que ./compilar.sh linux)
#   ./compilar.sh windows    para Windows
#   ./compilar.sh todo       para los dos
#
# Las características de cada uno (ver [features] en Cargo.toml) son las de
# aquí abajo; se cambian sin tocar nada con variables (vacía: ninguna):
#
#   CID_LINUX="wayland" ./compilar.sh linux       sin instancia única
#   CID_WINDOWS="" ./compilar.sh windows          sin ninguna
#
# Windows se compila aquí si están rustup con el destino de Windows y
# cargo-xwin (o el de MinGW y su gcc); si no, en GitHub con el CI (el código
# que esté subido a la rama de ahora) y se baja el .zip.

set -euo pipefail
cd "$(dirname "$0")"

LINUX_FEATURES="${CID_LINUX-una-instancia wayland}"
WINDOWS_FEATURES="${CID_WINDOWS-una-instancia}"

version=$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)
mkdir -p dist

# Los argumentos de cargo para unas características.
features() {
    flags=(--no-default-features)
    if [ -n "$1" ]; then flags+=(--features "$1"); fi
}

linux() {
    echo "── Linux (características: ${LINUX_FEATURES:-ninguna})"
    features "$LINUX_FEATURES"
    cargo build --release --locked "${flags[@]}"
    local name="cid-$version-linux-$(uname -m)"
    rm -rf "dist/$name" "dist/$name.tar.gz"
    mkdir -p "dist/$name"
    cp target/release/cid README.md packaging/install.sh packaging/cid.desktop packaging/cid.png "dist/$name/"
    [ -f LICENSE ] && cp LICENSE "dist/$name/"
    tar czf "dist/$name.tar.gz" -C dist "$name"
    echo "   dist/$name.tar.gz"
}

has_target() {
    command -v rustup >/dev/null && rustup target list --installed 2>/dev/null | grep -qx "$1"
}

windows() {
    echo "── Windows (características: ${WINDOWS_FEATURES:-ninguna})"
    features "$WINDOWS_FEATURES"
    local name="cid-$version-windows-x86_64" target exe
    if has_target x86_64-pc-windows-msvc && command -v cargo-xwin >/dev/null; then
        target=x86_64-pc-windows-msvc
        cargo xwin build --release --locked --target "$target" "${flags[@]}"
    elif has_target x86_64-pc-windows-gnu && command -v x86_64-w64-mingw32-gcc >/dev/null; then
        # Con MinGW el .exe sale sin el icono (build.rs lo mete solo con MSVC).
        target=x86_64-pc-windows-gnu
        cargo build --release --locked --target "$target" "${flags[@]}"
    else
        windows_github "$name"
        return
    fi
    exe="target/$target/release/cid.exe"
    rm -rf "dist/$name" "dist/$name.zip"
    mkdir -p "dist/$name"
    cp "$exe" README.md "dist/$name/"
    [ -f LICENSE ] && cp LICENSE "dist/$name/"
    if command -v zip >/dev/null; then
        (cd dist && zip -qr "$name.zip" "$name")
    else
        (cd dist && bsdtar -a -cf "$name.zip" "$name")
    fi
    echo "   dist/$name.zip"
}

# Sin lo de compilar para Windows aquí: en GitHub, con el CI.
windows_github() {
    if ! command -v gh >/dev/null; then
        echo "Para Windows hace falta rustup con cargo-xwin, o gh para compilarlo en GitHub." >&2
        exit 1
    fi
    local branch head start id
    branch=$(git rev-parse --abbrev-ref HEAD)
    head=$(git rev-parse HEAD)
    git fetch -q origin "$branch" 2>/dev/null || true
    if ! git merge-base --is-ancestor "$head" "origin/$branch" 2>/dev/null; then
        echo "No se puede compilar aquí para Windows, y en GitHub se compila lo subido:" >&2
        echo "sube antes la rama ($branch) con git push." >&2
        exit 1
    fi
    if [ -n "$(git status --porcelain --untracked-files=no)" ]; then
        echo "   Ojo: hay cambios sin subir; en GitHub se compila lo que está subido ($branch)."
    fi
    echo "   En GitHub (no está lo de compilar para Windows aquí)…"
    start=$(date -u +%Y-%m-%dT%H:%M:%SZ)
    gh workflow run ci.yml --ref "$branch" -f sistemas=windows -f features="${WINDOWS_FEATURES:-ninguna}"
    id=""
    for _ in $(seq 30); do
        sleep 4
        id=$(gh run list --workflow ci.yml --branch "$branch" --event workflow_dispatch --limit 5 \
            --json databaseId,createdAt -q ".[] | select(.createdAt >= \"$start\") | .databaseId" | head -1)
        [ -n "$id" ] && break
    done
    if [ -z "$id" ]; then
        echo "No aparece la compilación en GitHub." >&2
        exit 1
    fi
    gh run watch "$id" --exit-status >/dev/null
    rm -f "dist/$1.zip" "dist/$1-setup.exe"
    gh run download "$id" -n cid-Windows -D dist
    echo "   dist/$1.zip y dist/$1-setup.exe (el instalador)"
}

case "${1:-linux}" in
    linux) linux ;;
    windows) windows ;;
    todo | los-dos | ambos) linux; windows ;;
    *)
        sed -n '2,18p' "$0" | sed 's/^# \{0,1\}//'
        exit 1
        ;;
esac
