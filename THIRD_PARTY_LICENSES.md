# Third-Party Components & Licenses

Lore itself is licensed under **MIT OR Apache-2.0** (see `LICENSE`,
`LICENSE-MIT`, `LICENSE-APACHE`, and `NOTICE`). The following third-party
components are used at runtime, embedded in the binaries, or downloaded on
demand. License texts referenced here are bundled in [`licenses/`](licenses/)
and copied into the Windows application/installer and the macOS app bundle.

## Bundled macOS runtime stack (private/self-contained builds)

`scripts/package-windows.ps1` and `scripts/package-macos.sh` bundle the
following for private/self-contained use: standalone Python 3.12.16
(python-build-standalone, PSF License — `licenses/python-PSF-LICENSE.txt`),
PyMuPDF 2.2 and its Python dependencies (including `pymupdf-layout`,
`pymupdf4llm`, ONNX Runtime, NumPy and others; metadata/licenses remain in the
bundled `site-packages/*.dist-info`), Docling 2.159.1 with PyTorch 2.15.0 and
its Python dependencies (licenses in `*.dist-info` inside the bundle),
Tesseract 5 with its runtime libraries (5.5.5 Homebrew dylibs on macOS, 5.5.3
Windows DLLs; Apache-2.0/BSD-style licenses), the Apache-2.0 `tessdata_fast`
4.1.0 language data, and the MIT llama.cpp runtime (Windows x64 CPU build under
`tools/llama`; Apple Silicon macOS Metal build under `Contents/MacOS/tools/llama`).
GGUF model weights are not bundled; optional Windows CUDA 13/CUDA 12 runtimes
are downloaded on demand from the Models screen.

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
  commercial license
- **Upstream:** <https://github.com/pymupdf/PyMuPDF>
- **Distribution:** installed separately for source runs (`scripts/setup-macos.sh`
  or pip) and bundled into the self-contained Windows and Apple Silicon macOS
  installers for private/self-contained use.
- **Notice:** AGPL/commercial terms apply to redistributed applications that
  include PyMuPDF. Before sharing either installer, choose a compliant
  AGPL-3.0 distribution (complete corresponding source and notices, no extra
  restrictions on the AGPL-covered work), an Artifex commercial license, or a
  permissive-replacement path. See `licenses/PyMuPDF-AGPL-NOTICE.txt` and
  `docs/LICENSING.md`.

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
- **Distribution:** pinned prebuilt Windows binaries (CUDA/CPU) and macOS
  Metal binaries are downloaded on demand by the in-app runtime installer
  (`crates/lore-core/assets/runtimes.json`) into Lore's per-user application
  data folder (`%LOCALAPPDATA%\Lore\runtimes\llama` on Windows,
  `~/Library/Application Support/Lore/runtimes/llama` on macOS); they are not
  committed in this repository or bundled in release packages.
- **License text:** `licenses/llama.cpp-LICENSE.txt`

## Models

Model weights are not bundled with Lore. They are downloaded on demand from
their pinned Hugging Face repositories and retain their own licenses (for
example Qwen Apache-2.0, Gemma Terms of Use, BGE MIT). The in-app catalog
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
