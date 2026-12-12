# Cambios de Cid Text Editor

Lo nuevo de cada versión, de la más reciente a la más antigua. Lo que aún no
se ha publicado va en «Sin publicar», y de ahí sale la nota de la versión.

## 0.7.2 · 12 de diciembre de 2026

### Novedades
- **Visor de documentos en páginas**: Word (`.docx` y el antiguo `.doc`),
  OpenDocument de LibreOffice (`.odt`, `.ott`, `.fodt`) y RTF se ven como en
  un procesador de textos, página a página (o dos al lado), con sus
  márgenes, encabezados y pies, tablas e imágenes; zoom, elegir y copiar.
  Sin Word ni LibreOffice (con el motor de WordCraft y `docxide-pdf`). Con
  el ojo se leen de corrido, y al buscar se pasa a esa vista. De solo
  lectura. «Importar a las notas» también acepta Word, OpenDocument y RTF.
- **Visor de hojas de cálculo** (Excel `.xlsx`, `.xlsm`, `.xlsb`, `.xls` y
  LibreOffice `.ods`): cada hoja como tabla, con sus columnas y filas, las
  hojas abajo y la barra de arriba con la celda y su contenido o su fórmula.
  Se eligen celdas (ratón, flechas, Mayús) y se copian para pegarlas en otra
  hoja. Las fórmulas no se recalculan: se ve el resultado guardado.
- **CSV y TSV como tabla** con el ojo (y otra vez, el texto, que se sigue
  editando como siempre).
- **Escribir a Claude mientras trabaja**, como en la extensión de VS Code:
  lo que se añade o aclara (`Enter`, o «Enviar» junto a «Parar») queda «en
  cola» y Claude lo coge en cuanto acaba lo que está haciendo, dentro del
  mismo turno. Si se para, lo que estaba en cola vuelve a la caja.
- **`/btw pregunta`** en el panel de Claude: una pregunta aparte que contesta
  una copia de la conversación (sin herramientas, sin cambiar nada y sin
  guardarse), en una tarjeta que se cierra, sin interrumpir a Claude.
- **Preguntar a Claude por el código**: con el clic derecho en lo elegido
  (o en la línea), «Explicar», «Arreglar», «Mejorar» y «Escribir pruebas», o
  añadirlo a la conversación; y «Arreglar este error con Claude» en la línea
  de un error.
- **Revisar lo que Claude quiere cambiar** (con «Preguntar siempre»): el
  fichero de ahora y el que propone, lado a lado en una pestaña, y cada
  bloque se acepta o se rechaza (o todo a la vez). Los **planes** también se
  abren en su pestaña, para aprobarlos o pedir cambios.
- **Deshacer lo que Claude ha cambiado**: la lista de ficheros cambiados en
  la conversación y «Deshacer los cambios desde aquí» en cada mensaje.
- **Cobertura de código** en el panel de pruebas: Rust, Python, JavaScript /
  TypeScript, Go y Ada (GNATcoverage, o gcov). Colorea el editor (cubierto,
  sin cubrir, en parte), da el tanto por ciento de todo y de cada fichero, y
  escribe un **informe en HTML** (`.cid/cobertura.html`, botón «HTML»).
  **Sin instalar nada**: lo que hace falta tras las pruebas lo hace Cid.
- **Ada**: esquema, `ada_language_server`, esqueletos, plantillas de `.adb`,
  `.ads` y `.gpr`, Ejecutar / Compilar con Alire, `gprbuild` o `gnatmake`, y
  pruebas de AUnit en el panel de pruebas.
- **LaTeX**: coloreado, esquema, `texlab`, esqueletos y plantillas, y **vista
  previa al lado** que se compila al guardar (`latexmk`, `tectonic`,
  `pdflatex`…), con los errores debajo y un clic para ir a su línea. Si no
  hay TeX, ofrece instalarlo.
- **Plantillas…** en el menú de Cid: las de fichero y los esqueletos de
  código, por lenguaje y por tipo (ficheros, funciones, tipos, control,
  pruebas…), con lo que quedaría al lado.
- **Zoom en la barra de abajo** en todo (código, notas, vistas previas,
  imágenes y PDF), a la izquierda del agente de IA. El pellizco del touchpad
  también hace zoom en el código, a pasos.
- **PDF**: «Dos páginas» (una al lado de la otra) y «Ver la página entera»
  en la barra de abajo.
- **Pestañas que se desplazan**: si no caben, la fila se mueve con las
  flechas `‹` `›`, la rueda o el touchpad, y el «+ Nuevo» pasa a la barra de
  arriba.
- **Iconos en el explorador** según el tipo de fichero, y un botón para
  volver a leer la carpeta.

