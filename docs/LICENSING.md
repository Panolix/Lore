# Licensing and distribution

Lore's source code is **MIT OR Apache-2.0**, at the recipient's option.
`LICENSE` and `LICENSE-MIT` contain the standard MIT text; `LICENSE-APACHE`
contains the Apache alternative. Cargo manifests retain the SPDX expression;
see `NOTICE` and `THIRD_PARTY_LICENSES.md`.

Copyright © 2026 Panagiotis Smponias.

Unless explicitly stated otherwise, contributions intentionally submitted for
inclusion are dual-licensed as above, without additional terms or conditions.
Publisher material and model weights are not covered by Lore's source license.

## Release and dependency policy (v1.0.11)

Lore's repository and source code are public under MIT OR Apache-2.0. The Windows installer and macOS DMG (`Lore.app`) produced by the tag workflow are
published on the GitHub Releases page. Both self-contained installers bundle
standalone Python 3.12.16 (PSF License), PyMuPDF 2.2 and its Python
dependencies, Docling 2.159.1 and its Python dependencies, Tesseract 5 with its
runtime libraries, Apache-2.0 `tessdata_fast` language data
(`sidecar/tessdata`), sidecar source, docs, license texts and notices. The
Windows installer bundles the pinned llama.cpp CPU runtime under `tools\llama`;
the Apple Silicon (arm64) macOS bundle includes the Metal runtime. CUDA 13/CUDA 12
Windows runtimes and all GGUF model weights download on demand from **Models**.
Neither release package bundles GGUF model weights, a vault or publisher material.
Intel Macs are no longer supported.

PyMuPDF (`pymupdf==2.2`) is dual-licensed by Artifex under AGPL-3.0 or a
commercial license. It is included in these self-contained installers for
private/self-contained use and the source repository remains available to the
owner. **Before sharing either installer with anyone else**, choose a compliant
path first: full AGPL-3.0 distribution (complete corresponding source and
notices, no extra restrictions on the AGPL-covered work), an Artifex commercial
license, or a permissively licensed replacement with extraction revalidation.
Model weights and publisher materials retain their own licenses and are never
bundled in release packages.

## Bundled licensing files

`scripts/package-windows.ps1` copies `LICENSE`, `LICENSE-APACHE`, `LICENSE-MIT`,
`NOTICE`, `THIRD_PARTY_LICENSES.md`, `licenses/` (Inter OFL, egui default-font
licenses, llama.cpp MIT, tessdata_fast Apache-2.0, Python PSF, PyMuPDF AGPL
notice), and the `docs/` notices into the Windows stage; the Inno Setup installer installs them with the app and shows
`LICENSE` on its license page. `scripts/package-macos.sh` copies the same files
plus the macOS setup scripts into `Lore.app/Contents/Resources/`. The self-contained
Windows and macOS packages contain the bundled Python/PyMuPDF/Docling/Tesseract
stack plus language data as described above (and the llama.cpp Metal runtime on
macOS), but still no GGUF model weights, vault or publisher material.
German/English OCR language data ships in `sidecar/tessdata` under Apache-2.0 in
all packages.

The source repository remains MIT OR Apache-2.0, with optional user-installed
dependencies governed by their own licenses. See
[`THIRD_PARTY_LICENSES.md`](../THIRD_PARTY_LICENSES.md),
[`licenses/`](../licenses/), [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md),
and [`DEPENDENCIES.md`](DEPENDENCIES.md).
