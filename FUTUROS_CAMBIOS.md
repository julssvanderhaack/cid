# Futuros cambios técnicos

Apuntes de mantenimiento para abordar cuando aporten valor; no son cambios
necesarios para la siguiente versión.

> Hecho en la 0.9.10 (ver [PLAN_CID.md](PLAN_CID.md)): separar `Action`,
> unificar los trabajos en segundo plano, el formato, Clippy y las variantes en
> CI, los errores tipados al guardar y al subir, y las pruebas al azar del
> editor. Queda fijar la versión mínima de Rust y llevar los errores tipados al
> resto.

## Prioridad alta

- Separar `Action` y el despacho de `App` por dominios (ficheros, editor,
  PDF, agentes, git…). `Action` ya reúne más de doscientas órdenes y
  `app.rs` concentra mucho estado y coordinación.
- Unificar los trabajos en segundo plano. Hay muchos `thread::spawn` y
  canales con patrones parecidos: un tipo común de trabajo con cancelación,
  generación, resultado y repintado reduciría código repetido y carreras.
- Añadir a CI `cargo fmt --check`, Clippy y variantes de features
  (`--no-default-features` y `--all-features`). Fijar también la versión
  mínima de Rust.

## Prioridad media

- Usar errores tipados dentro de cada dominio y convertirlos a texto solo al
  mostrarlos. Ahora muchas APIs devuelven `Result<_, String>`, lo que pierde
  contexto útil para registrar, recuperar y probar errores.
- Dejar Clippy sin avisos de forma gradual: primero la API obsoleta de
  `lopdf`, comparaciones límite y sugerencias automáticas; después activar
  los avisos como error en CI.
- Reforzar las pruebas de propiedades del editor: tras secuencias aleatorias,
  cursor y selecciones válidos; `undo`/`redo` coherentes; y guardar/recargar
  idempotente.

## Prioridad baja

- Aislar los bloques `unsafe` de integración con el sistema en módulos muy
  pequeños y documentar el invariante de seguridad de cada uno.
- Mantener sincronizados los metadatos de versión: `Cargo.toml` y el
  changelog están en 0.9.3, mientras que la constante de fecha de lanzamiento
  de `app.rs` aún menciona la 0.6.

No hace falta migrar a Tokio: el modelo actual de hilos y canales encaja con
egui. Antes compensa estandarizar el ciclo de vida de esos trabajos.

## Funciones futuras

Estas propuestas aprovechan lo que Cid ya tiene; la prioridad busca combinar
impacto en el uso diario y coste razonable.

### Prioridad alta

- **Reemplazar en el proyecto con vista previa.** Elegir qué coincidencias y
  ficheros cambian antes de aplicarlo y deshacer toda la operación de una vez.
  La búsqueda actual, que respeta `.gitignore` y admite expresiones regulares,
  es una buena base.
- **Git por bloques.** Preparar, descartar o restaurar un *hunk* o una
  selección desde las marcas del margen y el comparador; redactar el mensaje
  de commit a partir de lo que quedó preparado.
- **Cambios de IA como propuesta transaccional.** Agrupar los cambios de cada
  petición, revisar y aceptar/rechazar por fichero o bloque, y guardar un
  punto de restauración con nombre. Parte de la base ya está: el diff del
  agente y «Deshacer desde aquí».

### Prioridad media

- **Símbolos de todo el proyecto (`Ctrl+T`).** Una paleta de funciones, tipos,
  métodos y ficheros de todas las raíces, alimentada por LSP y por el índice
  propio cuando no haya servidor de lenguaje.
- **Desarrollo remoto completo por SSH.** Ejecutar LSP, tareas, pruebas y
  depurador en la máquina remota, mostrando diagnósticos igual que en local.
  Cid ya permite explorar, editar, guardar y abrir una terminal remota.
- **Espacios de trabajo con varias raíces.** Reunir varios repositorios en una
  misma ventana, con explorador, búsqueda, git y tareas por raíz; útil para
  frontend y backend, monorepos y dependencias locales.
- **Buscar en el historial unificado.** Buscar texto entre las copias del
  historial local y las versiones de Git para responder «cuándo apareció o
  desapareció esto».

### Prioridad baja

- **PDF por lotes.** Una cola con previsualización y registro para aplicar OCR,
  marca de agua, numeración, protección, extracción o exportación a varios
  PDF de una vez.