### Cambios
- **Sin programas aparte**: los PDF los lee y los dibuja Cid (ya no hace
  falta poppler), Buscar en el proyecto ya no usa `rg` ni `grep` (y se salta
  lo de `.gitignore`), y el corrector ya no usa `hunspell`: trae los
  diccionarios de español e inglés (otros idiomas, con los de hunspell del
  sistema o de `~/.config/cid/diccionarios/`).
- En el autocompletado, `Tab` acepta y `Enter` y `→` lo cierran sin poner
  nada.
- Con las pestañas en la barra lateral ya no sale «+ Nuevo» arriba, y la
  barra lateral se puede abrir en el modo «solo el editor».

### Arreglos
- La vista previa de un Markdown (o un HTML) se actualiza cuando el fichero
  cambia en el disco.

## 0.7.1 · 11 de diciembre de 2026

### Novedades
- **Zoom en las vistas previas** (en lugar del código o al lado): botones − / % / + abajo a la derecha, Ctrl + rueda hacia donde está el ratón, Ctrl++ / Ctrl+− / Ctrl+0 y el pellizco del panel táctil (en Wayland). Crecen el texto y las imágenes, no se pierde lo que se estaba leyendo y Cid recuerda el zoom.
- **Zoom en las notas**, como en el resto del programa: crece toda la página (texto, sangrías, tablas, imágenes, viñetas y casillas) sin cambiar la nota, y el porcentaje sale en la barra de abajo.
- **Buscar en el proyecto**: el clic derecho en un fichero o en una de sus líneas da el mismo menú que en el explorador («Abrir», en una línea, lleva a ella). Si se renombra o se borra algo, la búsqueda se repite.
- **Mostrar en el Explorador de archivos** (en Linux, «Abrir la carpeta que lo contiene»), en el menú del explorador y en el de la búsqueda: abre su carpeta con el fichero señalado.

### Cambios
- Tus mensajes en la conversación con Claude llevan el color del acento y ya no se confunden con el fondo.

### Arreglos
- Ctrl + rueda sobre la vista previa de al lado o sobre una nota ya no cambia la letra del editor.
- Ctrl+F vuelve a buscar en el fichero aunque se estuviera buscando en el proyecto.
- Los ajustes pendientes (como mostrar u ocultar la barra lateral) se guardan también con una vista previa, una imagen o una nota delante.

## 0.7 · 10 de diciembre de 2026

### Novedades
- **Otros agentes, además de Claude**: los que pongas en `agentes.json` (en la carpeta de los ajustes, fuera del repositorio, porque lleva los códigos de acceso), a los que se pregunta por MCP. Se eligen pulsando el nombre del agente en la barra; cada uno guarda su conversación por carpeta, y la respuesta trae los documentos de los que sale y el coste estimado.
- **Buscar con la vista previa** (en lugar del código o al lado): lo encontrado se ilumina también en ella, tablas incluidas; un clic en la lista la lleva a esa coincidencia, y F3 / ↑ ↓ van de una en una.
- **Buscar y reemplazar en las notas**, en párrafos y tablas, sin quitar el formato y con un solo deshacer. **Navegar** lista el título de la página y los Título 1, 2 y 3, y lleva a cada uno.
- **Varios ficheros desde la terminal**: `cid a b c` abre cada uno en su pestaña, en su orden y con el primero delante, también cuando los recibe el Cid que ya está abierto. «Abrir con Cid» con varios ficheros los abre todos en el mismo Cid.

### Cambios
- Ya no hay versión para macOS: Cid se publica para Linux y Windows.

## 0.6.2 · 9 de diciembre de 2026

### Novedades
- **Panel de pruebas**: Cid encuentra las pruebas del proyecto (Rust, Python, Go, JavaScript…) y las ejecuta todas, solo las que fallaron o una sola; cada prueba lleva ✓ o ✗ en el editor, y «Crear pruebas» prepara el esqueleto.
- **Importar a las notas**: Markdown, HTML y PDF se convierten en notas dentro de la carpeta que elijas.
- **Archivos ocultos**: se pueden mostrar u ocultar en el explorador (Ajustes, menú de la carpeta o la paleta de órdenes).
- **Navegar en la vista previa**: el índice lateral también lleva a cada título en la vista previa del Markdown.
- **Imágenes para Claude**: pegar una imagen (Ctrl+V) en el panel de Claude la adjunta al mensaje.
- **Compilar a la carta**: un solo código para Linux y Windows, con características al compilar (`compilar.sh linux|windows|todo`).

### Arreglos
- La barra de desplazamiento de las notas ya se puede coger con el ratón.
- Cerrar Cid con Super+W ya no da error.
- Con un Cid abierto en otro escritorio (o minimizado), lanzar Cid abre su ventana al momento.
- Las fechas en macOS vuelven a salir.
- La orden de la salida se muestra con `~` en lugar de la carpeta personal.

## 0.6.1 · 8 de diciembre de 2026

Ahora también para **Windows y macOS**, y muchas novedades para programar y para las notas.

