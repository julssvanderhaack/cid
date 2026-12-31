# Cambios de Cid Text Editor

Lo nuevo de cada versión, de la más reciente a la más antigua. Lo que aún no
se ha publicado va en «Sin publicar», y de ahí sale la nota de la versión.

## Sin publicar

### Agentes de IA

- **Instalar y actualizar los agentes desde Cid**: en Ajustes → Modelos de IA → Programa, cada uno (Claude, Copilot, OpenCode, Codex, Antigravity y Gemini) dice si está, su versión y dónde, con un botón que lo instala o lo pone al día en la terminal. Antigravity se actualiza solo. Lo recién instalado se encuentra sin reiniciar Cid.

### Arreglos

- **El instalador de Windows deja Codex bien puesto**: se descargaba, pero quedaba a medias y sin poder usarse.
- El instalador de Windows ya no pone un segundo OpenCode (ni otro agente) si lo tenías por winget o por npm: actualiza el que hay.

## 0.9.12 · 30 de diciembre de 2026

### Buscar

- **Reemplazar en todo el proyecto** (en «Buscar en el proyecto», la casilla «Reemplazar» o Ctrl+H): la lista enseña cómo queda cada línea, se quitan las que no se quieran y se deshace todo de una vez. Con expresiones regulares valen `$1`, `$2`…

### Escribir

- **Cid respeta el `.editorconfig` del proyecto**: la sangría al abrir y, al guardar, el fin de línea, los espacios del final, el último salto de línea y la codificación. Manda sobre los ajustes.
- Al guardar solo, quitar los espacios del final ya no toca la línea en la que estás escribiendo.

### Git

- **Preparar un cambio suelto para el commit**, sin llevarte el fichero entero: al pulsar una marca del margen («Preparar para el commit», «Quitar del commit») o con el botón de cada cambio al abrir un fichero desde el panel de git.

### Depurar

- **Puntos de parada con condición** (Mayús+F9, o el botón derecho donde se ponen): parar solo si se cumple algo, a partir de tal vez, o no parar y apuntar un mensaje en la consola, como `n = {n}`. Se guardan con la sesión de la carpeta.
- **Los valores, junto al código**: con el programa parado, al final de cada línea de la función sale lo que valen ahora sus variables. Se quita en «Mostrar» o en Ajustes.

### Pruebas

- **Repetir al guardar las pruebas que elijas**: con las dos flechas de cada una (o de su fichero) en el panel Pruebas, o el botón derecho en el código. Su salida va a «Salida» sin ponerse delante, y se recuerdan con la sesión de la carpeta.

### Terminal

- **La terminal distingue tus órdenes** (con bash, también con ble.sh): una raya a la izquierda de cada una dice si acabó bien, si falló o si sigue en marcha. Ctrl+Mayús+↑ y ↓ saltan de una a otra, y el botón derecho copia la salida de esa sola.
- **Que lo arregle el agente**: un botón junto a la última orden que ha fallado le lleva al agente la orden, lo que escribió y su código.

### Arreglos

- Cortar unas pruebas lanzando otra tarea ya no las da por falladas.
- El botón derecho en la terminal abría dos menús, uno encima del otro.
- **Los errores se ponen al día al guardar**: Cid no avisaba al servidor de lenguaje, y los que comprueban al guardar (rust-analyzer con `cargo check`, clangd con las cabeceras) seguían enseñando lo de antes. Ahora se entera también de lo que cambia fuera del editor: el agente, un `git checkout`, un script.
- **Escribir en un fichero grande que está en git ya no se frena**: las marcas del margen se calculan aparte, al parar de escribir, y mientras tanto bajan y suben con su texto.

## 0.9.11 · 28 de diciembre de 2026

### Arreglos

- **El botón «HTML» de la cobertura abre el informe en el navegador**, el mismo que abre los enlaces, y nunca en Cid. Con Cid como programa de los `.html`, que es como lo deja `instalar.sh`, se abría en el propio Cid y se veía el código de la página. Si no hay ningún navegador, lo dice.
- Si la cobertura la había medido el agente, ese botón abría el informe de la medida anterior. Ahora es siempre de lo que enseña el panel.

## 0.9.10 · 26 de diciembre de 2026

### Gemini y Windows

- **Gemini en el panel del agente**, como los demás: respuesta en directo, permisos, modos, modelos, historial y «Deshacer desde aquí». Con una cuenta personal de Google va con **Antigravity** (`agy`); con una de empresa o una clave de API, con **Gemini CLI**.
- **Instalador para Windows**: pone Cid sin ser administrador, con su acceso en el menú, y te pregunta qué más quieres: Git, Tesseract (leer PDF escaneados), OpenSC (firmar con el DNIe) y los agentes que uses, que son Claude, Codex, Copilot, Antigravity, Gemini CLI y OpenCode. Los descarga de su sitio oficial, así que hace falta internet. Sigue estando el `.zip`.
- En Windows ya no hace falta tener instalado el Visual C++ Redistributable: sin él, Cid no arrancaba.
- En Windows, Cid encuentra Tesseract y los agentes recién instalados sin tener que cerrar la sesión.

### Dirigir al agente

- **Una guía para el agente en cada proyecto nuevo**: al empezar desde una idea, Cid deja un `AGENTS.md` con las herramientas de Cid que puede usar para probar y cómo configurar el proyecto para que Cid lo compile, lo pruebe y lo ejecute. Cid se la da a cualquier agente al empezar cada conversación. En un proyecto que ya tengas: Cid → «Preparar el proyecto para el agente».
- **El plan, con objetivos**: cuando apruebas el plan del agente, Cid lo guarda en `.cid/plan.md`. Marca cada objetivo cuando pasa su prueba y lo desmarca si deja de pasar. Si el agente lo marca sin que pase, le cambia la prueba o lo quita, te lo dice. La tarjeta del turno enseña por dónde va, con «Seguir con el siguiente», y una conversación nueva empieza por lo que queda.
- **Antes y después**: la tarjeta del turno enseña cómo se veía el programa y cómo se ve ahora, con lo que cambia señalado. De un programa de terminal, lo que escribe. En grande puedes señalar algo y pedir otro cambio. Con sway instalado, Cid lo hace solo al acabar cada turno, sin que se vea; se enciende en cada proyecto.
- **«¿Está listo para Cid?»** (menú de Cid) comprueba de verdad si el proyecto se compila, se prueba, se ejecuta y se depura, y si algo de lo que genera se colaría en git. Lo que falte lo arregla el agente con un botón.
- **El proyecto dice cómo se comprueba y cómo se ejecuta**, en `.cid/proyecto.toml` (`comprobar` y `ejecutar`), y lo puede escribir el agente. Mandan tus Ajustes. Con eso, «pasar las pruebas» del agente funciona también en C, C++ y Bash.
- **Chat paralelo** (con Claude): `/btw` abre una segunda columna junto al chat principal, con su propia caja para seguir preguntando mientras el agente trabaja. Ve la conversación principal, pero no toca nada ni entra en ella. También tiene botón en la cabecera del panel. Sustituye a la tarjeta de la pregunta aparte.

