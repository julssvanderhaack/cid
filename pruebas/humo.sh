#!/usr/bin/env bash
# Prueba de humo: abre cada fichero de una carpeta en un Cid de prueba, en un
# sway sin pantalla (no abre nada en tu escritorio), y comprueba que no se
# cae ni escribe «panicked». Deja una captura de cada uno.
#
#   python3 pruebas/raros.py /tmp/raros
#   pruebas/humo.sh target/debug/cid /tmp/raros
#
# Hace falta sway y grim. Usa una configuración y un estado propios (en una
# carpeta temporal): no toca los ajustes ni la sesión de verdad.
set -u
bin=$(readlink -f "$1"); dir=$(readlink -f "$2")
work=$(mktemp -d); trap 'kill "$sway" 2>/dev/null; rm -rf "$work"' EXIT
mkdir -p "$work/cfg" "$work/state" capturas-humo
printf 'output HEADLESS-1 resolution 1400x900\ndefault_border none\n' > "$work/sway.conf"
rt=${XDG_RUNTIME_DIR:-/run/user/$(id -u)}
before=$(ls "$rt" | grep '^wayland-[0-9]*$' | sort)
WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 sway -c "$work/sway.conf" >"$work/sway.log" 2>&1 &
sway=$!
sleep 2
wl=$(comm -13 <(echo "$before") <(ls "$rt" | grep '^wayland-[0-9]*$' | sort) | head -1)
[ -n "$wl" ] || { echo "no arranca sway"; exit 2; }
fail=0
for f in "$dir"/*; do
  n=$(basename "$f")
  WAYLAND_DISPLAY=$wl XDG_CONFIG_HOME=$work/cfg XDG_STATE_HOME=$work/state "$bin" "$f" >"$work/cid.log" 2>&1 &
  pid=$!
  sleep 4
  WAYLAND_DISPLAY=$wl grim "capturas-humo/$n.png" 2>/dev/null
  if ! kill -0 "$pid" 2>/dev/null; then
    echo "CAÍDO: $n"; tail -5 "$work/cid.log"; fail=1
  elif grep -q panicked "$work/cid.log"; then
    echo "PÁNICO: $n"; grep -A3 panicked "$work/cid.log" | head -5; fail=1
  else
    echo "bien: $n"
  fi
  kill "$pid" 2>/dev/null; wait "$pid" 2>/dev/null
done
[ $fail = 0 ] && echo "Todo bien." || echo "Hay fallos."
exit $fail
