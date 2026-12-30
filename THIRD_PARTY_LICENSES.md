# Third-Party Components & Licenses

Lore's own source code is licensed under **CC BY-NC-SA 4.0** (see `LICENSE`,
`NOTICE`, `COMMERCIAL.md` and `CLA.md`). Prebuilt release installers that bundle
PyMuPDF are distributed as a combined work under **AGPL-3.0** — see
`BINARY-LICENSING.md`. The following third-party components are used at
runtime, embedded in the binaries, or downloaded on demand. License texts
referenced here are bundled in [`licenses/`](licenses/) and copied into the
Windows installer and the macOS app bundle.

## Bundled release runtime stack (distributed under AGPL-3.0)

`scripts/package-windows.ps1` and `scripts/package-macos.sh` install the
bundled Python stack from the pinned lock files
(`sidecar/requirements-bundle-win-x64.txt` and
`sidecar/requirements-bundle-macos-arm64.txt`) and ship:

- standalone Python 3.12.16 (python-build-standalone, PSF License —
  `licenses/python-PSF-LICENSE.txt`),
- PyMuPDF 2.2, `pymupdf-layout` 2.2 and `pymupdf4llm` 2.2 (AGPL-3.0 or Artifex
  commercial — `licenses/AGPL-3.0.txt`, `licenses/PyMuPDF-AGPL-NOTICE.txt`),
- their Python dependencies (including ONNX Runtime, NumPy and others),
- Docling 2.159.1 with PyTorch and its Python dependencies,
- Tesseract 5 with its runtime libraries (5.5.5 Homebrew dylibs on macOS, 5.5.3
  Windows DLLs; Apache-2.0/BSD-style licenses),
- the Apache-2.0 `tessdata_fast` 4.1.0 language data, and
- the MIT llama.cpp runtime (Windows x64 CPU build under `tools/llama`; Apple
  Silicon macOS Metal build under `Contents/MacOS/tools/llama`).

At build time `scripts/collect_python_licenses.py` writes the exact installed
package list and collected license files to `licenses/python-stack/` inside the
bundle (alongside the pinned `requirements-bundle.txt`). GGUF model weights are
not bundled; optional Windows CUDA 13/CUDA 12 runtimes are downloaded on demand
from the Models screen.

## Tesseract language data

- **Files:** `sidecar/tessdata/deu.traineddata`, `eng.traineddata`,
  `osd.traineddata`, `configs/tsv`
- **Upstream:** `tesseract-ocr/tessdata_fast` tag `4.1.0`
  (<https://github.com/tesseract-ocr/tessdata_fast>)
- **License:** Apache License 2.0 — `licenses/tessdata_fast-LICENSE.txt`
- **Distribution:** bundled in the repository and copied into release packages
  under `sidecar/tessdata/`. The self-contained release installers also bundle
  the Tesseract 5 binary and its runtime libraries (Apache-2.0; Leptonica
  BSD-2-Clause). Source runs may install Tesseract separately (Homebrew on macOS
  or the UB Mannheim installer on Windows).

## PyMuPDF / MuPDF

- **Component:** Python sidecar dependency `pymupdf==2.2` (`sidecar/requirements.txt`)
- **License:** GNU Affero General Public License v3.0 (AGPL-3.0) or Artifex
  commercial license; the same applies to `pymupdf-layout` 2.2 and
  `pymupdf4llm` 2.2, which `pymupdf==2.2` requires
- **Upstream:** <https://github.com/pymupdf/PyMuPDF>
- **Distribution:** installed separately for source runs (`scripts/setup-macos.sh`
  or pip) and bundled into the self-contained Windows installer and Apple
  Silicon macOS bundle. Those prebuilt releases are distributed as a combined
  work under AGPL-3.0 (`licenses/AGPL-3.0.txt`); see `BINARY-LICENSING.md` for
  the Corresponding Source and pinned `licenses/python-stack/` contents.
- **Notice:** `licenses/PyMuPDF-AGPL-NOTICE.txt` and `docs/LICENSING.md`.

## Fonts

### Inter

- **File:** `crates/lore-app/assets/InterVariable.ttf`
- **Copyright:** Copyright 2016 The Inter Project Authors
  (<https://github.com/rsms/inter>)
- **License:** SIL Open Font License, Version 1.1
- **License text:** `licenses/Inter-OFL.txt`

### egui / epaint default fonts

Bundled by `egui`/`epaint` (`epaint_default_fonts` 0.33.3):

- **Ubuntu Light** — Ubuntu Font Licence 1.0 — `licenses/egui-fonts-UFL.txt`
- **Noto Emoji Regular** — SIL Open Font License 1.1 —
  `licenses/egui-fonts-OFL.txt`
- **Hack Regular** — MIT License, plus Bitstream Vera License for the DejaVu
  portions — `licenses/egui-fonts-Hack.txt`
- **emoji-icon-font** — MIT License (Copyright (c) 2014 John Slegers) —
  `licenses/egui-fonts-emoji-icon-MIT.txt`

## Engines

### llama.cpp / llama-server

- **License:** MIT — Copyright (c) 2023-2026 The ggml authors
- **Upstream:** <https://github.com/ggml-org/llama.cpp>
- **Distribution:** the prebuilt release installers include the pinned CPU
  runtime on Windows (`tools\llama`) and the Metal runtime in the Apple Silicon
  macOS bundle (`Contents/MacOS/tools/llama`). Optional CUDA 13/CUDA 12
  Windows runtimes are downloaded on demand by the in-app runtime installer
  (`crates/lore-core/assets/runtimes.json`) into Lore's per-user application
  data folder (`%LOCALAPPDATA%\Lore\runtimes\llama`). The runtime binaries are
  fetched from the pinned ggml-org releases at build time, not committed in
  this repository.
- **License text:** `licenses/llama.cpp-LICENSE.txt`

## Models

Model weights are not bundled with Lore. They are downloaded on demand from
their pinned Hugging Face repositories and retain their own licenses (for
example Qwen Apache-2.0, Gemma 4 Apache-2.0, BGE MIT). The default OCR model,
official PaddleOCR-VL 1.8 BF16 GGUF, and the legacy third-party PaddleOCR-VL
1.6 Q8 entry are Apache-2.0. The in-app catalog
(`crates/lore-core/assets/models.json`) records each model's source and
license. See `docs/MODELS.md`.

## Rust and Python dependencies

- Rust workspace dependency locks are recorded in `Cargo.lock`; the security
  and unmaintained-crate audit is documented in `docs/DEPENDENCIES.md`.
- The Python sidecar has one pinned required dependency (`pymupdf==2.2` in
  `sidecar/requirements.txt`); Docling 2.159.1 and its Python dependencies are
  bundled into the self-contained installers and installed separately for source
  runs; they retain their own terms.

## Publisher and source material

Lore does not bundle publisher PDFs, vault data, or generated media. Publisher
and teacher materials are private user data and must not be committed or
redistributed with Lore.