### Lo que el agente puede hacer con Cid

- **Usar el programa que está haciendo**: pulsa y escribe en su ventana, o le contesta en la terminal. Pide permiso. Si tienes sway, lo hace en una pantalla aparte y no te quita el ratón ni el teclado.
- **Depurarlo**, en C, C++, Ada, Rust y Python: lo para en una línea o donde se rompe, mira las variables y sigue paso a paso. Lo ves en el panel Depurar.
- **Saber qué no se prueba**: mide qué líneas recorren las pruebas y ve cuáles de las que acaba de escribir no recorre ninguna.
- **Saber con qué cuenta**: Cid le dice qué compiladores, depuradores y bibliotecas hay en tu equipo, y qué falta.
- Cuando pide permiso para algo de esto, se entiende: «Claude quiere depurar» y dónde va a parar, en vez del nombre interno de la herramienta y su JSON.

### Guardar, recuperar y diagnosticar

- **Cuando falla un guardado, Cid dice qué ha fallado, qué se conserva y cómo seguir**, también al subir a otra máquina. Si un fichero se queda a medias, lo que tenía se guarda aparte.
- **Informe de diagnóstico** (menú de Cid): tu equipo, los ajustes cambiados, los trabajos en segundo plano y los últimos fallos. No lleva nombres, textos, carpetas, conversaciones ni contraseñas. Se abre como un documento sin guardar, para revisarlo; Cid no lo manda a ningún sitio.
- **Quedarse sin memoria al compilar ya no cierra Cid**: antes, si el sistema cerraba algo lanzado desde Cid, se iba con él la ventana entera y la conversación. Hace falta systemd 254 o posterior.
- Si el sistema cierra al agente a medias, el chat dice por qué y cómo seguir. Antes se quedaba parado, sin más.
- Si un fichero cambia en el disco con Cid cerrado y tenías algo sin guardar en él, Cid pregunta con cuál te quedas.

### Probar, ejecutar y depurar

- **Cobertura de C y C++ con CMake** en el panel de Pruebas. Compila aparte, sin tocar tu carpeta de compilación.
- **Las pruebas de CTest**, una a una y con su ▶.
- **Python con el `.venv` del proyecto** para ejecutar, probar y depurar. Si no está pytest, las pruebas se pasan con unittest.
- Rust se depura con `rust-gdb`, que enseña bien los `String` y los `Vec`.

### Arreglos

- **F5 no depuraba C, C++ ni Ada** si el gdb de Alire iba delante en el `PATH`: viene sin Python y no sirve para esto. Cid busca otro que sirva y, si no lo hay, lo dice.
- Al depurar, el programa arranca con tu entorno; «Parar al empezar» para en su primera línea y no en el cargador del sistema; y si el depurador se cierra, el panel ya no se queda en «Arrancando…».
- **▶ daba por buenas pruebas que no había ejecutado**: las de `tests/`, `examples/` y `benches/` en Rust, y las que ya no existen.
- De cada clase de pruebas de Python solo salía la primera si había una línea en blanco entre ellas.
- La cobertura de Ada daba error con Alire si no estaba gnatcov: ahora usa gcov, el de la misma versión que tu compilador, y salen también los ficheros que ninguna prueba usa.
- Con las versiones nuevas de CMake, la tarjeta del turno vuelve a decir cuántas pruebas han pasado.
- Al parar un programa que no hace caso al cerrarse su terminal, ya no se queda abierto.
- **Un mensaje se quedaba sin punto de control** si el agente empezaba a leer ficheros antes de que Cid lo tuviera. Ahora solo pasa si podía haber cambiado algo.
- **Al recuperar lo que no se había guardado**: no faltan las últimas letras, vuelve a la pestaña en la que estabas, conserva la codificación y los finales de línea elegidos, y una copia que no se pueda poner en su sitio se guarda en lugar de borrarse.
- El mismo fichero sin guardar en dos ventanas ya no pisa un texto con otro al volver.
- Si el autoguardado falla, ya no lo intenta cada segundo y medio.
- Por SSH: una subida que se cae no para las siguientes, si allí se llena el disco no se pierde lo mandado, y funciona también con fish.
- Una compilación de LaTeX o un OCR se paran al cerrar su pestaña.
- **La vista previa de Markdown y HTML ya no tiembla** al llegar al final con dos dedos, ni al empujar estando en él: el borde cede y vuelve suave, como en un PDF.

## 0.9.9 · 23 de diciembre de 2026

### Dirigir al agente

- **Resumen del turno**: al acabar el agente sale una tarjeta con los ficheros que ha cambiado y botones para probarlo, comprobarlo, darlo por bueno o volver atrás. «Explícamelo» cuenta en lenguaje llano qué ha cambiado y qué conviene mirar.
- **Comprobar solo cada turno**: Cid compila el proyecto y pasa sus pruebas al acabar el agente. Si algo falla, se lo devuelve para que lo arregle, tres veces como mucho. Lo pregunta la primera vez en cada carpeta, porque ejecuta código del proyecto y gasta de tu cuenta de IA.
- **Un commit por turno bueno**, si lo enciendes, en una rama aparte (`cid/…`). Tu rama, lo preparado y tus ficheros no se tocan.
- **Probarlo y señalar**: lanza el programa y, con «Capturar y señalar», marcas en una captura de su ventana lo que quieres cambiar. El agente también puede lanzarlo y verlo él (te pide permiso).
- **Empezar desde una idea**: en una carpeta vacía, escribe qué programa quieres. El agente propone un plan y, cuando lo apruebas, lo crea y lo deja compilando. También en Cid → «Proyecto nuevo con IA…».
- **Memoria del proyecto**: si le corriges algo («no uses esa biblioteca»), Cid ofrece apuntarlo en `CLAUDE.md` o `AGENTS.md`. También con `/recuerda …`.

### La IA, dentro del editor

