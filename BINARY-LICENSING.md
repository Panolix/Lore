# Licensing of Lore releases

Copyright © 2026 Panagiotis Smponias.

Lore's own source code in this repository is licensed under
**CC BY-NC-SA 4.0** (see `LICENSE` and `NOTICE`).

## Prebuilt installers and bundles: AGPL-3.0

The self-contained release builds (the Windows installer
`Lore-<version>-windows-x64-setup.exe`, the Apple Silicon macOS disk image
`Lore-<version>-macos-arm64.dmg` and the staged portable folder/app) bundle
standalone Python 3.12, **PyMuPDF 2.2**, `pymupdf-layout 2.2`,
`pymupdf4llm 2.2`, Docling 2.159.1 and their Python dependencies.
PyMuPDF/MuPDF are licensed by Artifex under **AGPL-3.0** or a commercial
license.

Those prebuilt releases are therefore distributed as a combined work under the
**GNU Affero General Public License v3.0** (AGPL-3.0). The full license text is
in `licenses/AGPL-3.0.txt`.

### Corresponding source

For a prebuilt release tagged `v<version>`, the Corresponding Source is:

- this repository at the matching tag
  (`https://github.com/Panolix/Lore/tree/v<version>`), including the sidecar
  source, `scripts/package-macos.sh`, `scripts/package-windows.ps1`,
  `scripts/collect_python_licenses.py`, `installer/Lore.iss`, `licenses/` and
  the `docs/` notices;
- the pinned Python stack for that platform:
  `sidecar/requirements-bundle-macos-arm64.txt` or
  `sidecar/requirements-bundle-win-x64.txt` (also copied into the bundle under
  `licenses/python-stack/`), and the frozen package list written there at
  build time;
- the upstream source of the pinned components (Python 3.12.16
  python-build-standalone, PyMuPDF/MuPDF, `pymupdf-layout`, `pymupdf4llm`,
  Docling and its dependencies, Tesseract 5, llama.cpp, and the fonts). Each
  component remains under its own license; license texts and notices are
  collected in `licenses/` and `licenses/python-stack/` in the built bundle.
  `licenses/python-stack/license-inventory.txt` records, per distribution,
  which license files were copied and which packages ship no license file of
  their own (their metadata remains in `METADATA.txt`). Packaging fails if an
  identified license file cannot be located or copied.

You can rebuild the bundled Python environment from the pinned lock file with
`<bundled-python> -m pip install -r licenses/python-stack/requirements-bundle.txt`;
the rest of the build is `scripts/package-macos.sh` on macOS or
`scripts/package-windows.ps1` plus `scripts/build-installer.ps1` on Windows.

For recipients of those prebuilt binaries, Lore's own code at the matching tag
is **additionally offered under AGPL-3.0** as part of that combined work, in
addition to CC BY-NC-SA 4.0. Nothing in this repository grants rights to the
"Lore" name or logo (see `NOTICE`). Model weights, vault data and publisher
materials are not included in any release.

## Source builds

When you run Lore from source, `pip install -r sidecar/requirements.txt`
downloads PyMuPDF and its dependencies from PyPI into your own Python
environment. In that setup you receive PyMuPDF directly from its authors under
AGPL-3.0 or the Artifex commercial license; Lore's own source code remains
under CC BY-NC-SA 4.0.

## No warranty

Prebuilt releases and source are provided "AS IS", without warranty of any
kind. See `LICENSE`, `licenses/AGPL-3.0.txt` and `THIRD_PARTY_LICENSES.md`.
