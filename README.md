# Cid Text Editor

**Editor de texto / IDE ligero y libre, escrito en Rust, para vibecodear.**

Cid es nativo (sin Electron), arranca al momento y trae lo necesario para
programar con ayuda de la IA: **Claude, GitHub Copilot, OpenCode, Codex y Gemini** en un panel que puede usar
como contexto el fichero y las líneas que tienes delante. Al acabar cada encargo
ves qué ha cambiado el agente y si compila y pasa las pruebas, y conservas cada
cambio o vuelves atrás. Todo, junto a un editor con autocompletado
y errores por LSP, terminal, git, comparador, compilar, ejecutar, depurar y
pruebas. También lee PDF y documentos de Word, tiene vista previa de Markdown,
sesiones SSH y unas notas con formato con su agenda. En español y en inglés,
con temas propios y todos los de Omarchy. Funciona en Linux y en Windows, y es
software libre (GPL-3.0).

![Cid con un proyecto en C: el agente ha hecho un cambio, las pruebas pasan y lo nuevo sale marcado en el editor](docs/capturas/manual-claude.png)

## Instalar

En Linux (x86_64), con la versión ya compilada de la
[última release](https://github.com/julssvanderhaack/cid/releases/latest):

```sh
tar xf cid-0.9.12-linux-x86_64.tar.gz
cd cid-0.9.12-linux-x86_64
./install.sh            # en ~/.local: el programa, el icono y la entrada del menú
```

En **Windows** (x86_64), con el instalador de la misma release,
`cid-0.9.12-windows-x86_64-setup.exe`. No hace falta ser administrador. Te
pregunta qué más quieres instalar: Git, Tesseract (leer PDF escaneados), OpenSC
(firmar con el DNIe) y los agentes de IA que uses. Los descarga de su sitio
oficial, así que hace falta internet; Tesseract, OpenSC, Copilot, Gemini CLI y
OpenCode pueden pedir permiso de administrador (los tres últimos, por lo que
necesitan: PowerShell 7 o Node.js). El instalador no va firmado: si Windows avisa, «Más
información» → «Ejecutar de todas formas». También está el `.zip`, sin
instalar nada. Cid se compila y se prueba en GitHub Actions, pero en Windows
está menos usado que en Linux.

O desde el código (hace falta [Rust](https://rustup.rs)):

```sh
cargo build --release
./packaging/install.sh  # instala target/release/cid
```

O todo de una vez: `./instalar.sh` instala lo que hace falta para compilar
(con pacman, apt, dnf o zypper, pidiendo sudo) y los extras de los PDF
(tesseract para el OCR, espeak-ng para leer en voz alta, opensc y pcscd para
el DNIe), compila, instala y deja Cid por defecto. `--sin-extras` se salta
lo opcional y `--no-defecto` no toca los programas por defecto.

`install.sh --default` lo deja además como programa por defecto para el
texto, el código y los PDF (`xdg-mime`). Para usarlo:

```sh
cid [carpetas y ficheros…]
```

Sin argumento abre la carpeta actual como proyecto. Con una carpeta, esa; con
ficheros (`cid notas.md src/*.rs`), cada uno en su pestaña y en su orden, con
el primero delante (el proyecto es la carpeta actual, o la primera carpeta que
se pase; cada carpeta más se abre en otra ventana).

Para depurar hace falta `gdb` o `lldb-dap` (C, C++, Ada, Fortran, Go,
Rust…); para Python, `debugpy` (`pip install debugpy`), y para JavaScript con
Node, js-debug (el `js-debug-dap-*.tar.gz` de
[vscode-js-debug](https://github.com/microsoft/vscode-js-debug/releases)
descomprimido en `~/.local/share/cid/js-debug`; también vale el de Mason o la
ruta en `CID_JS_DEBUG`).

Para compilarlo para Windows, o con otras opciones, mira
[Compilar para Linux, para Windows o para los dos](docs/funciones.md#compilar-para-linux-para-windows-o-para-los-dos).


# Guía de uso

Esta guía enseña, con capturas, todo lo que hace Cid: dónde está cada cosa y
cómo se usa. Cada capítulo se entiende solo. Casi todo se puede buscar también
por su nombre en la **paleta de órdenes** (Ctrl+Shift+P).

La guía va al día con el código. Lo que aún no está en la última release se
lista en [«Sin publicar»](CHANGELOG.md#sin-publicar); para tenerlo ya, compila
Cid [desde el código](#instalar).

- [1. Primeros pasos](#1-primeros-pasos)
- [2. La ventana](#2-la-ventana)
- [3. Abrir y guardar](#3-abrir-y-guardar)
- [4. Escribir y editar](#4-escribir-y-editar)
- [5. Buscar y moverse](#5-buscar-y-moverse)
- [6. Entender el código](#6-entender-el-código)
- [7. Ver documentos](#7-ver-documentos)
- [8. Comparar](#8-comparar)
- [9. Git](#9-git)
- [10. Compilar, ejecutar, depurar y probar](#10-compilar-ejecutar-depurar-y-probar)
- [11. La terminal](#11-la-terminal)
- [12. Imprimir y exportar](#12-imprimir-y-exportar)
- [13. Trabajar en otra máquina (SSH)](#13-trabajar-en-otra-máquina-ssh)
- [14. Notas y agenda](#14-notas-y-agenda)
- [15. El agente de IA](#15-el-agente-de-ia)
- [16. Ajustes](#16-ajustes)
- [17. Atajos de teclado](#17-atajos-de-teclado)


Más: [todas las funciones en detalle](docs/funciones.md) (con los ajustes y el
mapa del código) y [lo nuevo de cada versión](CHANGELOG.md).

---

## 1. Primeros pasos

### Abrir Cid

Desde el menú de aplicaciones, o desde una terminal:

```sh
cid                    # la carpeta en la que estás
cid ~/proyectos/web    # esa carpeta
cid notas.md main.c    # esos ficheros, cada uno en su pestaña
```

Si Cid ya está abierto, lo que le pidas se abre en el que hay, no en otro. `cid --new` arranca uno aparte.

Sin ningún fichero abierto, Cid enseña su logo y los atajos más útiles. A la izquierda está ya el explorador con la carpeta del proyecto.

![Cid recién abierto en una carpeta](docs/capturas/manual-bienvenida.png)

### ¿Confías en esta carpeta?

La primera vez que abres una carpeta, Cid pregunta si confías en ella.

![La pregunta de confianza al abrir una carpeta](docs/capturas/manual-confiar.png)

- **Confiar**: Cid arranca los servidores de lenguaje (autocompletado, errores, ir a la definición) y da formato al guardar. Esas herramientas leen la configuración del proyecto y pueden ejecutar código suyo, así que hazlo con carpetas que conozcas.
- **No, sin ellas**: se edita igual, pero sin esas ayudas.

La pregunta se quita en Ajustes → Ajustes del editor → «Preguntar si se confía en una carpeta…».

### Al salir

Cid no pregunta si quieres guardar. Al volver a abrir la carpeta están las mismas pestañas, también lo que no habías guardado y las «sin título». Se puede quitar en Ajustes.

---

## 2. La ventana

![La ventana de Cid con un proyecto abierto y la terminal](docs/capturas/manual-ventana.png)

De arriba abajo:

- **La barra de arriba.** El botón **Cid**, con el menú principal; el lápiz, con el menú **Edición**; guardar, imprimir, deshacer y rehacer; el ojo de la vista previa, si el fichero la tiene; el martillo (o ▶ en un script), para compilar y ejecutar; y `+` para un fichero nuevo. A la derecha, minimizar, maximizar y cerrar. La barra se arrastra para mover la ventana.
- **Las pestañas.** Cada fichero abierto, con un color según su tipo: código, cabeceras (`.h`) o documentos. Empiezan en la barra de arriba, a continuación de los botones; cuando ya no caben, las siguientes salen en una fila debajo. Con el panel «Pestañas» de la barra lateral abierto, van todas en él. Se arrastran para cambiarlas de sitio, y fuera de la ventana para llevarlas a otra.
- **La barra lateral**, a la izquierda, con su columna de iconos: explorador, pestañas, navegar, esqueletos, buscar, git, pruebas y notas.
- **El editor**, con la ruta y la función donde estás encima, el minimapa a la derecha y, a la izquierda de los números, las marcas de git.
- **La terminal o la salida**, abajo, cuando están abiertas.
- **La barra de estado.** A la izquierda, botones para la barra lateral, la terminal, la pantalla completa, la vista partida, ajustar las líneas largas y **Mostrar**; luego si el fichero está guardado, el botón **IA** de las sugerencias (en el código) y su ruta. A la derecha, la línea y la columna, la sangría, la codificación, el fin de línea, el servidor de lenguaje, la rama de git, los errores, el lenguaje, el zoom, lo que lleva cambiado el agente y el botón del **agente de IA**.

### El menú Cid

![El menú Cid](docs/capturas/manual-menu-cid.png)

Aquí están los ficheros (nuevo, plantillas, abrir, recientes), los proyectos con IA (empezar uno, preparar el que ya tienes y ver si está listo), el historial local y la línea de tiempo, imprimir y exportar, comparar, las sesiones remotas, las disposiciones, los procesos de Cid, el informe de diagnóstico, los ajustes y salir.

### El menú Edición

El lápiz de la barra de arriba abre las herramientas de edición, agrupadas: líneas, mayúsculas y minúsculas, sangría, plegar y marcadores, macros, tareas y depurar.

![El menú Edición con el submenú Líneas](docs/capturas/manual-menu-edicion.png)

### El botón Mostrar

El ojo de la barra de abajo, **Mostrar**, enciende y apaga lo que quieres tener a la vista: el minimapa, la cabecera fija, la ruta y los símbolos, las guías de sangría, los paréntesis de colores, las muestras de colores, los caracteres invisibles, los tipos deducidos, los valores al depurar, cuántas veces se usa cada función, las marcas y el autor de git, el ajuste de línea y las sugerencias (palabras, esqueletos e IA). El menú se abre hacia arriba y se queda abierto para cambiar varias cosas seguidas.

![El menú Mostrar](docs/capturas/manual-mostrar.png)

Los atajos se ven en el menú y se cambian en **Ajustes → Atajos de teclado**:

| Atajo | Qué |
|---|---|
| Ctrl+Alt+M | Minimapa |
| Ctrl+Alt+H | Cabecera fija |
| Ctrl+Alt+R | Ruta y símbolos |
| Ctrl+Alt+G | Guías de sangría |
| Ctrl+Alt+B | Paréntesis de colores |
| Ctrl+Alt+U | Caracteres invisibles |
| Ctrl+Alt+Y | Tipos deducidos |
| Ctrl+Alt+A | Autor de cada línea (git) |
| Alt+Z | Ajustar las líneas largas |
| Ctrl+Alt+W | Sugerir palabras al escribir |
| Ctrl+Alt+S | Sugerir esqueletos |
| Ctrl+Alt+I | Sugerencias de la IA |

### La vista partida

**Ctrl+\\** (o su botón abajo a la izquierda) pone otro fichero al lado. Un clic en un lado le da el teclado; la raya del medio se arrastra para cambiar el ancho.

![Dos ficheros lado a lado](docs/capturas/manual-dividir.png)

El **candado** de la cabecera del panel de la derecha ata los dos paneles: lo que desplaces en uno se desplaza igual en el otro. Sirve para comparar a ojo dos ficheros parecidos. Otro clic lo suelta.

![Los dos paneles desplazándose a la vez con el candado echado](docs/capturas/guia-candado.png)

### Disposiciones con nombre

Una disposición recuerda cómo tienes la ventana: la barra lateral (abierta o no, qué muestra y su ancho), la terminal y su alto, el panel del agente y su ancho, y la vista partida.

Colócalo todo a tu gusto y elige **Cid → Disposiciones → Guardar la disposición actual…**. Ponle un nombre, como «Programar con terminal» o «Escribir sin distracciones». Al elegirla en ese menú, la ventana vuelve a quedar así.

![El menú de disposiciones](docs/capturas/guia-disposiciones.png)

### Pantalla completa y varias ventanas

- **F11** pone toda la ventana a pantalla completa, o solo el editor; se elige en Ajustes → Apariencia.
- **Ctrl+Alt+N** abre otra ventana, con sus propias pestañas, carpeta y terminal. Una pestaña pasa de una ventana a otra arrastrándola, tal como está, con sus cambios sin guardar.

### Procesos de Cid

**Cid → Procesos de Cid…** enseña todo lo que Cid ha puesto en marcha (terminales, servidores de lenguaje, tareas y lo que se lanza desde ellas), con la CPU y la memoria de cada uno. **Parar** le pide que acabe y **Matar** lo cierra a la fuerza. Por ahora solo en Linux.

![La lista de procesos de Cid](docs/capturas/guia-procesos.png)

Si el equipo se queda sin memoria al compilar algo, el sistema puede cerrar esa compilación o al agente, pero Cid sigue abierto (en Linux con systemd 254 o posterior).

### Informe de diagnóstico

**Cid → Informe de diagnóstico…** junta lo que sirve para averiguar qué ha fallado: el sistema, los ajustes cambiados, los trabajos en segundo plano y los últimos fallos. No lleva nombres ni texto de tus ficheros, ni carpetas, ni lo hablado con la IA, ni contraseñas. Se abre como un documento sin guardar para que lo leas y borres lo que quieras; Cid no lo manda a ningún sitio.

---

## 3. Abrir y guardar

### El explorador

El primer icono de la barra lateral (Ctrl+Shift+E). Un clic abre el fichero. Arriba, junto al nombre de la carpeta, están sus botones:

![Los menús de la cabecera del explorador: cambiar de carpeta y ordenar](docs/capturas/manual-explorador-cabecera.png)

- **La carpeta**: abrir otra, volver a una reciente, subir a la de arriba, y ver u ocultar los archivos ocultos.
- **La «i»**: qué se ve a la derecha de cada fichero: la fecha en que se cambió, su tamaño o nada.
- **Las rayas**: ordenar por nombre, por fecha o por tipo, también al revés.
- **La flecha circular**: volver a leer la carpeta. No suele hacer falta: lo que crean o borran otros programas, y también el agente, sale solo.

El botón derecho en un fichero o una carpeta da el resto:

![El menú del explorador](docs/capturas/manual-explorador-menu.png)

Comparar, copiar, cortar y pegar, archivo o carpeta nuevos, renombrar, eliminar, añadir el fichero a la conversación con el agente, copiar su ruta y abrir la carpeta en el gestor de archivos del sistema.

### Abrir rápido

**Ctrl+P** busca entre todos los ficheros del proyecto. No hace falta escribir el nombre entero ni seguido: «ma» encuentra `Makefile`, `main.c` y `almacen.csv`.

![Abrir rápido buscando «ma»](docs/capturas/manual-abrir-rapido.png)

Dos trucos: `:25` va a la línea 25 del fichero abierto, y `#nombre` busca funciones y tipos.

### Abrir archivo

**Ctrl+O** abre el diálogo de Cid: lugares a la izquierda (inicio, documentos, el proyecto, recientes), filtro al escribir, columnas con el tamaño y la fecha, y Ctrl+clic para abrir varios a la vez. Ctrl+Shift+O abre una carpeta como proyecto.

En este diálogo, y en los de guardar y exportar, **Nueva carpeta** (Ctrl+Shift+N) crea una carpeta y entra en ella. El lápiz (F2) cambia el nombre de la carpeta elegida. También puedes hacerlo con el clic derecho en la lista.

![El diálogo de abrir archivo](docs/capturas/manual-abrir-archivo.png)

### Plantillas

**Cid → Plantillas…** enseña las plantillas de cada lenguaje: ficheros enteros (el `main` de C, la guarda de un `.h`…) y trozos de código (bucles, funciones, estructuras, pruebas). A la derecha se ve cómo quedaría. Las de fichero piden un nombre y lo crean; las demás se escriben donde está el cursor.

![La galería de plantillas](docs/capturas/manual-plantillas.png)

Puedes añadir las tuyas en `~/.config/cid/snippets.toml` y en `~/.config/cid/plantillas/`.

### Guardar

- **Ctrl+S** guarda; la flecha del botón de guardar tiene «Guardar como» y «Guardar todo».
- La barra de estado dice si el fichero está **Guardado** o **Sin guardar**.
- Junto a cada número de línea, una barrita **naranja** marca lo que has cambiado y no está guardado, y **verde** lo que ya se guardó.
- Cid lee UTF-8, Latin-1 (Windows-1252) y UTF-16, con fin de línea LF, CRLF o CR, y guarda en lo mismo que leyó; se cambia en la barra de estado.
- Si el fichero cambia en el disco por otro programa, Cid lo vuelve a leer solo. Si tú también lo habías cambiado, te deja elegir: mantener lo tuyo, comparar o recargar. También si cambió con Cid cerrado.
- Si no se puede guardar (el disco lleno, sin permiso…), Cid dice qué ha fallado, qué se conserva y cómo seguir. El aviso se queda en la barra de estado hasta que se arregle, y al pulsarlo se vuelve a ver.

### Historial local

Cada vez que guardas, Cid guarda también una copia (hasta 50 por fichero, 30 días). En **Cid → Historial local…** eliges una por la hora y la comparas con lo de ahora o vuelves a ella. Ctrl+Z lo deshace.

---

## 4. Escribir y editar

### Autocompletado

Mientras escribes, Cid sugiere las palabras del fichero, las del lenguaje y lo que diga su servidor de lenguaje, con el tipo de cada cosa a la derecha. **Tab** acepta la sugerencia; **Esc** la cierra. Ctrl+Espacio la abre a mano.

![Sugerencias al escribir «valor_»](docs/capturas/manual-autocompletado.png)

### Esqueletos al escribir

Al empezar una estructura, la lista ofrece también su **esqueleto**: escribes `if` y sale `if` e `if / else`; `sw`, `switch / case`; `for`, el bucle. Al lado se ve cómo queda, y **Tab** lo pone con la sangría del fichero y el cursor donde hay que seguir escribiendo. Entran también tus esqueletos de `snippets.toml`. Se quitan en **Ajustes → Ajustes del editor → Escritura**.

### Sugerencias de la IA

Con un fichero de código abierto, el botón **IA** de la barra de abajo enciende las sugerencias del agente que tengas elegido (Claude o GitHub Copilot; con OpenCode, Codex o Gemini quedan en pausa): cuando paras de escribir al final de una línea, propone cómo sigue y lo ves en gris detrás del cursor. **Tab** lo pone; **Esc** o seguir escribiendo lo quita. Mientras está encendido, la IA ocupa el sitio de la lista de sugerencias (**Ctrl+Espacio** la sigue abriendo).

![La IA propone cómo sigue la línea, en gris detrás del cursor](docs/capturas/manual-sugerencia-ia.png)

Solo trabaja una IA a la vez: las da el agente elegido en el panel. Con Claude se usa su CLI con un modelo rápido (haiku); con Copilot, la suya con el modelo de tu cuenta. En los dos casos van sin herramientas y sin guardar nada. El modelo se cambia en **Ajustes → Modelos de IA → Sugerencias al escribir**. Cada sugerencia es una pregunta a la IA: si no la quieres, déjalo apagado.

Con Claude hay además **la próxima edición**: si lo que acabas de cambiar pide otro cambio en otra línea (los demás usos de algo que renombras, el mismo arreglo más abajo), se propone en una tarjeta al lado. **Tab** lo aplica, o lleva hasta él si no se ve, y **Esc** lo quita. Se apaga en **Ajustes → Modelos de IA → Próxima edición**.

![La próxima edición: tras cambiar un nombre, propone cambiarlo también donde se usa](docs/capturas/manual-proxima-edicion.png)

### Varios cursores

Con varios cursores, lo que escribes se escribe en todos los sitios a la vez.

- **Alt+clic** pone otro cursor donde pulses.
- **Ctrl+Alt+↑ / ↓** añade uno en la línea de arriba o de abajo.
- **Alt+arrastrar** selecciona en columna.
- **Esc** vuelve a un solo cursor.

![Cuatro cursores, cada uno con la palabra de su línea seleccionada](docs/capturas/manual-cursores.png)

La barra de estado dice cuántos hay:

![«4 cursores» en la barra de estado](docs/capturas/manual-cursores-estado.png)

### Modo Vim

En **Ajustes → Ajustes del editor → Escritura → Teclado** se elige **Vim** en lugar de **Normal**. El cursor pasa a ser un bloque y abajo se ve el modo (NORMAL, INSERTAR, VISUAL, V-LÍNEA, REEMPLAZAR) y lo que vas tecleando.

- Los movimientos de siempre: `h j k l`, `w b e`, `0 ^ $`, `gg G`, `f t ; ,`, `%`, `{ }`, `Ctrl+D / Ctrl+U`, con cuenta delante (`3w`).
- Los operadores `d c y > < gu gU g~` con un movimiento o un objeto de texto (`ciw`, `di(`, `ya"`, `>ip`…), y `dd cc yy >>`.
- `i a I A o O`, `x X s S D C Y p P r J u Ctrl+R ~ .`, y `Ctrl+A / Ctrl+X` para sumar o restar al número.
- `v` y `V` para elegir; `/` y `?` para buscar, `n N * #` para seguir.
- La línea de órdenes: `:w`, `:q`, `:wq`, `:x`, `:q!`, `:42`, `:s/a/b/g`, `:%s/a/b/g`, `:vs`, `:e fichero`.

Lo que copias o borras va también al portapapeles. Los atajos de Cid con Ctrl (guardar, abrir, buscar…) siguen igual.

### Mover y seleccionar

- **Ctrl+Alt+← / →** se para en cada parte de una palabra: en `parseHttpResponse`, en «parse», «Http» y «Response». Con **Shift**, va seleccionando.

  ![Seleccionando «Http» dentro de parseHttpResponse](docs/capturas/guia-partes.png)

- **Alt+Shift+→** amplía la selección paso a paso: la palabra, lo que hay entre comillas, lo de dentro de los paréntesis, la línea, el bloque y todo el documento. **Alt+Shift+←** da un paso atrás.

  ![La selección ampliada hasta el contenido de los paréntesis](docs/capturas/guia-ampliar.png)

- **Clic con la rueda** y soltar: el texto corre solo hacia donde lleves el ratón, más rápido cuanto más lejos. Un clic lo para.

  ![El indicador del desplazamiento automático](docs/capturas/guia-autodesplazar.png)

### Herramientas de edición

En el menú **Edición** (y con su atajo):

| Qué | Atajo |
|---|---|
| Comentar o descomentar | Ctrl+/ |
| Subir o bajar la línea | Alt+↑ / Alt+↓ |
| Borrar la línea | Ctrl+Shift+K |
| MAYÚSCULAS / minúsculas | Ctrl+Shift+U / Ctrl+Shift+L |
| Dar formato al documento | Ctrl+Shift+I |
| Plegar y desplegar un bloque | Ctrl+Shift+[ / Ctrl+Shift+] |
| Poner o quitar un marcador | Ctrl+F2 |
| Grabar una macro / repetirla | Ctrl+Shift+R / Ctrl+Shift+Y |

También unir, ordenar y quitar líneas repetidas, quitar los espacios del final, la fecha y la hora y las estadísticas del documento.

### Pegar del historial

Cid recuerda lo último que has copiado (hasta 20 cosas). **Ctrl+Alt+V** las enseña para volver a pegar cualquiera; escribe para filtrar. Solo se guardan en memoria, nunca en el disco.

![El historial de lo copiado](docs/capturas/manual-historial.png)

### El corrector ortográfico

Actívalo en Ajustes → Ajustes del editor → «Corregir la ortografía». Subraya en rojo las palabras que no conoce: en un texto, todas; en el código, solo las de los comentarios. El botón derecho sobre una da las sugerencias y «Añadir al diccionario».

![Sugerencias para «invetario»](docs/capturas/manual-ortografia.png)

Trae español e inglés. Para otro idioma, basta con un diccionario de hunspell en `~/.config/cid/diccionarios/`.

### El lenguaje de lo que pegas

Si pegas código en una pestaña nueva sin guardar, Cid adivina el lenguaje y le pone sus colores. Si se equivoca, el lenguaje se cambia pulsando su nombre abajo a la derecha.

![Código Python pegado en una pestaña nueva, ya con sus colores](docs/capturas/guia-detectar-lenguaje.png)

### Caracteres invisibles o que engañan

Cid encierra en un recuadro los caracteres que no se ven o que se confunden con otros: rojo los que cambian el sentido del texto, amarillo las letras de otro alfabeto que parecen nuestras («а» cirílica), gris el resto. Con el ratón encima dice qué carácter es.

![Recuadros sobre caracteres invisibles y la explicación al pasar el ratón](docs/capturas/guia-unicode.png)

---

## 5. Buscar y moverse

### Buscar en el fichero

**Ctrl+F** abre la búsqueda en la barra lateral. Lo encontrado se ilumina en el texto y en la barra de desplazamiento; **Intro** o **F3** van al siguiente y **Shift+F3** al anterior. **Ctrl+H** reemplaza; «Reemplazar todo» se deshace con un solo Ctrl+Z.

![Buscando «lista» en el fichero, para cambiarlo por «articulos»](docs/capturas/manual-buscar.png)

### Buscar en el proyecto

**Ctrl+Shift+F** busca en todos los ficheros a la vez, saltándose lo que ignora git. Los resultados salen agrupados por fichero; un clic lleva a la línea.

Para cambiarlo en todos, marca **Reemplazar** (o pulsa **Ctrl+H** ahí): cada línea enseña lo que se quita y lo que se pone, y con su casilla se deja fuera la que no quieras, o el fichero entero. **Deshacer** lo devuelve todo a la vez, salvo las líneas que hayas cambiado después. Lo que tengas abierto y sin guardar se cambia, pero no se guarda.

![Resultados de buscar en todo el proyecto](docs/capturas/manual-buscar-proyecto.png)

El botón con forma de pestañas que hay junto al resumen abre los resultados en una pestaña normal, para leerlos con calma o dejarlos abiertos mientras haces otra búsqueda.

![Los resultados de una búsqueda en su propia pestaña](docs/capturas/guia-busqueda-pestana.png)

### Navegar por el fichero

El panel **Navegar** (Ctrl+Shift+N) lista las funciones, los tipos o los títulos del fichero. Un clic lleva a cada uno, y se marca dónde estás.

![El panel Navegar](docs/capturas/manual-navegar.png)

Arriba del editor, la **ruta** dice en qué fichero y en qué función estás. Al bajar por una función larga, una **cabecera fija** deja a la vista su declaración y los bloques que te rodean.

### La paleta de órdenes

**Ctrl+Shift+P** busca cualquier orden de Cid por su nombre: menús, paneles, tareas, temas, idiomas…

![La paleta de órdenes](docs/capturas/manual-paleta.png)

### Esqueletos

El panel **Esqueletos** (el icono `{ }`) tiene trozos de código del lenguaje del fichero: un `if`, un bucle, una función… Un clic lo escribe donde está el cursor, con la sangría de la línea.

![El panel de esqueletos de C](docs/capturas/manual-esqueletos.png)

---

## 6. Entender el código

Para casi todo este capítulo hace falta el **servidor de lenguaje** de ese lenguaje (clangd para C y C++, rust-analyzer para Rust, pyright para Python…). Cid lo arranca solo si está instalado; abajo a la derecha sale su nombre.

### Errores y avisos

Los errores se subrayan en rojo y los avisos en amarillo, con un punto junto al número de línea. La barra de estado los cuenta, y un clic en esa cuenta los lista todos:

![Un error subrayado en el código](docs/capturas/manual-error.png)

![La lista de errores del fichero](docs/capturas/manual-errores-lista.png)

Si el servidor sabe arreglar un error, sale una **bombilla** al final de la línea. Ctrl+. ofrece los arreglos y cambios posibles de lo seleccionado.

### Ir a la definición

- **F12** o **Ctrl+clic**: ir a donde se define.
- **Alt+F12**: verla en una ventanita, sin moverte de donde estás. Un clic dentro te lleva allí; Esc la cierra.
- **Shift+F12**: todos los sitios donde se usa.
- **F2**: cambiarle el nombre en todo el proyecto.

![La definición de valor_articulo vista en una ventanita](docs/capturas/manual-ver-definicion.png)

Sin servidor de lenguaje, Cid busca la definición en un índice que hace él mismo del proyecto.

### Cuántas veces se usa cada función

Al final de la línea de cada función, Cid escribe cuántas veces se usa en el proyecto. Un «0 referencias» suele ser código que sobra.

![Las referencias al lado de cada función](docs/capturas/guia-referencias.png)

### Quién llama a esto y a qué llama

Con el cursor en una función, el botón derecho tiene **Quién llama a esto** (Alt+Shift+H) y **A qué llama esto**.

![Las dos órdenes en el menú del editor](docs/capturas/guia-menu-llamadas.png)

![Las funciones que llaman a sumar](docs/capturas/guia-quien-llama.png)

![Las funciones a las que llama informe](docs/capturas/guia-a-que-llama.png)

---

## 7. Ver documentos

### Markdown y HTML

**Ctrl+Shift+V** (o el ojo de la barra de arriba) enseña la vista previa. Con el botón derecho en el ojo, sale al lado del texto y se actualiza mientras escribes.

![Un README con su vista previa al lado](docs/capturas/manual-vista-previa.png)

### Tablas: CSV y hojas de cálculo

Los CSV se ven como tabla con el ojo. Las hojas de Excel y LibreOffice (`.xlsx`, `.ods`…) se abren directamente así: con sus hojas abajo y la celda elegida arriba. Ctrl+C copia las celdas elegidas.

![Un CSV visto como tabla](docs/capturas/manual-tabla.png)

### Imágenes

Las imágenes se abren en su propia pestaña. La rueda acerca, arrastrar mueve y doble clic ajusta a la ventana.

![Una imagen abierta en Cid](docs/capturas/manual-imagen.png)

### PDF y Word

Cid lee los PDF él mismo, sin instalar nada: índice y miniaturas en la barra lateral, buscar, ir a una página, zoom con Ctrl+rueda o el pellizco del touchpad, y dos páginas a la vez. También rellena formularios y firma con una imagen; Ctrl+S lo guarda en el mismo PDF.

![Un PDF abierto en Cid](docs/capturas/manual-pdf.png)

**Para leer**: la barra lateral tiene **Páginas** (miniaturas, de 50 a 150 % de tamaño), **Índice** (con su buscador), **Notas**, **Firmas**, **Capas** y **Adjuntos**. Abajo se ve la **numeración propia** del PDF si la tiene («iv (4 de 120)»; se puede escribir «iv» para ir a esa página), se **gira la vista** sin cambiar el PDF, se pone el **modo lectura** (dos páginas a pantalla completa, `Esc` para salir) y, con mucho zoom, la página se dibuja **por trozos**, nítida a cualquier aumento. En **Capas** se encienden y apagan las del PDF (solo cambia lo que se ve); en **Adjuntos** se abren, guardan, añaden y quitan los ficheros que lleva dentro.

![Los adjuntos de un PDF](docs/capturas/manual-pdf-adjuntos.png)

El botón **Exportar** de la barra de arriba pasa el PDF a Word, OpenDocument, PowerPoint, texto, HTML o imágenes, sin subirlo a ninguna web.

### Anotar y cambiar un PDF

El botón **Anotar** (arriba) saca una barra encima de las páginas: resaltar, subrayar y tachar (elige el texto arrastrando), nota, texto, dibujo a mano, rectángulo, elipse, línea y flecha; luego los colores, el grosor y deshacer/rehacer. Con el botón derecho sobre un texto elegido también se resalta, se comenta o se lee en voz alta. Todo se deshace con Ctrl+Z y se guarda con Ctrl+S, como anotaciones que ven Acrobat y los demás lectores.

Cada cambio se guarda **por partes** al final del fichero (rápido, y sin tocar firmas ni lo que ya había) o entero si no se puede, siempre pasando por un temporal comprobado. Lo que no se ha guardado se copia cada minuto y, si Cid se cierra, al volver a abrir el PDF ofrece **recuperarlo**. Si el PDF cambia en el disco, se vuelve a leer (o avisa si hay cambios aquí).

En la barra lateral del PDF hay estas pestañas:

- **Páginas**: las miniaturas y, encima, girar, borrar, insertar una página en blanco o las de otro PDF y guardar las elegidas en otro PDF. Ctrl+clic y Mayús+clic eligen varias; se arrastran para cambiarlas de sitio.
- **Índice**: los marcadores del PDF, con su buscador.
- **Notas**: los comentarios del PDF. Al pulsar uno se va a él, y se puede cambiar, **responder** o quitar.
- **Firmas**: quién ha firmado, cuándo y si la firma vale. Desde aquí también se firma.
- **Capas**: las capas del PDF se encienden y apagan (solo cambia lo que se ve).
- **Adjuntos**: los ficheros que lleva dentro el PDF; se abren, se guardan, se añaden y se quitan.

El botón **Herramientas** (el engranaje) tiene el resto:

- **Editar**: editar texto (pulsa en una línea y escribe lo nuevo), insertar una imagen, marca de agua, encabezado, pie, números de página y Bates, y **tachar de verdad**, que borra del PDF lo que hay debajo.
- **Páginas**: **Partir el PDF** en trozos (cada tantas páginas o delante de las que se digan, viendo antes los trozos) y **Juntar con otros PDF**, cada uno con su marcador en el índice. Al partir, juntar o sacar páginas se conservan los enlaces, el índice, los campos, las capas y los adjuntos.
- **Propiedades del documento**: título, autor, asunto y palabras clave (se cambian), versión, tamaño, fuentes y si van incrustadas, cifrado y permisos.
- **Reconocer texto (OCR)** en los escaneos (hace falta tesseract): luego se puede buscar y copiar. Antes limpia el escaneo si se pide (lo pone derecho, lo endereza, quita las motas y lo pasa a blanco y negro). Si se marca **Revisarlo antes de ponerlo en el PDF**, se revisa: cada palabra va coloreada por lo segura que es, `Tab` salta a la siguiente dudosa, se corrige, se guarda un diccionario propio y se puede volver a leer una zona o la página.
- **Firmar con certificado**: con un `.p12`/`.pfx` o con el DNIe (hace falta OpenSC). Eliges dónde se ve la firma y se guarda como otro PDF, «-firmado».
- **Proteger con contraseña** (y los permisos: imprimir, copiar, cambiar, comentar), o quitar la protección.
- **Formulario**: exportar e importar los datos en XFDF o FDF. Los totales y los formatos de número se calculan solos al escribir.
- **Comparar con otro PDF**, **comprobar la accesibilidad**, **medir** y **leer en voz alta**.

![Las propiedades del documento](docs/capturas/manual-pdf-propiedades.png)

![Partir el PDF](docs/capturas/manual-pdf-partir.png)

![Revisando el texto reconocido por OCR](docs/capturas/manual-ocr-revisar.png)

![Las opciones del OCR](docs/capturas/manual-ocr-opciones.png)

![Las opciones de Exportar un PDF](docs/capturas/manual-pdf-exportar.png)

Los documentos de Word (`.docx`, `.doc`), LibreOffice (`.odt`) y RTF se ven en páginas, como en un procesador de textos. Son de solo lectura.

---

## 8. Comparar

**Cid → Comparar…** compara el fichero con lo guardado en el disco, con otra pestaña, con otro fichero o con el portapapeles. También puedes pulsar con el botón derecho en un fichero o pestaña → «Elegir para comparar», y en el otro → «Comparar con…».

![El comparador, con lo que se quita en rojo y lo que se pone en verde](docs/capturas/manual-comparador.png)

- Se abre en **Unificado**, como git; arriba a la izquierda se cambia a **Lado a lado**, con lo de antes a la izquierda.
- Las palabras que cambian se resaltan dentro de cada línea.
- **Solo cambios** esconde lo que es igual.
- Las flechas, **N** y **P** (o F7 y F8) saltan de cambio en cambio.
- **Guardar .patch** guarda las diferencias.

Desde el explorador se comparan también dos carpetas enteras.

---

## 9. Git

### El panel de git

El icono de las ramas de la barra lateral (Ctrl+Shift+G).

![El panel de git, con el mensaje del commit escrito por la IA](docs/capturas/manual-git.png)

- **Traer**, **Bajar** y **Subir** hablan con el servidor (fetch, pull y push); **Más** tiene ramas, etiquetas, stash, deshacer el último commit y cualquier otra orden de git.
- En **Cambios**, un clic en un fichero enseña lo que ha cambiado; al pasar el ratón salen **+**, que lo prepara para el commit, y una flecha que descarta lo cambiado. Dentro, el **+** de cada cambio prepara solo ese.
- Escribe el mensaje, o pulsa la **chispa** para que lo escriba la IA, y pulsa **Commit de todo** (**Commit**, si has preparado solo algunos ficheros). «Enmendar el último» cambia el commit anterior en vez de hacer otro.
- **Revisar con IA** lee lo que va en el commit y [deja notas en sus líneas](#botones-de-ia).
- Si la carpeta aún no está en git, aquí sale el botón para crear el repositorio.

### Las marcas en el margen

Junto a los números de línea: **verde** lo nuevo, **azul** lo cambiado, **rojo** lo borrado. Al pulsar una se ve el cambio, y se puede deshacer o **preparar para el commit** solo ese, sin el resto del fichero. Con **Mostrar → Autor de cada línea (git)** (Ctrl+Alt+A), en la línea del cursor sale en gris quién la cambió por última vez.

### El historial

La pestaña **Historial** del panel lista los commits. Cada uno despliega sus ficheros, y un clic en uno enseña lo que cambió. El botón derecho tiene checkout, revert, cherry-pick, crear una rama desde ahí…

![El historial de commits](docs/capturas/manual-git-historial.png)

### Línea de tiempo de un fichero

**Cid → Línea de tiempo…** junta, de lo más nuevo a lo más viejo, las copias del historial local y los commits que tocaron el fichero. De cada uno puedes comparar con lo de ahora, ver el commit entero o volver a esa versión.

![La línea de tiempo de un fichero](docs/capturas/guia-linea-tiempo.png)

![Comparando la versión de un commit con la actual](docs/capturas/guia-linea-tiempo-comparar.png)

### Conflictos

Cuando un `git merge` deja conflictos, encima de cada uno salen botones: quedarse con lo tuyo, con lo suyo, con los dos, comparar o **Fusionar…**.

![Un conflicto con sus botones](docs/capturas/guia-conflictos.png)

**Fusionar…** abre tres columnas: **lo mío**, la **base** (cómo estaba antes de separarse las ramas) y **lo suyo**. En cada conflicto eliges qué se queda; **Aplicar al fichero** lo pone en el editor.

![La ventana de fusión con las tres columnas](docs/capturas/guia-fusionar.png)

---

## 10. Compilar, ejecutar, depurar y probar

### El botón de ejecutar

El martillo de la barra de arriba sabe qué hacer con el fichero que tienes delante: compilar un `.c`, ejecutar un script de Python, lanzar `make` si hay un Makefile…

![El menú del martillo para un fichero de C](docs/capturas/manual-tareas.png)

- **Ctrl+F5**: compilar y ejecutar. En C y C++, también los demás ficheros del proyecto que hagan falta: los de las cabeceras que incluye.
- **Ctrl+Shift+F5**: compilar y depurar.
- **F5**: repetir la última tarea. Si todavía no has lanzado ninguna, enseña la lista.

Lo que sale va a la pestaña **Salida**, abajo, con el tiempo que ha tardado. Los `fichero:línea` de los errores se pulsan para ir allí, y **Repetir** la vuelve a lanzar. Si falla, **Arreglar con IA** le pasa la salida al agente.

![La salida de make](docs/capturas/manual-salida.png)

### Tareas del proyecto

**Edición → Tareas…** (F5) lista lo que Cid encuentra en el proyecto (cargo, make, npm, cmake, go, pytest…) y las tareas tuyas de `.cid/tareas.toml` o `.vscode/tasks.json`:

```toml
[[tarea]]
nombre = "Servir la documentación"
orden = "python3 -m http.server"
carpeta = "docs"   # opcional
```

### Depurar

Con gdb o lldb para los lenguajes compilados, y debugpy para Python. El gdb tiene que llevar Python, como el de cualquier distribución; el de Alire no lo lleva, y Cid busca otro.

![El depurador parado en un punto de parada](docs/capturas/depurar.png)

| Qué | Tecla |
|---|---|
| Poner o quitar un punto de parada | F9 (o clic a la izquierda del número) |
| Punto de parada con condición | Shift+F9 (o el botón derecho en el mismo sitio) |
| Seguir | F5 |
| Siguiente línea | F10 |
| Entrar en la función | F11 |
| Salir de la función | Shift+F11 |
| Parar | Shift+F5 |

Abajo salen la pila, las variables y una **consola** donde puedes evaluar expresiones (`a + b * 10`) o dar órdenes a gdb (`p x`, `bt`).

### Pruebas

Cada prueba del fichero (Rust, Python, Go, JavaScript, Ada…) lleva un ▶ al final de su línea: al pulsarlo se ejecuta esa sola y queda marcada con ✓ o ✗. En C y C++ con CMake, cada `add_test` del `CMakeLists.txt`.

Para que una se repita sola cada vez que guardes, pulsa las dos flechas que salen al pasar el ratón por ella en el panel (o «Repetir esta prueba al guardar», con el botón derecho en el código).

El panel **Pruebas** (el matraz) las reúne todas, por fichero. Desde ahí se ejecutan todas o solo las que fallaron, y **Cobertura** colorea las líneas que las pruebas recorren (verde) y las que no (rojo). Vale para C y C++ con CMake, Ada, Rust, Python, JavaScript y Go; lo compilado se vuelve a compilar aparte la primera vez.

En Python, Cid usa el `.venv` del proyecto si lo hay. Sin pytest, pasa las pruebas con unittest.

![El panel de pruebas](docs/capturas/pruebas.png)

---

## 11. La terminal

**Ctrl+J** abre la terminal abajo, en la carpeta del proyecto. El `+` abre otra en una pestaña nueva. Con Ctrl pulsado se subrayan los `fichero:línea` y las direcciones web de la salida, y Ctrl+clic los abre.

Con bash, una raya a la izquierda de cada orden dice cómo le fue: verde si acabó bien, roja si falló, del color del tema mientras sigue en marcha. **Ctrl+Shift+↑** y **Ctrl+Shift+↓** saltan de una orden a otra; el botón derecho sobre una copia solo su salida. Junto a la última que ha fallado sale **Que lo arregle el agente**.

![La terminal con la salida de un programa](docs/capturas/manual-ventana.png)

---

## 12. Imprimir y exportar

El botón de la impresora abre una ventana con la impresora (o «Guardar como PDF»), las copias, las páginas, el papel, la orientación, la doble cara y el color. A la derecha se ven las hojas tal como van a salir.

![La ventana de imprimir con la vista de las hojas](docs/capturas/manual-imprimir.png)

Sirve para todo: el código sale con los números de línea; Markdown, HTML, las notas y las tablas, como en su vista previa; los PDF y los Word, con sus páginas. **Cid → Imprimir y exportar** tiene además exportar a PDF y a HTML.

---

## 13. Trabajar en otra máquina (SSH)

**Cid → Sesiones remotas (SSH)…** lista tus conexiones. «Conexiones…» abre la página de Ajustes donde se crean:

![Una conexión SSH en Ajustes](docs/capturas/manual-ssh.png)

- **Máquina**: `usuario@servidor`.
- **Clave privada** y **carpeta remota**, si hacen falta.
- **Cómo se llega**: directa, por un proxy o saltando por otras máquinas.

Al pulsar **Conectar** se abren una terminal ya en la carpeta remota (ahí escribes la contraseña, si la pide) y un explorador de esa carpeta. Los ficheros se editan como si fueran tuyos y se suben al guardar. Las máquinas de tu `~/.ssh/config` salen solas.

---

## 14. Notas y agenda

El último icono de la barra lateral abre las **notas**: páginas con formato, al estilo de OneNote, ordenadas en carpetas. La cinta de arriba tiene tipografía, colores, listas, tareas, tablas, imágenes y vínculos. Se guardan solas al dejar de escribir.

![Una nota con tareas, una tabla y una imagen](docs/capturas/notas.png)

La **agenda** es un calendario del mes. Doble clic en un día crea un evento; en el título vale lo rápido, como «10:30 Dentista». Cada evento puede tener su nota, y Cid avisa antes de que empiece.

![La agenda con el formulario de un evento](docs/capturas/agenda.png)

---

## 15. El agente de IA

El asterisco naranja de abajo a la derecha (Ctrl+Shift+A) abre el panel del agente. De serie es **Claude**; pulsando su nombre, arriba, se cambia a [GitHub Copilot, OpenCode, Codex o Gemini](#elegir-otro-agente). Solo hace falta su programa (para Claude, el de Claude Code: `claude`), no VS Code ni su extensión: si no está instalado o no tiene la sesión iniciada, el panel lo dice arriba, con un botón que lo instala o abre el inicio de sesión en la terminal de Cid (también con `/login`).

![El agente ha cambiado cuatro ficheros, las pruebas pasan y lo nuevo sale marcado en el editor](docs/capturas/manual-claude.png)

### Hablar con él

Escribe abajo qué quieres y pulsa **Intro** (Shift+Intro, otra línea). Con el panel vacío salen unas **ideas para empezar** que llenan la caja:

![El panel vacío con ideas para empezar](docs/capturas/manual-claude-nuevo.png)

- **La caja** lleva dentro su barra: el **clip** para adjuntar ficheros, el **fichero abierto** como contexto (se pulsa para darlo o no; tachado, no se da) y, a la derecha, la **flecha de enviar** o el **cuadrado de parar** mientras trabaja (también con **Esc**). Al lado se ve el coste.
- **`@`** y un nombre añade un fichero del proyecto; **`!`** delante lanza una orden de la terminal; **`/`** enseña sus órdenes: empezar de nuevo, resumir la conversación, elegir el modelo, exportarla…

  ![Las órdenes del agente](docs/capturas/manual-claude-ordenes.png)

- **Encima** va lo que hace, con su icono y la ruta del fichero desde el proyecto (un clic la abre), y su respuesta, con tablas y código. Al final de cada respuesta, un botón la **copia** entera.
- **Los enlaces** de sus respuestas se abren con un clic: las direcciones web en el navegador y los ficheros del proyecto (`src/main.rs:12`) en el editor, en esa línea. Al pasar el ratón se ve a dónde van; con el botón derecho se copian.
- **Desde el editor**, el botón derecho tiene **Preguntar al agente de IA por esto**: explicar, arreglar, mejorar o escribir pruebas de lo seleccionado. **Alt+K** añade lo seleccionado a la conversación.

Al mandar un mensaje, Cid **guarda** lo que tengas sin guardar, para que el agente lea lo último. Si acaba o te pide algo mientras estás en otra ventana, sale un **aviso en el escritorio**.

**Mientras trabaja** puedes seguir escribiendo: lo que mandes queda **en cola** y se puede editar, quitar o, con Claude, **mandárselo ya**. Con Claude, `/btw` abre un **chat paralelo** junto al principal para preguntar sin interrumpirlo.

**Cambiar un mensaje tuyo**: al pasar el ratón por él salen los botones de **copiar** y **editar** (el lápiz). Al volver a mandarlo, con Claude la conversación sigue desde antes de ese mensaje en una conversación nueva (la de antes queda intacta) y, si desde ahí se cambiaron ficheros, se pueden **deshacer sus cambios**.

![Editar un mensaje, con la casilla de deshacer sus cambios](docs/capturas/manual-claude-editar.png)

**El mensaje siguiente**: cuando Claude acaba de contestar, propone en gris qué escribirle después, en la caja vacía. **Tab** o **→** lo pone, para mandarlo o cambiarlo antes; **Esc** o escribir otra cosa lo quita. No siempre hay propuesta: al empezar una conversación, por ejemplo, no suele haberla. Las hace la CLI de Claude y cuentan como uso de tu cuenta; se apagan en **Ajustes → Modelos de IA → Mensaje siguiente**.

**El historial**: el botón del **reloj** en la cabecera del panel abre las conversaciones de la carpeta, con **buscador** y agrupadas por fechas (Hoy, Ayer, Esta semana, Este mes y Antes):

![El historial de conversaciones, con buscador y por fechas](docs/capturas/manual-claude-historial.png)

**Cuánto llevas gastado**: con el **clic derecho** en el botón del agente, abajo a la derecha, salen los límites de tu suscripción y cuándo se reinician, los tokens de cada día de la semana y los de cada modelo. Funciona con Claude, Codex y Copilot (de Copilot, solo los tokens).

![Los límites de la suscripción y los tokens por día y por modelo](docs/capturas/manual-uso.png)

### Qué puede hacer sin preguntarte

Debajo de la caja, **Permisos** dice hasta dónde llega solo. **Shift+Tab** pasa de uno a otro:

| Permiso | Qué hace |
|---|---|
| **Preguntar** | Te pregunta antes de cambiar nada |
| **Editar solo** | Cambia ficheros sin preguntar; las órdenes las pregunta |
| **Plan** | Solo mira y te propone un plan, que apruebas o le mandas cambiar |
| **Todo** | No pregunta nada |

Las órdenes que solo miran cosas del proyecto (`ls`, `grep`, `git status`…) se permiten solas; se quita en **Ajustes → Modelos de IA → Órdenes que solo miran**. En las demás, Cid avisa si borran, piden permisos de administrador o suben cambios, y **¿Qué hace?** lo explica. Que no haya aviso no quiere decir que la orden sea segura.

![Un permiso para una orden que borra ficheros, ya explicada, y una pregunta del agente](docs/capturas/manual-permiso.png)

Cuando es él quien pregunta, pulsa una opción o escribe tu respuesta y pulsa **Responder**. Si hay varias preguntas, Cid espera a que las hayas contestado todas; **No contestar** se las devuelve sin respuesta. OpenCode y otros agentes compatibles mandan formularios, con sus campos obligatorios marcados con un asterisco.

### Al acabar cada turno

Si el agente ha cambiado algo, sale una tarjeta con los ficheros y lo que puedes hacer:

- **Comprobar** compila el proyecto y pasa sus pruebas. La primera vez en cada carpeta, Cid pregunta si quieres que lo haga solo cada vez. Si lo aceptas y algo falla, se lo devuelve al agente para que lo arregle, tres veces como mucho. Ejecuta código del proyecto y gasta de tu cuenta de IA.

  ![La primera vez, Cid pregunta si comprobar cada turno](docs/capturas/manual-turno-preguntar.png)

  ![Una comprobación que falla vuelve al agente, que la arregla](docs/capturas/manual-turno-arreglar.png)

- **Probarlo** lanza el programa en la terminal. Si falla, «Que lo arregle» le manda la salida.

  ![El programa en marcha abajo, después de «Probarlo»](docs/capturas/manual-turno-probar.png)

- **Capturar y señalar** hace una captura de la ventana del programa: marca con el ratón lo que quieras cambiar, escribe qué («esto, más grande») y mándasela. La ves siempre antes de mandarla. En Hyprland, Sway y X11 encuentra la ventana sola; en otros escritorios se elige con el ratón y, si no hay con qué, puedes pegar tú una captura en la caja.

  ![Señalando en una captura del programa lo que hay que cambiar](docs/capturas/manual-capturar.png)

- **Antes y después**: cómo se veía el programa antes del cambio y cómo se ve ahora, con lo que cambia señalado. De un programa de terminal, lo que escribe. Sale cuando se ha ejecutado antes y después (lo hayas lanzado tú o el agente). Al pulsarlo se ve en grande: ahí puedes mantener pulsada la de después para ver en su sitio la de antes, o señalar algo y pedir otro cambio. Con [sway](https://swaywm.org) instalado, Cid puede ejecutarlo él al acabar cada turno en una pantalla que no se ve: se enciende ahí mismo o en **Este proyecto**.

  ![El programa antes y después del cambio, con lo que cambia señalado](docs/capturas/manual-antes-despues.png)

- **Explícamelo** cuenta en lenguaje llano qué ha cambiado y qué conviene que mires. Con la comprobación encendida sale solo.
- **Dar por bueno** quita la tarjeta y las marcas. **Restaurar el proyecto a este punto** vuelve atrás.

En **Ajustes → Modelos de IA → Este proyecto** se cambian las órdenes de comprobar y de ejecutar, y se enciende **guardar cada turno que pase en una rama aparte** (`cid/` y el nombre de la tuya). Tu rama y tus ficheros no se tocan; al final, «Commit limpio…» te lleva al panel de Git para hacer uno solo en la tuya.

La comprobación espera a que la ventana de Cid esté a la vista.

### Los cambios del agente en el editor

Lo que el agente cambia en un fichero queda marcado, con una barra abajo del texto: **Conservar** quita la marca, **Deshacer** devuelve lo de antes, **Ver lo de antes** lo enseña y las flechas van de uno a otro. «Conservar todo» y «Deshacer todo» son para el fichero entero, y «Otro fichero» lleva al siguiente que ha cambiado.

![Un cambio del agente marcado en el editor, con lo de antes a la vista](docs/capturas/manual-marcas-ia.png)

Para verlos todos juntos, en la barra de abajo, al lado del botón del agente, salen las líneas que lleva añadidas y quitadas (**+12 −3**), también mientras trabaja. Al pulsarlas se abre una pestaña con los ficheros cambiados a la izquierda y, del elegido, lo que ha cambiado.

![Todos los cambios del agente en una pestaña](docs/capturas/manual-cambios-agente.png)

### Volver atrás

Debajo de cada mensaje tuyo:

- **Deshacer los cambios desde aquí** devuelve los ficheros que ha cambiado el agente con sus herramientas.
- **Restaurar el proyecto a este punto** devuelve el proyecto entero a como estaba al mandar el mensaje, también lo que hayan cambiado sus órdenes **y lo que hayas cambiado tú**. Antes enseña la lista de ficheros, y después se puede volver a como estaba. Hace falta que la carpeta esté en git. No entran los ficheros ignorados ni los nuevos de más de 10 MB.

### Empezar desde una idea

En una carpeta vacía, o con **Cid → Proyecto nuevo con IA…**, elige el lenguaje (o que lo elija el agente) y escribe qué programa quieres. Te propone un plan, que se abre en su propia pestaña; al aprobarlo, lo crea con una prueba y lo deja compilando. La casilla «Comprobar cada turno, enseñar cómo queda el programa y guardar cada avance en git» viene marcada: crea el repositorio y enciende todo eso en esa carpeta.

![Una idea escrita en una carpeta vacía y el programa ya creado y comprobado](docs/capturas/manual-idea.png)

![El plan que propone el agente, para aprobarlo o pedir cambios](docs/capturas/manual-plan.png)

### El plan, con objetivos

Cuando apruebas un plan que trae objetivos, Cid lo guarda en `.cid/plan.md`. Cada objetivo es una casilla con su prueba:

```markdown
- [ ] La cuenta atrás no baja de cero · prueba: `test_no_baja_de_cero`
```

Al acabar cada turno, Cid pasa las pruebas de los objetivos y marca los que las pasan. Si uno deja de pasar, lo desmarca. Si el agente marca uno por su cuenta, le cambia la prueba o lo quita del plan, la tarjeta lo dice. Los que no tienen prueba los marcas tú.

La tarjeta enseña por dónde va el plan y **Seguir con el siguiente** le pide al agente el próximo objetivo. En una conversación nueva sale lo que queda. Se apaga en **Ajustes → Modelos de IA → El plan del proyecto**.

![Una conversación nueva, con los objetivos cumplidos y el que queda](docs/capturas/manual-objetivos.png)

### La guía del proyecto

Al empezar desde una idea, Cid crea `AGENTS.md`: qué es el proyecto, qué herramientas de Cid tiene el agente para probarlo y cómo se configura para que Cid lo compile y lo ejecute. `CLAUDE.md` solo apunta a él. Cid se la da al agente, sea cual sea, con el primer mensaje de cada conversación. Puedes cambiarla como cualquier fichero.

En un proyecto que ya tengas, **Cid → Preparar el proyecto para el agente** la crea (o la añade detrás de lo que ya haya en `AGENTS.md`) y deja escrito el mensaje para que el agente la rellene.

Si Cid no acierta con cómo se comprueba o se ejecuta el proyecto, se dice en `.cid/proyecto.toml`. Lo que pongas en Ajustes → Modelos de IA → Este proyecto manda sobre él:

```toml
comprobar = "make && ./pruebas.sh"
ejecutar = "./bin/programa --demo"
```

**Cid → ¿Está listo para Cid?** lo prueba todo de verdad: compila, pasa las pruebas, ejecuta el programa unos segundos, comprueba que se puede depurar y mira si algo de lo que genera se colaría en git. **Que lo arregle el agente** le manda lo que falte, con lo que ha salido.

![Lo que está bien y lo que falta para que el proyecto esté listo](docs/capturas/manual-listo.png)

### Lo que tiene que recordar

Cuando le corriges algo en mitad de una conversación y suena a regla («no uses boost», «a partir de ahora, comentarios en español»), Cid ofrece apuntarla en `CLAUDE.md` (con Claude) o en `AGENTS.md` (con los demás), que el agente lee en cada conversación. Puedes cambiarla antes de guardarla. `/recuerda …` la apunta directamente.

![Cid ofrece apuntar una preferencia en CLAUDE.md](docs/capturas/manual-memoria.png)

### Editar aquí con IA

Elige código (o deja el cursor en una línea), pulsa **Ctrl+I** y escribe qué quieres. El cambio sale debajo, con lo que quita en rojo y lo que pone en verde: **Intro** lo aplica y **Esc** lo deja. También puedes pedir otra cosa sobre lo propuesto. No pasa por la conversación y Ctrl+Z lo deshace.

![Un cambio propuesto debajo de lo elegido, sin aplicar todavía](docs/capturas/manual-ctrl-i.png)

### Botones de IA

- **Mensaje del commit**: la chispa de la derecha del campo, en el panel de Git.
- **Revisar con IA**, en el mismo panel: mira lo que va en el commit y deja notas en sus líneas. Cada una se aplica, se lleva al agente o se descarta.

  ![Una nota de la revisión en la línea del fallo, con el arreglo propuesto](docs/capturas/manual-revision-ia.png)

- **Arreglar con IA**: en la Salida de una tarea que falla, y en el panel de Pruebas al pasar el ratón por una que falla.
- **Terminal**: junto a la última orden que ha fallado sale «Que lo arregle el agente», y el botón derecho explica o arregla lo elegido (o lo último que se ve).
- **Conflictos**: «Juntarlos con IA», en la ventana de fusionar.

Los usa el agente que tengas elegido y cuentan como uso de tu cuenta. Con Claude, el modelo se cambia en **Ajustes → Modelos de IA → Preguntas sueltas**. Las [sugerencias al escribir](#sugerencias-de-la-ia) están en el capítulo del editor.

### El mapa de los agentes

El botón del mapa, en la cabecera del panel (a la izquierda de «+»), cambia la conversación por el **mapa de los agentes**; la caja de escribir sigue abajo.

![El mapa: los agentes en árbol y los ficheros que ha tocado cada uno](docs/capturas/manual-mapa-agentes.png)

- **Agentes**: el principal y los subagentes que lanza para buscar, planear o hacer partes de la tarea, en árbol. Cada uno con lo que le encargaron (o lo que hace en ese momento), el tiempo que lleva y cuántos ficheros ha tocado. El punto late mientras trabaja, queda lleno al acabar y en rojo si falla.
- **Ficheros**: los que han leído (punto hueco) o cambiado (punto lleno, en negrita), por carpetas, con el color del agente que los tocó. El que se está leyendo o cambiando ahora se ilumina.

Un clic en un agente deja solo sus ficheros (otro clic, los de todos). Un clic en un fichero lo abre.

### Lo que Cid le presta al agente

Claude, Codex, Copilot, OpenCode y Gemini reciben dos juegos de herramientas de Cid:

- **Las del editor**. Lo que cambia o ejecuta algo pide permiso. Si la ventana de Cid está minimizada o en otro escritorio no contestan, y el agente sigue sin ellas. Se quitan en **Ajustes → Modelos de IA → Herramientas del editor**.

  | Para qué | Qué puede hacer |
  |---|---|
  | Entender el código | Los errores de un fichero, dónde se usa o se define un símbolo y renombrarlo en todo el proyecto. Hace falta el servidor de lenguaje (clangd, rust-analyzer…) |
  | Probar | Pasar las pruebas, ver qué líneas de las que ha escrito no recorre ninguna, comprobar los objetivos del plan y si el proyecto está listo para Cid |
  | Ejecutar | Lanzar el programa, ver su ventana, pulsar y escribir en ella o contestarle en la terminal |
  | Depurar | Pararlo en una línea o donde se rompe, mirar las variables y seguir paso a paso, en C, C++, Ada, Rust y Python |

  Con sway instalado, el programa puede ir en una pantalla aparte que no ves (el sonido sí se oye). Sin él, para pulsar y escribir te quita un momento el ratón y el teclado, y te los devuelve: funciona en Hyprland, Sway y X11 (con xdotool).
- **Las de PDF**, como servidor MCP (`cid --mcp-pdf`): leer el texto, buscar, ver una página como imagen, el índice, girar, borrar y mover páginas, sacar, partir y juntar, las propiedades, anotar y responder comentarios, rellenar formularios, proteger y los adjuntos. Se quitan en **Ajustes → Modelos de IA → Panel de agentes** («Darle al agente las herramientas de PDF de Cid»).

### Elegir otro agente

Pulsando el nombre del agente, arriba del panel, o en **Ajustes → Modelos de IA → Agente**. Hace falta la CLI de cada uno con tu sesión iniciada; en **Ajustes → Modelos de IA → Programa** se ve cuáles están y su versión, con un botón para instalar o actualizar cada una. Si usas otra que no está en el `PATH`, se indica ahí mismo.

| Agente | Programa | Iniciar sesión |
|---|---|---|
| **Claude** | `claude` | `/login` en el panel |
| **GitHub Copilot** | `copilot` | `copilot login` |
| **OpenCode** | `opencode` | `opencode auth login` |
| **Codex** (OpenAI) | `codex` | `codex login` |
| **Antigravity** (Gemini, con tu cuenta de Google) | `agy` | `agy login` |
| **Gemini CLI** (Gemini de empresa o con clave de API) | `gemini` | `gemini`, o la clave en `GEMINI_API_KEY` |

El panel es el mismo con todos: la respuesta llega mientras la escribe, se ven las órdenes y los ficheros que toca, pide permiso con los mismos botones y tiene los mismos modos, lista de tareas, contexto usado, historial y «Deshacer los cambios desde aquí». Solo trabaja una IA a la vez: al elegir otro agente se para el que hubiera, y las sugerencias al escribir pasan a darlas él.

- **Codex** pide permiso antes de cada orden y de cada cambio (con «Preguntar»), o solo para las órdenes (con «Editar solo»).
- **OpenCode** usa `permission` en `opencode.json` para decidir cuándo pedir permiso. Las preguntas para aclarar la tarea se contestan en el panel incluso si has activado los permisos automáticos. El botón del modelo, arriba del panel, enseña todos los de tu cuenta, también los del plan, desde antes de empezar la conversación; al cambiarlo con la sesión abierta se aplica en el momento.
- **Gemini** tiene dos programas porque Google los ha separado: las cuentas personales (gratuitas, AI Pro y Ultra) van con Antigravity, y Gemini CLI es para las de empresa y las claves de API de pago.
- Con OpenCode, Codex y Gemini no hay sugerencias al escribir: arrancan un agente entero para cada una, demasiado lento para eso.

---

## 16. Ajustes

**Cid → Ajustes** (Ctrl+,). Las páginas van arriba; algunas tienen secciones a la izquierda.

**Apariencia**: el tema (56 de serie, claros y oscuros, y los de Omarchy que tengas instalados), los colores de las pestañas, las tipografías y su tamaño, el idioma, y la ventana y sus barras.

![Ajustes → Apariencia](docs/capturas/manual-ajustes-apariencia.png)

En **Apariencia → Ventana y barras** eliges los botones de la ventana (estilo y lado), si los de arriba llevan icono, texto o las dos cosas, y en qué lado va el menú de Cid. Para cambiar de sitio un botón de las barras, arrástralo ahí mismo.

![Los botones de la ventana y el orden de los de las barras](docs/capturas/manual-ajustes-barras.png)

En **Apariencia → Editor** se encienden y apagan las ayudas que se ven en el editor: el minimapa, las guías de sangría, la cabecera fija, los colores de los paréntesis, las referencias…

![Lo que se ve en el editor](docs/capturas/manual-ajustes-ver.png)

**Ajustes del editor**: las líneas largas, el margen derecho, lo que hace al escribir y al guardar, la ortografía, git, las tareas y la terminal. Si el proyecto tiene un fichero `.editorconfig`, lo que diga de la sangría, el fin de línea, los espacios del final y la codificación manda sobre esto.

![Ajustes del editor](docs/capturas/manual-ajustes-editor.png)

**Modelos de IA**: qué agente usas, su modelo y sus permisos, y cada cosa que hace Cid con él: los avisos, las marcas en el editor, los puntos de control, el resumen y la comprobación de cada turno, las sugerencias al escribir… Todo se puede apagar por separado. Lo de **Este proyecto** vale solo para la carpeta abierta.

![Ajustes → Modelos de IA](docs/capturas/manual-ajustes-ia.png)

**Sesiones remotas**: las conexiones SSH.

### Buscar en Ajustes

Si no sabes en qué página está algo, escríbelo en **Buscar en Ajustes**. Un clic en el resultado te lleva a la opción y la ilumina.

![Buscando «letra» en Ajustes](docs/capturas/manual-ajustes-buscar.png)

---

## 17. Atajos de teclado

**Ajustes → Atajos de teclado** lista todas las órdenes. Para cambiar uno, pulsa su botón y luego la combinación nueva; Retroceso lo deja sin atajo y Esc lo deja como estaba.

![La página de atajos de teclado](docs/capturas/manual-atajos.png)

Los más útiles. **Ficheros y ventana**:

| Qué | Atajo |
|---|---|
| Nuevo archivo / abrir / abrir carpeta | Ctrl+N / Ctrl+O / Ctrl+Shift+O |
| Abrir rápido | Ctrl+P |
| Paleta de órdenes | Ctrl+Shift+P |
| Guardar / guardar como | Ctrl+S / Ctrl+Shift+S |
| Cerrar la pestaña | Ctrl+W |
| Pestaña siguiente / anterior | Ctrl+AvPág / Ctrl+RePág |
| Explorador / git / navegar / pestañas | Ctrl+Shift+E / G / N / T |
| Barra lateral / terminal | Ctrl+B / Ctrl+J |
| Orden anterior / siguiente de la terminal | Ctrl+Shift+↑ / Ctrl+Shift+↓ |
| Vista previa / vista partida | Ctrl+Shift+V / Ctrl+\ |
| Ventana nueva / pantalla completa | Ctrl+Alt+N / F11 |
| Ajustes / salir | Ctrl+, / Ctrl+Q |

**Escribir y moverse**:

| Qué | Atajo |
|---|---|
| Buscar / reemplazar | Ctrl+F / Ctrl+H |
| Lo encontrado: siguiente / anterior | F3 / Shift+F3 |
| Buscar en el proyecto | Ctrl+Shift+F |
| Ir a la línea | Ctrl+G |
| Otro cursor | Alt+clic, Ctrl+Alt+↑ / ↓ |
| Comentar o descomentar | Ctrl+/ |
| Duplicar la línea / borrarla / moverla | Ctrl+D / Ctrl+Shift+K / Alt+↑ ↓ |
| Dar formato al documento | Ctrl+Shift+I |
| Abrir las sugerencias / aceptar una | Ctrl+Espacio / Tab |
| Pegar del historial | Ctrl+Alt+V |
| Ajustar las líneas largas | Alt+Z |

**Entender, ejecutar y depurar**:

| Qué | Atajo |
|---|---|
| Ir a la definición / verla aquí | F12 / Alt+F12 |
| Buscar sus usos / renombrar | Shift+F12 / F2 |
| Arreglos y cambios posibles | Ctrl+. |
| Compilar y ejecutar / depurar | Ctrl+F5 / Ctrl+Shift+F5 |
| Repetir la última tarea | F5 |
| Punto de parada | F9 |

**El agente de IA**:

| Qué | Atajo |
|---|---|
| Abrir su panel | Ctrl+Shift+A |
| Editar aquí con IA | Ctrl+I |
| Añadir lo elegido a la conversación | Alt+K |
| Cambiar de permisos (en su caja) | Shift+Tab |
| Aceptar una sugerencia o el mensaje siguiente | Tab |
| Parar lo que está haciendo (en su caja) | Esc |
| Sugerencias de la IA al escribir, sí o no | Ctrl+Alt+I |

**Con teclado español**, tres no se pulsan como se leen: comentar es Ctrl+Shift+7; la vista partida, Ctrl+Ç; y plegar y desplegar, Ctrl+Shift y las dos teclas que hay a la derecha de la P.

---

## Pruebas

- `cargo test` pasa las pruebas, entre ellas miles de teclas y textos al azar contra el editor, Vim y el comparador (`CID_FUZZ=30000 cargo test fuzz` para más rondas).
- `pruebas/con-tope.sh` lanza lo que se le diga con un tope de memoria (`pruebas/con-tope.sh cargo test`). Compilar Cid pide varios GB y puede dejar sin memoria un equipo con 8.
- `pruebas/revisar.sh` mira el formato, los avisos de Clippy y que compile con cada combinación de características. Es lo mismo que hace la CI. Los ficheros de `pruebas/sin-formato.txt` aún no siguen el formato: uno nuevo sí tiene que seguirlo.
- `pruebas/grandes.sh` mide tiempo y memoria con ficheros de 1 a 500 MB (los deja en `target/medidas`, 1 GB más o menos).
- `python3 pruebas/raros.py /tmp/raros` crea ficheros difíciles y `pruebas/humo.sh target/debug/cid /tmp/raros` los abre uno a uno en un Cid sin pantalla (hace falta sway y grim) y comprueba que no se cae.

---

## Licencia

Cid Text Editor © 2026 Julio Albisua. Es software libre: puedes
redistribuirlo y/o modificarlo bajo los términos de la [Licencia Pública
General de GNU](LICENSE), versión 3 o (a tu elección) cualquier versión
posterior. Se distribuye tal cual, con la esperanza de que sea útil, pero
**sin ninguna garantía**; ni siquiera la garantía implícita de
comerciabilidad o de idoneidad para un propósito particular.

Cid es un proyecto independiente de software libre. Las integraciones con agentes de IA utilizan las herramientas oficiales instaladas localmente por el usuario. Cada usuario es responsable de disponer de las credenciales correspondientes y cumplir las condiciones de uso de cada proveedor. Cid no está afiliado ni patrocinado por dichos proveedores.