- **Editar aquí con IA (Ctrl+I)**: elige código, escribe qué quieres y ve el cambio ahí mismo, con lo que quita y lo que pone. Intro lo aplica, Esc lo deja y puedes pedir otra cosa sobre lo propuesto. No pasa por la conversación.
- **Los cambios del agente, marcados en el editor**: conserva o deshaz cada bloque, o todos los del fichero, desde la barra de abajo del texto. Lo que cambies tú encima cuenta como tuyo.
- **Puntos de control**: cada mensaje guarda cómo está todo el proyecto y «Restaurar el proyecto a este punto» lo devuelve ahí, también lo que hayan cambiado las órdenes del agente. Enseña antes la lista de ficheros y se puede volver atrás. Lo hace git, sin tocar tu rama ni lo preparado; no entra lo ignorado ni los ficheros nuevos de más de 10 MB.
- **Revisar con IA** (panel de Git): mira lo que va en el commit y deja notas en sus líneas, con «Aplicar», «Llevar al agente» o «Descartar».
- **La próxima edición**: con las sugerencias encendidas y Claude, si lo que acabas de cambiar pide otro cambio en otra línea, se propone ahí; Tab lo aplica. Las sugerencias de Claude llegan además antes, porque su programa se queda abierto un rato entre una y otra.
- **La chispa del mensaje del commit** lo escribe con el estilo de los anteriores. «Arreglar con IA» sale en una tarea o una prueba que falla; en la terminal, el botón derecho explica o arregla lo que dice; y en los conflictos, «Juntarlos con IA» propone cómo quedan los dos lados.

### El agente

- **Herramientas del editor para el agente** (Claude, Codex, Copilot y OpenCode): errores del analizador, dónde se usa y se define un símbolo, renombrarlo en todo el proyecto y pasar las pruebas. Con la ventana minimizada o en otro escritorio no contestan, y el agente sigue sin ellas.
- **Guarda lo que tengas sin guardar** al mandar un mensaje. Antes el agente leía lo del disco y no se enteraba de lo último. Si no puede guardar algo, se lo dice.
- **Avisa en el escritorio** cuando acaba o te necesita y estás en otra ventana.
- **Las órdenes que solo miran** (`ls`, `grep`, `git status`…) y no salen del proyecto se permiten solas. En las demás se avisa de lo delicado (borrar, `sudo`, `push --force`…) y «¿Qué hace?» lo explica.

Todo se apaga en Ajustes → Modelos de IA.

### Lo demás

- **El uso, de un vistazo**: el clic derecho en el botón del agente enseña los límites de la suscripción y cuándo se reinician, los tokens de cada día de la semana y los de cada modelo. Los límites de Claude salen sin tener que hablar antes con él, también los de un solo modelo. Vale para Claude, Codex y Copilot (este no dice sus límites).
- **Las comparaciones se abren unificadas**, como las de git: también las de «Comparar…» y las del panel de Git. Arriba a la izquierda se cambia a «Lado a lado».
- **Los enlaces del agente se abren**: las direcciones web, en el navegador; los ficheros del proyecto (`src/main.rs:12`), en el editor y en su línea, aunque el agente no los escriba como enlace. Al pasar el ratón se ve a dónde van, y con el botón derecho se copian.
- **Los enlaces web no se abrían en ninguna parte de Cid** (vista previa, PDF, terminal, «Acerca de»), ni el informe de cobertura. Ya se abren.
- **Claude propone tu mensaje siguiente**: al acabar de contestar, sale en gris en la caja vacía del panel. **Tab** o **→** lo pone, para mandarlo o cambiarlo; **Esc** o escribir otra cosa lo quita. Se apaga en Ajustes → Modelos de IA → Mensaje siguiente.
- Con el menú de Cid a la derecha, los submenús como «Recientes» se abren hacia la izquierda y ya no tapan el resto del menú.
- El explorador enseña los ficheros que crea o borra el agente sin tener que recargarlo, y al abrir otra carpeta la barra de abajo enseña enseguida su rama de git.
- **Logo nuevo**: la espada del Cid y la pluma cruzadas sobre un pergamino con código.
- **La guía, al día**: capturas nuevas de todo lo que ha cambiado, el capítulo del agente ordenado por lo que vas haciendo y los botones del explorador, que no estaban.

### Arreglos

- **Ctrl+F5 en un proyecto de C o C++ de varios ficheros** ya enlaza: se compilan también los de las cabeceras del proyecto que incluye el que ejecutas, y los de las que incluyan esas.
- Las flechas, los vistos y las rayas (`←`, `→`, `✓`, `└─`) salían como un cuadro vacío en los menús y en lo que escribe el agente.
- La terminal se quedaba en blanco mientras había un menú o un cuadro abierto.
- **Al llegar al final con dos dedos** en la conversación del agente y en las demás listas que ceden, el tope se estira mientras empujas; antes se quedaba clavado y daba un salto al soltar. Si llega más texto durante el rebote, la conversación sigue en el final. En los PDF, el borde aguanta estirado hasta que levantas los dedos.
- En «Salida» ya no sale en rojo una línea como «5 passed; 0 failed», ni en naranja «0 warnings».
- Los botones del panel de Pruebas se cortaban con la barra lateral estrecha: ahora bajan a otra fila.
- Con clangd, las listas de C ya no llevan al final de la línea cosas como «: [0]=».
- En el agente, el plan y las preguntas de Claude salen con su nombre, no como «ExitPlanMode» y «AskUserQuestion».
- Al depurar, calcular una expresión que llama a una función ya no cambia el motivo de la parada.
- Si un turno no se guarda en la rama porque el agente empezó demasiado pronto, se dice eso, y no que falta git.

## 0.9.8 · 22 de diciembre de 2026

### Archivos grandes

- **Hasta 512 MB** (antes, 64). Cid lee y escribe por bloques: abrir o guardar ya no necesita varias copias del texto en memoria. Con un archivo de 500 MB, el máximo al abrir baja de 1,6 GB a 0,6 GB.
- **Líneas larguísimas** (JSON o JavaScript en una sola línea): a partir de 10.000 caracteres la línea se ve partida en filas y solo se prepara el trozo visible. Con 10 MB en una línea, cada tecla tardaba 8 segundos y ahora menos de un milisegundo.
- **Aviso «Archivo grande»** en la barra de abajo desde 8 MB, 300.000 líneas o una línea de 100.000 caracteres. Se edita, se busca y se guarda igual, pero sin coloreado, plegado, símbolos, marcas de git, corrector, autocompletado del servidor, vista previa, ni formato y recorte al guardar. Al pasar el ratón por el aviso se ve la lista.
- **Buscar** no copia las líneas, y al escribir en un archivo grande espera a que pares para volver a buscar.
- Las copias de la sesión, el autoguardado y la relectura de un archivo que cambia en el disco se espacian según lo que tarda el archivo en leerse o guardarse.

### Diálogos de archivos

