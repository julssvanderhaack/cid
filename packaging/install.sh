#!/bin/sh
# Instala Cid Text Editor para el usuario, en ~/.local: el programa, el icono
# y la entrada del menú de aplicaciones.
#   ./install.sh            instalar
#   ./install.sh --default  instalar y dejarlo como editor de texto por defecto
#   ./install.sh --remove   desinstalar
set -e
here=$(cd "$(dirname "$0")" && pwd)
bin="$HOME/.local/bin"
apps="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
icons="${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor"

if [ "$1" = "--remove" ]; then
    rm -f "$bin/cid" "$apps/cid.desktop" "$icons/scalable/apps/cid.svg" "$icons/512x512/apps/cid.png"
    command -v update-desktop-database >/dev/null && update-desktop-database "$apps" || true
    echo "Cid desinstalado."
    exit 0
fi

# El programa: junto a este script (en la release) o recién compilado (en el código).
if [ -x "$here/cid" ]; then
    src="$here/cid"
elif [ -x "$here/../target/release/cid" ]; then
    src="$here/../target/release/cid"
else
    echo "No encuentro el programa: compílalo antes con «cargo build --release»." >&2
    exit 1
fi

mkdir -p "$bin" "$apps" "$icons/512x512/apps"
install -m 755 "$src" "$bin/cid"
install -m 644 "$here/cid.png" "$icons/512x512/apps/cid.png"
rm -f "$icons/scalable/apps/cid.svg"
install -m 644 "$here/cid.desktop" "$apps/cid.desktop"
command -v update-desktop-database >/dev/null && update-desktop-database "$apps" || true
command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache -q -t "$icons" 2>/dev/null || true
echo "Cid instalado en $bin/cid (y en el menú de aplicaciones)."

if [ "$1" = "--default" ]; then
    types=$(sed -n 's/^MimeType=//p' "$here/cid.desktop" | tr ';' ' ')
    xdg-mime default cid.desktop $types
    echo "Cid es ahora el editor de texto por defecto."
fi
case ":$PATH:" in
    *":$bin:"*) ;;
    *) echo "Ojo: $bin no está en el PATH." ;;
esac
