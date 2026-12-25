#!/usr/bin/env python3
"""Prints the licences of everything that is compiled into the program or its pages; most of them ask to travel with it.
With `sbom` as the second argument: the same packages as a CycloneDX list, to look up known holes in."""
import json, os, pathlib, re, subprocess, sys

root = pathlib.Path(__file__).resolve().parent.parent
target = sys.argv[1]
texts = {}
parts = []


def add(name, licence, folder, only=False):
    # Deep inside as well: C libraries that a package brings along have licences of their own.
    files = [f for f in sorted(folder.glob("*") if only else folder.rglob("*")) if f.is_file() and "node_modules" not in f.relative_to(folder).parts and f.name.upper().startswith(("LICENSE", "LICENCE", "COPYING", "NOTICE"))]
    text = "\n\n".join(f.read_text(errors="replace").strip() for f in files) or f"No licence file in the package; it declares: {licence}"
    texts.setdefault(text, []).append(f"{name} ({licence})")


def cargo(*args):
    return subprocess.run(["cargo", *args, "--locked"], cwd=root, check=True, capture_output=True, text=True).stdout


used = {line.split(" ")[0] + " " + line.split(" ")[1][1:] for line in cargo("tree", "--target", target, "-e", "normal", "--prefix", "none").splitlines() if line}
for p in json.loads(cargo("metadata", "--format-version", "1", "--filter-platform", target))["packages"]:
    if p["source"] and f"{p['name']} {p['version']}" in used:
        add(f"{p['name']} {p['version']}", p["license"] or "see the text", pathlib.Path(p["manifest_path"]).parent)
        parts.append((p["name"], p["version"], f"pkg:cargo/{p['name']}@{p['version']}"))
for path, p in json.loads((root / "web/package-lock.json").read_text())["packages"].items():
    folder = root / "web" / path
    if path and not p.get("dev") and folder.is_dir():
        name = path.split("node_modules/")[-1]
        add(f"{name} {p['version']}", p.get("license", "see the text"), folder)
        parts.append((name, p["version"], f"pkg:npm/{name.replace('@', '%40')}@{p['version']}"))
if "android" in target:
    # The app also carries the camera server, which is written in Go: build.sh has just made it.
    go = lambda *args: subprocess.run(["go", *args], check=True, capture_output=True, text=True).stdout
    modules = pathlib.Path(go("env", "GOMODCACHE").strip())
    add("Go", "BSD-3-Clause", pathlib.Path(go("env", "GOROOT").strip()), only=True)
    for line in go("version", "-m", os.environ["GOPATH"] + "/bin/android_arm64/go2rtc").splitlines():
        kind, *module = line.split() or [""]
        if kind in ("mod", "dep"):
            name, version = module[:2]
            add(f"{name} {version}", "see the text", modules / (re.sub("[A-Z]", lambda m: "!" + m[0].lower(), name) + "@" + version))
            parts.append((name, version, f"pkg:golang/{name}@{version}"))
mit = (root / "LICENSE-MIT").read_text().strip().splitlines()
texts["\n".join(["Copyright (c) 2018 Daniel Miessler" if line.startswith("Copyright") else line for line in mit])] = ["src/common-passwords.txt, from SecLists (MIT)"]

assert len(texts) > 50, "far too few packages: is web/node_modules there?"
if sys.argv[2:] == ["sbom"]:
    components = [{"type": "library", "name": n, "version": v, "purl": u, "bom-ref": u} for n, v, u in sorted(set(parts))]
    sys.exit(print(json.dumps({"bomFormat": "CycloneDX", "specVersion": "1.6", "version": 1, "components": components}, indent=1)))
print("Domochek contains the following software. Where a package offers a choice of licences, the permissive one is used (libdbus: AFL-2.1).\n")
for text, names in sorted(texts.items(), key=lambda t: t[1]):
    print("=" * 80, *sorted(set(names)), "", text, "", sep="\n")