- **Carpetas en los diálogos de guardar, exportar y abrir**: el botón «Nueva carpeta» (Ctrl+Shift+N) crea una y entra en ella, y el lápiz (F2) cambia el nombre de la elegida. También están en el clic derecho de la lista.
- Al renombrar una carpeta, los archivos y las notas abiertos que hay dentro siguen apuntando a su sitio.

### Arreglos

- AvPág y RePág con el ajuste de línea avanzaban una sola fila. Ahora avanzan una página.
- Con millones de líneas, el desplazamiento perdía precisión al final del archivo.
- Con el ajuste de línea, en el margen de cada fila asomaba la última letra de la anterior.
- Con el ajuste de línea, las filas con letras de otros alfabetos empiezan en su sitio.
- El aviso de que un archivo tenía bytes rotos al abrirlo se borraba antes de poder leerlo.

## 0.9.7 · 22 de diciembre de 2026

### Guardado y recuperación

- Si falla el guardado de una nota, la nota sigue abierta y puedes descartarla tú, en lugar de perderla.
- Los cambios sin guardar de notas, PDF y archivos remotos cuentan al cerrar pestañas o salir de Cid.
- «Guardar como» actualiza la ruta y el nombre solo tras escribir con éxito, y desvincula la copia local del destino SSH del que venía.
- Si falla la conversión a UTF-8 al escribir, Cid conserva la codificación original del archivo.
- Las subidas SSH se ordenan por destino entre ventanas, y guardar y cerrar una pestaña espera la confirmación de la última versión.
- Los PDF usan temporales exclusivos y Cid comprueba que no pisa los archivos vecinos.
- El empaquetado de Linux lleva el icono PNG nuevo y el índice de ajustes queda corregido.

### Preguntas de los agentes

- OpenCode y otros agentes que envían formularios por ACP pueden hacer preguntas en el panel. Puedes elegir opciones, escribir respuestas y rechazar la pregunta.
- Las preguntas de Claude y Codex también admiten respuestas escritas.

### Copiar y pegar

- El menú contextual conserva todas las filas al copiar o cortar una columna. Al pegar se respetan las filas vacías y los saltos de línea de Windows.
- El clic derecho en una hoja conserva el rango seleccionado. En notas y Markdown, Cid usa el texto completo si el HTML del portapapeles omite líneas.
- La terminal admite Ctrl+Mayús+C y Ctrl+Mayús+V. El menú y el teclado envían los bloques de texto del mismo modo.

### Rendimiento al guardar

- Al guardar un archivo, Cid actualiza sus símbolos en segundo plano. «Abrir rápido» refleja las altas, eliminaciones y cambios de nombre del explorador. Actualizar el explorador reconstruye todo el índice.
- El formateo se ejecuta en segundo plano. Puedes seguir escribiendo, cambiar de pestaña o pulsar Esc para cancelar el formato de la pestaña activa. Si editas el texto durante la espera, Cid descarta el resultado anterior y te avisa para que vuelvas a guardar.
- «Guardar como» y «Guardar y cerrar» siguen asociados a la pestaña original. Las tareas que necesitan los archivos guardados esperan a que termine el formateo.
- Si falla el formateador, Cid intenta guardar el texto sin formato y muestra el resultado.

## 0.9.5 · 20 de diciembre de 2026

### Novedades
- **Claude solo con su CLI**: no hace falta VS Code ni su extensión. Si
  Claude Code no está instalado o no tiene la sesión iniciada, el panel lo
  dice y lo arregla con un botón, en la terminal de Cid (también `/login`).
  Se encuentra aunque no esté en el `PATH` (npm, bun, Volta, pnpm, mise,
  nvm, Homebrew…), y Ajustes enseña cuál se usa, su versión y la sesión.
- **Los cambios del agente, a la vista**: en la barra de abajo, al lado de
  su botón, las líneas que lleva añadidas y quitadas (**+12 −3**), que suben
  mientras trabaja. Al pulsarlas, una pestaña con los ficheros cambiados a
  un lado y, del elegido, el antes y el ahora en paralelo; se pone al día
  sola. Sustituye a la comparación de todo junto de `/diff`.
- **OpenCode: elegir el modelo de tu plan**: el botón del modelo ya enseña
  todos los que ofrece tu cuenta (también antes de empezar la conversación)
  y, si se cambia con la sesión abierta, se aplica en el momento.

- **Explorador**: ordena por nombre, tipo o fecha, elige qué datos
  mostrar y copia o mueve archivos y carpetas desde el menú contextual.

### Arreglos
- El portapapeles del chat conserva la selección entre líneas y mensajes.
  La terminal y los campos de Ajustes tienen opciones para copiar y pegar
  con el botón derecho. Los avisos que comparten varios proveedores se
  refieren al agente de IA.
- Las conversaciones, el uso y los modelos de Claude se leen de la carpeta
  de datos que use la CLI (otra cuenta o `CLAUDE_CONFIG_DIR`), no siempre de
  `~/.claude`.

## 0.9.3 · 18 de diciembre de 2026

### Novedades
- **El panel del agente, más como el de VS Code**: la caja lleva dentro su
  barra (clip para adjuntar, el fichero que se le da como contexto, que se
  pulsa para darlo o no, y la flecha de enviar o el cuadrado de parar); las
  herramientas salen con su icono y la ruta desde el proyecto, que se abre
  con un clic; botón de copiar al final de cada respuesta y en tus mensajes;
  ideas para empezar con el panel vacío; y el historial con buscador y
  agrupado por fechas (Hoy, Ayer, Esta semana…).
- **Editar un mensaje ya mandado** (el lápiz al pasar el ratón): al
  mandarlo, la conversación sigue desde antes de él (con Claude, en una
  conversación nueva sacada de la de antes, que queda intacta) y, si se
  quiere, se deshacen los cambios que hizo desde ahí. Con Copilot, OpenCode
  y Codex, solo el primero (se empieza de cero).
- **La cola, editable**: lo escrito mientras el agente trabaja espera a que
  acabe el turno y, hasta entonces, se puede editar, quitar o (con Claude)
  mandárselo ya.
- **PDF: guardar por partes y recuperar**: lo cambiado se añade al final del
  fichero (rápido, y sin tocar firmas ni lo que había) y siempre pasando por
  un temporal comprobado; lo no guardado se copia cada minuto y, si Cid se
  cierra, se ofrece recuperarlo. Si el PDF cambia en el disco, se vuelve a leer.
- **PDF: partir y juntar mejor**: partir cada tantas páginas o delante de
  las que se digan; juntar con otros PDF, cada uno con su marcador. Al
  partir, juntar o sacar páginas se conservan enlaces, índice, campos, capas
  y adjuntos.
