#!/usr/bin/env bash
# Lanza una orden con tope de memoria. Compilar Cid pide varios GB: sin tope, un
# equipo con 8 se queda sin memoria y el sistema cierra programas, entre ellos
# el editor desde el que se compila.
#
#   pruebas/con-tope.sh cargo test
#   pruebas/con-tope.sh pruebas/revisar.sh
#
# El tope es la mitad de la memoria del equipo. Cerca de él la orden va más
# despacio y, si no le basta, cae ella sola. Lo pone systemd (254 o posterior);
# donde no lo haya, la orden se lanza igual y se avisa.

set -euo pipefail

if [ $# = 0 ]; then
    sed -n '2,11p' "$0" | sed 's/^# \{0,1\}//'
    exit 2
fi

# A systemd se le habla por el D-Bus de siempre, y la orden se queda con el
# suyo: en la pantalla aparte de Cid hay otro, y ahí systemd no está.
tope=(env -u DBUS_SESSION_BUS_ADDRESS systemd-run --user --scope --quiet --collect --expand-environment=no
    -p MemoryHigh=40% -p MemoryMax=50% -p MemorySwapMax=40% -p OOMPolicy=continue --)
bus=(env)
if [ -n "${DBUS_SESSION_BUS_ADDRESS:-}" ]; then bus+=("DBUS_SESSION_BUS_ADDRESS=$DBUS_SESSION_BUS_ADDRESS"); fi

# Con `exec` acaba siendo la propia orden: para Cid, «cargo» es que aún se está
# compilando, y un guion del proyecto, que el programa ya ha arrancado.
if "${tope[@]}" true 2>/dev/null; then
    exec "${tope[@]}" "${bus[@]}" nice -n 10 "$@"
fi
echo "con-tope.sh: aquí no se puede poner tope de memoria (falta systemd)" >&2
exec nice -n 10 "$@"
