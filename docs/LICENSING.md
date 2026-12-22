# Licensing and distribution

Copyright © 2026 Panagiotis Smponias.

Lore's own source code is licensed under **CC BY-NC-SA 4.0** (see `LICENSE`
and `NOTICE`). Commercial use requires a separate written license; see
`COMMERCIAL.md`. Contributions are accepted under `CLA.md`.

Releases published up to and including v1.0.12 keep the MIT OR Apache-2.0
terms they were published with for anyone who received them. New releases use
the terms below.

## Prebuilt releases: AGPL-3.0

The tag workflow publishes the Windows installer and the macOS DMG/zip on the
GitHub Releases page. Both self-contained packages bundle standalone
Python 3.12.16 (PSF License), PyMuPDF 2.2 together with `pymupdf-layout` and
`pymupdf4llm`, Docling 2.159.1 and their Python dependencies, Tesseract 5 with
its runtime libraries, Apache-2.0 `tessdata_fast` language data
(`sidecar/tessdata`), sidecar source, docs, license texts and notices, plus the
pinned llama.cpp runtime (CPU on Windows, Metal on Apple Silicon macOS).

PyMuPDF, `pymupdf-layout` and `pymupdf4llm` are licensed under AGPL-3.0 or an
Artifex commercial license. Because those prebuilt packages include them, each
prebuilt release is distributed as a combined work under **AGPL-3.0** (full
text: `licenses/AGPL-3.0.txt`). Lore's own code at the matching release tag is
additionally offered under AGPL-3.0 to recipients of those binaries. See
`BINARY-LICENSING.md` for the Corresponding Source and rebuild instructions.

GGUF model weights, Docling model weights, vault data and publisher material
are not bundled in release packages. Optional CUDA 13/CUDA 12 Windows runtimes
are downloaded on demand from **Models**.

## Pinned bundled Python stack

`scripts/package-macos.sh` and `scripts/package-windows.ps1` install the
bundled Python stack from the pinned lock files:

- `sidecar/requirements-bundle-macos-arm64.txt`
- `sidecar/requirements-bundle-win-x64.txt`

At build time both scripts write the exact installed environment and the
collected third-party license files into `licenses/python-stack/` inside the
bundle, using `scripts/collect_python_licenses.py`.

## Bundled licensing files

The Windows staging (`scripts/package-windows.ps1`) and the macOS bundle
(`scripts/package-macos.sh`) both ship:

- `LICENSE`, `NOTICE`, `COMMERCIAL.md`, `CLA.md`, `THIRD_PARTY_LICENSES.md`,
  `BINARY-LICENSING.md`, `README.md`;
- `licenses/`: `AGPL-3.0.txt`, `PyMuPDF-AGPL-NOTICE.txt`, Inter OFL, egui
  default-font licenses (UFL/OFL/MIT/Bitstream Vera), llama.cpp MIT,
  `tessdata_fast` Apache-2.0, Python PSF and the generated `python-stack/`
  notices;
- `docs/` including `LICENSING.md` and `THIRD_PARTY_NOTICES.md`.

The Inno Setup installer shows the generated `RELEASE-LICENSING.txt` on its
license page. The macOS staging directory also carries `RELEASE-LICENSING.txt`
and `RUN-MACOS.txt`.

## Source runs

Source runs install third-party dependencies yourself (pip, Tesseract, optional
Docling). They remain under their own licenses. See `THIRD_PARTY_LICENSES.md`,
`docs/THIRD_PARTY_NOTICES.md`, `docs/DEPENDENCIES.md` and `licenses/`.
