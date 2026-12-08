#!/usr/bin/env python3
"""Escribe cid.svg: el logo de src/logo.rs (la Tizona y la pluma sobre un folio),
con las mismas medidas, para el icono del programa."""
import math

SIZE, R = 256, 124.0
C = SIZE / 2
PAPER, PAPER_FOLD, PAPER_LINE = "#F4ECDC", "#D8C7A4", "#D6C6A6"
STEEL, STEEL_SHADE = "#E6EBF1", "#A9B6C6"
GOLD, GOLD_SHADE, GRIP = "#F0B43C", "#D08E22", "#5B3B2A"
FEATHER, FEATHER_SHADE, SHAFT, NIB = "#4FB7E8", "#2E8CC9", "#1F5F95", "#2A2D36"

out = []
at = lambda x, y: (C + x * R, C + y * R)
fmt = lambda p: f"{p[0]:.2f},{p[1]:.2f}"
poly = lambda pts, col: out.append(f'<polygon points="{" ".join(fmt(p) for p in pts)}" fill="{col}"/>')
def line(a, b, w, col):
    out.append(f'<line x1="{a[0]:.2f}" y1="{a[1]:.2f}" x2="{b[0]:.2f}" y2="{b[1]:.2f}" stroke="{col}" stroke-width="{w:.2f}"/>')
def circle(c, r, col):
    out.append(f'<circle cx="{c[0]:.2f}" cy="{c[1]:.2f}" r="{r:.2f}" fill="{col}"/>')

# El folio: esquinas redondeadas y la de arriba a la derecha doblada.
w, h, f = 0.68, 0.88, 0.26
rad = R * 0.12
(x0, y0), (x1, y1) = at(-w, -h), at(w, h)
fold = f * R
pts = []
def arc(cx, cy, a0):
    for i in range(7):
        a = a0 + math.pi / 2 * i / 6
        pts.append((cx + math.cos(a) * rad, cy + math.sin(a) * rad))
arc(x0 + rad, y0 + rad, math.pi)
pts += [(x1 - fold, y0), (x1, y0 + fold)]
arc(x1 - rad, y1 - rad, 0)
arc(x0 + rad, y1 - rad, math.pi / 2)
poly(pts, PAPER)
poly([at(w - f, -h), at(w, -h + f), at(w - f + 0.06, -h + f)], PAPER_FOLD)
th = R * 0.07
for i in range(5):
    y = -0.46 + i * 0.24
    xe = 0.02 if i == 4 else 0.44
    a, b = at(-0.44, y), at(xe, y)
    out.append(f'<rect x="{a[0]:.2f}" y="{a[1]-th/2:.2f}" width="{b[0]-a[0]:.2f}" height="{th:.2f}" rx="{th/2:.2f}" fill="{PAPER_LINE}"/>')

reach = 0.80
length = 2 * reach * math.sqrt(2)
s2 = 1 / math.sqrt(2)

# La pluma.
dx, dy = -s2, -s2
px, py = -dy, dx
q = lambda u, v: at(reach + dx * u + px * v, reach + dy * u + py * v)
start = 0.32 * length
width = lambda t: max(math.sin(math.pi * t ** 0.75), 0) ** 0.65 * 0.19
us = [start + (length - start) * i / 14 for i in range(15)]
for side, col in ((-1, FEATHER), (1, FEATHER_SHADE)):
    poly([q(u, side * width((u - start) / (length - start))) for u in us], col)
line(q(0.12 * length, 0), q(0.90 * length, 0), R * 0.045, SHAFT)
poly([q(0, 0), q(0.06 * length, -0.06), q(0.14 * length, -0.05), q(0.14 * length, 0.05), q(0.06 * length, 0.06)], NIB)

# La Tizona.
dx, dy = s2, -s2
px, py = -dy, dx
sw = lambda u, v: at(-reach + dx * u + px * v, reach + dy * u + py * v)
b0, bw, tip = 0.46, 0.12, length - 0.30
poly([sw(b0, 0), sw(b0, -bw), sw(tip, -bw * 0.85), sw(length, 0)], STEEL)
poly([sw(b0, 0), sw(length, 0), sw(tip, bw * 0.85), sw(b0, bw)], STEEL_SHADE)
line(sw(0.12, 0), sw(0.44, 0), R * 0.13, GRIP)
gw = R * 0.11
g0, g1 = sw(0.45, -0.34), sw(0.45, 0.34)
line(g0, g1, gw, GOLD)
circle(g0, gw / 2, GOLD)
circle(g1, gw / 2, GOLD_SHADE)
line(sw(0.45, 0), g1, gw, GOLD_SHADE)
pr = R * 0.12
pc = sw(0.06, 0)
circle(pc, pr, GOLD)
n = math.atan2(py, px)
poly([(pc[0] + math.cos(n - math.pi / 2 + math.pi * i / 10) * pr, pc[1] + math.sin(n - math.pi / 2 + math.pi * i / 10) * pr) for i in range(11)], GOLD_SHADE)

svg = f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {SIZE} {SIZE}" width="{SIZE}" height="{SIZE}">\n' + "\n".join(out) + "\n</svg>\n"
open(__file__.rsplit("/", 1)[0] + "/cid.svg" if "/" in __file__ else "cid.svg", "w").write(svg)
