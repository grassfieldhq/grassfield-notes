#!/usr/bin/env python3
"""Turns assets/symbols/*.svg into src/symbols/shapes.rs: each symbol as lines
of points in its 24 x 24 box, ready to be stroked at any size.

    python3 tools/symbols.py           # writes src/symbols/shapes.rs
    python3 tools/symbols.py --check   # says if it is out of date (used by CI)

Reads the few SVG elements the symbols use: path (M L H V C S Q A Z, absolute
and relative), circle and rect with round corners. Anything else is an error.
"""
import math
import re
import sys
import xml.etree.ElementTree as ET
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "src" / "symbols" / "shapes.rs"
TOKEN = re.compile(r"[A-Za-z]|[-+]?(?:\d*\.\d+|\d+)(?:e[-+]?\d+)?")
COUNT = {"M": 2, "L": 2, "H": 1, "V": 1, "C": 6, "S": 4, "Q": 4, "A": 7, "Z": 0}


def tokens(d):
    """Commands and numbers; the two flags of an arc may touch what follows ("1 0 10-4")."""
    out, i, cmd, args = [], 0, None, 0
    d = d.replace(",", " ")
    while i < len(d):
        if d[i].isspace():
            i += 1
        elif d[i].isalpha():
            cmd, args = d[i], 0
            out.append(cmd)
            i += 1
        elif cmd in "aA" and args % 7 in (3, 4):
            out.append(float(d[i]))
            args += 1
            i += 1
        else:
            m = TOKEN.match(d, i)
            if not m or m.group().isalpha():
                raise ValueError(f"path data at {d[i:i + 12]!r}")
            out.append(float(m.group()))
            args += 1
            i = m.end()
    return out


def arc(p0, rx, ry, turn, large, sweep, p1):
    """An SVG arc as points (the end included), from the SVG 1.1 notes, F.6.5."""
    if p0 == p1 or not rx or not ry:
        return [p1]
    phi = math.radians(turn)
    c, s = math.cos(phi), math.sin(phi)
    dx, dy = (p0[0] - p1[0]) / 2, (p0[1] - p1[1]) / 2
    x, y = c * dx + s * dy, -s * dx + c * dy
    grow = x * x / (rx * rx) + y * y / (ry * ry)
    if grow > 1:
        rx, ry = rx * math.sqrt(grow), ry * math.sqrt(grow)
    top = max(rx * rx * ry * ry - rx * rx * y * y - ry * ry * x * x, 0)
    k = math.sqrt(top / (rx * rx * y * y + ry * ry * x * x)) * (-1 if large == sweep else 1)
    cx, cy = k * rx * y / ry, -k * ry * x / rx
    ox, oy = c * cx - s * cy + (p0[0] + p1[0]) / 2, s * cx + c * cy + (p0[1] + p1[1]) / 2
    a0 = math.atan2((y - cy) / ry, (x - cx) / rx)
    a1 = math.atan2((-y - cy) / ry, (-x - cx) / rx)
    sweepby = a1 - a0
    if sweep and sweepby < 0:
        sweepby += 2 * math.pi
    if not sweep and sweepby > 0:
        sweepby -= 2 * math.pi
    n = max(2, math.ceil(abs(sweepby) / (math.pi / 10)))
    pts = []
    for i in range(1, n + 1):
        a = a0 + sweepby * i / n
        u, v = rx * math.cos(a), ry * math.sin(a)
        pts.append((c * u - s * v + ox, s * u + c * v + oy))
    pts[-1] = p1
    return pts


def curve(ps, n=10):
    out = []
    for i in range(1, n + 1):
        t = i / n
        q = list(ps)
        while len(q) > 1:
            q = [(a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t) for a, b in zip(q, q[1:])]
        out.append(q[0])
    return out


def path(d):
    """[(points, closed)] of a path."""
    toks, i, lines, cur, start, cmd, ctrl = tokens(d), 0, [], (0.0, 0.0), (0.0, 0.0), None, None
    while i < len(toks):
        if isinstance(toks[i], str):
            cmd = toks[i]
            i += 1
        up, rel = cmd.upper(), cmd.islower()
        n = COUNT[up]
        a = toks[i:i + n]
        i += n
        ox, oy = cur if rel else (0.0, 0.0)
        pt = lambda k: (a[k] + ox, a[k + 1] + oy)
        smooth, ctrl = ctrl, None
        if up == "Z":
            lines[-1][1] = True
            cur = start
            continue
        if up == "M":
            cur = start = pt(0)
            lines.append([[cur], False])
            cmd = "l" if rel else "L"
            continue
        if lines[-1][1]:  # after a Z: a new line from where the last began
            lines.append([[cur], False])
        if up == "L":
            new = [pt(0)]
        elif up == "H":
            new = [(a[0] + ox, cur[1])]
        elif up == "V":
            new = [(cur[0], a[0] + oy)]
        elif up == "C":
            new, ctrl = curve([cur, pt(0), pt(2), pt(4)]), pt(2)
        elif up == "S":
            first = (2 * cur[0] - smooth[0], 2 * cur[1] - smooth[1]) if smooth else cur
            new, ctrl = curve([cur, first, pt(0), pt(2)]), pt(0)
        elif up == "Q":
            new = curve([cur, pt(0), pt(2)])
        else:
            new = arc(cur, a[0], a[1], a[2], a[3], a[4], (a[5] + ox, a[6] + oy))
        lines[-1][0] += new
        cur = new[-1]
    return [(p, c) for p, c in lines]


