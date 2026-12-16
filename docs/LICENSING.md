# Licensing and distribution

Lore's source code is **MIT OR Apache-2.0**, at the recipient's option.
`LICENSE` and `LICENSE-MIT` contain the standard MIT text; `LICENSE-APACHE`
contains the Apache alternative. Cargo manifests retain the SPDX expression;
see `NOTICE` and `THIRD_PARTY_LICENSES.md`.

Copyright © 2026 Panagiotis Smponias.

Unless explicitly stated otherwise, contributions intentionally submitted for
inclusion are dual-licensed as above, without additional terms or conditions.
Publisher material and model weights are not covered by Lore's source license.

## Release and dependency policy (v1.9.0)

Lore's repository and source code are public under MIT OR Apache-2.0. Windows
installers and macOS app zips (`Lore.app`) produced by the tag workflow are
published on the GitHub Releases page. The Windows installer contains the Rust
binaries (`lore.exe`, `lore-app.exe`), sidecar source, install helper scripts,
bundled Apache-2.0 Tesseract language data (`sidecar/tessdata`), docs, license
texts and notices; it leaves Python, PyMuPDF, Tesseract and llama.cpp to the
user. The self-contained Apple Silicon macOS bundle additionally bundles
standalone Python 3.12 (PSF License), PyMuPDF 2.2 and its Python dependencies,
Docling 2.158.0 and its Python dependencies, Tesseract 5 with relocatable
dylibs, and the llama.cpp Metal runtime. Neither release package bundles GGUF
model weights, a vault or publisher material.

PyMuPDF (`pymupdf==2.2`) is dual-licensed by Artifex under AGPL-3.0 or a
commercial license. In the self-contained macOS bundle it is included for
private/self-contained use and the source repository remains available to the
owner. **Before sharing that macOS installer with anyone else**, choose a
compliant path first: full AGPL-3.0 distribution (complete corresponding source
and notices, no extra restrictions on the AGPL-covered work), an Artifex
commercial license, or a permissively licensed replacement with extraction
revalidation. Model weights and publisher materials retain their own licenses
and are never bundled in release packages.

## Bundled licensing files

`scripts/package-windows.ps1` copies `LICENSE`, `LICENSE-APACHE`, `LICENSE-MIT`,
`NOTICE`, `THIRD_PARTY_LICENSES.md`, `licenses/` (Inter OFL, egui default-font
licenses, llama.cpp MIT, tessdata_fast Apache-2.0, Python PSF, PyMuPDF AGPL
notice), and the `docs/` notices into the Windows stage; the Inno Setup installer installs them with the app and shows
`LICENSE` on its license page. `scripts/package-macos.sh` copies the same files
plus the macOS setup scripts into `Lore.app/Contents/Resources/`. The Windows
installer and staged folder contain **no Python interpreter, bundled llama.cpp
runtime, model weights, Tesseract binary, vault or publisher material**; the
macOS bundle contains the bundled Python/PyMuPDF/Docling/Tesseract/llama.cpp
stack plus language data as described above, but still no model weights, vault
or publisher material. German/English OCR language data ships in
`sidecar/tessdata` under Apache-2.0 in all packages.

The source repository remains MIT OR Apache-2.0, with optional user-installed
dependencies governed by their own licenses. See
[`THIRD_PARTY_LICENSES.md`](../THIRD_PARTY_LICENSES.md),
[`licenses/`](../licenses/), [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md),
and [`DEPENDENCIES.md`](DEPENDENCIES.md).
