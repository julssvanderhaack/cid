# Cid: todas las funciones en detalle

La [guía de uso](../README.md#guía-de-uso) enseña Cid con capturas. Aquí está
la lista completa de lo que hace, con los detalles técnicos: qué programas usa
cada cosa, dónde guarda lo suyo, los ajustes y el mapa del código.

## Capturas

| | |
|---|---|
| ![Markdown con su vista previa al lado](capturas/markdown.png) | ![Compilar, ejecutar y depurar desde la barra de arriba](capturas/compilar.png) |
| **Markdown y HTML** con su vista previa al lado, que se actualiza al escribir. | **Compilar y ejecutar**: un botón según el lenguaje (C, C++, Ada, Fortran, Go, Rust, Zig, Python, bash…). |
| ![El depurador parado en un punto de parada, con la pila, las variables y la consola](capturas/depurar.png) | ![Git: los cambios y el comparador, aquí lado a lado](capturas/git-comparar.png) |
| **Depurar** con gdb o debugpy: pila, variables y una consola para evaluar expresiones. | **Git** en su panel y un **comparador** unificado o lado a lado, con las palabras que cambian. |
| ![Una nota con formato: tareas, tabla, imagen y cita](capturas/notas.png) | ![La agenda con el formulario de un evento](capturas/agenda.png) |
| **Notas** al estilo de OneNote, en carpetas: tipografías, colores, tareas, tablas e imágenes. | **Agenda**: eventos con su franja, de todo el día o de varios días, y su nota. |
| ![Ajustes: el desplegable de temas](capturas/temas.png) | ![El editor con un tema claro](capturas/tema-claro.png) |
| **Ajustes** por páginas; los temas de Omarchy, cada uno con sus colores. | **Temas claros y oscuros**; los colores de las pestañas, a tu gusto. |
| ![El panel de pruebas con lo que salió de cada una](capturas/pruebas.png) | ![Ajustes: el desplegable de los botones de la ventana](capturas/botones.png) |
| **Pruebas** de todo el proyecto (Rust, Python, Go, JavaScript, Ada): todas, las que fallaron o una sola, con ✓ y ✗, y su **cobertura**. | **Botones de la ventana** en el estilo que prefieras, cada uno con su muestra. |
| ![Un PDF con su índice y miniaturas](capturas/manual-pdf.png) | ![Las propiedades del documento](capturas/manual-pdf-propiedades.png) |
| **PDF** con la numeración propia, miniaturas de tamaño ajustable, índice con buscador, giro de vista, modo lectura, capas y adjuntos. | **Propiedades del documento**: título, autor, asunto, palabras clave, versión, fuentes y permisos. |
| ![Partir un PDF en trozos](capturas/manual-pdf-partir.png) | ![Los adjuntos de un PDF](capturas/manual-pdf-adjuntos.png) |
| **Partir y juntar PDF** conservando enlaces, índice, campos, capas y adjuntos. | **Capas y adjuntos** en la barra lateral: abrir, guardar, añadir y quitar. |
| ![Revisando el texto reconocido por OCR](capturas/manual-ocr-revisar.png) | ![Las opciones del OCR](capturas/manual-ocr-opciones.png) |
| **OCR revisado**: cada palabra según lo segura que es, `Tab` a la dudosa, diccionario propio y volver a leer una zona. | **OCR** que limpia antes el escaneo (derecho, enderezado, sin motas, en blanco y negro) o lo revisa antes de aceptar. |
| ![El agente al acabar un turno, con las pruebas pasadas](capturas/manual-claude.png) | ![El panel vacío con ideas para empezar](capturas/manual-claude-nuevo.png) |
| **El agente** en su panel: la caja con clip, fichero de contexto y enviar/parar; lo que hace, con su icono y su ruta, y la **tarjeta del turno**. | **Ideas para empezar** con el panel vacío. |
| ![Una comprobación que falla vuelve al agente, que la arregla](capturas/manual-turno-arreglar.png) | ![Un cambio del agente marcado en el editor](capturas/manual-marcas-ia.png) |
| **Comprobar cada turno**: compila y pasa las pruebas; si falla, se lo devuelve al agente. | **Los cambios del agente** en el editor, para conservarlos o deshacerlos uno a uno. |
| ![Un cambio propuesto debajo de lo elegido](capturas/manual-ctrl-i.png) | ![Una nota de la revisión en su línea](capturas/manual-revision-ia.png) |
| **Editar aquí con IA** (Ctrl+I), sin pasar por la conversación. | **Revisar con IA** lo que va en el commit, con notas en sus líneas. |
| ![Un permiso explicado y una pregunta del agente](capturas/manual-permiso.png) | ![Una idea en una carpeta vacía y el programa ya creado](capturas/manual-idea.png) |
| **Permisos** con sus avisos y «¿Qué hace?», y las preguntas del agente. | **Desde una idea**: propone un plan y crea el programa, ya comprobado. |
| ![El historial de conversaciones con buscador y fechas](capturas/manual-claude-historial.png) | ![Editar un mensaje y la cola](capturas/manual-claude-editar.png) |
| **Historial** de conversaciones de la carpeta, con buscador y agrupado por fechas (Hoy, Ayer, Esta semana…). | **Editar un mensaje** ya mandado, con deshacer sus cambios, y la **cola** editable (editar, quitar, mandar ya). |


## Compilar para Linux, para Windows o para los dos

El código es uno solo para todos los sistemas: lo que es de cada uno va
apartado en `src/sys.rs` (y en algún `#[cfg(windows)]`), y lo que se puede
poner o quitar al compilar son *características* de Cargo:

| Característica | Qué hace | De serie |
|---|---|---|
| `una-instancia` | Un solo Cid: lanzarlo otra vez abre lo que se le pasa en el que ya está (`cid --new` arranca otro aparte) | sí |
| `wayland` | Soltar ficheros y el pellizco del touchpad hablando con Wayland (solo Linux) | sí |

`compilar.sh` elige las de cada sistema y deja los paquetes en `dist/`:

```sh
./compilar.sh            # Linux:   dist/cid-X-linux-x86_64.tar.gz
./compilar.sh windows    # Windows: dist/cid-X-windows-x86_64.zip
./compilar.sh todo       # los dos
CID_LINUX="wayland" ./compilar.sh linux   # otras características (vacía: ninguna)
```

Para Windows compila en la propia máquina si están `rustup target add
x86_64-pc-windows-msvc` y [cargo-xwin](https://github.com/rust-cross/cargo-xwin)
(o el destino `x86_64-pc-windows-gnu` con MinGW); si no, lo compila en GitHub
Actions (lo que esté subido en la rama actual, con `gh`) y se baja el `.zip`.
A mano: `cargo build --release --no-default-features --features "wayland"`.

## En Windows

Se compila igual, con el Rust de [rustup](https://rustup.rs) y las
herramientas de C++ de Visual Studio: `cargo build --release` deja
`target\release\cid.exe`. Lo que cambia respecto a Linux (está todo en
`src/sys.rs`):

- Los ajustes, los esqueletos, el diccionario y las notas van en
  `%APPDATA%\cid\`; las sesiones y la copia de los ficheros remotos, en
  `%LOCALAPPDATA%\cid\`.
- Las tareas y «Ejecutar» usan `cmd`, y la terminal, PowerShell.
- Las tipografías se leen de las carpetas de Windows; la fecha, los avisos
  de la agenda y el portapapeles (HTML e imágenes) son los del sistema.
- El PDF se hace con Edge (o Chrome); «Imprimir» se lo pide al programa que
  tenga los PDF (el papel, la doble cara y el color los pone la impresora)
  y, si no sabe, lo abre.
- SSH: el `ssh` de Windows no tiene conexión maestra, así que listar, abrir
  y guardar necesitan entrar con clave o con el agente (sin contraseña).
- Claude: se instala desde el panel con su instalador oficial (PowerShell);
  no hace falta VS Code.
- No hay pellizco del touchpad (`Ctrl+rueda` sí).
- La biblioteca de C va dentro del `.exe` (`.cargo/config.toml`): no hace
  falta el Visual C++ Redistributable.

El instalador lo hace el CI con Inno Setup (`packaging/windows/cid.iss`), y lo
prueba: lo instala, mira que Cid conteste y lo desinstala. Los programas y los
agentes que se marcan los instala `dependencias.ps1`, cada uno por su vía
oficial (winget, npm o el instalador del agente); si uno falla, sigue con los
demás y lo dice. El que ya está se actualiza por donde se puso. Cid lleva dentro
el mismo guion para los botones de **Ajustes → Modelos de IA → Programa**
(`src/agent/clis.rs`), y queda también en su carpeta, para usarlo a mano:

```powershell
powershell -ExecutionPolicy Bypass -File "$env:LOCALAPPDATA\Programs\Cid\dependencias.ps1" -Que gemini
```

Sin preguntas: `cid-X-windows-x86_64-setup.exe /VERYSILENT /TASKS="git,claude"`.
Para probar en el CI que se instalan todos de verdad: `gh workflow run ci.yml
-f probar_agentes=true`.

## Qué tiene

- **Ventana propia**, sin la barra de título del sistema. Arriba, a todo lo
  ancho: el botón del logo con su menú (Nuevo archivo, Plantillas, Ventana nueva,
  Abrir archivo, Abrir carpeta, Proyecto nuevo con IA, Recientes, Recargar,
  Historial local, Línea de tiempo, Imprimir y exportar, Comparar, Sesiones
  remotas, Disposiciones, Procesos, Ajustes, Acerca de, Salir), el menú
  Edición, los botones de guardar (con su flecha), imprimir, deshacer y
  rehacer (solo el icono), el de vista previa y el de compilar o ejecutar, y
  minimizar / maximizar / cerrar; el resto de la barra queda limpio. El logo puede ser icono y texto,
  solo el icono o solo el texto (Ajustes → Apariencia). La barra se arrastra
  para mover la ventana; doble clic la maximiza.
- **Pestañas en la barra de arriba**: empiezan en el hueco que dejan los
  botones, tras el último; cuando no caben más, las siguientes pasan a la
  fila de debajo. Con el panel de pestañas de la barra lateral abierto van
  todas en él y arriba no hay ninguna.
- **Fila de pestañas** debajo (solo con las que no caben arriba), a todo lo ancho, con los colores del
  tema en tres grupos (o los que elijas en Ajustes → Apariencia → «Colores
  de las pestañas»: paleta o cualquier color): código, cabeceras (`.h`, `.hpp`…) y documentos (PDF,
  HTML, Markdown y notas). Clic derecho en una pestaña no activa: «Abrir» o
  «Ver al lado». No está mientras se ve el
  panel de pestañas de la barra lateral, ni cuando caben todas arriba (el
  `+` de nuevo archivo va entonces tras la última).
  Las pestañas se **arrastran** para cambiarlas de sitio, también de arriba
  a la fila y al revés. Si no caben, no
  se encogen: la fila se **desplaza** con las flechas `‹` `›` de los lados,
  la rueda del ratón o el touchpad (y la que eliges se pone a la vista); el
  `+` de nuevo archivo pasa entonces a la barra de arriba.
- **Varias ventanas** (`Ctrl+Alt+N` o «Ventana nueva» en el
  menú): cada una con sus pestañas, su carpeta, su terminal y su panel del
  agente. Una pestaña se lleva a otra ventana arrastrándola fuera de la suya
  (si no la sueltas sobre otra ventana de Cid, se abre una nueva con ella) o
  con clic derecho → «Mover a otra ventana»; va tal como está, con sus
  cambios sin guardar y su deshacer. La `x` cierra solo esa ventana; `Ctrl+Q`
  sale de todas (lo de las demás pasa a la principal, que es la que guarda
  la sesión).
- **Historial local** (menú de Cid → «Historial local…»): cada vez que se
  guarda un fichero queda una copia (hasta 50 por fichero y 30 días, en
  `~/.local/state/cid/historial`). Se elige una por la hora y se compara con
  lo de ahora o se vuelve a ella (`Ctrl+Z` lo deshace). Se puede quitar en
  Ajustes.
- **Soltar ficheros** arrastrados desde el gestor de archivos: en cualquier
  parte de la ventana se abren en pestañas (una carpeta sola, como
  proyecto); en el panel de Claude se adjuntan a su próximo mensaje.
- **Barra lateral** con su riel de iconos (su botón está abajo a la
  izquierda, en la línea de estado):
  - el **explorador** de la carpeta del proyecto (clic derecho: nuevo
    archivo, nueva carpeta, renombrar, eliminar, copiar la ruta y mostrarlo
    en el explorador de archivos del sistema: el Explorador de Windows, el
    Finder o el gestor de archivos de Linux); los
    archivos ocultos (los que empiezan por punto) se ven o no según Ajustes
    → Apariencia, o desde el menú de la carpeta junto a su título;
  - **Pestañas**: los ficheros abiertos en lista, con su carpeta;
  - **Navegar**: las funciones, tipos y títulos del fichero, con filtro; un
    clic lleva a su línea y se marca dónde está el cursor; con la vista
    previa (en lugar del código o al lado), la lleva también a ese título.
    En una nota, sus títulos (el de la página y los de Título 1, 2 y 3);
  - **Esqueletos**: un `switch`, un bucle, una función… del lenguaje del
    fichero, que se insertan con la sangría de la línea;
  - **Buscar**, como el de Xedit: lo encontrado se ilumina en el texto y en
    la barra de desplazamiento, `Enter` / `F3` van al siguiente, «Reemplazar»
    y «Reemplazar todo» (un solo `Ctrl+Z` lo deshace) e «Ignorar mayúsculas»,
    que escribe el nuevo como estaba el viejo (`PUERTO` → `PORT`). Con la
    vista previa (en lugar del código o al lado), lo encontrado se ilumina
    también en ella (tablas incluidas), un clic en la lista la lleva a esa
    coincidencia y `F3` / ↑ ↓ van de una en una por lo que se ve, marcando la
    misma en la lista. En una nota busca en sus párrafos y tablas, y
    reemplaza sin quitar el formato. Con «En
    el proyecto» (`Ctrl+Shift+F`) busca en todos los ficheros (lo hace
    Cid, sin `rg` ni `grep`, saltándose lo de `.gitignore`), por palabra completa o expresión regular, agrupado por fichero;
    el clic derecho, en un fichero o en una de sus líneas, da el mismo menú
    que en el explorador («Abrir», en una línea, lleva a ella), y si se
    renombra o se borra algo, la búsqueda se repite. Con «Reemplazar» (o
    `Ctrl+H` ahí) se ve cómo queda cada línea antes de cambiarla, se quita la
    que no se quiera y se deshace todo de una vez; el fin de línea y la
    codificación de cada fichero se respetan;
  - **Git** (`Ctrl+Shift+G`): ver abajo;
  - **Pruebas**: las pruebas unitarias de todo el proyecto (ver abajo).

  Navegar solo aparece con un fichero de un lenguaje reconocido o una nota, y
  Esqueletos, con un fichero de un lenguaje reconocido.
- **Varios cursores**: `Alt+clic` pone otro, `Ctrl+Alt+↑/↓` (o
  `Mayús+Alt+↑/↓`) añade uno en la línea de al lado y `Alt+arrastrar` elige
  en columna. Escribir, borrar, moverse, copiar y pegar actúan en todos, y es
  un solo paso de deshacer. `Esc` vuelve a uno.
- **Esqueletos en las sugerencias** (como company-mode): los del lenguaje y
  los de `snippets.toml` cuya palabra empieza por lo escrito van los primeros
  de la lista, con su forma a la vista al lado; Tab los pone con
  `Doc::insert_snippet`. Ajuste `suggest_snippets`.
- **Sugerencias de la IA** (`aisuggest.rs`, botón «IA» de la barra de abajo,
  solo con código): tras 650 ms sin teclear al final de una línea se le pasa
  lo de alrededor del cursor (120 líneas antes y 40 después) al **agente
  elegido en la barra**, porque solo trabaja una IA a la vez:
  - Con Claude: `claude -p --input-format stream-json --tools ""
    --no-session-persistence --model haiku`, que se queda abierto entre una y
    otra (`ai::Warm`): arrancarlo cuesta más de un segundo y con él en marcha
    contesta en unas décimas. Se cambia por otro cada 10 preguntas y se cierra
    a los dos minutos y medio sin usarlo.
  - Con GitHub Copilot: `copilot -p … --silent --available-tools
    --no-custom-instructions --session-id <uuid>`, con el código en la orden
    (Copilot no lee la entrada), recortado a 60 KB (6 KB en Windows). Se lanza
    en una carpeta temporal y su sesión se borra al acabar, para que no llene
    su historial.
  - Con OpenCode, Codex, Gemini o un agente de `agentes.json` quedan en pausa (sin tocar el ajuste).

  Lo que contesta se dibuja en gris detrás del cursor, tapando los cierres que
  ya había (el `)` que pone el editor). Tab lo pone y, si ya traía esos
  cierres, los sustituye en vez de repetirlos. Ajustes `ai_suggest`,
  `ai_suggest_model` (Claude) y `copilot_suggest_model` (Copilot, vacío: el
  de la cuenta).
- **La próxima edición** (con Claude, ajuste `ai_next_edit`): si el cursor no
  está al final de una línea, o ahí no hay nada que seguir, se le pasan los
  últimos cambios como un diff, el código de alrededor con sus números de
  línea y los errores del analizador, y contesta con unas líneas y su texto
  nuevo (o nada). Se enseña en una tarjeta junto a ellas; Tab lo aplica y
  pregunta por el siguiente.
- **Editar aquí con IA** (`aiedit.rs`, Ctrl+I): una pregunta suelta
  (`ai::Engine`) con lo elegido y su fichero (entero hasta 400 líneas; si no,
  150 a cada lado). Contesta solo el texto que lo sustituye; no se aplica si
  lo elegido ha cambiado entre medias.
- **Las marcas de los cambios del agente** (`aimarks.rs`, ajuste
  `agent_hunks`): de cada fichero se guarda cómo estaba y cómo lo ha dejado;
  conservar un bloque lo pasa a lo de antes y deshacerlo lo quita del
  fichero (que se guarda, si no tenía nada pendiente). Un bloque en el que
  escribe el usuario deja de contar.
- **Revisar los cambios** (`aireview.rs`): el diff de lo preparado (o de todo),
  con 12 líneas alrededor y el número de cada una, y las notas en JSON. Cada
  nota recuerda lo que ponía su línea para encontrarla si se mueve.
- **Los cambios del agente** (`agentdiff.rs`): en la barra de abajo, al lado
  de su botón, las líneas añadidas y quitadas en la conversación (`+12 −3`,
  contadas como git), al día mientras trabaja. Al pulsarlas (o con `/diff`,
  o eligiendo un fichero en «ficheros cambiados») se abre una pestaña con la
  lista de ficheros a la izquierda, cada uno con sus líneas, y el elegido
  comparado: como estaba antes de su primer cambio y como está en
  el disco. Doble clic en uno lo abre; el borde de la lista se arrastra.
  Cuentan los cambios hechos con sus herramientas de editar, no los de las
  órdenes de la terminal (un `sed`, un script…).
- **Mapa de los agentes** (`agentmap.rs`, botón de la cabecera del panel de
  Claude): se construye con los mensajes `stream-json` de la CLI (cada uno
  pasa por `AgentMap::on_event` en `AgentState::handle`). Un `tool_use` de
  `Task`/`Agent` es un subagente nuevo; lo que hace lleva
  `parent_tool_use_id`. Los `file_path`/`notebook_path` de Read, Edit,
  Write, MultiEdit y NotebookEdit son sus ficheros (leídos o cambiados) y,
  hasta su `tool_result`, lo que está tocando ahora.
- **Botón «Mostrar»** (el ojo de la barra de abajo): interruptores de lo que se ve y de
  las sugerencias, con su marca; el menú vuelve a abrirse al cambiar uno. La
  lista, sus nombres de orden y sus atajos de fábrica (Ctrl+Alt+letra) están
  en `show.rs`; las órdenes van en `keys::COMMANDS` y los atajos de fábrica
  salen de ahí en `App::shortcut`.
- **Modo Vim** (Ajustes → Editor → Teclado): Normal, Insertar, Visual,
  Visual de líneas y Reemplazar; movimientos, operadores con cuentas y
  objetos de texto, registro (también al portapapeles), repetir con `.`,
  buscar con `/ ? n N * #` y la línea de órdenes (`:w :q :wq :x :q! :N :s
  :%s :vs :e`). Está en `vim.rs`, delante de `editor::handle_event`.
- **Ajuste de línea** (`Alt+Z` o su botón): las líneas largas se parten al
  ancho de la vista en lugar de desplazarse con la barra horizontal; ↑ y ↓
  van por las filas de la pantalla.
- **Vista previa** de Markdown y de HTML (`Ctrl+Shift+V` o el botón del ojo):
  títulos, listas, citas, código, tablas, enlaces, imágenes y emojis en color. Del HTML se ve
  la estructura y el texto, sin CSS ni JavaScript. Los enlaces a otra parte
  del documento (`[Índice](#índice)`, con los nombres de los títulos como en
  GitHub, `{#id}` o un `id` de HTML) llevan a ella, y `otro.md#sección` abre
  ese fichero por esa sección. Los atajos siguen valiendo: `Ctrl+F` marca lo
  buscado en lo que se ve y `F3` / `Shift+F3` van de uno a otro; `Ctrl+Z` /
  `Ctrl+Y`. **Zoom**, también en la de al lado: los botones `−` `100 %` `+`
  de la barra de abajo (a la izquierda del agente de IA; el porcentaje vuelve
  al normal), `Ctrl++` / `Ctrl+-` / `Ctrl+0`, `Ctrl+rueda` y el pellizco del
  touchpad. Las imágenes crecen con la letra, lo que se estaba leyendo no se
  mueve de su sitio y las vistas previas siguientes se abren con el último
  tamaño elegido.
- **Visor**: las imágenes (PNG, JPEG, GIF animado, WebP, BMP, ICO; la rueda
  acerca, arrastrar mueve, doble clic ajusta) y los PDF (los lee y los
  dibuja el propio Cid, sin instalar nada; `Ctrl+rueda`, `Ctrl++` / `Ctrl+-` / `Ctrl+0` y el pellizco del
  touchpad cambian el tamaño, suave y hacia donde está el ratón; si la página
  no cabe a lo ancho, se mueve también de lado; el desplazamiento y el
  pellizco tienen inercia, y los bordes ceden y vuelven, como en Vista Previa). En un PDF, la barra de abajo lleva además
  **dos páginas** (una al lado de la otra) y **la página entera** (o las dos).
- **Lector de PDF**: en la barra lateral, el botón **Páginas y marcadores**
  (el **índice** y las **miniaturas**); en la barra de abajo, junto a «PDF»,
  volver, anterior y siguiente, la **página actual / total** (`Ctrl+G`; con
  la **numeración propia** del PDF si la tiene: «iv (4 de 120)», y se puede
  ir escribiendo «iv») y
  **buscar** (`Ctrl+F`, `F3`, sin tildes ni mayúsculas); y los **enlaces**, a otra parte del PDF o a internet
  («Volver» o `Alt+←` para regresar). El índice tiene su **buscador**; las
  miniaturas, su **tamaño** (del 50 al 150 %). **Girar la vista** (abajo, o
  en «Herramientas → Ver»; clic derecho: al otro lado) gira lo que se ve sin
  cambiar el PDF; el **modo lectura** pone dos páginas a pantalla completa sin
  nada más (`Esc` para salir); y con mucho aumento la página se dibuja **por
  trozos**, nítida a cualquier zoom. Las **capas** del PDF se encienden y
  apagan (solo cambia lo que se ve) y los **adjuntos** se abren, se guardan,
  se añaden y se quitan, cada cosa en su pestaña de la barra lateral.
  **Rellena formularios** (los de la
  Administración y cualquiera: texto, casillas de una letra, marcas, opciones
  y listas; `Tab` pasa al siguiente) y **firma con una imagen** («Firmar», en la barra de arriba: PNG o JPG,
  que se pone, se mueve y se agranda con el ratón; si tiene fondo blanco se
  quita). Se guarda en el mismo PDF con `Ctrl+S`, sin Acrobat.
  **«Anotar»** (arriba) saca una barra flotante: resaltar, subrayar y tachar
  (sobre el texto elegido, o un recuadro en los escaneos), nota, texto,
  dibujo a mano, rectángulo, elipse, línea y flecha, con cinco colores y el
  grosor; también **tachar de verdad** (borra del PDF las letras, imágenes y
  anotaciones de debajo), **editar texto** (pulsar en una línea o arrastrar
  un recuadro y escribir lo nuevo) y **medir** (con la escala del plano).
  Cada cambio es una versión: `Ctrl+Z` / `Ctrl+Y` (y los botones de la barra)
  los deshacen y rehacen; se hacen en otro hilo y en orden, y `Ctrl+S` los
  guarda: **por partes** al final del fichero (rápido, y sin tocar lo que ya
  había, firmas incluidas) si se puede, y si no, entero; siempre a un
  temporal que se comprueba antes de ponerlo en su sitio. Lo que no se ha
  guardado se copia cada minuto aparte: si Cid se cierra sin guardar, al
  volver a abrir el PDF ofrece **recuperarlo**. Si el PDF cambia en el disco,
  se vuelve a leer (o, si hay cambios aquí, avisa). La barra lateral del PDF tiene **Páginas** (girar, borrar, en
  blanco, insertar otros PDF, guardar las elegidas en otro PDF, elegir varias
  con `Ctrl`/`Mayús` y arrastrarlas para ordenarlas), **Notas** (los
  comentarios en hilos: ir, cambiar, **responder**, quitar) y **Firmas** (comprobarlas: quién,
  cuándo, si vale o si el PDF cambió después; RSA con SHA-1/256/384/512, sin
  mirar si la entidad es de confianza). **«Herramientas»** (el engranaje):
  **partir** (cada tantas páginas o delante de las que se digan, viendo antes
  los trozos), **juntar con otros PDF** (cada uno con su marcador en el
  índice; al partir, juntar o sacar páginas se conservan los enlaces, el
  índice, los campos, las capas y los adjuntos), las **propiedades del
  documento** (título, autor, asunto y palabras clave, que se cambian; la
  versión, el tamaño de página, las fuentes y si van incrustadas, el cifrado
  y los permisos), insertar imágenes, marca de agua, encabezado,
  pie, números de página y Bates (`{n}`, `{total}`, `{fecha}`, `{bates}`),
  **OCR** con tesseract (capa de texto invisible; antes limpia la imagen si
  se pide: ponerla derecha, enderezarla, quitarle las motas, pasarla a blanco
  y negro; y se puede **revisar** antes de aceptarlo: cada palabra coloreada
  por lo segura que es, `Tab` a la siguiente dudosa, corregirla, un
  diccionario propio en `~/.config/cid/ocr-diccionario.txt` y volver a leer
  una zona o la página), **firmar con certificado**
  PAdES (`.p12`/`.pfx` o tarjeta PKCS#11 con OpenSC, visible donde se diga y
  con la imagen de la firma; se guarda aparte, «-firmado»), **proteger** con
  contraseña AES-256 y permisos (y quitarla; los PDF con contraseña la piden
  al abrirse y se vuelven a cifrar al guardar), exportar e importar los datos
  del formulario (XFDF y FDF), **comparar con otro PDF** (el texto, en el
  comparador), **comprobar la accesibilidad** y **leer en voz alta**
  (espeak-ng o speech-dispatcher; en Windows y macOS, la voz del sistema).
  Los formularios **calculan** como en Acrobat (`AFSimple_Calculate`,
  `AFNumber_Format`, `AFPercent_Format` y JavaScript sencillo).
  **«Exportar»**, también arriba, pasa el PDF a **Word** (con el diseño de la
  página o solo el texto, en párrafos y títulos), OpenDocument, PowerPoint,
  texto, página web o imágenes PNG/JPG, sin subirlo a ninguna web (conservar
  el diseño lo hace LibreOffice, si está instalado).
  Los **documentos** de Word (`.docx`, y también el antiguo `.doc`),
  OpenDocument de LibreOffice (`.odt`, `.ott`, `.fodt`) y RTF se ven **en
  páginas**, como en un procesador de textos: con sus márgenes, encabezados
  y pies, tablas e imágenes, una página bajo otra o dos al lado (con el
  zoom y la página entera del visor de PDF), y se elige y copia el texto.
  Cid los reparte en páginas él mismo (con el motor de WordCraft,
  `ravenrs-word`, y `docxide-pdf`), sin Word ni LibreOffice; la primera vez
  tarda un poco y luego se guardan en la caché. Con el **ojo** se leen de
  corrido, sin páginas, y al **buscar** se pasa a esa vista, que es donde se
  marcan los resultados. Son de solo lectura.
  Las **hojas de cálculo** (Excel `.xlsx`, `.xlsm`, `.xlsb`, `.xls` y
  LibreOffice `.ods`) se ven como tabla: columnas A, B, C…, filas, las hojas
  abajo y, arriba, la celda elegida con lo que tiene o su fórmula. Se eligen
  celdas con el ratón (o pulsando en las letras y números de los lados) y
  con las flechas y Mayús, y `Ctrl+C` las copia con tabuladores, para
  pegarlas en otra hoja. Las fórmulas no se recalculan (se ve el resultado
  que se guardó) y no se editan. Los **CSV** y **TSV** se ven igual con el
  ojo, y con el ojo se vuelve al texto, que se edita como siempre.
- **Zoom en la barra de abajo**, en todo (código, notas, vistas previas,
  imágenes, PDF): `−` `100 %` `+` a la izquierda del agente de IA. El
  pellizco del touchpad también vale en el código y va **a pasos**, como los
  botones (en el código, un punto de letra cada vez), igual que `Ctrl+rueda`.
- **Seleccionar y copiar en los visores** (la vista previa, la de al lado,
  los PDF y el comparador): el texto que se ve se elige arrastrando con el
  ratón (doble clic: la palabra; triple: el párrafo o la línea; `Mayús+clic`:
  hasta ahí; arrastrar fuera de la vista la desplaza), `Ctrl+A` lo selecciona
  todo y `Ctrl+C` lo copia. El botón derecho abre un menú con «Copiar» y
  «Seleccionar todo» (y, sobre un enlace, abrirlo o copiarlo). De la vista
  previa se copia lo que se lee, no el Markdown: las listas con sus marcas y
  las tablas con tabuladores. En el comparador se elige en un lado cada vez.
  En los PDF se elige por palabras (el texto lo saca Cid de la página; en
  una página sin texto, o con el botón del medio, arrastrar la mueve). En una
  imagen, `Ctrl+C` y el botón derecho copian la imagen. Lo mismo en la
  **conversación con Claude**: se elige de un mensaje a otro (preguntas,
  respuestas y lo que va haciendo) y, tras pulsar en ella, `Ctrl+C` y
  `Ctrl+A` son suyos hasta que se pulse o se teclee en otro sitio.
- **Tipografías**: las del editor y de la interfaz se eligen en Ajustes entre
  las instaladas en el sistema (para el editor, las monoespaciadas).
- **Vista partida** (`Ctrl+\` o su botón): otro fichero al lado, o la vista
  previa junto al Markdown / HTML, que va a la parte donde está el cursor
  (se quita en Ajustes). Un clic en un lado le da el teclado; la raya del
  medio se arrastra. El candado de su cabecera hace que los dos ficheros se
  desplacen a la vez.
- **Disposiciones con nombre** (menú de Cid → Disposiciones): qué paneles se
  ven y de qué tamaño, guardado con un nombre para volver a ello.
- **Procesos de Cid** (menú de Cid): lo que ha lanzado Cid, con procesador y
  memoria, y un botón para pararlo.
- **Comparador**, con los colores de la
  sintaxis como en el editor: unificado (así se abre) o lado a lado,
  las palabras que cambian resaltadas, «solo cambios», saltar de cambio en
  cambio (`N` / `P`, `F7` / `F8`), las marcas en la barra de desplazamiento y
  guardar como `.patch`. Desde «Comparar…»: con lo guardado en el disco, con
  otra pestaña, con un fichero o con el portapapeles. También entre dos
  pestañas o dos ficheros cualesquiera: clic derecho en uno → «Elegir para
  comparar», y en el otro → «Comparar con «…»». Lo mismo con **dos
  carpetas** desde el explorador: sale la lista de lo que cambia y lo que
  está solo en una (sin `.git`, `target`, `node_modules`…); elegir uno que
  cambia lo abre en el comparador.
- **Git**, en su panel: cambios preparados y sin preparar (clic: ver los
  cambios; `+` preparar; deshacer: descartar), commit y enmendar, traer /
  bajar / subir, ramas (cambiar, crear, fusionar, rebase, borrar), etiquetas,
  stash, deshacer el último commit, continuar o abortar un merge / rebase,
  `git init`, y «Orden de git…» para cualquier otra. El **historial**: cada
  commit despliega sus ficheros; clic, lo que cambió; clic derecho, el fichero
  tal como estaba antes o como quedó, checkout, revert, cherry-pick, reset,
  rama o etiqueta desde ahí. También el historial y el *blame* de un fichero.
  La rama se ve en la línea de estado.
- **Inercia al desplazar** con dos dedos en el touchpad, en todo Cid: al
  levantarlos, lo que se mueve sigue deslizándose y frena poco a poco. En la
  vista previa de Markdown y HTML, los bordes ceden y vuelven como en un PDF.
- **Sesión, como Notepad++**: al salir no pregunta; al volver a abrir la
  carpeta están las mismas pestañas, incluso las que no se habían guardado
  (y las «sin título»). Se guarda cada pocos segundos en
  `~/.local/state/cid/sessions/`. Se puede quitar en Ajustes. Sin decirle
  carpeta, Cid se abre en la de la última vez; lanzado desde la terminal, en
  la carpeta donde se esté. Si un fichero con cambios sin guardar ha cambiado
  en el disco mientras tanto, se pregunta. Una copia que no se puede poner en
  su sitio, o de una sesión que no se puede leer, no se borra: se queda en esa
  carpeta como `recuperado-…`.
- **Código** (con el servidor LSP del lenguaje): errores y avisos subrayados y
  contados en la línea de estado; `F12` / `Ctrl+clic` ir a la definición,
  `Ctrl+F12` a la declaración, también a la implementación, `Alt+F12` **ver la
  definición** en una ventanita sin salir de donde estás, `Shift+F12` sus
  usos (en el panel de Buscar, por ficheros), `F2` renombrar en todo el proyecto, la ayuda al pasar el ratón y la
  de los parámetros al escribir. **Arreglos rápidos**: una bombilla al final
  de la línea con un error cuando el servidor sabe arreglarlo (importar,
  corregir…), y `Ctrl+.` para los arreglos y refactorizaciones de lo
  seleccionado (extraer, reescribir…). Los **tipos deducidos** salen al final
  de la línea (se puede quitar en Ajustes). Sin LSP, la definición se busca en
  un índice del proyecto, y el autocompletado sugiere sus funciones.
- **Historial de lo copiado** (`Ctrl+Alt+V`, o «Pegar del historial…» en
  el menú del botón derecho): lo último que se ha copiado o cortado en Cid, y
  lo pegado de fuera (hasta 20), para volver a pegarlo. Solo en memoria: no
  se guarda en el disco.
- **Herramientas de edición**, como las de gedit (menú Edición): comentar
  (`Ctrl+/`), subir y bajar líneas (`Alt+↑/↓`), borrar línea
  (`Ctrl+Shift+K`), unir, ordenar, quitar repetidas, mayúsculas / minúsculas
  / Título, quitar espacios finales, tabuladores ↔ espacios, fecha y hora,
  estadísticas. Además: **cada pareja de paréntesis de un color** según lo
  honda que esté, en HTML / XML **la etiqueta de cierre cambia a la vez** que
  la de apertura (y al revés), las dos se quitan en Ajustes; el paréntesis pareja iluminado, paréntesis y comillas
  que se cierran solos, margen derecho y quitar espacios al guardar. Si el
  proyecto tiene `.editorconfig`, manda él: la sangría al abrir y, al
  guardar, el fin de línea, los espacios y el salto del final y la
  codificación (los tabuladores se siguen viendo de 4).
- **Esqueletos propios** en `~/.config/cid/snippets.toml` (el `+` del panel lo
  crea con ejemplos); se recargan al guardarlo.
- **Abrir archivo** renovado: lugares (inicio, documentos, proyecto,
  recientes), filtro al teclear, tamaño y fecha, ordenar por columnas, ver
  ocultos, manejo con flechas / Enter / Retroceso y `Ctrl+clic` para abrir
  varios. Aquí y al guardar o exportar se crean carpetas (`Ctrl+Shift+N`) y se
  renombran (`F2`), también con el clic derecho.
- **Idioma**: español o inglés, en Ajustes, al momento.
- **Texto en una cuerda (rope)**: insertar y borrar es rápido en ficheros
  grandes. Deshacer y rehacer por pasos.
- **Archivos grandes**, hasta 512 MB: se leen y se escriben por bloques.
  Desde 8 MB, 300.000 líneas o una línea de 100.000 caracteres, la barra de
  abajo dice «Archivo grande» y se quita lo que cuesta según el tamaño
  (coloreado, plegado, símbolos, git, corrector, servidor de lenguaje, vista
  previa, y formato y recorte al guardar). Una línea de más de 10.000
  caracteres se ve partida en filas, también sin el ajuste de línea. El
  historial local guarda copias de ficheros de hasta 4 MB.
- **Historial de cambios por línea, como Notepad++**: una barrita junto al
  número, naranja mientras la línea no se ha guardado y verde una vez
  guardada. Deshacer devuelve a cada línea la marca que tenía.
- **Coloreado de sintaxis** de unos 200 lenguajes (las gramáticas de Sublime
  Text y de `bat`). Se adivina por el nombre o la primera línea, y se cambia
  pulsando su nombre en la línea de estado. Los colores son los de la terminal
  del tema, como en Xedit.
- **Autocompletado**: las palabras del fichero y las palabras clave del
  lenguaje, y lo que diga su servidor LSP si está instalado (`rust-analyzer`,
  `clangd`, `pyright`, `typescript-language-server`, `gopls`,
  `lua-language-server`, `bash-language-server`, `ada_language_server`…).
  Sale solo al escribir, o con `Ctrl+Espacio`; `Tab` lo acepta, y `Enter` y
  `→` lo cierran sin poner nada (Enter sigue en la línea siguiente).
- **Terminal integrada** (`Ctrl+J`): el emulador de Alacritty, con los
  colores del tema. Se abre en la carpeta del proyecto o en la del fichero
  activo, según se elija en Ajustes. Con `Ctrl` pulsado se subrayan los
  `fichero:línea` (de gcc, rustc, Python…) y las direcciones web de la
  salida; `Ctrl+clic` los abre. Con bash distingue las órdenes: una raya dice
  si cada una acabó bien, falló o sigue en marcha; `Ctrl+Shift+↑`/`↓` van de
  una a otra, el botón derecho copia la salida de una sola, y junto a la
  última que ha fallado sale «Que lo arregle el agente». Para eso Cid arranca
  bash con unas líneas suyas detrás del `.bashrc`, que no se toca (con otra
  shell, dentro de `ssh` o en Windows, la terminal va sin marcas).
- **Botones de la ventana** en el estilo que se elija (Ajustes → Apariencia,
  en un desplegable con una muestra de cada uno): GNOME en caja (el de
  serie), Cid, Windows 11, Windows clásico, macOS, Windows XP, GNOME, KDE u
  Omarchy.
- **Un solo Cid**: lanzarlo otra vez (`cid carpeta`, `cid fichero…`) abre lo
  pedido en el que ya está abierto, en una ventana o en pestañas; `cid
  --new` arranca uno aparte. La ventana principal vuelve a nacer donde
  estaba la última vez.
- **Temas**: Tokyo Night, Catppuccin (Mocha y Latte), Gruvbox, Nord,
  Everforest, Matte Black, Indra (claro y oscuro), CWP, Cobalt2, Roadster…, y
  todos los de Omarchy (los de `~/.config/omarchy/themes` y los del sistema,
  de su `colors.toml`). Se eligen en un desplegable en Ajustes, cada uno con
  sus colores.
- **Barra de arriba**: el menú Cid (archivos, imprimir, comparar, SSH,
  ajustes) y a su lado **Edición** (líneas, mayúsculas, sangría, plegar,
  macros, tareas, depurar); luego guardar (con su flecha: guardar como,
  guardar todo), imprimir, deshacer, rehacer, vista previa (clic derecho:
  al lado) y nuevo. Los botones pueden ser solo icono, solo texto o los dos.
  Abajo a la izquierda: barra lateral, terminal, pantalla completa, vista
  partida y ajustar las líneas. Los botones de las dos barras se ordenan
  como quieras arrastrándolos (Ajustes → Apariencia → Ventana y barras).
- **F11** (la barra de abajo sigue a la vista): toda la ventana a pantalla completa o solo el editor (con la vista
  partida y la terminal, y si se quiere la barra del agente de IA), según
  Ajustes → Apariencia.
- **Plantillas** (menú de Cid → Plantillas…): las de fichero y los
  esqueletos de código de cada lenguaje, con un selector de lenguaje (sale el
  del fichero que se ve) y por tipos: ficheros, funciones, clases y tipos,
  control, pruebas y otras, con lo que quedaría al lado. Las de fichero piden
  el nombre y lo crean; las demás se escriben donde está el cursor. Salen
  también las tuyas (`snippets.toml` y `~/.config/cid/plantillas/`).
- **Plantillas de fichero nuevo**: lo que se crea desde el explorador sale
  con lo de siempre de su lenguaje (el `main` de C, C++, Go, Java, Zig, Ada o
  Fortran, la guarda de un `.h`, el `#!` de bash, el esqueleto de HTML…) y,
  si se elige una licencia en Ajustes (`MIT`, `GPL-3.0-or-later`…), una
  cabecera con ella, el año y el autor (el de git). Las propias, en
  `~/.config/cid/plantillas/`: `plantilla.<ext>` o el nombre entero
  (`Makefile`), con `${nombre}`, `${fichero}`, `${fecha}`, `${año}`,
  `${autor}`, `${licencia}`, `${GUARDA}` y `${cursor}`.
- **Explorador**: cada fichero con su icono (la carpeta abierta o cerrada,
  las letras y el color de su lenguaje, una imagen, un documento…). En su
  cabecera, los botones para **abrir otra carpeta** (o una reciente, o la de
  arriba, y ver los archivos ocultos), elegir **qué se ve a la derecha** (la
  fecha y la hora en que se cambió, el tamaño o nada), **ordenar** (por
  nombre, por fecha o por tipo, también al revés) y volver a leer la carpeta.
  El botón derecho tiene comparar, copiar, cortar y pegar, archivo o carpeta
  nuevos, renombrar, eliminar, añadir a la conversación con el agente, copiar
  la ruta y abrir la carpeta que lo contiene.

### Moverse

- **Abrir rápido** (`Ctrl+P`): ficheros del proyecto con búsqueda difusa;
  `:N` va a la línea N y `#nombre` busca símbolos.
- **Paleta de órdenes** (`Ctrl+Shift+P`): todo — los menús, las órdenes con
  atajo, ejecutar y compilar, las tareas y lanzadores del proyecto, las
  pruebas, los paneles, los temas y los idiomas.
- **Marcadores** (`Ctrl+F2`, `Shift+F2` / `Ctrl+Shift+F2` para saltar), con
  marcas en la barra de desplazamiento.
- **Ruta y símbolos** sobre el editor, y **cabecera fija** con la función o el
  bloque donde está el cursor.
- **Partes de palabra** (`Ctrl+Alt+←/→`): para en cada parte de `camelCase` y
  `snake_case`.
- **Desplazarse con el botón del medio**: clic con la rueda y el texto corre
  hacia el ratón.
- **Jerarquía de llamadas**: quién llama a una función (`Shift+Alt+H`) y a qué
  llama, y «N referencias» al final de la línea de cada función.

### Editar

- **Plegado** de bloques (llaves, sangría, títulos de Markdown):
  `Ctrl+Shift+[` / `]` o la flecha del margen.
- **Guías de sangría** y **minimapa**.
- **Muestras de color** junto a `#hex` y `rgb()`; al pulsarlas se abre un
  selector que cambia el texto.
- **Emmet** en HTML y CSS con `Tab` (`ul>li.item*3`, `m10`, `!`…).
- **Macros**: grabar con `Ctrl+Shift+R` y repetir con `Ctrl+Shift+Y`.
- **Ampliar / reducir la selección** (`Shift+Alt+→/←`): palabra, comillas,
  paréntesis, línea, párrafo, todo.
- **Caracteres invisibles o que engañan** (anchura cero, dirección, letras
  cirílicas que parecen latinas) marcados en un recuadro.
- **Lenguaje adivinado** al pegar en un documento nuevo.
- **Corrector ortográfico**, dentro de Cid (sin `hunspell`): en los textos
  todo y en el código solo los comentarios. El clic derecho da sugerencias y
  «Añadir al diccionario» (`~/.config/cid/palabras.dic`). Trae el español y
  el inglés; para otro idioma basta un diccionario de hunspell (`xx_YY.aff` y
  `.dic`) en `~/.config/cid/diccionarios/` o en los del sistema.

### Git en el editor

- **Marcas en el margen** (verde lo nuevo, azul lo cambiado, rojo lo borrado);
  al pulsarlas se ve el cambio, y se puede revertir, preparar para el commit
  o quitar de él, sin llevarse el resto del fichero. También en el comparador,
  al abrir un fichero desde el panel de git (el botón de cada cambio, o Intro).
- **Autor de la línea** (blame) en gris al final de la línea del cursor.
- **Conflictos**: botones «Aceptar la mía / la suya / Ambas / Comparar /
  Fusionar…»; «Fusionar…» abre lo mío, la base y lo suyo lado a lado.
- **Línea de tiempo** de un fichero: historial local y commits juntos.

### Compilar, ejecutar y depurar

- **Tareas** (`F5` repite la última): las del proyecto primero
  (`.cid/tareas.toml` y `.vscode/tasks.json`) y luego lo que detecta: cargo,
  make, npm/pnpm/yarn, cmake, meson, go y pytest. La salida va a la pestaña
  «Salida», con los `fichero:línea` pulsables, y el tiempo que ha tardado.
  Con la salida escondida, la barra de abajo enseña la tarea en marcha y su
  cronómetro (clic: verla); si tarda más de 10 s y Cid no está delante, un
  aviso del escritorio al acabar (`notify-send`; se quita en Ajustes). En
  `.cid/tareas.toml`:

  ```toml
  [[tarea]]
  nombre = "Servir la documentación"
  orden = "python3 -m http.server"
  carpeta = "docs"   # opcional
  ```
- **Pruebas**: cada prueba del fichero lleva un ▶ al final de su línea
  (Rust `#[test]`, pytest `def test_…`, Go `func TestX`, y `test(…)` /
  `it(…)` de JavaScript y TypeScript con vitest, jest o `node --test`, y en
  Ada las de AUnit: `Register_Routine` y `Test_Caller.Create`; en CMake,
  los `add_test`). Al
  pulsarlo se ejecuta esa sola en «Salida» y se queda con ✓ o ✗. En el menú
  del botón derecho, «Ejecutar esta prueba» y «Ejecutar las pruebas del
  fichero» (también en Ajustes → Atajos, sin atajo de fábrica).
- **Panel de pruebas** (el matraz de la barra lateral): todas las pruebas del
  proyecto, por fichero, con cómo salieron la última vez (sin probar, en
  marcha, ✓ o ✗) y la cuenta de cada cosa. «Ejecutar todas» (un `cargo test`
  por crate y la orden de cada fichero de lo demás), «Las que fallaron», y el
  ▶ de cada fichero o de cada prueba; un clic en una lleva a ella. Las dos
  flechas la repiten sola al guardar cualquier fichero del proyecto (menos los
  `.md`), sin poner la salida delante. Se
  actualiza al escribir en el fichero activo. **Crear pruebas** hace las del
  fichero activo: en Rust, un `mod tests` al final; en Python
  `test_<fichero>.py`, en Go `<fichero>_test.go` y en JavaScript /
  TypeScript `<fichero>.test.<ext>` (con vitest, jest o `node:test`, el que
  use el proyecto); si ya existe, lo abre.
- **Cobertura** (el botón «Cobertura» del panel de pruebas): pasa las pruebas
  midiendo qué líneas recorren y colorea
  el editor: verde lo cubierto, rojo lo que ninguna prueba recorre y naranja
  lo que solo en parte (una condición que nunca fue verdadera, una rama sin
  tomar); con el ratón encima se ve por qué. El panel da el tanto por ciento
  de todo y de cada fichero (un clic lleva a la primera línea sin cubrir) y el
  ojo enciende o apaga los colores.
  - **Ada** (y C/C++ en proyectos `.gpr`): **GNATcoverage**. `gnatcov
    instrument`, compilar con `gprbuild` y su runtime, ejecutar los programas
    del proyecto y `gnatcov coverage --annotate=xcov+`; el nivel (`stmt`,
    `stmt+decision` o `stmt+mcdc`) se elige al lado del botón. El informe
    queda en `<Object_Dir>/cid-cobertura`. Hace falta haber preparado una vez
    el runtime de gnatcov (`gnatcov setup`); con Alire, va con `alr exec`.
    Sin gnatcov, con **gcov** (viene con GNAT): se compila aparte con
    `--coverage`, se ejecutan los programas y Cid lee lo que sale.
  - **C y C++ con CMake**: se compila aparte en la caché con `--coverage`, se
    pasa `ctest` y se lee con el gcov del compilador que haya usado CMake (o
    `llvm-cov gcov`, con clang).
  - **Sin instalar nada más**: lo que hace falta después de las pruebas
    (juntar las trazas, convertirlas) lo hace el propio Cid.
    - **Rust**: `cargo test` con `-C instrument-coverage` (viene con
      rustc), compilado aparte en la caché (no toca tu `target`), y el
      informe con el `llvm-cov` de rustc o del sistema.
    - **Python**: coverage.py si ya lo tienes; si no, un rastreador que trae
      Cid (solo la biblioteca estándar), con pytest o unittest.
    - **JavaScript / TypeScript**: jest y `node --test` ya la traen; vitest,
      con `@vitest/coverage-v8` si está o, si no, con la de V8
      (`NODE_V8_COVERAGE`), que Cid convierte.
    - **Go**: `go test -coverprofile`.
  - **Informe en HTML**: cada vez se escribe `<proyecto>/.cid/cobertura.html`
    (el resumen y el código de cada fichero con sus líneas coloreadas, en un
    solo fichero); el botón «HTML» del panel lo abre en el navegador, aunque
    los `.html` se abran con Cid. Si la ha medido el agente no se escribe
    nada en el proyecto: se hace al pulsar el botón.
  - Con varias en el mismo proyecto, se elige con cuál. Y si el proyecto ya
    tiene un `lcov.info` (de la CI, de gcov/lcov…), se carga al abrir el
    panel.
- **Ada**: además del coloreado, el esquema (paquetes, tipos, procedimientos
  y funciones), `ada_language_server` si está, esqueletos, plantillas de
  `.adb`, `.ads` y `.gpr`, y Ejecutar / Compilar con el proyecto: `alr` si es
  de Alire, `gprbuild -P` si hay un `.gpr` (sus `Main`, `Exec_Dir`…) o, sin
  gprbuild, `gnatmake` con las carpetas de fuentes del proyecto.
- **LaTeX**: el coloreado, el esquema (partes, capítulos, secciones y
  subsecciones), `texlab` si está, esqueletos (listas, figuras, tablas,
  ecuaciones…) y plantillas (artículo, beamer, carta). **Vista previa al
  lado** (el ojo, o `Ctrl+Shift+V`): se compila al abrirla y cada vez que se
  guarda, con `latexmk`, `tectonic`, `pdflatex`, `xelatex` o `lualatex` (el
  que haya; lo compilado va a la caché, no junto al fichero), y el PDF se ve
  con el visor de PDF (zoom, dos páginas…) sin perder por dónde ibas. Los
  errores salen debajo y al pulsar uno vas a su línea. Entiende
  `% !TEX root = principal.tex` y `% !TEX program = xelatex`. Si no hay TeX,
  ofrece instalarlo (TeX Live o tectonic).
- **Lanzadores** de `.vscode/launch.json` (tipos `cppdbg`, `lldb`,
  `debugpy`/`python` y `node`/`pwa-node`, con `program`, `args`, `cwd`,
  `env`, `stopOnEntry` y `preLaunchTask`), en «Tareas…» y en el menú del
  botón de ejecutar. Se entienden los comentarios, las comas de sobra y las
  variables (`${workspaceFolder}`, `${file}`, `${fileDirname}`,
  `${fileBasenameNoExtension}`, `${env:X}`…).
- **Dar formato** (`Ctrl+Shift+I`, o al guardar): rustfmt, clang-format,
  prettier, ruff/black, gofmt, shfmt, zig fmt, stylua, taplo.
- **Varias terminales**, en pestañas.
- **Ejecutar / Compilar**: un botón en la barra de arriba según el fichero
  (se quita en Ajustes → Ajustes del editor). Los **scripts** (bash, zsh,
  Python, Node, Perl, Ruby, Lua, PHP, R… o lo que diga su `#!`) se ejecutan
  en una terminal nueva (`Ctrl+F5`), que se queda abierta con el código de
  salida, o en «Salida». Los **compilados** (C, C++, Ada, Fortran, Go, Rust,
  Zig, Pascal) se compilan en «Salida», con los errores pulsables, y luego se
  ejecutan en la terminal (`Ctrl+F5`) o se depuran (`Ctrl+Shift+F5`); con un
  `Makefile`, también `make`. Dentro de un proyecto de Cargo, `cargo build`.
- **Depurador** (DAP): gdb (`gdb -i dap`; de los que haya en el `PATH`, el
  primero que lleve Python) o lldb (`lldb-dap`, si no hay gdb
  o con `debug_adapter` en los ajustes) para los compilados (en Rust, con los
  tipos de `rust-gdb`), debugpy para
  Python (`pip install debugpy`; sin él, pdb en la terminal) y js-debug para
  Node (sin él, `node inspect` en la terminal); bash con bashdb o `bash -x`
  y Perl con `perl -d`, en la terminal.
  `F9` o clic a la izquierda del número para los puntos de parada (se
  guardan con la sesión de la carpeta); `Shift+F9` o el botón derecho ahí,
  para darle una condición, desde qué vez para, o un mensaje que apunta sin
  parar (`n = {n}`). `F5`
  seguir, `F10` siguiente, `F11` entrar, `Shift+F11` salir, `Shift+F5` parar.
  Abajo, la pila, las variables (desplegables) y la **consola de
  depuración**: lo que escribe el programa y una línea para evaluar
  expresiones en el marco elegido (`a + b * 10`, `len(lista)`) o, con gdb,
  sus órdenes (`p x`, `bt`, `info locals`, `set var x = 3`); `↑` recupera
  las anteriores.

### Ficheros

- **Aviso si cambia en el disco**: si no hay cambios propios se recarga solo;
  si los hay, se elige entre mantener, comparar o recargar.
- **Guardar solo** al dejar de escribir.
- **Codificación y fin de línea** desde la línea de estado (UTF-8, Latin-1,
  UTF-16 LE / BE; LF, CRLF o CR). Los UTF-16 con BOM se abren como texto; lo
  que no es UTF-8 se lee como Windows-1252 (comillas tipográficas, €); un
  UTF-8 con algún byte suelto se abre como UTF-8 y avisa. Si al guardar en
  Latin-1 hay letras que no caben, se guarda en UTF-8 y se avisa.
- **Visor hexadecimal** para los binarios.
- **Imprimir** (el botón de la impresora, junto a guardar): una ventana con
  la impresora (o «Guardar como PDF»), las copias, las páginas (`1-3, 5`),
  el papel (A4, A3, A5, Carta, Legal), la orientación, la doble cara, color
  o blanco y negro y el **tema de impresión**, y a la derecha **las hojas tal
  como saldrán**. Sirve para todo: los PDF (con lo rellenado y las firmas) y
  los Word salen con sus páginas, ajustadas a la hoja; el código, con los
  números de línea y las líneas largas ajustadas; Markdown, HTML, las notas,
  los CSV y las hojas de cálculo, como en su vista previa. Por defecto con el
  tema White (fondo blanco, para no gastar tinta). Se imprime con `lp` (las
  opciones van a CUPS); a PDF, las hojas tal cual (en blanco y negro, un PDF
  ya hecho se guarda como imagen, como saldría).
- **Exportar a PDF** (menú Cid): la misma ventana, sin las opciones de la
  impresora, y un PDF con el texto (se puede buscar y copiar). Exportar a
  HTML (con el tema de impresión) y las notas, también a Markdown. Lo que no
  viene ya en páginas lo pasa a PDF Chromium sin ventana.

### Sesiones remotas (SSH)

Con el `ssh` del sistema. Cada conexión puede ser **directa** (red local),
**por un proxy** (`socks5://`, `http://` o una ProxyCommand entera) o
**saltando por otras máquinas** (`ProxyJump`: `usuario@bastión1,bastión2`).
También salen los `Host` de `~/.ssh/config`. Al conectar se abre una terminal
con ssh **ya en la carpeta remota** (ahí se escribe la contraseña o el 2FA) y
un explorador de la carpeta; los ficheros se abren en el editor y al guardar
se suben. Las terminales que se abran con un fichero remoto activo también
entran por ssh en su carpeta. Una conexión maestra (`ControlMaster`) evita
volver a autenticarse. Cada 15 segundos mira (con `cksum`) si alguno de los
ficheros abiertos ha cambiado allí: si no tienes cambios sin guardar se
vuelve a leer, y si los tienes pregunta (mantener lo tuyo, comparar o
recargar). La sesión recuerda qué pestañas eran remotas.

### Notas y agenda

Un botón más en la barra lateral (se quita en Ajustes → Ajustes del editor).
Las notas son páginas con formato, al estilo de OneNote, guardadas como HTML
en `~/.local/share/cid/notas/` (la misma carpeta para todas las ventanas de
Cid: se guardan solas al dejar de escribir y las demás ventanas las recargan).
Se ordenan en **carpetas** (crear, renombrar, papelera; una página se mueve
arrastrándola a una carpeta) y se buscan por su texto. Las notas Markdown
antiguas se convierten solas (el original queda en `.markdown/`).
**Importar** (clic derecho en una carpeta, o en «Notas»): Markdown, HTML y
Word (`.docx`, `.doc`), OpenDocument (`.odt`) y RTF se convierten en páginas con su formato, tablas, tareas e
imágenes (que se copian a `imagenes/`); de un PDF se saca el texto en párrafos (lo lee
Cid, sin poppler) y el PDF queda adjunto, enlazado al principio.

La **cinta** de arriba tiene dos pestañas:

- **Inicio**: tipografía (todas las del sistema, con buscador), tamaño,
  negrita, cursiva, subrayado, tachado, código, color del texto y resaltado,
  viñetas, números, tareas, sangría, alineación, estilos (Título 1–3, cita,
  código) y quitar el formato.
- **Insertar**: tabla (eligiendo filas × columnas), imagen, vínculo,
  casilla para marcar (también `Ctrl+1`), fecha, hora y línea.

En las tablas `Tab` pasa de celda en celda (y en la última añade una fila); el
clic derecho añade o quita filas y columnas. Las imágenes se eligen con clic y
se agrandan o encogen con el asa de la esquina. Al pegar: una **imagen** se
guarda en `imagenes/`; lo copiado de una **web** conserva títulos, negritas,
listas, enlaces y tablas; una tabla de una hoja de cálculo se vuelve tabla; una
**dirección** se vuelve enlace. Escribir «- », «1. », «[] » o «> » al principio
de una línea crea la lista, la tarea o la cita.

**Zoom**, como en el resto del programa: `Ctrl+rueda` (hacia donde está el
ratón), `Ctrl++` / `Ctrl+-` / `Ctrl+0` y el pellizco del touchpad agrandan o
encogen toda la página (letra, sangrías, tablas e imágenes) sin cambiar la
nota ni perder lo que se estaba leyendo. Vale para todas las notas y se
recuerda; si no es el 100 %, sale abajo, junto a las palabras.

La vista **Agenda** es un calendario del mes con puntos en los días con
eventos. Doble clic en un día (o `+`) abre el formulario del evento: título,
«Todo el día» o su franja (empieza y termina, con hora), y para **varios
días** otra fecha en «Termina» (sale en todos sus días). En el título también
vale lo rápido: «10:30 Dentista» o «9-11 Reunión». Clic derecho → «Cambiar…»
para editarlo. Cada evento puede tener su
nota (clic), y cada día su nota de diario. Cada evento tiene su casilla para
marcarlo como hecho (se tacha y ya no avisa). Debajo, los próximos 14 días. Los
eventos van en `agenda.json` (compartida) y se exportan a `agenda.ics` para
cualquier programa de calendario; a su hora sale una notificación.

**Notas y agenda juntas**, al estilo de org-mode: una tarea (casilla) de una
nota que lleva una fecha («11 de diciembre», «11/12», «2026-12-11») sale en
la agenda ese día y en los próximos; su casilla se marca desde allí o desde la
nota, y un clic la abre. En la nota, las fechas van subrayadas: un clic lleva
a ese día en la agenda.

### Claude

Un botón en la esquina de abajo a la derecha (se quita en Ajustes → Modelos de
IA). **Clic**: la barra de la derecha con la conversación, como el plugin de
VS Code: respuestas en vivo, las herramientas que usa, el coste, el historial
de las conversaciones de la carpeta (con buscador, agrupadas en Hoy, Ayer,
Esta semana, Este mes y Antes; y seguir cualquiera) y, si se quiere, el
fichero y las líneas abiertos como contexto. **Clic derecho**: el uso
(`src/usage.rs`): los límites de la suscripción con su barra y cuándo se
reinician, los tokens de cada uno de los últimos siete días y los de cada
modelo (al pasar el ratón, la entrada, la salida, la caché y lo de la semana),
y botones para cambiar de modelo o de agente. Los límites de Claude se le
piden a su CLI, sin gastar tokens; los de Codex son los de su última
respuesta; Copilot no los dice. Los tokens salen de las conversaciones que
cada CLI guarda en este equipo: no cuentan las que ya ha borrado ni lo que
Claude gasta aparte (resumir la conversación, ponerle título). Con OpenCode y los de `agentes.json`, el clic
derecho cambia de agente. Usa la CLI de Claude Code con su cuenta (`Ctrl+Shift+A`).

**Solo hace falta la CLI** (`src/agent/claude.rs`), no VS Code ni su
extensión. Se usa el programa de Ajustes; si está vacío, el `claude` del
`PATH` o el de las carpetas donde lo dejan el instalador oficial, npm, bun,
Volta, pnpm, mise, asdf, nvm, Nix o Homebrew (y, si no hay ninguno, el que
traiga la extensión de VS Code). Cid le pregunta la versión, si tiene la
sesión iniciada y su carpeta de datos (`claude auth status`), así que las
conversaciones, el uso y los modelos son los de la cuenta que use, también
con `CLAUDE_CONFIG_DIR`. Si falta el programa o la sesión, arriba del panel
sale un aviso con su botón: **Instalarlo** (el instalador oficial) o
**Iniciar sesión** (`claude auth login`, también con **`/login`**), los dos
en la terminal de Cid; el aviso se va solo al acabar. En Ajustes → Modelos
de IA se ve qué programa se usa, su versión y la sesión.

Los ficheros que se sueltan en el panel (o se eligen con el **clip** de la
caja) quedan adjuntos encima de la caja de escribir (cada uno con su aspa para
quitarlo) y Claude los lee con el próximo mensaje. Como en VS Code, la caja
lleva dentro su barra: el clip, el **fichero abierto** que se le da como
contexto (se pulsa para darlo o no; tachado, no se le da) y, a la derecha, la
**flecha de enviar** (con el coste al lado) y, mientras trabaja, el
**cuadrado de parar**. Con el panel vacío salen unas **ideas para empezar**
(«Explica el fichero abierto», «Busca fallos…») que llenan la caja. La caja crece con lo que se escribe hasta casi media barra y, a
partir de ahí, se desplaza por dentro. Las respuestas se ven con su formato
(títulos, negritas, listas, tablas, citas y el código partido en líneas para
que quepa) y sus enlaces se abren con un clic. Las **herramientas** salen
con su icono y lo que hacen («Leer src/main.rs», «Orden cargo build»), con
las rutas desde la carpeta del proyecto; un clic en la ruta abre el fichero.
Al final de cada respuesta, un botón la **copia** entera; al pasar el ratón
por un mensaje tuyo, **copiarlo** o **editarlo**.

**Editar un mensaje ya mandado** (el lápiz): vuelve a la caja con sus
adjuntos, lo de después queda atenuado y, al mandarlo, la conversación
**sigue desde antes de él**: con Claude, en una conversación nueva sacada de
la de antes (`--resume … --resume-session-at … --fork-session`; la original
queda como estaba); si es el primero, se empieza de cero (así también con
Copilot, OpenCode, Codex y Gemini, que no saben volver atrás). Si desde ese mensaje
cambió ficheros, «Deshacer sus cambios» (marcado) los devuelve a como
estaban; «Cancelar» lo deja todo igual.

Como en la extensión, la CLI sigue en marcha entre un mensaje y el siguiente,
y lo que no esté permitido **se pregunta en la conversación**: qué herramienta
quiere usar, con la orden o el cambio, y «Permitir», «Permitir siempre» o
«Denegar». También ahí salen sus preguntas, con las opciones para elegir. Los
permisos se eligen debajo de la caja («Plan», «Preguntar», «Editar solo» y
«Todo») o en Ajustes → Modelos de IA, donde se llaman «Solo mirar (plan)»,
«Preguntar siempre», «Puede editar» y «Todo, sin preguntar». Las conversaciones son las mismas que
ve la extensión.

**Mientras trabaja se le puede seguir escribiendo**, como en la extensión:
`Enter` (o la flecha, con parar a su izquierda) deja lo que se añade o aclara
«en cola», y se le da en cuanto acaba el turno. Mientras está en cola tiene
sus botones: **editar** (vuelve a la caja con sus adjuntos), **quitar** y,
con Claude, **mandárselo ya** (lo lee en cuanto puede, dentro del mismo
turno; desde ahí ya no se puede editar). Cuando lo coge pasa a la
conversación en su sitio. Si se para, lo que estaba en
cola vuelve a la caja.

Con Claude hay además un **chat paralelo**, en una columna junto al principal:
se abre con **`/btw pregunta`** (o `/btw` a secas, o su botón de la cabecera) y
tiene su propia caja para seguir preguntando. Cada pregunta la contesta una
copia de la conversación tal como esté en ese momento (sin herramientas, sin
cambiar nada y sin guardarse), sin parar ni ensuciar lo que Claude esté
haciendo. El aspa lo cierra sin borrarlo; el **+** y una conversación principal
nueva lo vacían. Si la ventana es estrecha, va en la mitad de abajo de la barra
del agente.

**Como en Claude Code**: al escribir **`/`** sale el menú de órdenes
(`/clear`, `/compact`, `/context`, `/model`, `/effort`, `/plan`, `/export`,
`/diff` y las del proyecto y sus habilidades); **`@`** busca un fichero del
proyecto y lo adjunta; **↑/↓** en la caja vacía traen lo escrito antes;
**Tab** pone el mensaje siguiente que propone Claude al acabar (en gris);
**`!orden`** lanza una orden en la carpeta del proyecto y su salida va con el
próximo mensaje. Encima de la caja queda fija la **lista de tareas** de Claude
y, mientras trabaja, se ve qué hace y cuánto lleva; lo que **razona** sale
plegado bajo «Razonamiento». La **última instrucción** queda fija arriba
mientras se lee la respuesta (recortada si es larga, con «Mostrar más»; se
cambia en Ajustes → Modelos de IA). Debajo de la caja se eligen el **modo** (Preguntar,
Editar solo, Plan o Todo; también con `Shift+Tab`, sin pararle) y el
**esfuerzo**, y se ve el **contexto usado**; en «···», **exportar la
conversación** (Markdown o nota) y **revisar todos sus cambios juntos**. Con el
teclado en la caja, **`Esc` le para**.

**Puntos de control** (`checkpoint.rs`, ajuste `agent_checkpoints`): al mandar
un mensaje se hace una foto del proyecto con git y un índice aparte
(`GIT_INDEX_FILE`, `add -u`, `update-index --add`, `write-tree`): un árbol
suelto, sin rama ni commit y sin tocar lo preparado, que git limpia solo a las
semanas. Restaurar compara la foto con otra de ahora (`diff-tree`), enseña la
lista y escribe o borra solo esos ficheros; la de ahora queda para volver. Si
el agente empieza a tocar cosas antes de acabar la foto, no se ofrece.

**El turno, de principio a fin** (`turn.rs`, ajuste `agent_turn_card`): al
acabar, otro hilo compara la foto del mensaje con la de ahora (sin git, lo que
el agente ha escrito con sus herramientas) y sale la tarjeta. Lo de cada
carpeta va en `[projects]` de los ajustes: `check` (sin contestar, no se
ejecuta nada solo), `check_cmd`, `run_cmd`, `shots` y `commits`. La orden la deduce
`check.rs` (Cargo, GNAT, CMake, Meson, Go, Make, npm, pytest o, si no, los
ficheros cambiados) y corre aparte, sin tocar la Salida. Un fallo vuelve al
agente como un mensaje a la vista, tres veces como mucho; si no cambia nada
entre dos, para antes. No se le devuelve lo que no es culpa suya (falta el
programa, no acaba). `turngit.rs` guarda el turno en `cid/<rama>` con
`commit-tree` y `update-ref`; lo tuyo de antes del turno va en un commit
aparte. Con la ventana oculta no se dibuja y todo esto espera.

**Ver el programa** (`shot.rs`): la ventana se busca por el proceso de su
terminal y sus descendientes (`hyprctl`, `swaymsg`, `xdotool`) y solo se
captura si está a la vista; si no se encuentra, se elige con `slurp`, `import`
o `screencapture`. El agente tiene `run_app`, `screenshot` y `stop_app` en las
herramientas del editor: solo ven la ventana del programa que han lanzado, y
piden permiso.

**Usar el programa** (`drive.rs` y `screen.rs`, ajuste `agent_drive`): `click`
y `type_text` pulsan y escriben en esa ventana, en los puntos de la última
imagen que ha visto el agente; `send_input` le escribe a uno de terminal. En
Wayland, con los protocolos de ratón y teclado virtuales (`drive/wl.rs`); en
X11, con `xdotool`. Con `hidden`, `run_app` lo pone en una pantalla aparte: un
sway sin monitor de 1280×800, que se cierra con el programa. Sin ella, el
teclado y el ratón vuelven a donde los tenía el usuario al acabar. No se pulsa
donde tape otra ventana ni se mandan teclas del escritorio.

**Antes y después** (`snaps.rs`): de cada vez que se ejecuta el programa queda
una captura (o lo que escribe), en memoria. La primera antes de que el agente
cambie nada es «Antes»; se sabe comparando el árbol de git de ese momento con
el del punto de control. Con `shots`, lo lanza Cid (`trial.rs`) en la pantalla
aparte al acabar cada turno que cambia algo, y al empezarlo si no hay con qué
comparar o el proyecto ya no está como entonces.

**El plan** (`plan.rs`, ajuste `agent_plan`): al aprobarlo va a
`.cid/plan.md` (el de antes, a `.cid/planes/`, y lo que le quedaba pasa al
nuevo). Un objetivo es una casilla con `· prueba:` y el nombre de una prueba o
una orden. Detrás de la comprobación del turno se pasan las suyas y se ponen y
quitan las marcas por el texto de cada uno; lo que cambia el agente en el plan
sale en la tarjeta. Lo que queda va en el contexto del primer mensaje.

**¿Está listo para Cid?** (`ready.rs`): lanza la comprobación, ejecuta el
programa tres segundos, lo para con gdb en su primera línea, mira si hay
servidor de lenguaje y si `git status` enseña algo de lo compilado. `target.rs`
saca de la orden de ejecutar cuál es el programa.

**Desde una idea** (`idea.rs`) y **la memoria** (`memo.rs`, ajuste
`agent_memory`): en una carpeta vacía el primer mensaje va en modo plan con
unas instrucciones. Las reglas se reconocen por cómo están escritas, sin
preguntar a ninguna IA, y van al apartado «## Preferencias» del fichero.

**La guía del proyecto** (`guide.rs`, textos en `assets/guia/`): `AGENTS.md`,
con `CLAUDE.md` apuntando a él. La crean «desde una idea» y «Preparar el
proyecto para el agente», sin quitar lo que hubiera. Va en el contexto del
primer mensaje de cada conversación (entera hasta 16 000 bytes; si es más
larga, se le dice que la lea); a los de `agentes.json`, solo con el contexto
del editor encendido. `.cid/proyecto.toml` (`comprobar` y `ejecutar`) manda
sobre lo que deduce `check.rs`, y los Ajustes sobre él; `run_tests` usa esa
orden cuando se piden todas las pruebas, o la deducida si no reconoce ninguna.

**Lo que pide el agente** (`agentsafe.rs`): `read_only` dice si una orden solo
mira cosas del proyecto. Es muy estricto: lo que no entiende del todo
(variables, `$(…)`, redirecciones, `&`, opciones que ejecutan o escriben, rutas
de fuera) se pregunta. En Windows no se permite ninguna sola. `warnings` avisa
de lo delicado.

**Herramientas del editor para el agente** (`edmcp.rs`, ajuste
`agent_editor_tools`): `cid --mcp-editor <fichero>` es un servidor MCP que le
pasa cada petición a la ventana por 127.0.0.1. El puerto y la clave van en ese
fichero de la carpeta de estado, que solo lee el usuario y se borra al cerrar.
Son `diagnostics`, `references`, `definition`, `symbols`, `rename`,
`open_file`, `run_tests`, `coverage`, `check_goals`, `project_ready`, `debug` y
las de ejecutar el programa, solo dentro del proyecto. Antes de preguntar se
pone al día al servidor de lenguaje con lo que hay en el disco, y renombrar
comprueba que cada cambio cae sobre el símbolo: o se aplica entero o no se toca
nada.

`debug` (`agentdebug.rs`) usa el mismo depurador que el usuario, a la vista en
su panel: compila, para donde se le diga o donde se rompe, y contesta con el
código de alrededor, las variables, la pila y lo que ha escrito el programa.
Las expresiones solo pueden ser órdenes de gdb que miran. `coverage`
(`agentcover.rs`) cruza lo que recorren las pruebas con las líneas que el
agente ha cambiado en el turno.

**Con qué cuenta** (`kit.rs`): con el primer mensaje se le dice qué
compiladores, depuradores, servidores de lenguaje, bibliotecas y módulos de
Python hay en el equipo para los lenguajes del proyecto, y qué falta. No va en
`AGENTS.md`, que se guarda en git y lo leen otros equipos.

**Herramientas de PDF para el agente**: Claude, Codex y los agentes por ACP
(Copilot, OpenCode…) reciben las de Cid como servidor MCP (`cid --mcp-pdf`):
leer el texto, buscar, ver una página como imagen, el índice, girar, borrar y
mover páginas, sacar, partir y juntar, las propiedades, anotar (también
resaltando lo que diga un texto) y responder, rellenar formularios, proteger y
los adjuntos. Se quita en Ajustes → Modelos de IA.

### GitHub Copilot

En la lista de agentes (pulsando el nombre del agente arriba de la barra, o
en Ajustes → Modelos de IA → Agente) está **GitHub Copilot**, con el mismo
panel que Claude (`src/agent/acp.rs`). Cid habla con
`copilot --acp --no-ask-user` por el **Agent Client Protocol** (JSON-RPC, una
línea por mensaje), que se queda abierta entre mensajes:

- `initialize` y `session/new`, o `session/load` para retomar una
  conversación del historial (Copilot la vuelve a contar y se enseña; si se
  relanza la CLI en mitad de una, lo repetido se calla).
- El texto y el razonamiento llegan trozo a trozo (`agent_message_chunk`,
  `agent_thought_chunk`); las herramientas (`tool_call`) salen como «Orden
  cargo build», «Editar src/main.rs»…; el `plan` es la lista de tareas; y
  `usage_update` es el contexto usado.
- Los permisos (`session/request_permission`) usan los botones de Claude:
  Permitir, Permitir siempre o Denegar. Varios a la vez esperan en cola.
- Los modos de Cid se traducen con `session/set_config_option`: Preguntar es
  el modo agente; Plan, el modo plan; Todo, «permitir todo»; y con Editar solo,
  Cid permite él mismo las ediciones. Si Copilot cambia de modo solo (al
  aprobar un plan), pasa a Ajustes.
- Lo escrito mientras trabaja se le manda en cuanto acaba el turno.
- Antes de cada edición se guarda cómo estaba el fichero, de lo que dice la
  herramienta o del parche (`*** Update File: …`), y así funciona «Deshacer
  desde aquí». Si no hay foto, se saca del diff del resultado.
- El historial se lee de `~/.copilot/session-state/*/workspace.yaml` (las de
  esta carpeta). Los modelos son los que ofrece la cuenta al abrir la sesión.
- Ajustes: `copilot_cli` (vacío: `copilot` del `PATH`), `copilot_model`, y el
  esfuerzo de Claude, que va como `--reasoning-effort`.

Solo trabaja una IA: al cambiar de agente se para el de antes, y con él lo
que estuviera sugiriendo al escribir.

### OpenCode

También en la lista, con el mismo código que Copilot (`src/agent/acp.rs`):
Cid lanza `opencode acp` y le habla por el **Agent Client Protocol**. Lo que
cambia:

- El modelo, el esfuerzo y el modo van en las opciones de la sesión
  (`configOptions` al abrirla, `session/set_config_option` para cambiarlas):
  los modelos que se ofrecen son los de esa opción; el esfuerzo se elige
  entre los del modelo (el más parecido al de Cid: «medio» es su
  `default`), y por eso se pide después de cambiar de modelo. Además, antes
  de abrir la sesión se le pregunta a `opencode models` para que el botón
  del modelo tenga todos los de la cuenta desde el principio (también los
  del plan), y si se cambia con la sesión abierta se le dice en el momento.
- Sus modos son `build` y `plan` (Plan → `plan`, los demás → `build`). No
  tiene «permitir todo»: con «Todo, sin preguntar» Cid contesta que sí él
  mismo a lo que pida. Contesta a cada `set_config_option` con cómo han
  quedado las opciones, y Cid lo lee como un `config_option_update`.
- Pide permiso según su configuración (`permission` en `opencode.json`); por
  defecto no pregunta. Cid no puede cambiarlo: la sesión la lleva su
  servicio de fondo, que no lee el entorno de quien lo lanza.
- De cada herramienta, `tool_call` trae solo el nombre («shell», «write»), y
  lo que hace llega en el `tool_call_update` siguiente: la línea se rehace, y
  la foto de los ficheros para «Deshacer desde aquí» se saca entonces.
- El historial se le pide a él: `session/list` con la carpeta, en un
  `opencode acp` aparte que se cierra al acabar (las que se llaman «New
  session - …» no se han llegado a usar y no salen).
- Ajustes: `opencode_cli` (vacío: `opencode` del `PATH`) y `opencode_model`.

### Codex

Codex (la CLI de OpenAI) no habla ACP: Cid usa su **`codex app-server`**, el
mismo que su extensión de VS Code (JSON-RPC, una línea por mensaje y sin el
campo `jsonrpc`; `src/agent/codex.rs`):

- `initialize` y la notificación `initialized`; `model/list` (los modelos de
  la cuenta); `thread/start`, o `thread/resume` para retomar una
  conversación. Al abrirla del historial, lo hablado se pide con
  `thread/items/list` y se pinta antes de mandar nada.
- Cada mensaje es un `turn/start` (con las imágenes pegadas como `data:`).
  Mientras trabaja cuenta `item/started`/`item/completed` (mensajes,
  razonamiento, órdenes, cambios de ficheros, herramientas MCP, búsquedas),
  el texto trozo a trozo (`item/agentMessage/delta`), el razonamiento
  (`item/reasoning/summaryTextDelta`), el plan (`turn/plan/updated`, la lista
  de tareas) y el contexto (`thread/tokenUsage/updated`); el turno acaba con
  `turn/completed`. Lo escrito mientras trabaja va al acabar.
- Las órdenes salen sin el `bash -lc '…'` con que las envuelve (de
  `commandActions` si las trae).
- Permisos: `item/commandExecution/requestApproval` e
  `item/fileChange/requestApproval` con los botones de siempre («Permitir
  siempre» es `acceptForSession` o, si no lo ofrece, la regla de órdenes
  que propone); `item/tool/requestUserInput`, con las preguntas de
  AskUserQuestion; `item/permissions/requestApproval`, como un permiso más.
- Los modos de Cid son sus permisos, que van en cada `turn/start`
  (`approvalPolicy` y `sandboxPolicy`): Plan y Preguntar → `untrusted` sin
  escribir (`readOnly`); Puede editar → `untrusted` escribiendo en el
  proyecto (`workspaceWrite`), y Cid permite él mismo los cambios de
  ficheros; Todo → `never` sin caja (`dangerFullAccess`). En Plan se le pide
  además, en el mensaje, que solo proponga un plan. El esfuerzo va como
  `effort`.
- «Deshacer desde aquí»: al empezar un `fileChange` se guarda cómo están sus
  ficheros, y al acabar se apunta lo que ha cambiado.
- El historial se le pide a él: `thread/list` con la carpeta, en un
  `codex app-server` aparte que se cierra al acabar.
- Ajustes: `codex_cli` (vacío: `codex` del `PATH`) y `codex_model`.

### Gemini: Antigravity y Gemini CLI

Google tiene dos programas, y Cid habla con los dos por el **Agent Client
Protocol**, con el mismo código que OpenCode: **Antigravity** (`agy acp`), el
de las cuentas personales, y **Gemini CLI** (`gemini --acp`), que desde junio
de 2026 es para las de empresa y las claves de API de pago. La sesión se
inicia en cada uno (`agy login`; `gemini`, o la clave en `GEMINI_API_KEY`):
Cid no toca sus credenciales. Lo que cambia:

- Antigravity da el modelo (`model`), el razonamiento (`thought_level`) y el
  modo (`mode`) como opciones de la sesión. Gemini CLI los cambia con
  `session/set_model` y `session/set_mode`, y no tiene esfuerzo.
- De los modos solo se les dice `plan` o `default`: con «Editar solo» y
  «Todo, sin preguntar» contesta Cid a lo que piden.
- Gemini CLI no manda `rawInput`: la orden es el título del permiso, y el
  cambio, el fichero entero antes y después (se enseña lo que cambia). Para
  salir del modo plan pide permiso con el fichero del plan, que Cid lee.
- El historial de Antigravity se le pide a él (`session/list`); el de Gemini
  CLI, que no sabe listarlo, se lee de `~/.gemini/tmp/<proyecto>/chats`.
- Ajustes: `antigravity_cli` (vacío: `agy` del `PATH`), `antigravity_model`,
  `gemini_cli` y `gemini_model`.

Con OpenCode, Codex y Gemini no hay sugerencias al escribir (quedan en pausa,
como con los de `agentes.json`): `opencode run` y `codex exec` arrancan un
agente entero para cada una.

### Otros agentes (`agentes.json`)

La barra no es solo de Claude: **pulsando el nombre del agente**, arriba a la
izquierda de la barra, se elige otro (o con el clic derecho en el botón de
abajo → «Cambiar de agente…»). Los demás agentes se leen de `agentes.json`, en
la carpeta de los ajustes (`%APPDATA%\cid\agentes.json` en Windows,
`~/.config/cid/agentes.json` en Linux). Ese fichero **no va en el
repositorio**, porque lleva los códigos de acceso, y no hay nada de ningún
agente escrito en el código. «Editar agentes.json…», en la misma lista, lo
abre en el editor (si no existe, lo crea con un ejemplo):

```json
{
  "agentes": [
    {
      "id": "documental",
      "nombre": "Agente documental",
      "descripcion": "La documentación técnica del proyecto",
      "url": "https://servidor/mcp",
      "codigo": "XXXX-XXXX-XXXX-XXXX"
    }
  ]
}
```

Son agentes que se consultan por **MCP** (HTTP): cada pregunta es una llamada
a su herramienta (la de `"herramienta"`, o la primera que ofrezca), con el
código en la cabecera `Authorization: Bearer`. Si la herramienta los admite,
también se le pasan las últimas intervenciones de la conversación (para
entender «ese requisito») y lo que lleva gastado. La respuesta se ve con su
formato, con los **documentos de los que sale** como enlaces y una línea que
avisa de que la ha generado una IA, con el coste estimado. Si «Con la
selección» está marcado, el texto elegido en el editor va con la pregunta.
Las conversaciones se guardan por carpeta (en `%APPDATA%\cid\agentes\` o
`~/.local/share/cid/agentes/`) y salen en el historial de la barra; cada
agente conserva la suya mientras se usa otro. Las llamadas las hace `curl`
(viene con Windows 10 y 11), que recibe la petición y el código por su
entrada, no en la línea de órdenes. Opcionales: `"color"` (`"#rrggbb"`) y
`"herramienta"`.

## Atajos

| Qué | Tecla |
|---|---|
| Nuevo, abrir archivo, abrir carpeta | `Ctrl+N`, `Ctrl+O`, `Ctrl+Shift+O` |
| Ventana nueva | `Ctrl+Alt+N` |
| Guardar, guardar como | `Ctrl+S`, `Ctrl+Shift+S` |
| Cerrar pestaña; pestaña siguiente / anterior | `Ctrl+W`; `Ctrl+Tab` / `Ctrl+Shift+Tab` |
| Buscar, reemplazar, siguiente / anterior | `Ctrl+F`, `Ctrl+H`, `F3` / `Shift+F3` |
| Ir a la línea | `Ctrl+G` |
| Autocompletar | `Ctrl+Espacio` |
| Duplicar la línea o lo elegido | `Ctrl+D` |
| Sangrar / quitar sangría | `Tab` / `Shift+Tab` |
| Barra lateral; explorador, pestañas, navegar | `Ctrl+B`; `Ctrl+Shift+E`, `Ctrl+Shift+T`, `Ctrl+Shift+N` |
| Otro cursor | `Alt+clic`, `Ctrl+Alt+↑/↓` |
| Por partes de palabra | `Ctrl+Alt+←/→` |
| Ampliar / reducir la selección | `Shift+Alt+→` / `Shift+Alt+←` |
| Quién llama a esto | `Shift+Alt+H` |
| Ajustar las líneas largas | `Alt+Z` |
| Vista previa (Markdown, HTML) | `Ctrl+Shift+V` |
| Pegar del historial de lo copiado | `Ctrl+Alt+V` |
| Buscar en el proyecto | `Ctrl+Shift+F` |
| Ir a la definición / declaración / usos; renombrar | `F12` / `Ctrl+F12` / `Shift+F12`; `F2` |
| Ver la definición aquí | `Alt+F12` |
| Arreglos y refactorizaciones | `Ctrl+.` |
| Comentar; subir / bajar línea; borrar línea | `Ctrl+/`; `Alt+↑/↓`; `Ctrl+Shift+K` |
| Mayúsculas / minúsculas | `Ctrl+Shift+U` / `Ctrl+Shift+L` |
| Vista partida | `Ctrl+\` |
| Git | `Ctrl+Shift+G` |
| Terminal | `Ctrl+J` |
| Tamaño de letra | `Ctrl+rueda`, `Ctrl++`, `Ctrl+-`, `Ctrl+0` |
| Abrir rápido; paleta de órdenes | `Ctrl+P`; `Ctrl+Shift+P` |
| Plegar / desplegar | `Ctrl+Shift+[` / `Ctrl+Shift+]` |
| Marcador; siguiente / anterior | `Ctrl+F2`; `Shift+F2` / `Ctrl+Shift+F2` |
| Grabar macro / repetirla | `Ctrl+Shift+R` / `Ctrl+Shift+Y` |
| Dar formato | `Ctrl+Shift+I` |
| Repetir tarea / pararla (o seguir / parar al depurar) | `F5` / `Shift+F5` |
| Punto de parada; siguiente, entrar, salir | `F9`; `F10`, `F11`, `Shift+F11` |
| Panel de Claude; editar aquí con IA | `Ctrl+Shift+A`; `Ctrl+I` |
| Ajustes | `Ctrl+,` |
| Pantalla completa (si no se depura) | `F11` |
| Salir | `Ctrl+Q` |

En la terminal, `Ctrl+C` copia si hay algo seleccionado y si no interrumpe;
`Ctrl+V` pega.

## Ajustes

Se guardan al momento en `~/.config/cid/settings.toml` y se organizan en
cinco páginas. El campo **Buscar en Ajustes** (arriba a la
derecha, o `Ctrl+F` con Ajustes abierto) encuentra cualquier opción, en
español o en inglés: un clic lleva a ella y la ilumina.

- **Apariencia**, en secciones con una columna a la izquierda (como los
  ajustes de GNOME): **Tema y colores** (el tema y los colores de las
  pestañas), **Texto e idioma** (tipografías, tamaños, idioma), **Ventana y
  barras** (redondez, botones de la ventana, estilo de los botones, logo,
  pantalla completa y el **orden de los botones** de la barra de arriba y de
  la de abajo, que se arrastran) y **Editor** (minimapa, guías de sangría,
  cabecera fija, ruta y símbolos, muestras de color, paréntesis de colores,
  tipos deducidos, valores al depurar).
- **Ajustes del editor**: ajuste de línea, margen, al escribir (cerrar
  paréntesis, Emmet, ortografía y su diccionario), al guardar (quitar espacios,
  dar formato, guardar solo), git (marcas, autor de la línea), recordar la
  sesión y dónde se abre la terminal.
- **Modelos de IA**: mostrar el botón de Claude, el modelo, los permisos (solo
  mirar, puede editar, todo sin preguntar), el contexto, qué se guarda y se
  avisa, las marcas de sus cambios, los puntos de control, las herramientas del
  editor y si puede usar el programa, el resumen del turno, el plan, la
  memoria, lo de este proyecto (comprobar, enseñar el antes y el después,
  guardar los turnos y sus órdenes), las sugerencias, el modelo de las
  preguntas sueltas y el programa.
- **Sesiones remotas**: las conexiones SSH.
- **Atajos de teclado**: cada orden con su atajo; un clic y la combinación
  nueva lo cambia (Retroceso lo quita, «De fábrica» lo devuelve) y avisa si
  ya lo usa otra. Los menús enseñan el atajo que vale. Se guardan en
  `[keys]` del mismo fichero.

Lo más invasivo se puede apagar; vienen apagados el autor de la línea, dar
formato al guardar, guardar solo y el corrector. Sin página propia:
`debug_adapter` (el adaptador DAP) y `printer` (la impresora de `lp`).

## El código

| Fichero | Qué hace |
|---|---|
| `src/buffer.rs` | El texto (rope), deshacer / rehacer y las marcas de cambio por línea |
| `src/doc.rs` | Un fichero abierto: cargar, guardar, cursor, selección y órdenes de edición |
| `src/editor.rs` | La vista del editor: dibujo, ratón y teclado |
| `src/vim.rs` | El modo Vim: modos, movimientos, operadores, objetos de texto y la línea de órdenes |
| `src/aisuggest.rs` | Las sugerencias de la IA al escribir código (lo que se pide a Claude o a Copilot y cómo se limpia) y la próxima edición |
| `src/ai.rs` | Las preguntas sueltas a la IA elegida, y el Claude que se queda abierto para las sugerencias |
| `src/aiact.rs` | Los botones de IA (mensaje del commit, arreglar lo que falla…), guardar antes de mandar y los avisos |
| `src/aiedit.rs` | Editar aquí con IA (Ctrl+I) y las tarjetas que flotan sobre el editor |
| `src/aimarks.rs` | Los cambios del agente marcados en el editor: conservar o deshacer cada bloque |
| `src/aireview.rs` | La revisión de los cambios antes del commit, con notas en sus líneas |
| `src/checkpoint.rs` | Los puntos de control: fotos del proyecto con git y volver a ellas |
| `src/turn.rs` | El turno del agente: comprobarlo, contarlo, probarlo y guardarlo, y su tarjeta |
| `src/check.rs` | Qué orden comprueba o ejecuta un proyecto, y lanzarla aparte |
| `src/usage.rs` | La ventanita del uso: límites, tokens por día y por modelo |
| `src/turngit.rs` | Los commits de cada turno en la rama `cid/…` |
| `src/shot.rs` | La captura de la ventana del programa, para señalar en ella |
| `src/screen.rs` | Las ventanas del escritorio (Hyprland, Sway, X11) y la pantalla aparte |
| `src/drive.rs`, `src/drive/wl.rs` | Pulsar y escribir en el programa: lo común y lo de Wayland |
| `src/trial.rs` | Lanzar un momento el programa sin que se vea |
| `src/snaps.rs` | El antes y el después de cada turno |
| `src/plan.rs` | El plan del proyecto y sus objetivos (`.cid/plan.md`) |
| `src/ready.rs`, `src/target.rs` | «¿Está listo para Cid?», y qué programa es el del proyecto |
| `src/agentdebug.rs` | El depurador, para el agente |
| `src/agentcover.rs` | Lo que no recorre ninguna prueba, para el agente |
| `src/kit.rs`, `src/pyenv.rs` | Qué hay instalado en el equipo, y el Python del proyecto (`.venv`) |
| `src/sidechat.rs` | El chat paralelo de Claude |
| `src/idea.rs` | Empezar un proyecto desde una idea |
| `src/guide.rs` | La guía del proyecto para el agente (`AGENTS.md`) y `.cid/proyecto.toml` |
| `src/links.rs` | Los enlaces de la conversación con el agente (web y ficheros con su línea) y abrir una dirección fuera |
| `src/memo.rs` | Apuntar en `CLAUDE.md` o `AGENTS.md` lo que se le corrige al agente |
| `src/agentsafe.rs` | Si una orden del agente solo mira, y de qué cuidarse en las demás |
| `src/edmcp.rs` | Lo que sabe el editor, para el agente (un servidor MCP: `cid --mcp-editor`) |
| `src/show.rs` | Los interruptores del botón «Mostrar» y sus atajos |
| `src/agentdiff.rs` | Los cambios del agente: las líneas en la barra de abajo y la pestaña con los ficheros |
| `src/agentmap.rs` | El mapa de los agentes: árbol de subagentes y ficheros que tocan |
| `src/syntax.rs` | Coloreado de sintaxis (syntect + two-face) |
| `src/search.rs` | Buscar y reemplazar |
| `src/complete.rs`, `src/lsp.rs` | Autocompletado: palabras y cliente LSP |
| `src/terminal.rs` | La terminal (alacritty_terminal) |
| `src/orders.rs` | Las órdenes de la terminal: dónde empieza cada una y cómo acabó |
| `src/explorer.rs` | El árbol de archivos |
| `src/snippets.rs` | Los esqueletos de código de cada lenguaje |
| `src/gallery.rs` | Plantillas…: las de fichero y de código, por lenguaje |
| `src/preview.rs` | La vista previa de Markdown y HTML |
| `src/media.rs` | El visor de imágenes |
| `src/pdfview.rs` | El lector de PDF: páginas, índice, miniaturas, buscar, enlaces, formularios y firmas |
| `src/pdfdoc.rs` | Lo de dentro de un PDF (índice, enlaces, campos) y guardar lo rellenado y las firmas (con lopdf) |
| `src/pdfedit.rs` | Cambiar el PDF desde el lector: versiones con deshacer, anotar, tachar, editar texto, medir, OCR, leer en voz alta y los paneles de notas y firmas |
| `src/pdfops.rs` | Las operaciones sobre el PDF (con lopdf): páginas, anotaciones, marcas, capa de texto, cifrado, datos del formulario y accesibilidad |
| `src/pdfredact.rs` | Tachar de verdad: quita del contenido de la página las letras e imágenes de una zona |
| `src/pdfsign.rs` | Firmar con certificado (PAdES, CMS a mano) con un `.p12` o una tarjeta, y comprobar firmas |
| `src/pdfjs.rs` | Los cálculos y formatos de los formularios (el JavaScript de Acrobat que se usa) |
| `src/pdftools.rs` | El menú Herramientas de los PDF y sus diálogos |
| `src/pdfmeta.rs` | Lo que va aparte de las páginas (con lopdf): índice, destinos, numeración de páginas, capas, adjuntos y propiedades; y llevarlo al partir y juntar |
| `src/pdfmore.rs` | Más del lector: recuperar lo no guardado, ver si cambió en el disco, numeración, miniaturas, girar la vista, capas, adjuntos y dibujar por trozos |
| `src/pdfocr.rs` | El OCR: reconocer con tesseract y la pantalla de revisar las palabras |
| `src/ocrprep.rs` | Limpiar un escaneo antes del OCR: ponerlo derecho, enderezarlo, quitarle las motas, blanco y negro |
| `src/pdfmcp.rs` | Las herramientas de PDF para el agente de IA (un servidor MCP: `cid --mcp-pdf`) |
| `assets/dict/` | Los diccionarios del corrector (español de RLA-ES y inglés de SCOWL, con sus licencias) |
| `src/sheet.rs` | Las hojas de cálculo y los CSV como tabla |
| `src/office.rs` | Leer los documentos (Word, OpenDocument, RTF): en páginas (PDF en la caché) y en HTML para leerlos de corrido |
| `src/pdf.rs` | Leer y dibujar los PDF (con hayro, sin poppler) y sacar su texto |
| `src/latex.rs` | La vista previa de LaTeX (compilarlo y ver el PDF) |
| `src/fileicons.rs` | Los iconos del explorador, por tipo de fichero |
| `src/fonts.rs` | Las tipografías propias y las del sistema |
| `src/code.rs`, `src/index.rs` | Ir a la definición, usos, renombrar, errores; el índice del proyecto |
| `src/replace.rs` | Reemplazar en todo el proyecto y deshacerlo |
| `src/psearch.rs` | Buscar en todo el proyecto (y los resultados en una pestaña) |
| `src/lens.rs` | «N referencias» y la jerarquía de llamadas |
| `src/merge.rs` | Fusionar los conflictos a tres bandas |
| `src/procview.rs` | Los procesos de Cid |
| `src/layouts.rs` | Las disposiciones con nombre |
| `src/unimark.rs` | Los caracteres invisibles o que engañan |
| `src/langguess.rs` | Adivinar el lenguaje de lo pegado |
| `src/perfgate.rs` | Las pruebas de rendimiento |
| `src/grandes.rs` | Las mediciones y pruebas con ficheros grandes (`pruebas/grandes.sh`) |
| `src/split.rs` | La vista partida |
| `src/diff.rs` | El comparador de textos |
| `src/git.rs` | El panel de git |
| `src/session.rs` | Guardar y recuperar la sesión |
| `src/tools.rs` | Las herramientas de edición |
| `src/filedialog.rs` | El diálogo de abrir y guardar |
| `src/i18n.rs` | El inglés |
| `src/filedrop.rs` | Soltar ficheros en la ventana en Wayland |
| `src/gestures.rs` | El pellizco del touchpad en Wayland |
| `src/theme.rs` | Los temas |
| `src/app.rs` | El estado de la aplicación |
| `src/app/` | Lo que hace cada orden, por áreas: `files.rs`, `windows.rs`, `view.rs`, `edit.rs`, `code.rs`, `launch.rs`, `pdf.rs`, `agent.rs`, `notes.rs` y `remote.rs`; `action.rs` dice de quién es cada una |
| `src/job.rs` | Los trabajos en segundo plano: cancelarlos, descartar los que llegan tarde, y qué pasa si uno se cae |
| `src/fault.rs` | Los fallos al guardar y al subir: qué falló, qué se conserva y cómo seguir |
| `src/diag.rs` | El registro y el informe de diagnóstico, sin nada del contenido del usuario |
| `src/apart.rs` | Cada cosa que lanza Cid, en su unidad de systemd: si falta memoria, el sistema no cierra Cid con ella |
| `src/chrome.rs` | El dibujo de la ventana |
| `src/dialogs.rs` | Menús y diálogos |
| `src/widgets.rs` | Botones, cajas de texto e iconos |
| `src/palette.rs` | Abrir rápido y la paleta de órdenes |
| `src/fold.rs`, `src/decor.rs`, `src/crumbs.rs` | Plegado y marcadores; guías, colores y cabecera fija; la ruta |
| `src/emmet.rs` | Emmet, macros y el selector de color |
| `src/disk.rs` | Lo que cambia en el disco fuera del editor, para los servidores de lenguaje |
| `src/breakpoint.rs` | Los puntos de parada con condición |
| `src/values.rs` | Los valores de las variables junto al código, al depurar |
| `src/gitpart.rs` | Preparar para el commit un bloque suelto |
| `src/gitline.rs` | Las marcas de git, el blame y los conflictos |
| `src/tasks.rs` | Tareas, la salida y dar formato |
| `src/files.rs` | Cambios en el disco, guardar solo, codificación y visor hex |
| `src/textio.rs` | Leer y escribir ficheros por bloques, sin copias enteras en memoria |
| `src/edconf.rs` | Lo que pide el `.editorconfig` del proyecto |
| `src/encoding.rs` | Leer y escribir UTF-8, Latin-1 / Windows-1252 y UTF-16, y adivinar el fin de línea |
| `src/fuzz.rs` | Las pruebas a lo bruto (solo en `cargo test`): teclas, órdenes y textos al azar |
| `src/spell.rs` | El corrector ortográfico |
| `src/templates.rs` | Las plantillas de los ficheros nuevos |
| `src/cliphist.rs` | El historial de lo copiado |
| `src/print.rs` | Imprimir y exportar: el HTML con el tema de impresión, el PDF, `lp`, las páginas elegidas (y las notas, a Markdown) |
| `src/printdlg.rs` | La ventana de imprimir y de exportar a PDF, con la vista de las hojas |
| `src/debug.rs` | El depurador (cliente DAP: gdb, lldb, debugpy y js-debug) y su consola |
| `src/testrun.rs` | Las pruebas: encontrarlas (en el fichero y en el proyecto), ejecutarlas, leer qué salió y crear las de un fichero |
| `src/retest.rs` | Las pruebas que se repiten al guardar |
| `src/testpanel.rs` | El panel Pruebas de la barra lateral |
| `src/launch.rs` | Las tareas y lanzadores del proyecto (`.cid/tareas.toml`, `.vscode/tasks.json`, `launch.json`) |
| `src/run.rs` | Ejecutar, compilar y depurar el fichero activo según su lenguaje |
| `src/remote.rs` | Las sesiones SSH |
| `src/pdfexport.rs` | Exportar un PDF a Word, PowerPoint, texto, HTML e imágenes |
| `src/agent.rs` | El panel del agente (Claude y, con `acp.rs` y `codex.rs`, GitHub Copilot, OpenCode, Codex y Gemini) |
| `src/agent/clis.rs` | Los programas de los agentes: cuáles están, instalarlos y actualizarlos |
| `src/agent/claude.rs` | El programa de Claude Code: encontrarlo, su versión, la sesión, instalarlo y entrar |
| `src/agent/acp.rs` | GitHub Copilot, OpenCode y Gemini por el Agent Client Protocol (`copilot --acp`, `opencode acp`, `agy acp`, `gemini --acp`): sesión, mensajes, permisos, modos e historial |
| `src/agent/codex.rs` | Codex por su `codex app-server`: conversación, mensajes, permisos, modos e historial |
| `src/agentbox.rs` | La caja de escribir del panel: «/», «@», «!», tareas, modo y esfuerzo |
| `src/agents.rs` | Los otros agentes del panel: `agentes.json` y las consultas por MCP |
| `src/notes.rs`, `src/agenda.rs` | El panel de notas con sus carpetas; la agenda |
| `src/rich/` | El editor de notas con formato: modelo, lectura y escritura en HTML, vista y cinta |

`cargo test` prueba el buffer (deshacer, marcas), la búsqueda, los cursores
múltiples, los esqueletos, los símbolos, el índice, las herramientas de
edición, el comparador, git, las traducciones, la lectura de Markdown y HTML,
el plegado, Emmet, los colores, las marcas de git, las tareas, el visor hex,
el corrector, la exportación, el protocolo DAP, las opciones de ssh y los
mensajes de la CLI de Claude.

Las letras (Ubuntu y JetBrains Mono, en `assets/fonts`) tienen sus propias
licencias: Ubuntu Font Licence y SIL Open Font License.
