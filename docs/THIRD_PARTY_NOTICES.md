# Third-party notices and release constraints

Lore's own source code is **MIT OR Apache-2.0**, Copyright © 2026 Panagiotis
Smponias. This file summarizes runtime assets and dependencies that need
separate notices or a distribution decision. The authoritative component list
is [`../THIRD_PARTY_LICENSES.md`](../THIRD_PARTY_LICENSES.md), and the bundled
license texts live in [`../licenses/`](../licenses/).

## PyMuPDF / MuPDF

The Python sidecar uses **PyMuPDF 2.2** (`pymupdf==2.2`), which is licensed
under **AGPL-3.0 or the Artifex commercial license**. The Windows installer
does not bundle Python or PyMuPDF/MuPDF; PyMuPDF is installed separately by the
user. The self-contained Apple Silicon macOS bundle includes standalone Python
3.12 (PSF License, `licenses/python-PSF-LICENSE.txt`) and PyMuPDF 2.2 with its
Python dependencies for private/self-contained use. Sharing that bundle
requires complying with AGPL-3.0 or obtaining an Artifex commercial license;
see `docs/LICENSING.md` and `licenses/PyMuPDF-AGPL-NOTICE.txt`.

The same applies to any MuPDF shared libraries installed alongside it.

## Fonts

- `InterVariable.ttf` (`crates/lore-app/assets/InterVariable.ttf`) is licensed
  under the **SIL Open Font License 1.1**; the bundled license text is
  `licenses/Inter-OFL.txt`.
- egui's default fonts bundle **Ubuntu Light** (Ubuntu Font Licence 1.0),
  **Noto Emoji** (OFL 1.1), **Hack** (MIT plus Bitstream Vera terms) and
  **emoji-icon-font** (MIT). Their license texts are bundled in
  `licenses/egui-fonts-UFL.txt`, `licenses/egui-fonts-OFL.txt`,
  `licenses/egui-fonts-Hack.txt`, and
  `licenses/egui-fonts-emoji-icon-MIT.txt`.

`scripts/package-windows.ps1` copies these files into the Windows stage and the
Inno Setup installer installs them with the app; `scripts/package-macos.sh`
copies them into `Lore.app/Contents/Resources/`. Preserve these notices and the
applicable font licenses when distributing a binary.

## Tesseract language data

`sidecar/tessdata/` bundles the Apache-2.0 `tessdata_fast` 4.1.0 German,
English and orientation data (`deu`, `eng`, `osd`) plus Tesseract config files.
The license text is `licenses/tessdata_fast-LICENSE.txt`. On macOS the bundle
also includes the Tesseract 5 binary and its relocatable third-party dylibs
(Apache-2.0/BSD-style licenses; package metadata stays in the bundled
`Contents/Resources/python` and `Contents/Resources/tesseract`). On Windows
Tesseract is installed separately by the user. Extra/custom language data can
still be fetched with `scripts/fetch-tessdata.sh` or `scripts/fetch-tessdata.ps1`.

## Engines

`llama.cpp` / `llama-server` is **MIT** licensed (Copyright (c) 2023-2026 The
ggml authors); its license text is `licenses/llama.cpp-LICENSE.txt`. Windows
runtime binaries are downloaded on demand by the in-app runtime installer from
the pinned catalog in `crates/lore-core/assets/runtimes.json`. The Apple
Silicon macOS bundle includes the pinned Metal runtime under
`Lore.app/Contents/MacOS/tools/llama`. Tesseract is Apache-2.0 (Leptonica
BSD-2-Clause); its bundled `tessdata_fast` language data is Apache-2.0.

## Models and source material

Lore does **not** bundle model weights, publisher PDFs, vault data or generated
media. Model weights retain their own licenses and are downloaded by the user.
Publisher and teacher materials are private user data and must not be committed
or redistributed with Lore.

## Rust and Python dependencies

The Rust dependency audit is documented in `docs/DEPENDENCIES.md`. The Python
sidecar has one pinned required dependency (`pymupdf==2.2`); Docling and its
model/runtime dependencies are installed on demand in a separate environment
and retain their own terms.
