#!/usr/bin/env python3
"""Collect third-party license notices for a bundled Python environment.

Usage:
    python collect_python_licenses.py <output-dir> [--lock <requirements file>]

Standard-library only; run it with the bundled Python interpreter after
installing the bundle's dependencies. It writes:

    <output-dir>/python-stack-lock.txt        exact banner lines (name==version)
    <output-dir>/requirements-bundle.txt      copy of --lock, when supplied
    <output-dir>/<name>-<version>/METADATA.txt  license/attribution fields
    <output-dir>/<name>-<version>/files/...     licence files shipped by the wheel

This produces the notice bundle shipped under licenses/python-stack/ in the
release artifacts. It does not modify the installed environment.
"""
from __future__ import annotations

import importlib.metadata as metadata
import shutil
import sys
from pathlib import Path

FIELDS = (
    "Name",
    "Version",
    "Summary",
    "Home-page",
    "Project-URL",
    "Author",
    "Author-email",
    "License",
    "License-Expression",
    "License-File",
    "Classifier",
)


def safe(component: str) -> str:
    return "".join(c if (c.isalnum() or c in "._-") else "_" for c in component) or "unknown"


def is_license_file(parts: tuple[str, ...]) -> bool:
    if not parts:
        return False
    lower = tuple(p.lower() for p in parts)
    name = lower[-1]
    if any(p in ("licenses", "license", "licences", "licences") for p in lower[:-1]):
        return True
    if name.startswith(("license", "copying", "notice", "authors", "copyright", "patents")):
        return True
    return name in ("copying", "unlicense", "ofl.txt")


def main() -> int:
    args = sys.argv[1:]
    if not args:
        print(__doc__, file=sys.stderr)
        return 2
    out = Path(args[0])
    lock = None
    if "--lock" in args:
        idx = args.index("--lock")
        if idx + 1 >= len(args):
            print("--lock needs a path", file=sys.stderr)
            return 2
        lock = Path(args[idx + 1])

    out.mkdir(parents=True, exist_ok=True)
    rows: list[str] = []
    copied_files = 0
    distributions = sorted(metadata.distributions(), key=lambda d: (d.metadata.get("Name") or "").lower())

    for dist in distributions:
        md = dist.metadata
        name = md.get("Name") or "unknown"
        version = md.get("Version") or "0"
        rows.append(f"{name}=={version}")
        target = out / f"{safe(name)}-{safe(version)}"
        target.mkdir(parents=True, exist_ok=True)

        lines: list[str] = []
        for field in FIELDS:
            for value in md.get_all(field) or []:
                lines.append(f"{field}: {value}")
        (target / "METADATA.txt").write_text("\n".join(lines) + "\n", encoding="utf-8")

        for rel in dist.files or []:
            parts = tuple(rel.parts)
            if not is_license_file(parts):
                continue
            try:
                source = Path(dist.locate_file(rel))
            except Exception:
                continue
            if not source.is_file():
                continue
            destination = target / "files" / Path(*parts)
            destination.parent.mkdir(parents=True, exist_ok=True)
            try:
                shutil.copyfile(source, destination)
                copied_files += 1
            except OSError as exc:
                print(f"warning: could not copy {source}: {exc}", file=sys.stderr)

    (out / "python-stack-lock.txt").write_text("\n".join(rows) + "\n", encoding="utf-8")
    if lock is not None and lock.is_file():
        shutil.copyfile(lock, out / "requirements-bundle.txt")
    elif lock is not None:
        print(f"warning: lock file not found: {lock}", file=sys.stderr)

    print(f"Collected notices for {len(distributions)} Python distributions ({copied_files} license files) into {out}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
