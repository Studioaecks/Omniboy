#!/usr/bin/env python3
"""Lists the Rust packages built into Omniboy for this system, with the
licence texts they come with, as one text file.

Usage: third-party-licences.py OUTPUT_FILE

Omniboy's own licence is not in the list. Packages only used to build or
test Omniboy are left out, because nothing of them ends up in the program.
"""

import hashlib
import json
import pathlib
import re
import subprocess
import sys

LICENCE_FILE = re.compile(r"^(licen[sc]e|copying|notice|unlicense|copyright)", re.I)


def host():
    for line in subprocess.check_output(["rustc", "-vV"], text=True).splitlines():
        if line.startswith("host: "):
            return line[6:].strip()
    raise SystemExit("rustc did not say which system it builds for")


def built_in(meta):
    """The packages the program is made of: the root's dependencies, and
    theirs, following only the ones that are linked in."""
    nodes = {node["id"]: node for node in meta["resolve"]["nodes"]}
    root = meta["resolve"]["root"]
    seen, todo = set(), [root]
    while todo:
        for dep in nodes[todo.pop()]["deps"]:
            linked = any(kind.get("kind") is None for kind in dep["dep_kinds"])
            if linked and dep["pkg"] not in seen:
                seen.add(dep["pkg"])
                todo.append(dep["pkg"])
    seen.discard(root)
    packages = [p for p in meta["packages"] if p["id"] in seen]
    return sorted(packages, key=lambda p: (p["name"].lower(), p["version"]))


def licence_files(package):
    folder = pathlib.Path(package["manifest_path"]).parent
    named = package.get("license_file")
    files = [f for f in sorted(folder.iterdir()) if f.is_file() and LICENCE_FILE.match(f.name)]
    if named and (folder / named).is_file() and folder / named not in files:
        files.append(folder / named)
    return files


def copyleft_only(package):
    """True when every licence the package offers is a copyleft one."""
    expression = package.get("license") or ""
    choices = re.split(r"\s+OR\s+|/", expression)
    return bool(expression) and all(re.search(r"GPL|MPL|EUPL|CDDL|SSPL|OSL|CC-BY", c) for c in choices)


def main(out):
    meta = json.loads(
        subprocess.check_output(
            ["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", host()]
        )
    )
    packages = built_in(meta)
    if not packages:
        raise SystemExit("no packages found: something is wrong")

    texts = {}  # fingerprint of a licence text -> (text, packages that carry it)
    lines = [
        "Omniboy is built with the open-source Rust packages listed here.",
        "Each one stays under its own licence. The full licence texts the",
        "packages come with follow the list.",
        "",
        "Built for: " + host(),
        "",
        "PACKAGES",
        "========",
        "",
    ]
    for p in packages:
        label = f"{p['name']} {p['version']}"
        lines.append(label)
        lines.append("  licence: " + (p.get("license") or "see the texts below"))
        if p.get("repository"):
            lines.append("  source:  " + p["repository"])
        files = licence_files(p)
        if not files:
            lines.append("  (the package carries no licence file; its licence is named above)")
        for f in files:
            text = f.read_text(encoding="utf-8", errors="replace").strip()
            key = hashlib.sha256(" ".join(text.split()).encode()).hexdigest()
            texts.setdefault(key, (text, []))[1].append(label)
        lines.append("")

    # Omniboy's own code is under permissive licences. A package that only
    # allows copyleft terms would change what Omniboy may be given out as,
    # so the build stops for a person to look.
    strict = [f"{p['name']} {p['version']}: {p.get('license')}" for p in packages if copyleft_only(p)]
    if strict:
        raise SystemExit("these packages need a look before release:\n  " + "\n  ".join(strict))

    lines += ["LICENCE TEXTS", "=============", ""]
    for text, users in sorted(texts.values(), key=lambda t: (-len(t[1]), t[1][0])):
        lines.append("-" * 72)
        lines.append("Comes with: " + ", ".join(sorted(set(users))))
        lines.append("-" * 72)
        lines.append("")
        lines.append(text)
        lines.append("")
    pathlib.Path(out).write_text("\n".join(lines) + "\n", encoding="utf-8")
    print(f"{len(packages)} packages, {len(texts)} different licence texts -> {out}")


if __name__ == "__main__":
    if len(sys.argv) != 2:
        raise SystemExit(__doc__)
    main(sys.argv[1])
