#!/usr/bin/env python3
"""Copy Tesseract and its non-system dylibs into a relocatable folder.

    python scripts/bundle-macos-tesseract.py /opt/homebrew/bin/tesseract OUT_DIR

Every copied binary/dylib gets its install names rewritten to @loader_path so
the folder runs without Homebrew or /opt/homebrew on the target Mac.
"""

from __future__ import annotations

import shutil
import subprocess
import sys
from pathlib import Path


def run(args: list[str]) -> str:
    return subprocess.check_output(args, text=True)


def linked_deps(path: Path) -> list[str]:
    out = run(["otool", "-L", str(path)])
    deps: list[str] = []
    for line in out.splitlines()[1:]:
        line = line.strip()
        if not line:
            continue
        dep = line.split(" (compatibility version", 1)[0].strip()
        if dep:
            deps.append(dep)
    return deps


def rpaths(path: Path) -> list[str]:
    out = run(["otool", "-l", str(path)])
    lines = out.splitlines()
    found: list[str] = []
    for index, line in enumerate(lines):
        if "cmd LC_RPATH" in line:
            for follow in lines[index + 1 : index + 4]:
                stripped = follow.strip()
                if stripped.startswith("path "):
                    found.append(stripped[len("path ") :].split(" (offset", 1)[0])
                    break
    return found


def is_system(dep: str) -> bool:
    return dep.startswith(("/usr/lib/", "/System/Library/", "/Library/Apple/"))


def resolve_dep(dep: str, owner: Path) -> Path | None:
    if is_system(dep):
        return None
    if dep.startswith("@loader_path/"):
        candidate = owner.parent / dep[len("@loader_path/") :]
        return candidate.resolve()
    if dep.startswith("@executable_path/"):
        candidate = owner.parent / dep[len("@executable_path/") :]
        return candidate.resolve()
    if dep.startswith("@rpath/"):
        relative = dep[len("@rpath/") :]
        for rpath in rpaths(owner):
            if rpath.startswith("@loader_path"):
                base = owner.parent / rpath[len("@loader_path/") :].lstrip("/")
            else:
                base = Path(rpath)
            candidate = base / relative
            if candidate.is_file():
                return candidate.resolve()
        raise FileNotFoundError(f"cannot resolve {dep} from {owner}")
    candidate = Path(dep)
    if candidate.is_file():
        return candidate.resolve()
    raise FileNotFoundError(f"missing dependency {dep} from {owner}")


def main() -> int:
    if len(sys.argv) != 3:
        print(__doc__, file=sys.stderr)
        return 2
    binary = Path(sys.argv[1])
    destination = Path(sys.argv[2]).resolve()
    if not binary.is_file():
        print(f"Tesseract binary not found: {binary}", file=sys.stderr)
        return 1
    binary = binary.resolve()
    destination.mkdir(parents=True, exist_ok=True)

    queue: list[tuple[Path, str]] = [(binary, "tesseract")]
    seen: dict[Path, str] = {}
    by_name: dict[str, Path] = {}
    while queue:
        source, name = queue.pop(0)
        if source in seen:
            continue
        if name in by_name:
            if by_name[name] != source:
                raise RuntimeError(f"two different libraries are named {name}")
            continue
        seen[source] = name
        by_name[name] = source
        target = destination / name
        shutil.copy2(source, target)
        target.chmod(target.stat().st_mode | 0o755)
        for dep in linked_deps(source):
            resolved = resolve_dep(dep, source)
            if resolved is None:
                continue
            queue.append((resolved, resolved.name))

    for source, name in seen.items():
        target = destination / name
        for dep in linked_deps(source):
            resolved = resolve_dep(dep, source)
            if resolved is None:
                continue
            mapped_name = seen[resolved]
            subprocess.run(
                [
                    "install_name_tool",
                    "-change",
                    dep,
                    f"@loader_path/{mapped_name}",
                    str(target),
                ],
                check=True,
            )
        if name.endswith(".dylib"):
            subprocess.run(
                ["install_name_tool", "-id", f"@loader_path/{name}", str(target)],
                check=True,
            )
        subprocess.run(
            ["codesign", "--force", "--sign", "-", str(target)],
            check=False,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )

    print(f"bundled {len(seen)} files into {destination}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