def element(e):
    tag = e.tag.split("}")[-1]
    f = lambda k, d=0.0: float(e.get(k, d))
    if tag == "path":
        return path(e.get("d"))
    if tag == "circle":
        x, y, r = f("cx"), f("cy"), f("r")
        n = 32 if r > 2 else 12
        return [([(x + r * math.cos(2 * math.pi * k / n), y + r * math.sin(2 * math.pi * k / n)) for k in range(n)], True)]
    if tag == "rect":
        x, y, w, h, r = f("x"), f("y"), f("width"), f("height"), f("rx")
        return path(f"M{x + r} {y}h{w - 2 * r}a{r} {r} 0 0 1 {r} {r}v{h - 2 * r}a{r} {r} 0 0 1 {-r} {r}h{2 * r - w}a{r} {r} 0 0 1 {-r} {-r}v{2 * r - h}a{r} {r} 0 0 1 {r} {-r}z")
    raise ValueError(f"unknown element <{tag}>")


def triangles(pts):
    """Indices of the triangles that fill a simple outline (ear clipping)."""
    area = sum(a[0] * b[1] - b[0] * a[1] for a, b in zip(pts, pts[1:] + pts[:1]))
    left = list(range(len(pts))) if area > 0 else list(range(len(pts)))[::-1]
    cross = lambda a, b, c: (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
    out = []
    while len(left) > 2:
        for k in range(len(left)):
            i, j, l = left[k - 1], left[k], left[(k + 1) % len(left)]
            a, b, c = pts[i], pts[j], pts[l]
            if cross(a, b, c) <= 1e-9:
                continue
            if any(cross(a, b, pts[m]) >= 0 and cross(b, c, pts[m]) >= 0 and cross(c, a, pts[m]) >= 0 for m in left if m not in (i, j, l)):
                continue
            out += [i, j, l]
            left.pop(k)
            break
        else:
            break  # (what is left has no surface)
    return out


def build():
    names, body = [], []
    for svg in sorted((ROOT / "assets" / "symbols").glob("*.svg")):
        name = "".join(w.capitalize() for w in svg.stem.split("-"))
        names.append(name)
        lines = []
        for e in ET.parse(svg).getroot():
            fill = e.get("fill", "none") != "none"
            stroke = e.get("stroke", "#000") != "none"
            for pts, closed in element(e):
                if closed and len(pts) > 1 and math.dist(pts[0], pts[-1]) < 0.01:
                    pts = pts[:-1]
                flat = ", ".join(f"({x:.2f}, {y:.2f})" for x, y in pts)
                lines.append(f"Line {{ points: &[{flat}], closed: {str(closed).lower()}, fill: &{triangles(pts) if fill else []}, stroke: {str(stroke).lower()} }}")
        body.append(f"        Symbol::{name} => &[{', '.join(lines)}],")
    names_text = "\n".join(f"    {n}," for n in names)
    lines_text = "\n".join(body)
    return f"""// Made by tools/symbols.py from assets/symbols: change the drawings there.

use super::Line;

/// The window's icons.
#[allow(dead_code)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Symbol {{
{names_text}
}}

#[rustfmt::skip]
#[cfg(test)]
pub const ALL: [Symbol; {len(names)}] = [{', '.join('Symbol::' + n for n in names)}];

#[rustfmt::skip]
pub(super) const fn lines(s: Symbol) -> &'static [Line] {{
    match s {{
{lines_text}
    }}
}}
"""


if __name__ == "__main__":
    text = build()
    if "--check" in sys.argv:
        same = OUT.exists() and OUT.read_text() == text
        print("symbols: up to date" if same else "symbols: run tools/symbols.py")
        sys.exit(0 if same else 1)
    OUT.parent.mkdir(parents=True, exist_ok=True)
    OUT.write_text(text)
    print(f"{OUT.relative_to(ROOT)}: {text.count('Symbol::') // 2} symbols")
