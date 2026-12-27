#!/usr/bin/env python3
"""How many lines of the hub are run by its tests, without the lines of the tests, which live in the same files.

cargo llvm-cov --locked --json --output-path coverage.json && .github/coverage.py coverage.json [part of a file name]
Fails below 90 %. With a part of a name it lists the lines that no test runs in the files it fits.
"""
import json
import re
import sys

LEAST = 90


def tests_in(path):
    """The lines of everything marked with #[cfg(test)]."""
    out, lines, i = set(), open(path).read().split("\n"), 0
    while i < len(lines):
        if lines[i].strip() == "#[cfg(test)]":
            pad, j = len(lines[i]) - len(lines[i].lstrip()), i + 1
            while lines[j].strip().startswith("#["):
                j += 1
            if not lines[j].rstrip().endswith(";"):
                while not (len(lines[j]) - len(lines[j].lstrip()) == pad and re.match(r"\s*[})\]];?$", lines[j])):
                    j += 1
            out.update(range(i + 1, j + 2))
            i = j
        i += 1
    return out


def counted(segments):
    """How often each line has run, by the rules of llvm: by a region that begins on it or one that goes on over it."""
    out, by, over = {}, {}, None
    for s in segments:
        by.setdefault(s[0], []).append(s)
    for n in range(1, max(by, default=0) + 1):
        here = by.get(n, [])
        begun = [s for s in here if s[3] and s[4]]
        on = bool(over and over[3])
        if (on or begun) if here and (here[0][3] or not here[0][4]) else (on and not here):
            out[n] = max([s[2] for s in begun] + [over[2] if on else 0])
        over = here[-1] if here else over
    return out


files = []
for f in json.load(open(sys.argv[1]))["data"][0]["files"]:
    name = f["filename"].split("/src/", 1)[-1]
    if not name.endswith("tests.rs"):
        skip = tests_in(f["filename"])
        files.append((name, {n: v for n, v in counted(f["segments"]).items() if n not in skip}))
total = sum(len(lines) for _, lines in files)
share = 100 * sum(v > 0 for _, lines in files for v in lines.values()) / total
if len(sys.argv) > 2:
    for name, lines in files:
        if sys.argv[2] in name:
            print(name, *[n for n, v in lines.items() if not v])
else:
    for missing, all_, name in sorted((sum(not v for v in lines.values()), len(lines), name) for name, lines in files)[-15:]:
        print(f"{100 - 100 * missing / max(all_, 1):5.1f} %  {missing:4} lines missing  {name}")
print(f"{share:.2f} % of {total} lines")
sys.exit(share < LEAST)