### Programar
- **Tareas y lanzadores del proyecto**: `.cid/tareas.toml`, `.vscode/tasks.json` y `.vscode/launch.json` (con comentarios, variables como `${file}` y `preLaunchTask`), en «Tareas…» (`F5`) y en el botón de ejecutar.
- **Más depuradores**: lldb (`lldb-dap`) y JavaScript con Node (js-debug), además de gdb y debugpy.
- **Pruebas desde el editor**: un ▶ al final de cada prueba (Rust, pytest, Go, vitest/jest/`node --test`) que se queda con ✓ o ✗; y las de todo el fichero.
- **Cronómetro** de la tarea en marcha en la barra de abajo y **aviso del escritorio** cuando acaba una larga con Cid detrás.
- **Plantillas de fichero nuevo** por lenguaje (el `main` de C, la guarda de un `.h`, el `#!` de bash…), con cabecera de licencia opcional y plantillas propias.
- **Comparar carpetas** desde el explorador; el comparador usa los colores de la sintaxis, como el editor.
- **Historial de lo copiado** (`Ctrl+Alt+V`): los últimos 20, solo en memoria.
- Ver la definición aquí (`Alt+F12`), buscar sus usos, paréntesis de colores y etiquetas HTML que cambian a la vez.

### Notas y agenda
- **Juntas, al estilo de org-mode**: las tareas de las notas con fecha salen en la agenda y se marcan desde allí; las fechas de las notas, subrayadas, llevan a su día.
- Las notas se **exportan** a PDF, HTML y Markdown.

### Interfaz
- **Paleta de órdenes** con todo, y **atajos de teclado** que se cambian en Ajustes (con buscador en Ajustes).
- La **vista previa** al lado sigue al cursor; en la vista previa valen los atajos, buscar (`F3`) y el zoom.
- Exportar pregunta dónde y con qué nombre; barra de arriba más limpia; un solo botón para elegir el estilo de los botones de la ventana; el logo, con icono, texto o ambos.

## 0.6 · 8 de diciembre de 2026

Correcciones de la revisión de derpyspike (#1) y varias novedades.

### Arreglos
- **Una nota con `&` junto a una letra con tilde (por ejemplo «Q&A sesión») cerraba Cid al arrancar, en cada arranque.** Arreglado, junto con otro fallo del lector de notas con letras acentuadas.
- Guardar no deja ficheros a medias (fichero temporal y cambio de nombre), y respeta permisos y enlaces.
- Unos ajustes, una agenda o una nota que no se pueden leer se guardan como `.bad` en vez de perderse.
- Solo una ventana lleva la sesión de cada carpeta: dos a la vez se borraban las copias de lo no guardado.
- Comparador con `\r` sueltos, CRLF y BOM; marcadores tras recargar; cambiar de lenguaje; comentar en Dart, Fortran, Verilog…
- Seguridad: un `debugpy.py` del proyecto ya no se ejecuta al buscar el depurador; git no ejecuta lo que diga `core.fsmonitor` del repositorio; pegar en la terminal ya no deja meter órdenes ocultas.
- Los nombres con tildes ya no rompen el panel de Git; el formateador no se cuelga con ficheros grandes.

### Novedades
- **Varias ventanas** (`Ctrl+Alt+N`): las pestañas se arrastran de una a otra, o fuera para abrir una ventana nueva, con sus cambios y su deshacer.
- **Soltar ficheros** desde el gestor de archivos: se abren en pestañas, o se adjuntan a Claude si se sueltan en su panel.
- Panel de Claude: las respuestas se ven con su formato (títulos, listas, tablas, código, enlaces) y la caja de escribir ya no se sale de la ventana.
- Vista previa de Markdown: los enlaces a otras partes del documento (`#sección`) y a `otro.md#sección` llevan a su sitio.
- Las pestañas se reordenan arrastrándolas.

## 0.5 · 8 de diciembre de 2026

Un editor de texto y código ligero escrito en Rust, nativo y rápido, que sirve como un pequeño IDE.

- Pestañas con colores por tipo de fichero, explorador, búsqueda en el proyecto, minimapa y cabecera fija.
- Coloreado de sintaxis y autocompletado con servidores LSP.
- Terminal integrada, git en su panel y comparador lado a lado.
- **Ejecutar, compilar y depurar** el fichero activo según su lenguaje (C, C++, Ada, Fortran, Go, Rust, Zig, Python, bash…), con depurador gdb/debugpy y **consola de depuración**.
- Vista previa de Markdown y HTML.
- Sesiones remotas por SSH.
- **Notas con formato** al estilo de OneNote, en carpetas, con casillas, tablas e imágenes, y una **agenda** con eventos por franjas, de todo el día o de varios días.
- Temas claros y oscuros, incluidos todos los de Omarchy; en español y en inglés.
