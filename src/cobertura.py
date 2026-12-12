# Cobertura de Python de Cid, sin instalar nada: solo la biblioteca estándar.
# Uso: python cobertura.py SALIDA.lcov CARPETA -m pytest -v
#      python cobertura.py SALIDA.lcov CARPETA script.py args...
# Ejecuta lo pedido apuntando qué líneas del proyecto se ejecutan y escribe un
# informe lcov con todas las líneas de código de los ficheros del proyecto
# (menos los de pruebas). Sale con el código de salida de las pruebas.
import os
import runpy
import sys
import threading

out, root = sys.argv[1], os.path.realpath(sys.argv[2])
rest = sys.argv[3:]
SKIP = {".git", ".venv", "venv", "env", "node_modules", "__pycache__", "site-packages", "dist-packages", "build", "dist", ".tox", ".nox", ".mypy_cache", ".pytest_cache"}
hits = {}
want_cache = {}


def wanted(f):
    r = want_cache.get(f)
    if r is None:
        p = os.path.realpath(f) if f and not f.startswith("<") else ""
        r = p if p.startswith(root + os.sep) and not any(part in SKIP for part in p[len(root):].split(os.sep)) else ""
        want_cache[f] = r
    return r


def is_test(path):
    name = os.path.basename(path)
    parts = path[len(root):].split(os.sep)
    return name.startswith("test_") or name.endswith("_test.py") or name == "conftest.py" or "tests" in parts or "test" in parts


def start():
    mon = getattr(sys, "monitoring", None)
    if mon is not None:
        tool = mon.COVERAGE_ID
        mon.use_tool_id(tool, "cid")

        def on_line(code, line):
            p = wanted(code.co_filename)
            if p:
                hits.setdefault(p, set()).add(line)
            return mon.DISABLE

        mon.register_callback(tool, mon.events.LINE, on_line)
        mon.set_events(tool, mon.events.LINE)
        return

    def local(frame, event, arg):
        if event == "line":
            p = wanted(frame.f_code.co_filename)
            if p:
                hits.setdefault(p, set()).add(frame.f_lineno)
        return local

    def glob(frame, event, arg):
        return local if wanted(frame.f_code.co_filename) else None

    sys.settrace(glob)
    threading.settrace(glob)


def code_lines(path):
    """Las líneas con código de un fichero (las de sus objetos de código)."""
    try:
        with open(path, "rb") as fh:
            src = fh.read()
        top = compile(src, path, "exec")
    except Exception:
        return set()
    lines, todo = set(), [top]
    while todo:
        co = todo.pop()
        if hasattr(co, "co_lines"):
            for _, _, ln in co.co_lines():
                if ln:
                    lines.add(ln)
        else:
            import dis
            for _, ln in dis.findlinestarts(co):
                if ln:
                    lines.add(ln)
        todo.extend(c for c in co.co_consts if hasattr(c, "co_code"))
    return lines


def report():
    sys.settrace(None)
    files = set(p for p in hits if not is_test(p))
    for d, dirs, names in os.walk(root):
        dirs[:] = [x for x in dirs if x not in SKIP and not x.startswith(".")]
        for n in names:
            if n.endswith(".py"):
                p = os.path.join(d, n)
                if not is_test(p):
                    files.add(p)
    os.makedirs(os.path.dirname(out) or ".", exist_ok=True)
    with open(out, "w", encoding="utf-8") as fh:
        for p in sorted(files):
            lines = code_lines(p)
            if not lines:
                continue
            seen = hits.get(p, set())
            fh.write("SF:%s\n" % p)
            for ln in sorted(lines):
                fh.write("DA:%d,%d\n" % (ln, 1 if ln in seen else 0))
            fh.write("LF:%d\nLH:%d\nend_of_record\n" % (len(lines), len(lines & seen)))


sys.path.insert(0, os.getcwd())
code = 0
start()
try:
    if rest[:1] == ["-m"]:
        sys.argv = [rest[1]] + rest[2:]
        runpy.run_module(rest[1], run_name="__main__", alter_sys=True)
    else:
        sys.argv = rest
        runpy.run_path(rest[0], run_name="__main__")
except SystemExit as e:
    code = e.code if isinstance(e.code, int) else (0 if e.code is None else 1)
finally:
    report()
sys.exit(code)
