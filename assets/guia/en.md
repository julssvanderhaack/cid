# Agent guide

Read all of this before running anything. What the user asks for takes
precedence over what is written here.

## This project

<!-- Fill this in when creating the project and keep it up to date. -->

- What it is:
- Build and test:
- Run:

## Working with Cid

This project is opened in the Cid editor. If you have its tools
(`cid-editor`), use the ones you need; otherwise do the same in the terminal.

| To | Tool |
|---|---|
| See the errors after editing | `diagnostics` |
| Understand the code | `symbols`, `definition`, `references` |
| Rename something across the project | `rename` |
| Run the tests | `run_tests` |
| See which new code no test runs | `coverage` |
| Run it and read its output | `run_app`, and `stop_app` when done |
| Answer it, if it runs in the terminal | `send_input` |
| See its window | `run_app`, then `screenshot` |
| Use its window | `run_app` with `hidden`, then `click` and `type_text` |
| Find out why it fails | `debug` (C, C++, Ada, Rust and Python) |
| Get a goal of the plan ticked | `check_goals` |

If you are going to change something visible, or what the program prints, run
it before touching it too: when you finish, the user sees before and after.

## The plan

If you propose a plan, end it with its goals: one per line, in the order
they will be done and with the test that proves each one. The test is its
name or, if it has none, a command that first builds whatever is needed:

    - [ ] Adds and subtracts · test: `adds_and_subtracts`
    - [ ] Reads the sums from a file · test: `make && ./tests/read.sh`

Once approved it is kept in `.cid/plan.md`; if it is not there, save it
yourself. Cid ticks each box when its test passes: do not tick them, and do
not change a goal or its test without saying so. If there are goals left
when you start, carry on with the first one unless the user asks for
something else.

## Setting the project up for Cid

Cid works out how to check and run the project from the files in its root.
When creating the project, keep only the languages it uses:

- **Rust**: `Cargo.toml`, with `src/main.rs` if it can be run.
- **C and C++**: `CMakeLists.txt` with `enable_testing()` and `add_test`. The
  main program is the first `add_executable(`, with its name written out (no
  variables) and the executable directly in `build/`. Add
  `set(CMAKE_EXPORT_COMPILE_COMMANDS ON)` so that `diagnostics` is accurate.
- **Ada**: a `.gpr` with `for Main use`, the main program first. Cid only
  builds it: set `check` so that the tests run too.
- **Python**: `main.py` or `app.py`, and the tests in `tests/test_*.py`. Cid
  uses the `.venv` in the root if there is one, and pytest or, without it,
  `unittest`.
- **Bash**: a `Makefile` with `run` and `test` targets, and a default one
  that checks the scripts with `bash -n`.

If what it works out is not right, write it in `.cid/proyecto.toml`. The
commands run from the root:

```toml
check = "make && ./tests.sh"
run = "./bin/program --demo"
```

`check` builds and runs all the tests, ends by itself, asks nothing and
returns a non-zero code if anything fails. Cid may run it after every turn.

Other useful commands go in `.cid/tareas.toml` (listed with F5):

```toml
[[task]]
name = "Build the documentation"
command = "make docs"
```

How to debug it, if needed, goes in `.vscode/launch.json`. Generated files
go in `.gitignore` (`build/`, `target/`, `obj/`, `.cid/cobertura.html`), but
not the rest of `.cid/`.

Once it is set up, `project_ready` tells whether Cid can build, test, run
and debug it, and what is missing.

## Before calling something done

1. It builds without errors and the tests pass.
2. New behaviour has a test.
3. You have run it; if it has a window, you have looked at it.
4. If something could not be checked, say so.
