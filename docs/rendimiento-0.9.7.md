# Rendimiento del guardado en Cid · 0.9.7

Medición local del 21 de diciembre de 2026 sobre la copia de trabajo de Cid 0.9.5, con las correcciones de guardado de la fase 0.9.6. El punto de partida del repositorio era `7d4d561`. La revisión inicial y la final incluyen cambios locales.

## Cómo repetir la medición

En Linux con Rust y `rustfmt` en el PATH, ejecutar desde la raíz del proyecto.

```bash
CARGO_PROFILE_TEST_OPT_LEVEL=0 cargo test --locked medir_guardado -- --ignored --nocapture
```

La [prueba de rendimiento](../src/code.rs) genera proyectos temporales con una función Rust por archivo, 100 archivos por directorio y una edición del primer archivo en cada repetición. Usamos el perfil de pruebas sin optimización para Cid, con historial local y recorte de espacios desactivados, en una carpeta de confianza. Equipo con Intel Core i5-5287U, 7,6 GiB de RAM, Linux 7.3.8-4-omarchy, Rust 1.100.1 y rustfmt 1.11.0.

## Apertura inicial

Una apertura por tamaño y pasada, desde la creación de la ventana de prueba hasta disponer del índice. Las cifras incluyen la preparación del editor. No se vació la caché del sistema operativo.

La primera pasada con los cambios se realizó al conectar el índice y el formateador. La final, tras completar la coordinación de tareas y cierres, coincidió con otras compilaciones en la máquina. Las diferencias entre pasadas combinan efectos del código y de la carga del equipo.

| Archivos | Antes (ms) | Primera pasada (ms) | Final con carga (ms) |
| ---: | ---: | ---: | ---: |
| 100 | 23,20 | 25,21 | 87,48 |
| 1.000 | 22,25 | 31,89 | 87,23 |
| 10.000 | 127,80 | 158,63 | 1.402,65 |

## Guardados posteriores

Los tiempos siguen el orden **antes → primera pasada → final con carga**. En las dos pasadas con cambios, el contador registró un único archivo analizado por guardado. Los tiempos se expresan en milisegundos. La escritura y la disponibilidad de los símbolos son medianas de tres repeticiones desde la orden de guardar. La última columna recoge el mayor tiempo observado en una llamada de la interfaz durante las tres repeticiones.

| Archivos | Formato | Analizados por guardado | Escritura | Símbolos visibles | Pausa máxima |
| ---: | :--- | ---: | ---: | ---: | ---: |
| 100 | Sin formato | 100 → 1 | 0,13 → 0,11 → 1,24 | 5,57 → 4,54 → 7,16 | 0,14 → 0,11 → 5,21 |
| 100 | rustfmt | 100 → 1 | 20,79 → 16,53 → 47,53 | 26,21 → 20,94 → 51,90 | 102,52 → 0,66 → 1,76 |
| 1.000 | Sin formato | 1.000 → 1 | 0,12 → 0,12 → 0,26 | 15,21 → 5,64 → 10,00 | 0,42 → 0,12 → 1,71 |
| 1.000 | rustfmt | 1.000 → 1 | 20,81 → 16,55 → 103,95 | 35,99 → 22,15 → 117,89 | 20,80 → 0,18 → 3,81 |
| 10.000 | Sin formato | 10.000 → 1 | 0,17 → 0,13 → 0,25 | 114,21 → 12,12 → 32,87 | 1,81 → 1,13 → 4,90 |
| 10.000 | rustfmt | 10.000 → 1 | 20,82 → 16,77 → 59,68 | 137,17 → 30,86 → 83,80 | 21,01 → 3,69 → 7,80 |

La escritura se detecta cuando el documento deja de estar pendiente y se verifica leyendo el archivo. La prueba consulta el índice y el formateador cada milisegundo. Mide las llamadas que atienden el guardado y reciben los resultados, sin dibujar una ventana ni medir los fotogramas del escritorio. Los máximos incluyen el arranque en frío de rustfmt y pueden variar con la carga del equipo.

## Decisión sobre la caché

La fase 0.9.7 conserva en memoria los símbolos por ruta y las expresiones regulares compiladas. Se aplaza la caché persistente. El ensayo de apertura con archivos pequeños aún no permite estimar su beneficio en repositorios reales con varios lenguajes y almacenamiento lento. Antes de incorporarla, conviene repetir las aperturas en esos proyectos y comparar el tiempo de validar la caché con el de reconstruir el índice.

El índice aún prepara una vista ordenada de todos los símbolos en segundo plano. El coste de esa ordenación crece con el número de símbolos. Si cambia un archivo externo que Cid no tiene abierto, se puede actualizar el explorador para forzar una reconstrucción.
