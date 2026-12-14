#!/usr/bin/env bash
# Compila Cid desde este código, instala lo que haga falta y lo deja como
# programa por defecto para el texto, el código y los PDF.
#
#   ./instalar.sh               todo: dependencias, extras, compilar, instalar
#   ./instalar.sh --sin-extras  sin lo opcional (OCR, leer en voz alta, DNIe…)
#   ./instalar.sh --no-defecto  instalarlo sin hacerlo el programa por defecto
#
# Lo que hace falta para compilar (Rust, compilador de C, las bibliotecas de
# Wayland/X11) se instala con el gestor de paquetes (pacman, apt, dnf o
# zypper, con sudo). Los extras son para las herramientas de PDF:
#   tesseract (+ español)   reconocer texto (OCR)
#   espeak-ng               leer en voz alta
#   opensc, ccid, pcsclite  firmar con el DNIe u otras tarjetas
#   ghostscript             (para lo que venga: PDF/A, comprimir)

set -euo pipefail
cd "$(dirname "$0")"

extras=1
defecto=1
for a in "$@"; do
    case "$a" in
        --sin-extras) extras=0 ;;
        --no-defecto) defecto=0 ;;
        -h|--help) sed -n '2,15p' "$0"; exit 0 ;;
        *) echo "No entiendo «$a» (prueba --help)" >&2; exit 1 ;;
    esac
done

paso() { printf '\n\033[1;36m── %s\033[0m\n' "$1"; }
hay() { command -v "$1" >/dev/null 2>&1; }

# ---- 1. Dependencias -------------------------------------------------------------
paso "Dependencias"
if hay pacman; then
    base=(base-devel pkgconf fontconfig libxkbcommon wayland libx11 libxcursor libxrandr libxi mesa wl-clipboard)
    opc=(tesseract tesseract-data-spa tesseract-data-eng espeak-ng opensc ccid pcsclite ghostscript)
    hay cargo || base+=(rustup)
    sudo pacman -S --needed --noconfirm "${base[@]}"
    if [ $extras = 1 ]; then
        sudo pacman -S --needed --noconfirm "${opc[@]}" || echo "Ojo: algún extra no se pudo instalar (sigue sin él)."
    fi
elif hay apt-get; then
    base=(build-essential pkg-config libfontconfig1-dev libxkbcommon-dev libwayland-dev libx11-dev libxcursor-dev libxrandr-dev libxi-dev libgl1-mesa-dev wl-clipboard curl)
    opc=(tesseract-ocr tesseract-ocr-spa tesseract-ocr-eng espeak-ng opensc pcscd libccid ghostscript)
    sudo apt-get update
    sudo apt-get install -y "${base[@]}"
    if [ $extras = 1 ]; then
        sudo apt-get install -y "${opc[@]}" || echo "Ojo: algún extra no se pudo instalar (sigue sin él)."
    fi
elif hay dnf; then
    base=(gcc gcc-c++ make pkgconf-pkg-config fontconfig-devel libxkbcommon-devel wayland-devel libX11-devel libXcursor-devel libXrandr-devel libXi-devel mesa-libGL-devel wl-clipboard curl)
    opc=(tesseract tesseract-langpack-spa espeak-ng opensc pcsc-lite ccid ghostscript)
    sudo dnf install -y "${base[@]}"
    if [ $extras = 1 ]; then
        sudo dnf install -y "${opc[@]}" || echo "Ojo: algún extra no se pudo instalar (sigue sin él)."
    fi
elif hay zypper; then
    base=(gcc gcc-c++ make pkg-config fontconfig-devel libxkbcommon-devel wayland-devel libX11-devel libXcursor-devel libXrandr-devel libXi-devel Mesa-libGL-devel wl-clipboard curl)
    opc=(tesseract-ocr tesseract-ocr-traineddata-spanish espeak-ng opensc pcsc-lite pcsc-ccid ghostscript)
    sudo zypper --non-interactive install "${base[@]}"
    if [ $extras = 1 ]; then
        sudo zypper --non-interactive install "${opc[@]}" || echo "Ojo: algún extra no se pudo instalar (sigue sin él)."
    fi
else
    echo "No conozco el gestor de paquetes de este sistema: instala a mano Rust, un compilador de C y las bibliotecas de Wayland/X11."
fi

# El lector de tarjetas (DNIe): el servicio pcscd, si está.
if [ $extras = 1 ] && hay systemctl && systemctl list-unit-files pcscd.socket >/dev/null 2>&1; then
    sudo systemctl enable --now pcscd.socket || true
fi

# Rust: el de rustup (o el que ya hubiera).
if ! hay cargo; then
    if hay rustup; then
        rustup default stable
    else
        curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal
    fi
    # shellcheck disable=SC1091
    [ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"
fi
hay cargo || { echo "No se ha podido instalar Rust." >&2; exit 1; }

# ---- 2. Compilar -----------------------------------------------------------------
paso "Compilando (unos minutos, con el procesador a tope)"
cargo build --release --locked

# ---- 3. Instalar -----------------------------------------------------------------
paso "Instalando"
if [ $defecto = 1 ]; then
    # Con --default queda para el texto, el código y los PDF (la lista
    # MimeType de packaging/cid.desktop).
    ./packaging/install.sh --default
else
    ./packaging/install.sh
fi

paso "Listo"
echo "Cid $(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1) instalado. Ábrelo desde el menú o con «cid»."
