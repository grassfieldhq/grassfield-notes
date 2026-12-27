#!/usr/bin/env python3
"""Write the notices of the libraries built into the program (standard library only).

The licences of the crates ask that their copyright and permission notices go with every copy, a compiled one included. This
collects the licence, copyright and notice files that each crate publishes, writes each text once with the crates it covers, and
names the crates published without one. Cargo.lock decides which crates and versions: `cargo metadata` lists those the program is
built from (not the ones that only build or test it).

Usage: tools/notices.py [--target TRIPLE]... [-o FILE]      (default: every system; target/THIRD-PARTY-NOTICES.txt)
"""
import argparse
import json
import os
import pathlib
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parents[1]
NAMES = ("license", "licence", "copying", "copyright", "notice", "unlicense", "ofl", "ufl")
ASIDE = ("tests", "benches", "examples", "docs")  # never built into a program
RULE = "=" * 78


def crates(targets):
    """The packages the program is built from, its own workspace left out: [(name, version, licence, project, folder)]."""
    command = [os.environ.get("CARGO", "cargo"), "metadata", "--format-version", "1", "--locked"]
    for target in targets:
        command += ["--filter-platform", target]
    data = json.loads(subprocess.run(command, cwd=ROOT, check=True, stdout=subprocess.PIPE).stdout)
    packages = {p["id"]: p for p in data["packages"]}
    nodes = {n["id"]: n for n in data["resolve"]["nodes"]}
    own = set(data["workspace_members"]) | {i for i, p in packages.items() if p["name"].startswith(packages[data["resolve"]["root"]]["name"])}
    seen, queue = set(), list(own)
    while queue:
        node = queue.pop()
        if node in seen:
            continue
        seen.add(node)
        for dep in nodes[node]["deps"]:
            if any(kind["kind"] is None for kind in dep["dep_kinds"]):
                queue.append(dep["pkg"])
    found = [packages[i] for i in seen - own]
    return sorted(((p["name"], p["version"], p["license"] or "see its licence file", p["repository"] or "", pathlib.Path(p["manifest_path"]).parent)
                   for p in found), key=lambda p: p[:2])


def is_notice(file):
    """Named as a licence ("LICENSE-MIT", "emoji-icon-font-mit-license.txt"), or the text beside a font ("Hack-Regular.txt")."""
    name = file.name.lower()
    if file.suffix.lower() in (".rs", ".html", ".toml"):
        return False
    return (name.startswith(NAMES) or any(word in name for word in ("license", "licence", "notice"))
            or (file.suffix == ".txt" and any(file.with_suffix(kind).is_file() for kind in (".ttf", ".otf"))))


def texts(folder):
    """The notice files of a crate: a part taken from elsewhere (a font, a table) may keep its own beside it."""
    return sorted(f for f in folder.rglob("*") if f.relative_to(folder).parts[0] not in ASIDE and f.is_file() and is_notice(f))


def notices(found):
    by_text, bare = {}, []
    for name, version, licence, project, folder in found:
        files = texts(folder)
        if not files:
            bare.append(f"{name} {version}  {licence}  {project}".rstrip())
        for file in files:
            text = file.read_text(encoding="utf-8", errors="replace").replace("\r\n", "\n").strip("\n")
            by_text.setdefault(text, [])
            if f"{name} {version}" not in by_text[text]:
                by_text[text].append(f"{name} {version}")
    out = ["Notices of the libraries built into this program, as each of them publishes them.",
           "A text that several of them share stands once.", "", "The libraries: name, version, licence", ""]
    out += [f"{name} {version}  {licence}" for name, version, licence, _project, _folder in found]
    for text, names in by_text.items():
        out += ["", RULE, ", ".join(names), "", text]
    if bare:
        out += ["", RULE, "Published without a licence file: name, version, licence, and the project that holds its text and its authors", ""] + bare
    return "\n".join(out) + "\n"


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--target", action="append", default=[], help="only what is built for this system (repeat for several)")
    parser.add_argument("-o", "--output", type=pathlib.Path, default=ROOT / "target" / "THIRD-PARTY-NOTICES.txt")
    options = parser.parse_args()
    found = crates(options.target)
    if not found:
        sys.exit("notices: cargo names no library")
    options.output.parent.mkdir(parents=True, exist_ok=True)
    options.output.write_text(notices(found), encoding="utf-8", newline="\n")
    print(f"notices: {len(found)} libraries: {options.output}")


if __name__ == "__main__":
    main()