- **PDF: propiedades del documento**: título, autor, asunto y palabras
  clave (se cambian), versión, tamaño, fuentes, cifrado y permisos.
- **PDF: para leer**: la numeración propia de las páginas («iv (4 de
  120)»), buscador en el índice, tamaño de las miniaturas, girar la vista sin
  cambiar el PDF, modo lectura a pantalla completa y nitidez a cualquier zoom
  (se dibuja por trozos).
- **PDF: capas y adjuntos** en la barra lateral (encender y apagar capas;
  abrir, guardar, añadir y quitar adjuntos) y **respuestas** a los comentarios.
- **OCR revisado**: antes limpia el escaneo (derecho, enderezado, sin motas,
  en blanco y negro) y, si se quiere, se revisa antes de aceptarlo: cada
  palabra coloreada por lo segura que es, `Tab` a la siguiente dudosa, un
  diccionario propio y volver a leer una zona.
- **Herramientas de PDF para el agente**: Claude, Codex, Copilot y OpenCode
  pueden leer, anotar, rellenar, partir y juntar PDF con las de Cid (un
  servidor MCP). Se quita en Ajustes → Modelos de IA.

## 0.9.2 · 16 de diciembre de 2026

### Novedades
- **GitHub Copilot en el panel del agente**, con el mismo cliente que Claude:
  respuesta en directo, razonamiento, órdenes y ficheros que toca, permisos
  con los mismos botones, modos (Preguntar, Editar solo, Plan, Todo),
  esfuerzo, lista de tareas, contexto usado, historial de conversaciones y
  «Deshacer desde aquí». Habla con `copilot --acp` (el Agent Client
  Protocol). Se elige pulsando el nombre del agente o en Ajustes → Modelos
  de IA → Agente.
- **OpenCode y Codex en el panel del agente**, con el mismo cliente que
  Claude y Copilot: respuesta en directo, razonamiento, órdenes y ficheros
  que tocan, permisos con los mismos botones, modos, modelo y esfuerzo,
  lista de tareas, contexto usado, historial de conversaciones (retomarlas
  incluido) y «Deshacer desde aquí». OpenCode habla por ACP (`opencode
  acp`) y Codex por su `codex app-server` (el de su extensión de VS Code).
  Con OpenCode, los permisos que se piden son los de su configuración (por
  defecto no pregunta).
- **Solo trabaja una IA a la vez**: las sugerencias al escribir las da el
  agente elegido (Claude o Copilot; con OpenCode y Codex quedan en pausa). Al cambiar de agente se para el de antes
  y lo que estuviera sugiriendo; con un agente de `agentes.json` quedan en
  pausa.

### Arreglos
- Las sugerencias de la IA ya no repiten el `)` (o el `]`, la comilla…) que
  el editor había puesto detrás del cursor: se ven enteras y, al aceptarlas,
  lo sustituyen.

## 0.9.1 · 15 de diciembre de 2026

### Novedades
- **Más codificaciones**: los ficheros UTF-16 (LE y BE, con BOM) se abren
  como texto y se guardan igual; los de Windows-1252 enseñan bien las
  comillas tipográficas y el €; un UTF-8 con algún byte suelto se abre como
  UTF-8 y avisa de lo que se arregló; los ficheros con solo CR (Mac antiguo)
  se guardan con CR. Si al guardar en Latin-1 hay letras que no caben, se
  guarda en UTF-8 y lo dice, en vez de perderlas.
- **Pruebas a lo bruto** (`cargo test`): miles de pulsaciones, órdenes de
  edición y textos al azar contra el editor, el modo Vim, el comparador,
  Emmet, Markdown, CSV y los ajustes, con semillas fijas y un reductor que
  deja el caso mínimo cuando algo falla (`CID_FUZZ=30000` para más rondas).
- **Pruebas de humo** en `pruebas/`: `raros.py` crea ficheros difíciles
  (binarios, enormes, rotos, en otras codificaciones…) y `humo.sh` los abre
  uno a uno en un Cid sin pantalla y comprueba que no se cae.

### Arreglos
- Vim: `:110` no iba a la línea 110; pegar o cortar en Visual dejaba el
  cursor fuera del texto; un `.` dentro de otro `.` podía colgar Cid; `:q!`
  y `:wq` podían cerrar otra pestaña.
- El comparador: «Aceptar todo» podía perder o repetir líneas y algunos
  cambios hacían caer Cid.
- Mover líneas al final del fichero dejaba el cursor fuera del texto.
- Varios cursores que se pisaban no se juntaban y escribían dos veces.
- Cerrar, cerrar las demás, mover o partir desde el menú de una pestaña
  actuaba sobre otra si las pestañas cambiaban mientras tanto; «Cerrar» en la
  paleta no hacía nada; «Guardar y cerrar» podía cerrar otra.
- Cerrar una ventana con otras abiertas ya pregunta siempre si hay cambios
  sin guardar.
- Copias de seguridad: una copia vieja ya no pisa a una más nueva, y las de
  ficheros grandes solo cuentan como hechas cuando terminan.
- SSH: al subir un fichero se escribe primero aparte y se comprueba el
  tamaño, así un corte no deja el fichero remoto a medias; los avisos de
  cambio anteriores a la subida se ignoran.
- Guardar ya no vacía el fichero antes de escribirlo cuando no se puede
  hacer de golpe: si falla, deja lo que había.
- Migrar las notas ya no pisa ficheros con el mismo nombre.
- Claude: deshacer un Edit solo usa el atajo cuando el texto es único;
  abrir una conversación larga ya no congela la ventana; varias peticiones de
  permiso a la vez se ponen en cola en vez de perderse.
- Emmet: abreviaturas enormes o muy anidadas (`div*99999`) ya no cuelgan Cid.
- Servidor de lenguaje: renombrar y los arreglos rápidos van al fichero
  correcto aunque haya dos con el mismo nombre, en el orden correcto, y se
  cancelan si el fichero cambió mientras tanto.
- Las sugerencias de la IA se cancelan de verdad al seguir escribiendo y se
  paran al minuto.
- `!orden` en Claude, git, el portapapeles y el depurador tienen tiempo
  límite y límite de salida: un programa colgado o muy hablador ya no
  congela Cid. Las vistas de git de solo lectura (log, blame, show) van en
  segundo plano.
- El depurador ya no se cae si no puede conectar con el adaptador.
- Ajustes con números rotos (`NaN`, infinito) vuelven a los de siempre.

## 0.9.0 · 15 de diciembre de 2026

