# Archivos grandes en Cid · 0.9.8

Medición local del 22 de diciembre de 2026. La línea base es Cid 0.9.7 (`a33d3f9`) con el límite de 64 MB levantado solo para poder medir.

## Cómo repetir la medición

```bash
pruebas/grandes.sh                      # todos los casos
pruebas/grandes.sh codigo:500 una:10    # algunos
```

Cada caso se ejecuta en un proceso propio, compilado con optimización y sin LTO, con un tope de 6 GB de memoria y 60 segundos. La [prueba](../src/grandes.rs) abre el archivo, lo guarda sin tocarlo, busca un texto que no está, dibuja el editor sin ventana y escribe hasta 100 teclas en medio. Los archivos quedan en `target/medidas` (algo más de 1 GB). La memoria máxima se lee de Linux en cada paso. Equipo con Intel Core i5-5287U, 7,6 GiB de RAM y btrfs.

## Resultados

Antes → después. Tiempos en milisegundos y memoria del proceso en MB (unos 40 son del propio programa).

| Archivo | MB | Abrir | Memoria al abrir | Guardar | Buscar | Primer dibujo | Memoria al dibujar | Tecla (mediana) |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Código | 1 | 5,9 → 8,7 | 42 → 40 | 14 → 12 | 18 → 4,1 | 66 → 72 | 55 → 55 | 8,7 → 9,0 |
| Varios alfabetos, CRLF | 1 | 5,8 → 7,3 | 43 → 41 | 14 → 13 | 16 → 9,7 | 14 → 15 | 47 → 47 | 0,90 → 0,97 |
| Windows-1252 | 1 | 8,3 → 11 | 42 → 42 | 17 → 23 | 16 → 6,1 | 8,3 → 14 | 47 → 47 | 0,82 → 0,90 |
| Una sola línea | 1 | 3,3 → 5,5 | 42 → 41 | 12 → 12 | 17 → 4,1 | 572 → 13 | 266 → 46 | 548 → 0,23 |
| Código | 10 | 32 → 53 | 70 → 51 | 31 → 21 | 191 → 39 | 64 → 11 | 66 → 57 | 8,7 → 0,68 |
| Varios alfabetos, CRLF | 10 | 55 → 60 | 78 → 52 | 38 → 30 | 162 → 92 | 13 → 15 | 74 → 57 | 0,93 → 1,2 |
| Windows-1252 | 10 | 83 → 103 | 69 → 52 | 73 → 88 | 155 → 37 | 8,4 → 9,9 | 57 → 57 | 0,83 → 0,97 |
| Líneas de 1 MB | 10 | 30 → 43 | 70 → 51 | 33 → 25 | 147 → 53 | 5511 → 14 | 1875 → 57 | 569 → 0,27 |
| Una sola línea | 10 | 34 → 45 | 70 → 51 | 31 → 31 | 163 → 43 | 5703 → 12 | 2245 → 57 | 7900 → 0,45 |
| Código | 100 | 375 → 535 | 353 → 154 | 216 → 208 | 2769 → 797 | 114 → 22 | 168 → 160 | 10 → 2,0 |
| Varios alfabetos, CRLF | 100 | 1005 → 1160 | 436 → 154 | 447 → 528 | 2164 → 3238 | 16 → 68 | 159 → 159 | 1,2 → 3,0 |
| Líneas de 1 MB | 100 | — → 2143 | — → 154 | — → 549 | — → 1062 | — → 53 | — → 160 | — → 1,0 |
| Una sola línea | 100 | — → 724 | — → 154 | — → 277 | — → 2229 | — → 351 | — → 160 | — → 0,83 |
| Código | 500 | 2279 → 5708 | 1610 → 611 | 1496 → 2482 | 8929 → 5225 | 81 → 75 | 625 → 617 | 8,8 → 1,3 |

**Cómo leerlos** · Es una pasada por caso. La base se midió con el equipo casi en reposo. La versión nueva se midió con otras compilaciones en marcha, así que sus tiempos son pesimistas, sobre todo desde 100 MB. En abrir la nueva sale más lenta en la tabla, y no se ha separado cuánto es por la carga. Al alternar las dos versiones dos veces con 100 MB de código, bajo la misma carga, la base dio 2.535 y 670 ms al abrir y la nueva 489 y 648. En buscar, 11.061 y 5.727 frente a 372 y 660. La memoria no depende de la carga.

Con 100 MB en líneas larguísimas no hay medida de la base: con 10 MB ya usaba 4 GB al escribir y tardaba 7,9 segundos por tecla.

**Bytes** · En todos los casos medidos, abrir y guardar sin editar dejó los mismos bytes. Las pruebas automáticas lo comprueban también con BOM, Windows-1252, UTF-16 y saltos LF, CRLF y CR. Dos casos no los conservan, como en versiones anteriores: un archivo con finales de línea mezclados se guarda con el que más hay, y uno UTF-8 con bytes rotos se guarda en UTF-8 correcto (Cid avisa).

## Dónde se copiaba el texto

| Operación | Antes | Ahora |
| :--- | :--- | :--- |
| Abrir | Los bytes, el texto y el texto con otros saltos | Bloques de 1 MB directos al búfer |
| Guardar | El texto, el texto con otros saltos y los bytes | Trozo a trozo al temporal, con el mismo reemplazo atómico |
| Dibujar | La línea entera, por larga que sea | Las filas que se ven |
| Buscar | Cada línea | Nada |
| Copia de la sesión | El texto, en el hilo de la interfaz | Se comparte el búfer y se escribe por trozos |
| Historial local | El texto, aunque después no se guardara | Se mira antes el tamaño |

## Límites de las funciones costosas

Colorear guarda el estado de cada línea. Con 4 MB de código (141.715 líneas) la memoria pasó de 45 a 221 MB, unos 45 MB por cada MB de texto. Un documento cuenta como grande desde **8 MB, 300.000 líneas o una línea de 100.000 caracteres**. Las 300.000 líneas ya eran el tope del ajuste de línea. La barra de abajo muestra entonces «Archivo grande» y la lista de lo que se ha quitado. El tope para abrir es de **512 MB**, lo máximo medido.

## Historial local

Simulación de 50 guardados con dos cambios pequeños en cada uno. La columna de diferencias es una estimación con una copia completa cada diez versiones.

| Archivo | 50 copias completas | Con diferencias | Escribir una copia |
| ---: | ---: | ---: | ---: |
| 100 KB | 5,2 MB | 0,5 MB | 10 ms |
| 1 MB | 53 MB | 5,3 MB | 14 ms |
| 4 MB | 206 MB | 21 MB | 19 ms |

Se mantienen las copias completas. Se escriben en segundo plano, cada versión se recupera sin depender de otra, y el límite de 4 MB por copia acota el espacio.

## Lo que queda

Abrir, buscar y guardar siguen en el hilo de la interfaz: con 500 MB la detienen entre uno y seis segundos.
