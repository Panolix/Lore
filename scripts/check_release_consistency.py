#!/usr/bin/env python3
"""Verify that release metadata across the repository agrees.

Usage:
    python scripts/check_release_consistency.py [--tag v1.2.3]

Checked sources:
- Cargo.toml `[workspace.package]` version
- sidecar/pyproject.toml `[project]` version
- sidecar/lore_extract/__init__.py `__version__`
- installer/Lore.iss `AppVersion`
- crates/lore-cli/src/mcp.rs `MCP_VERSION` and `#[tool_handler(version = ...)]`
- Docling pin across sidecar/pyproject.toml, crates/lore-extract/src/setup.rs, scripts/install-docling.{ps1,sh}
- docs/releases/v<version>.md exists
- README.md advertises the current version and links its release notes
- optional --tag (v<version>) matches the workspace version
"""

from __future__ import annotations

import argparse
import os
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def _section(text: str, header: str) -> str:
    match = re.search(rf"(?ms)^{re.escape(header)}\s*(.*?)(?=^\[|\Z)", text)
    return match.group(1) if match else ""


def _version_in_section(text: str, header: str) -> str | None:
    match = re.search(r'(?m)^\s*version\s*=\s*"([^"]+)"', _section(text, header))
    return match.group(1) if match else None


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--tag", default=None, help="release tag to validate, e.g. v1.2.3"
    )
    args = parser.parse_args()
    tag = args.tag
    if tag is None and os.environ.get("GITHUB_REF", "").startswith("refs/tags/"):
        tag = os.environ.get("GITHUB_REF_NAME")

    errors: list[str] = []

    cargo = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
    version = _version_in_section(cargo, "[workspace.package]")
    if not version:
        errors.append("Cargo.toml: missing [workspace.package] version")
        version = ""

    if version:
        pyproject = (ROOT / "sidecar" / "pyproject.toml").read_text(encoding="utf-8")
        py_version = _version_in_section(pyproject, "[project]")
        if py_version != version:
            errors.append(
                f"sidecar/pyproject.toml version {py_version!r} != Cargo.toml {version!r}"
            )

        init_py = (ROOT / "sidecar" / "lore_extract" / "__init__.py").read_text(
            encoding="utf-8"
        )
        init_match = re.search(r'(?m)^__version__\s*=\s*"([^"]+)"', init_py)
        init_version = init_match.group(1) if init_match else None
        if init_version != version:
            errors.append(
                f"sidecar/lore_extract/__init__.py __version__ {init_version!r} != Cargo.toml {version!r}"
            )

        iss = (ROOT / "installer" / "Lore.iss").read_text(encoding="utf-8-sig")
        iss_match = re.search(r'(?m)^\s*#define\s+AppVersion\s+"([^"]+)"', iss)
        iss_version = iss_match.group(1) if iss_match else None
        if iss_version != version:
            errors.append(
                f"installer/Lore.iss AppVersion {iss_version!r} != Cargo.toml {version!r}"
            )

        mcp = (ROOT / "crates" / "lore-cli" / "src" / "mcp.rs").read_text(
            encoding="utf-8"
        )
        mcp_match = re.search(
            r'(?m)^\s*const\s+MCP_VERSION\s*:\s*&str\s*=\s*"([^"]+)"\s*;', mcp
        )
        mcp_version = mcp_match.group(1) if mcp_match else None
        if mcp_version != version:
            errors.append(
                f"crates/lore-cli/src/mcp.rs MCP_VERSION {mcp_version!r} != Cargo.toml {version!r}"
            )
        handler_match = re.search(
            r'(?s)#\[tool_handler\([^]]*?version\s*=\s*"([^"]+)"', mcp
        )
        handler_version = handler_match.group(1) if handler_match else None
        if handler_version != version:
            errors.append(
                f"crates/lore-cli/src/mcp.rs #[tool_handler(version)] {handler_version!r} != Cargo.toml {version!r}"
            )

        py_docling = re.search(r'docling==([0-9][0-9.]*)', pyproject)
        expected_docling = py_docling.group(1) if py_docling else None
        setup_rs = (ROOT / "crates" / "lore-extract" / "src" / "setup.rs").read_text(
            encoding="utf-8"
        )
        setup_docling = re.search(
            r'(?m)^\s*pub\s+const\s+DOCLING_VERSION\s*:\s*&str\s*=\s*"([^"]+)"',
            setup_rs,
        )
        if not expected_docling or (setup_docling.group(1) if setup_docling else None) != expected_docling:
            errors.append(
                f"crates/lore-extract/src/setup.rs DOCLING_VERSION "
                f"{(setup_docling.group(1) if setup_docling else None)!r} != sidecar/pyproject.toml {expected_docling!r}"
            )
        ps1_docling = re.search(
            r"(?m)\$DoclingVersion\s*=\s*'([0-9][0-9.]*)'",
            (ROOT / "scripts" / "install-docling.ps1").read_text(encoding="utf-8"),
        )
        if (ps1_docling.group(1) if ps1_docling else None) != expected_docling:
            errors.append(
                f"scripts/install-docling.ps1 DoclingVersion "
                f"{(ps1_docling.group(1) if ps1_docling else None)!r} != sidecar/pyproject.toml {expected_docling!r}"
            )
        sh_docling = re.search(
            r'(?m)^DOCLING_VERSION="([0-9][0-9.]*)"',
            (ROOT / "scripts" / "install-docling.sh").read_text(encoding="utf-8"),
        )
        if (sh_docling.group(1) if sh_docling else None) != expected_docling:
            errors.append(
                f"scripts/install-docling.sh DOCLING_VERSION "
                f"{(sh_docling.group(1) if sh_docling else None)!r} != sidecar/pyproject.toml {expected_docling!r}"
            )

        release_notes = ROOT / "docs" / "releases" / f"v{version}.md"
        if not release_notes.is_file():
            errors.append(f"missing release notes: docs/releases/v{version}.md")

        readme = (ROOT / "README.md").read_text(encoding="utf-8")
        if f"**Current release: v{version}**" not in readme:
            errors.append(f"README.md does not advertise 'Current release: v{version}'")
        if f"docs/releases/v{version}.md" not in readme:
            errors.append(f"README.md does not link docs/releases/v{version}.md")

    if tag:
        tag_version = tag[1:] if tag.startswith("v") else tag
        if tag_version != version:
            errors.append(f"tag {tag!r} does not match Cargo.toml version {version!r}")

    if errors:
        for error in errors:
            print(f"release consistency error: {error}", file=sys.stderr)
        return 1
    print(f"release metadata consistent: v{version}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
