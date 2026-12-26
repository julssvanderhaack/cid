# Guía para el agente

Lee esto entero antes de ejecutar nada. Lo que te pida el usuario manda
sobre lo que pone aquí.

## Este proyecto

<!-- Rellénalo al crear el proyecto y mantenlo al día cuando cambie. -->

- Qué es:
- Compilar y probar:
- Ejecutar:

## Trabajar con Cid

El proyecto se abre en el editor Cid. Si tienes sus herramientas
(`cid-editor`), usa las que necesites; si no, haz lo mismo en la terminal.

| Para | Herramienta |
|---|---|
| Ver los errores después de editar | `diagnostics` |
| Entender el código | `symbols`, `definition`, `references` |
| Cambiar un nombre en todo el proyecto | `rename` |
| Pasar las pruebas | `run_tests` |
| Ver qué código nuevo no prueba nadie | `coverage` |
| Ejecutarlo y leer lo que escribe | `run_app`, y `stop_app` al terminar |
| Contestarle, si es de terminal | `send_input` |
| Ver su ventana | `run_app` y después `screenshot` |
| Usar su ventana | `run_app` con `hidden`, y después `click` y `type_text` |
| Saber por qué falla | `debug` (C, C++, Ada, Rust y Python) |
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
Al crear el proyecto, deja aquí solo los lenguajes que use:

- **Rust**: `Cargo.toml`, con `src/main.rs` si se ejecuta.
- **C y C++**: `CMakeLists.txt` con `enable_testing()` y `add_test`. El
  programa principal es el primer `add_executable(`, con su nombre escrito
  tal cual (sin variables) y el ejecutable directamente en `build/`. Pon
  `set(CMAKE_EXPORT_COMPILE_COMMANDS ON)` para que `diagnostics` acierte.
- **Ada**: un `.gpr` con `for Main use`; el programa principal, el primero.
  Cid solo lo compila: para que pase también las pruebas, pon `comprobar`.
- **Python**: `main.py` o `app.py`, y las pruebas en `tests/test_*.py`. Cid
  usa el `.venv` de la raíz si lo hay, y pytest o, si no está, `unittest`.
- **Bash**: un `Makefile` con los objetivos `run` y `test`, y uno por
  defecto que compruebe los scripts con `bash -n`.

Si lo que deduce no vale, escríbelo en `.cid/proyecto.toml`. Las órdenes se
lanzan desde la raíz:

```toml
comprobar = "make && ./pruebas.sh"
ejecutar = "./bin/programa --demo"
```

`comprobar` compila y pasa todas las pruebas, acaba sola, no pregunta nada y
devuelve un código distinto de 0 si algo falla. Cid puede lanzarla al acabar
cada turno.

Otras órdenes útiles van en `.cid/tareas.toml` (salen con F5):

```toml
[[tarea]]
nombre = "Generar la documentación"
orden = "make docs"
```

Cómo se depura, si hace falta, en `.vscode/launch.json`. En `.gitignore` va
lo que se genera (`build/`, `target/`, `obj/`, `.cid/cobertura.html`), pero
no el resto de `.cid/`.

Al terminar de configurarlo, `project_ready` dice si Cid lo compila, lo
prueba, lo ejecuta y lo depura, y qué falta.

## Antes de dar algo por terminado

1. Compila sin errores y pasan las pruebas.
2. Lo nuevo tiene su prueba.
3. Lo has ejecutado; si tiene ventana, la has mirado.
4. Si algo no se ha podido comprobar, dilo.
