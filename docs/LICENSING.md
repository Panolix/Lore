# Licensing and distribution

Lore's source code is **MIT OR Apache-2.0**, at the recipient's option.
`LICENSE` and `LICENSE-MIT` contain the standard MIT text; `LICENSE-APACHE`
contains the Apache alternative. Cargo manifests retain the SPDX expression;
see `NOTICE` and `THIRD_PARTY_LICENSES.md`.

Copyright © 2026 Panagiotis Smponias.

Unless explicitly stated otherwise, contributions intentionally submitted for
inclusion are dual-licensed as above, without additional terms or conditions.
Publisher material and model weights are not covered by Lore's source license.

## Release and dependency policy (v1.8.4)

Lore's repository and source code are public under MIT OR Apache-2.0. Windows
installers produced by the tag workflow are published on the GitHub Releases
page. The installer contains the Rust binaries (`lore.exe`, `lore-app.exe`),
the Python sidecar source and install helper scripts, docs, license texts and
notices. It does **not** bundle a Python interpreter, PyMuPDF/MuPDF wheels,
llama.cpp runtime binaries, model weights, Tesseract, a vault or publisher
material.

PyMuPDF (`pymupdf==2.2`) is a separately installed user dependency of the PDF
extraction sidecar. It is dual-licensed by Artifex under AGPL-3.0 or a
commercial license. Because no PyMuPDF binaries are redistributed in Lore's
release packages, users who install it are responsible for complying with its
license for their use. Before any future release bundles Python, PyMuPDF or
other AGPL components, choose a compliant path first: full AGPL-3.0 distribution
(complete corresponding source and notices, no extra restrictions on the
AGPL-covered work), an Artifex commercial license, or a permissively licensed
replacement with extraction revalidation. Model weights and publisher materials
retain their own licenses and are never bundled.

## Bundled licensing files

`scripts/package-windows.ps1` copies `LICENSE`, `LICENSE-APACHE`, `LICENSE-MIT`,
`NOTICE`, `THIRD_PARTY_LICENSES.md`, `licenses/` (Inter OFL, egui default-font
licenses, llama.cpp MIT, PyMuPDF AGPL notice), and the `docs/` notices into the
Windows stage; the Inno Setup installer installs them with the app and shows
`LICENSE` on its license page. The installer and staged folder contain **no
Python interpreter, bundled llama.cpp runtime, model weights, Tesseract, vault
or publisher material**; the llama.cpp runtime is downloaded on demand from the
pinned runtime catalog.

The source repository remains MIT OR Apache-2.0, with optional user-installed
dependencies governed by their own licenses. See
[`THIRD_PARTY_LICENSES.md`](../THIRD_PARTY_LICENSES.md),
[`licenses/`](../licenses/), [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md),
and [`DEPENDENCIES.md`](DEPENDENCIES.md).
