# Guía para el agente

Lee esto entero antes de ejecutar nada. Lo que te pida el usuario manda
sobre lo que pone aquí.

## Epste proyecto

<!-- Mantenlo al día cuando cambie. -->

- Qué es: Cid Text Editor, el mismo editor en el que se abre este proyecto:
  código, agente de IA, terminal, git, PDF y notas. En Rust con egui, para
  Linux y Windows. Lo que cambies aquí no llega al Cid del usuario, ni a las
  herramientas que te da, hasta que se instale.
- Compilar y probar: `pruebas/con-tope.sh cargo test`. Pon `con-tope.sh`
  delante de todo lo que compile, también de `./compilar.sh`: Cid pide varios
  GB y, sin tope, puede dejar el equipo sin memoria. Antes de subir algo,
  `pruebas/con-tope.sh pruebas/revisar.sh`, que mira lo mismo que el CI.
- Ejecutar: `run_app` con `hidden`. Arranca el Cid recién compilado, aparte
  del que esté abierto y con ajustes, sesión y notas de prueba (en
  `target/cid-de-prueba`). La orden está en `.cid/proyecto.toml`.

Cuidado:

- Ni `cargo run` ni `pkill cid`: el primero le pasa la carpeta al Cid que ya
  esté abierto, sin probar lo compilado; el segundo cierra el del usuario.
- `debug` no sirve con este programa: gdb pasa de 4 GB y deja de contestar, y
  lo arranca con los ajustes y la sesión de verdad. Mejor una prueba que
  repita el fallo.
- `coverage` compila Cid entero otra vez y sin tope: pregunta antes.

Costumbres:

- La interfaz se escribe en español, con su traducción en `src/i18n.rs`. Lo
  que es de un solo sistema va en `src/sys.rs`.
- Nada de `cargo fmt` a todo: los ficheros de `pruebas/sin-formato.txt` aún
  no siguen el formato. Uno nuevo sí: `rustfmt --edition 2021 <fichero>`.
- Lo que vaya a notar el usuario se apunta en `CHANGELOG.md`, en «Sin
  publicar».

## Trabajar con Cid

El proyecto se abre en el editor Cid. Si tienes sus herramientas
(`cid-editor`), usa las que necesites; si no, haz lo mismo en la terminal.

| Para | Herramienta |
|---|---|
| Ver los errores después de editar | `diagnostics` |
| Entender el código | `symbols`, `definition`, `references` |
| Cambiar un nombre en todo el proyecto | `rename` |
| Pasar las pruebas | `run_tests` |
| Ejecutarlo y leer lo que escribe | `run_app`, y `stop_app` al terminar |
| Contestarle, si es de terminal | `send_input` |
| Ver su ventana | `run_app` y después `screenshot` |
| Usar su ventana | `run_app` con `hidden`, y después `click` y `type_text` |
| Dar por cumplido un objetivo del plan | `check_goals` |

Si vas a cambiar algo que se ve, o lo que escribe el programa, ejecútalo
también antes de tocarlo: al acabar, el usuario ve el antes y el después.

## El plan

Si propones un plan, acábalo con sus objetivos: uno por línea, en el orden
en que se harán y con la prueba que demuestra cada uno. La prueba es su
nombre o, si no la hay con nombre, una orden que compile antes lo que haga
falta:

    - [ ] Suma y resta · prueba: `suma_y_resta`
    - [ ] Lee las cuentas de un fichero · prueba: `make && ./pruebas/leer.sh`

Al aprobarlo queda en `.cid/plan.md`; si no está, guárdalo tú. Las casillas
las marca Cid cuando pasa su prueba: no las marques, y no cambies un
objetivo ni su prueba sin decirlo. Si al empezar quedan objetivos, sigue por
el primero, salvo que el usuario pida otra cosa.

## Configurar el proyecto para Cid

Cid deduce cómo se comprueba y cómo se ejecuta por los ficheros de la raíz.
Aquí, por `Cargo.toml`, serían `cargo test` y `cargo run`, que no valen por lo
dicho arriba. Las buenas están en `.cid/proyecto.toml` y se lanzan desde la
raíz.

`comprobar` compila y pasa todas las pruebas, acaba sola, no pregunta nada y
devuelve un código distinto de 0 si algo falla. Cid puede lanzarla al acabar
cada turno. Una prueba suelta no pasa por ella (es un `cargo test` con su
nombre): lo que necesiten para compilarse va en `Cargo.toml`.

Otras órdenes útiles van en `.cid/tareas.toml` (salen con F5):

```toml
[[tarea]]
nombre = "Generar la documentación"
orden = "make docs"
```

Cómo se depura, si hace falta, en `.vscode/launch.json`. En `.gitignore` va
lo que se genera (`target/`, `dist/`, `.cid/cobertura.html`), pero no el resto
de `.cid/`.

Al terminar de configurarlo, `project_ready` dice si Cid lo compila, lo
prueba, lo ejecuta y lo depura, y qué falta.

## Antes de dar algo por terminado

1. Compila sin errores y pasan las pruebas.
2. Lo nuevo tiene su prueba.
3. Lo has ejecutado; si tiene ventana, la has mirado.
4. Si algo no se ha podido comprobar, dilo.