### Novedades
- **Modo Vim** (Ajustes → Editor → Escritura → Teclado: Normal o Vim): los
  modos Normal, Insertar, Visual, Visual de líneas y Reemplazar, con el
  cursor de bloque y el modo en la barra de abajo. Movimientos (h j k l, w b
  e, 0 ^ $, gg G, f t ; ,, %, { }, Ctrl+D/U), operadores (d c y > < gu gU g~)
  con cuentas y objetos de texto (iw, i", i(, a{…), p P x r J u Ctrl+R . ~
  Ctrl+A/X, buscar con / ? n N * #, y la línea de órdenes: :w, :q, :wq, :x,
  :q!, :N, :s///, :%s///g, :vs, :e fichero. Lo copiado va también al
  portapapeles.
- **Esqueletos en las sugerencias**, como company-mode: al escribir `if`,
  `sw`, `for`, `ma`… la lista ofrece el esqueleto (`if / else`, `switch /
  case`, `match`…) con su forma a la vista al lado, y Tab lo pone con la
  sangría y el cursor en su sitio. También los propios de `snippets.toml`. Se
  quita en Ajustes → Editor → Al escribir.
- **Sugerencias de la IA al escribir código**: con el botón «IA» de la barra
  de abajo (solo con ficheros de código), al parar de escribir al final de
  una línea Claude propone cómo sigue, en gris detrás del cursor; Tab lo pone
  y Esc o seguir escribiendo lo quita. Usa la CLI de Claude Code con un
  modelo rápido (haiku; se cambia en Ajustes → Modelos de IA), sin
  herramientas y sin guardar la sesión. Mientras está encendida, sustituye a
  la lista de sugerencias (que sigue con Ctrl+Espacio).
- **Botón «Mostrar»** (el ojo de la barra de abajo): enciende y apaga con un clic lo
  que se ve en el editor (minimapa, cabecera fija, ruta, guías, paréntesis de
  colores, caracteres invisibles, tipos deducidos, marcas y autor de git,
  ajuste de línea) y las sugerencias (palabras, esqueletos, IA), con el menú
  abierto para cambiar varias cosas. Cada una tiene su atajo (Ctrl+Alt+M el
  minimapa, Ctrl+Alt+H la cabecera, Ctrl+Alt+I la IA…), que se cambia en
  Ajustes → Atajos.
- **Mapa de los agentes** (el botón de la lista en la cabecera del panel de
  Claude): arriba, el árbol de agentes (Claude y los subagentes que lanza,
  con lo que les encargó, lo que hacen ahora, el tiempo y si acabaron bien o
  fallaron); debajo, los ficheros que han leído (punto hueco) o cambiado
  (punto lleno) por carpetas, con el color de cada agente y resaltado el que
  se está tocando en ese momento. Un clic en un agente deja solo sus
  ficheros; un clic en un fichero lo abre.

### Cambios
- **Las pestañas empiezan en la barra de arriba**, en el hueco que dejan los
  botones; cuando se llena, las que no caben pasan a la fila de debajo, que
  solo sale entonces. Con el panel de pestañas de la barra lateral abierto,
  van todas en él y la barra de arriba se queda limpia. Se arrastran de una
  zona a otra para cambiarlas de sitio.

### Arreglos
- **Vim**: `:110` (un número solo) no iba a esa línea; decía que no conocía
  la orden.

## 0.8.5 · 14 de diciembre de 2026

### Novedades
- **`instalar.sh`**: instala las dependencias (pacman, apt, dnf o zypper) y
  los extras de los PDF (OCR, voz, DNIe), compila, instala y deja Cid por
  defecto. Ahora también abre por defecto los PDF.
- **Anotar los PDF**: el botón «Anotar» de arriba saca una barra con resaltar,
  subrayar y tachar (eligiendo el texto), notas, texto en la página, dibujo a
  mano, rectángulos, elipses, líneas y flechas, en cinco colores y con su
  grosor. Lo hecho queda como anotaciones de verdad (las ve Acrobat), se
  deshace con `Ctrl+Z` y se guarda con `Ctrl+S`. Con el botón derecho sobre
  lo elegido: resaltar, subrayar, comentar, tachar y leer en voz alta.
- **Panel de comentarios** (barra lateral del PDF, «Notas»): todas las
  anotaciones por página, con quién y cuándo; se va a ellas, se cambia el
  comentario o se quitan. Tu nombre se pone en «Herramientas → Tu nombre en
  los comentarios».
- **Ordenar las páginas** en las miniaturas: girar, borrar, insertar una en
  blanco o las de otros PDF (juntar), guardar las elegidas en otro PDF y
  partirlo en un PDF por página; `Ctrl+clic` y `Mayús+clic` eligen varias y
  se arrastran para cambiarlas de sitio.
- **Firmar con certificado** (PAdES, como Autofirma): con un `.p12`/`.pfx` o
  una tarjeta (DNIe, con OpenSC), visible en el recuadro que se elija y con la
  imagen de tu firma si quieres. Se guarda aparte («-firmado») y Acrobat y
  `pdfsig` la dan por buena.
- **Panel de firmas**: quién firmó, cuándo, por qué y si la firma vale o el
  PDF ha cambiado después.
- **Tachar de verdad**: lo que hay debajo (letras, imágenes, anotaciones) se
  borra del PDF, no solo se tapa.
- **Editar texto**: se pulsa en una línea (o se arrastra un recuadro), se
  escribe lo nuevo y lo de antes desaparece del PDF.
- **Marca de agua, encabezado, pie, números de página y Bates**, en las
  páginas que se diga; **insertar imágenes** que se mueven y agrandan.
- **Reconocer texto (OCR)** de los escaneos con tesseract: queda una capa de
  texto invisible para buscar, elegir y copiar.
- **Proteger con contraseña** (AES de 256 bits) y permisos (imprimir, copiar,
  cambiar, comentar), o quitar la protección; los PDF con contraseña la piden
  al abrirlos.
- **Formularios con cálculos**: los totales, sumas, porcentajes y formatos de
  número de Acrobat se calculan al escribir; los datos se exportan e importan
  en XFDF y FDF.
- **Comparar con otro PDF** (el texto, en el comparador), **comprobar la
  accesibilidad** (etiquetas, idioma, título, texto alternativo…), **medir**
  distancias con escala y **leer en voz alta** (espeak-ng o
  speech-dispatcher; en Windows y macOS, la voz del sistema).

## 0.8.1 · 13 de diciembre de 2026

### Novedades
- **Moverse por partes de una palabra**: `Ctrl+Alt+←` / `→` para en cada
  parte de `parseHttpResponse` o de `mi_variable_larga` (con `Shift`,
  eligiendo).
- **Ampliar y reducir la selección** (`Shift+Alt+→` / `←`): la palabra, lo de
  dentro de las comillas, las comillas, lo de dentro de los paréntesis, los
  paréntesis, la línea, el párrafo y todo; reducir vuelve paso a paso.
- **Caracteres invisibles o que engañan**, en un recuadro: espacios de
  anchura cero, controles de dirección (el truco «Trojan Source», en rojo),
  espacios duros y letras cirílicas o griegas que parecen latinas en mitad de
  un nombre. Al pasar el ratón dice cuál es (`U+202E`…). Se quita en Ajustes →
  Editor.
- **Desplazarse con el botón del medio**: un clic con la rueda y el texto
  corre hacia donde se lleve el ratón, más deprisa cuanto más lejos; otro
  clic o una tecla lo para.
- **Candado en la vista partida**: los dos ficheros se desplazan a la vez.
- **Procesos de Cid** (menú de Cid): todo lo que ha lanzado Cid (terminales,
  tareas, servidores de lenguaje, Claude…) en árbol, con su procesador y su
  memoria; «Parar» le pide que acabe y, si no, «Matar».
- **Los resultados de Buscar en el proyecto, en una pestaña**: todo junto y
  marcado, para leerlo o buscar dentro; doble clic en una línea lleva a ella.
- **Línea de tiempo de un fichero** (menú de Cid): las copias del historial
  local y los commits de git que lo tocan, juntos y por fecha; de un commit se
  puede comparar con lo de ahora, verlo o volver a él.
- **«N referencias»** al final de la línea de cada función (lo cuenta el
  servidor de lenguaje).
- **Jerarquía de llamadas**: «Quién llama a esto» (`Shift+Alt+H`) y «A qué
  llama esto», en el menú del botón derecho.
- **Adivina el lenguaje al pegar** en un documento nuevo sin nombre: pegar
  Python lo colorea como Python.
- **Disposiciones con nombre** (menú de Cid → Disposiciones): guardar qué
  paneles se ven y de qué tamaño (barra lateral y su apartado, terminal,
  Claude, vista partida) y volver a ellas con un clic.
- **Fusionar a tres bandas**: «Fusionar…» en un conflicto de git abre lo mío,
  la base y lo suyo lado a lado; se elige qué queda en cada conflicto (lo
  mío, lo suyo, los dos, la base) y se aplica al fichero de una vez.
- **Pruebas de rendimiento**: escribir en mitad de un fichero de 50.000
  líneas y desplazarse por él tienen un tiempo máximo por fotograma
  (`cargo test --release perfgate -- --ignored`).
- **Una guía de uso de todo el programa, con capturas, como portada del
  repositorio** (el README): de los primeros pasos a Claude, pasando por git,
  depurar, SSH, notas y ajustes. La lista detallada de funciones, los ajustes
  y el mapa del código pasan a `docs/funciones.md`.

### Arreglos
- **La cabecera fija funciona como la de VS Code**: enseña todos los bloques
  donde estás, de fuera a dentro (el `impl` o la clase, la función y los de
  dentro), y cada fila lleva el bloque de la línea que queda debajo de ella.
  Así un bloque sale en cuanto su cabecera sube y se va justo cuando sube su
  llave de cierre: ya no se pierde la función ni el `impl`, ni va y viene de
  tamaño al bajar. En un `} else {` se ve él solo, como en VS Code. Como
  mucho ocupa un tercio de lo que se ve; si no cabe, se quita primero lo de
  fuera de la función. Tampoco se confunde con una cadena o un comentario
  de varias líneas sin sangría.
- **Cid ya no se cae al cerrarlo** (por ejemplo con Super+W en Hyprland): el
  hilo que lee el pellizco del touchpad soltaba sus objetos de Wayland cuando
  la conexión ya estaba cerrada.
- **Abrir rápido (`Ctrl+P`) encuentra todos los ficheros del proyecto**: antes
  solo salían los de código, no el `README`, el `Makefile`, un `.csv`…; y lo
  creado fuera de Cid sale tras pulsar la flecha de recargar del explorador.
- **El menú del botón derecho ya no se sale de la ventana** cuando es más
  alto que ella: se pega arriba y lo que sobra baja con la rueda. Las
  sugerencias de ortografía son como mucho seis, y en texto plano no salen
  las órdenes de código (ir a la definición, renombrar…), que ahí no hacen
  nada.
- **Un `.h` se abre como C**, no como Objective-C.
- **Las rutas de la carpeta personal salen con `~`** en lo que hace Claude
  («Read ~/proyecto/main.c») y en la orden de una tarea en «Salida».

## 0.8 · 13 de diciembre de 2026

### Novedades
- **Zoom suave en los PDF**, como en Vista Previa del Mac: el pellizco y
  `Ctrl+rueda` acercan **hacia donde está el ratón** (lo que hay debajo se
  queda debajo), y los botones y `Ctrl++` / `Ctrl+-` llegan a su tamaño poco
  a poco, sin saltos. El pellizco del touchpad es **continuo** (ya no va a
  saltos) y responde al momento; al soltarlo sigue un poco, frenando. Al
  desplazar con dos dedos, el PDF **sigue deslizándose** tras soltarlos y
  frena poco a poco (un clic lo para), y al pasarse del principio o del
  final, o del zoom mínimo o máximo, **cede como una goma y vuelve**. Mientras cambia se ve la página estirada y, al quedarse
  quieta, se vuelve a dibujar nítida. Si la página no cabe a lo ancho, se
  mueve también de lado (arrastrando, con el touchpad o con su barra).
- **Emojis en color** en la vista previa de Markdown (y en el resto de Cid),
  con la tipografía de emojis del sistema (Noto Color Emoji, Twemoji…).
- **La última instrucción a Claude, fija arriba** mientras se lee la
  respuesta, como en el complemento de VS Code: si es larga, recortada con
  «Mostrar más», que la abre un momento. Se quita o se cambia cuántas líneas
  se ven en Ajustes → Modelos de IA.
- **Inercia al desplazar con dos dedos en todo Cid** (el editor, las vistas
  previas, el explorador, las notas, el panel de Claude…): al levantar los
  dedos del touchpad sigue deslizándose y frena poco a poco, como en el Mac.
  Un clic, una tecla o volver a tocar el touchpad la paran.
- **Atajos de teclado en dos columnas** en Ajustes; el «De fábrica» de cada
  uno es ahora un botón pequeño, y si dos comparten atajo se marca.
- En el panel de Claude, el modo dice **«Permisos: …»** y el menú de
  exportar la conversación y revisar sus cambios lleva su icono.
- El botón **Edición** de la barra de arriba sale solo con ficheros que se
  editan como texto (no en PDF, imágenes, notas…).
- **Ajustes del editor por apartados**: Escritura, Ficheros y guardado, y Git
  y herramientas, en una columna a la izquierda como los de Apariencia.
- **Cid se abre en la carpeta de la última vez**, salvo si se lanza desde la
  terminal: entonces, en la carpeta donde se esté.
- **Barra de progreso en la barra de abajo** para lo que tarda (exportar un
  PDF a otro formato, hacer un PDF, imprimir): qué se está haciendo y por
  dónde va (con su %, o moviéndose de lado a lado si no se sabe). Al acabar
  lo dice en verde, un rato más que los demás avisos, y con un **aviso del
  escritorio** si Cid no está delante o ha tardado más de 10 s (el mismo
  ajuste que el de las tareas largas).
- **Exportar un PDF a otros formatos** (como en ilovepdf, pero sin subirlo a
  ninguna web): en las pestañas de PDF, el botón **«Exportar»** de la barra
  de arriba lo pasa a **Word** (`.docx`, con el diseño de la página o solo
  el texto, corrido en párrafos y títulos), **OpenDocument** (`.odt`),
  **PowerPoint** (`.pptx`, una diapositiva por página), **texto**, **página
  web** o **imágenes** PNG o JPG (una por página). Lo que conserva el diseño
  lo hace LibreOffice, si está instalado; lo demás, Cid solo. El documento
  exportado se abre en una pestaña, y lo rellenado y firmado en el PDF va
  también aunque no se haya guardado.
- **El panel de Claude, con ideas de Claude Code**:
  - **Órdenes con «/»**: al escribir `/` sale un menú con las de Cid
    (`/clear`, `/compact`, `/context`, `/model`, `/effort`, `/plan`, `/btw`,
    `/export`, `/diff`) y las del proyecto y sus habilidades, que dice la
    propia CLI; se criba escribiendo y se elige con ↑/↓ y Enter o Tab.
  - **Ficheros con «@»**: `@` busca entre los ficheros del proyecto (búsqueda
    difusa); el elegido queda en el texto y adjunto al mensaje.
  - **Lo escrito antes, con ↑/↓** en la caja vacía (también lo escrito en
    Claude Code en esa carpeta).
  - **«!orden»** lanza una orden en la carpeta del proyecto: su salida se ve
    en la conversación y va con el próximo mensaje.
  - **La lista de tareas de Claude**, fija encima de la caja, con lo hecho,
    lo que está haciendo y lo que falta (se pliega pulsando su título).
  - **Qué está haciendo y cuánto lleva** («Bash cargo test… · 12 s»), y el
    **contexto usado** (en %, con aviso cuando queda poco para que resuma).
  - **El razonamiento a la vista**: plegado bajo «Razonamiento», se abre
    pulsándolo.
  - **Modo y esfuerzo debajo de la caja**: Preguntar, Editar solo, Plan o
    Todo (también con **Shift+Tab**; a Claude se le dice en marcha, sin
    volver a lanzarlo) y cuánto piensa (de bajo a máximo).
  - **Esc para a Claude** con el teclado en la caja.
  - **Exportar la conversación** a Markdown (en una pestaña) o guardarla
    como nota, y **revisar todos los cambios de la conversación juntos** en
    una sola comparación (menú «···» y el de ficheros cambiados).
- **Lector de PDF completo**: un botón nuevo en la barra lateral de Cid,
  «Páginas y marcadores del PDF», con el **índice** (los marcadores del PDF,
  plegables, con la sección por la que se va) y las **miniaturas** de las
  páginas. En la barra de abajo, junto a «PDF»: volver, página anterior y
  siguiente, la **página actual / total** (se escribe el número para ir, o
  Ctrl+G) y **buscar** en todo el PDF (Ctrl+F, sin distinguir mayúsculas ni
  tildes, con todo lo encontrado resaltado y F3 / Mayús+F3).
- **Enlaces dentro del PDF**: los que llevan a otra parte del documento
  (también los de los marcadores y los destinos con nombre) y los de
  internet, que se abren en el navegador. Después de seguir uno, «Volver»
  (o Alt+←) lleva a donde se estaba.
- **Rellenar formularios PDF** (los de la Administración y cualquier otro):
  campos de texto (también los de una letra por casilla, como el NIF),
  casillas, opciones y listas, con Tab para pasar de uno a otro. Se guarda
  en el propio PDF (Ctrl+S o «Guardar»), también en los protegidos, y se ve
  igual en Acrobat y en los demás lectores.
- **Firmar PDF con una imagen**: «Firmar», en la barra de arriba
  cuando la pestaña es un PDF (o pulsar en el hueco de firma
  del formulario) pone tu firma, una imagen PNG o JPG; se coloca con un
  clic, se mueve arrastrándola y se cambia de tamaño por la esquina. Si es
  una foto o un escaneo, el fondo blanco se vuelve transparente. Cid
  recuerda la imagen para la próxima vez. Sin Adobe Acrobat.
- **Imprimir, con vista de las hojas**: un botón con la impresora junto a
  guardar abre una ventana con la impresora (o «Guardar como PDF»), copias,
  páginas, papel (A4, A3, A5, Carta, Legal), orientación, doble cara, color
  o blanco y negro y el tema de impresión, y a la derecha las hojas tal
  como saldrán. Vale para los PDF (con lo rellenado y las firmas), los Word,
  el código (con los números de línea y las líneas largas ajustadas) y todo
  lo que tiene vista previa (Markdown, HTML, notas, CSV, hojas de cálculo),
  que se imprime como en ella y, por defecto, con el tema White (fondo
  blanco, para ahorrar tinta).
- **Exportar a PDF** con la misma ventana (papel, orientación, tema y
  páginas): un PDF con el texto, que se puede buscar y copiar.

### Cambios

- **Guardar** lleva una flecha con «Guardar», «Guardar como…» y «Guardar
  todo»; ya no están en el menú Cid.
- **Partir** (la vista partida) y **Ajustar** pasan a la barra de abajo,
  junto a la pantalla completa.
- **Ajustes → Apariencia** va en secciones, con una columna a la izquierda
  como en los ajustes de GNOME: Tema y colores, Texto e idioma, Ventana y
  barras, y Editor.
- **El orden de los botones** de la barra de arriba y de la de abajo se
  cambia arrastrándolos (Ajustes → Apariencia → Ventana y barras), con
  «Por defecto» para volver al de siempre.
- **Acerca de**: «Cid, un editor de texto IDE completo, ligero y libre», la
  licencia GPL v3, el aviso de que no tiene ningún tipo de garantía y los
  enlaces al código fuente y al texto de la licencia.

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
