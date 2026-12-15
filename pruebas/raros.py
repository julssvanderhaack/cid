#!/usr/bin/env python3
"""Crea en la carpeta que se diga los ficheros «raros» con que se prueba Cid:
vacíos, binarios, enormes, en otras codificaciones, falsos PDF/PNG/XLSX…

    python3 pruebas/raros.py /tmp/raros
"""
import os, random, sys

d = sys.argv[1] if len(sys.argv) > 1 else "raros"
os.makedirs(d, exist_ok=True)
random.seed(7)

def w(name, data):
    with open(os.path.join(d, name), "wb") as f:
        f.write(data)

w("vacio.txt", b"")
w("una_linea_enorme.txt", ("palabra " * 150000).encode())
w("muchas_lineas.rs", "".join(f"fn f{i}() {{ let x = {i}; }}\n" for i in range(120000)).encode())
w("binario.bin", bytes(random.randrange(256) for _ in range(200000)))
w("latin1.txt", "año, canción, pingüino\n".encode("latin-1") * 100)
w("cp1252.txt", b"\x93comillas\x94 y \x80 euros\r\n")
w("utf8_con_un_byte_roto.txt", "año, canción, pingüino, it".encode() + b"\x92s\n")
w("utf16.txt", "hola mundo\n".encode("utf-16"))
w("utf16be.txt", b"\xfe\xff" + "hola ñ\n".encode("utf-16-be"))
w("crlf.c", b"int main(void)\r\n{\r\n\treturn 0;\r\n}\r\n")
w("mezcla_finales.txt", b"uno\r\ndos\ntres\r\ncuatro\r\n")
w("cr_suelto.txt", b"uno\rdos\rtres\r")
w("bom.py", b'\xef\xbb\xbfprint("hola")\n')
w("nul.txt", b"antes\x00despues\n" * 50)
w("emoji.md", ("# Título 👨‍👩‍👧\n\n- é́ 日本語 ​\n\n| a | b |\n|---|\n| 1 |\n\n```rust\nfn x(){\n```\n\n![img](noexiste.png)\n[enlace](http://x)\n<div><b>html</b>\n").encode())
w("roto.html", b"<html><body><table><tr><td>a<td>b</tr><div><p>sin cerrar<script>while(1){}</script>&#99999999;&bogus;")
w("roto.csv", b'a,b,"c\n1,2\n"3",,,,,,\n\xff\xfe,x\n')
w("grande.json", ('{"a":[' + ",".join(str(i) for i in range(200000)) + "]}").encode())
w("profundo.json", b"[" * 5000 + b"]" * 5000)
w("falso.png", b"esto no es un png")
w("truncado.png", b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR\x00\x00\x10\x00\x00\x00\x10\x00\x08\x06")
w("falso.pdf", b"%PDF-1.7\nbasura\n%%EOF")
w("vacio.pdf", b"")
w("falso.xlsx", b"PK\x03\x04basura")
w("falso.docx", b"no es un zip")
w("raro.tex", b"\\documentclass{article}\\begin{document}\\section{A}$$\\frac{1}{0}\\end{document")
w("largo_" + "x" * 120 + ".txt", b"nombre largo\n")
w("espacios y ñ (1).txt", b"nombre raro\n")
w("Makefile", b"all:\n\techo hola\n")
w("tabs_mezcla.py", b"def f():\n\tif 1:\n        pass\n")
w("svg.svg", b'<svg xmlns="http://www.w3.org/2000/svg" width="99999" height="99999"><circle r="5"/></svg>')
print(f"{len(os.listdir(d))} ficheros en {d}")
