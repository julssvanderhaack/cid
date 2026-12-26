# Cid · Plan de estabilización y rendimiento hasta la versión 1.0

**Actualizado el 26 de diciembre de 2026** · Versión de partida **0.9.5**

El objetivo es proteger el trabajo del usuario, mantener la interfaz fluida y facilitar el mantenimiento de Cid. Las versiones son hitos propuestos. Las casillas marcadas indican trabajo realizado en el código local. La publicación se comprueba por separado.

| Hito | Prioridad | Objetivo | Estado |
| --- | --- | --- | --- |
| [0.9.6](#096-guardado-y-recuperación) | Crítica | Guardado y recuperación | Implementación inicial terminada, validación pendiente |
| [0.9.7](#097-rendimiento-al-guardar) | Alta | Índice incremental y formateo asíncrono | Implementado en local |
| [0.9.8](#098-archivos-grandes) | Alta | Memoria y archivos grandes | Implementado |
| 0.9.9 | Alta | Dirigir al agente: comprobar, resumir y deshacer ([cambios](CHANGELOG.md)) | Implementado |
| [0.9.10](#0910-mantenimiento-y-diagnóstico) | Media | Arquitectura, diagnóstico y pruebas | Implementado en local, CI por ejecutar |
| [1.0](#10-validación-y-publicación) | Alta | Validación en Linux y Windows | Pendiente |

## 0.9.6 Guardado y recuperación

### Implementado

- [x] Mantener abierta una nota si falla el guardado y permitir descartarla de forma explícita.
- [x] Incluir los cambios pendientes de notas, PDF y archivos remotos en las decisiones de cierre y sesión.
- [x] En «Guardar como», actualizar la ruta y el nombre tras escribir con éxito. Desvincular la copia local del destino SSH original.
- [x] Conservar la codificación original si falla la conversión a UTF-8 durante la escritura.
- [x] Ordenar las subidas SSH por destino entre ventanas y esperar la confirmación de la última versión al guardar y cerrar una pestaña.
- [x] Reservar temporales exclusivos para PDF y comprobar que se respetan los archivos vecinos.
- [x] Corregir el índice de ajustes y la referencia al nuevo icono PNG en el empaquetado de Linux.

**Verificación local** · Compilación comprobada con `cargo check --locked`. La ejecución de `CARGO_PROFILE_TEST_OPT_LEVEL=0 cargo test --locked` terminó con 222 pruebas superadas, 0 fallidas y 7 ignoradas. Se probó el instalador de Linux en un directorio temporal con un ejecutable existente. Las pruebas de SSH usaron respuestas simuladas.

### Pendiente de validar o implementar

- [ ] Probar disco lleno, pérdida de permisos y cierre inesperado durante el guardado. Comprobar el contenido recuperado al reiniciar.
- [ ] Añadir recuperación de borradores de notas y comprobar que una copia antigua nunca sustituya automáticamente una edición más reciente.
- [ ] Probar dos ventanas sobre el mismo archivo y cambios externos durante la edición. Permitir comparar las versiones antes de sobrescribir.
- [ ] Validar con un servidor SSH de pruebas dos guardados rápidos, desconexión, reconexión y cierre con una subida pendiente.
- [ ] Incorporar reintentos controlados y una indicación persistente del estado de sincronización. Evitar que un reintento antiguo sustituya una versión nueva.
- [ ] Comprobar la instalación desde los paquetes generados por CI para Linux y Windows.

**Criterio de cierre** · Ante cada fallo probado, el usuario conserva una versión recuperable o puede seguir editando. Ninguna subida fallida aparece como sincronizada. Los paquetes se instalan y muestran el nuevo icono.

Archivos principales: [app.rs](src/app.rs), [doc.rs](src/doc.rs), [notes.rs](src/notes.rs), [remote.rs](src/remote.rs), [pdfview.rs](src/pdfview.rs) y [session.rs](src/session.rs).

## 0.9.7 Rendimiento al guardar

**Resultados** · [Mediciones y procedimiento reproducible](docs/rendimiento-0.9.7.md). El índice mantiene los datos en memoria. Se aplaza la caché en disco hasta disponer de pruebas de apertura en proyectos reales con varios lenguajes.

**Verificación en Linux** · `cargo check --locked` completado y 230 pruebas superadas, 0 fallidas y 8 ignoradas con `CARGO_PROFILE_TEST_OPT_LEVEL=0 cargo test --locked`. La prueba de rendimiento, incluida entre las ignoradas por defecto, se ejecutó por separado. Se comprobaron la edición durante una espera de cinco segundos, la cancelación con Esc, los cambios externos de destino, la escritura previa a una tarea y el cierre tras guardar todo.

### 1. Medir antes de cambiar

- [x] Preparar proyectos reproducibles de 100, 1.000 y 10.000 archivos. Registrar equipo, sistema, versión y perfil de compilación.
- [x] Medir el tiempo desde «Guardar» hasta la escritura, el número de archivos analizados, el tiempo de actualización de símbolos y la pausa máxima de la interfaz.
- [x] Repetir las mediciones con el formateo activado y desactivado. Separar la primera apertura de los guardados posteriores.

### 2. Actualizar el índice por archivo

- [x] Conservar los símbolos por ruta y actualizar únicamente el archivo modificado al guardar.
- [x] Tratar altas, eliminaciones y renombrados. Actualizar también la lista de «Abrir rápido».
- [x] Agrupar guardados consecutivos y descartar resultados de una carpeta o revisión anterior.
- [x] Mantener la reconstrucción completa para cambios de proyecto, reglas de exclusión o recuperación de inconsistencias.
- [x] Evaluar una caché persistente según las mediciones de apertura.

**Prueba de aceptación** · Guardar un único archivo conocido analiza solo ese archivo. Tras una secuencia de altas, cambios, renombrados y borrados, los símbolos y las rutas coinciden con los de una reconstrucción completa.

### 3. Ejecutar el formateador en segundo plano

- [x] Enviar al trabajador el identificador de documento, la versión del búfer, el destino y el texto. Mantener la comprobación de confianza del proyecto.
- [x] Aplicar el resultado solo si el documento, su versión y su destino siguen vigentes. Conservar cursor, desplazamiento y deshacer.
- [x] Mantener el límite de tiempo y permitir cancelar. Mostrar el error si falla el formato y dejar claro si se guardó el texto.
- [x] Coordinar «Guardar todo», «Guardar como» y «Guardar y cerrar» con operaciones pendientes.

**Prueba de aceptación** · Con un formateador simulado que tarda cinco segundos, se puede escribir y cambiar de pestaña. Una edición posterior sobrevive al resultado tardío. El cierre espera a que se confirme la escritura o pide una decisión al usuario.

Archivos principales: [index.rs](src/index.rs), [code.rs](src/code.rs), [tasks.rs](src/tasks.rs) y [app.rs](src/app.rs).

## 0.9.8 Archivos grandes

**Resultados** · [Comparación de tiempos y memoria con la línea base](docs/rendimiento-0.9.8.md). El historial local sigue con copias completas de archivos de hasta 4 MB. Las diferencias ahorrarían en torno al 90 % del espacio, pero el máximo actual (unos 200 MB por archivo) no justifica todavía complicar la recuperación.

- [x] Medir apertura, búsqueda, edición, guardado y consumo máximo de memoria con documentos de 1, 10, 100 y 500 MB. Incluir líneas largas y texto multilingüe.
- [x] Identificar dónde se materializan copias completas del búfer. Priorizar las operaciones con mayor coste medido.
- [x] Escribir y convertir por bloques cuando sea viable, conservando el reemplazo atómico, la codificación, la marca BOM y los finales de línea.
- [x] Medir el coste del historial local y evaluar diferencias entre versiones con puntos de recuperación completos.
- [x] Definir umbrales medidos para limitar las funciones costosas en archivos grandes e indicar al usuario qué se ha limitado.

**Pendiente para más adelante** · Abrir, buscar y guardar siguen en el hilo de la interfaz: con 500 MB la detienen unos segundos. Al guardar sobre un archivo con enlaces duros o de otro dueño, el contenido anterior se guarda entero en memoria para poder reponerlo.

**Criterio de cierre** · Publicar la comparación de tiempos y memoria frente a la línea base. Comprobar que abrir y guardar sin editar conserva los bytes en los casos compatibles, con formato y recorte de espacios desactivados.

## 0.9.10 Mantenimiento y diagnóstico

- [x] Separar el despacho de acciones de [app.rs](src/app.rs) por áreas, empezando por archivos y ciclo de vida de ventanas.
- [x] Compartir el manejo de cancelación, versiones, errores y repintado entre trabajos en segundo plano.
- [x] Introducir errores tipados en guardado y sincronización. Traducir los mensajes al mostrarlos.
- [x] Ofrecer un registro de diagnóstico que excluya contenido de documentos y credenciales, con revisión previa a la exportación.
- [x] Añadir pruebas de edición aleatoria, deshacer y rehacer, posiciones de cursor, codificaciones y recuperación.
- [x] Incorporar gradualmente formato, Clippy y variantes de características a [CI](.github/workflows/ci.yml).

**Resultados** · Cada acción se declara con su área en [action.rs](src/app/action.rs) y se hace en el fichero de esa área, en `src/app/`. Los trabajos en segundo plano pasan por [job.rs](src/job.rs), los fallos de guardado y subida por [fault.rs](src/fault.rs) y el informe por [diag.rs](src/diag.rs). Las pruebas al azar están en [fuzz.rs](src/fuzz.rs), con semillas fijas (`CID_FUZZ=N` prueba más). [revisar.sh](pruebas/revisar.sh) mira en local lo mismo que la CI. Quedan 71 ficheros antiguos sin formato en [una lista](pruebas/sin-formato.txt) que solo puede menguar.

**Verificación en Linux** · Pasan 409 pruebas y ninguna falla. Hay 15 ignoradas: miden tiempos, piden una cuenta de IA o una ventana, o se lanzan a mano. `pruebas/revisar.sh` pasa entero: formato, Clippy sin avisos y cada combinación de características. Quedan 71 ficheros por pasar al formato, en [sin-formato.txt](pruebas/sin-formato.txt).

**Pendiente de validar** · Ejecutar la CI nueva en GitHub, probar los fallos de subida contra un servidor SSH real (las pruebas usan respuestas simuladas) y repetirlo todo en Windows.

**Criterio de cierre** · Cada extracción conserva las pruebas de comportamiento. Los fallos de guardado y sincronización indican qué operación falló, qué datos se conservaron y cómo recuperarlos.

## 1.0 Validación y publicación

- [ ] Ejecutar las pruebas en Linux y Windows. Revisar individualmente las pruebas ignoradas y documentar sus requisitos.
- [ ] Verificar instalación limpia, actualización desde la versión anterior, apertura de sesiones existentes y desinstalación.
- [ ] Probar edición de texto, notas, PDF, SSH, varias ventanas y recuperación tras cierre inesperado.
- [ ] Comparar los resultados de rendimiento con la línea base y documentar las regresiones pendientes.
- [ ] Sincronizar versión, fecha, [historial de cambios](CHANGELOG.md), [documentación](README.md) y paquetes.

**Criterio de publicación** · Las pruebas obligatorias pasan en ambos sistemas, los paquetes se han probado y no quedan incidencias conocidas de pérdida de datos sin resolver.

## Seguimiento

Registrar cada medición con el mismo conjunto de archivos y perfil de compilación para poder comparar los resultados.

| Fecha y revisión | Sistema y equipo | Escenario | Medida inicial | Medida final | Observaciones |
| --- | --- | --- | --- | --- | --- |
| 21/12/2026 · 0.9.7 local | Linux · i5-5287U | Guardar un archivo entre 10.000 | 10.000 archivos analizados | 1 archivo analizado | [Tiempos de guardado y actualización](docs/rendimiento-0.9.7.md) |
| 22/12/2026 · 0.9.8 | Linux · i5-5287U | Abrir 500 MB, memoria máxima | 1.610 MB | 611 MB | [Archivos grandes](docs/rendimiento-0.9.8.md) |

Las propuestas adicionales de mantenimiento y funciones se conservan en [FUTUROS_CAMBIOS.md](FUTUROS_CAMBIOS.md).
