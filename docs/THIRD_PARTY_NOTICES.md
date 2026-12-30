# Third-party notices and release constraints

Lore's own source code is licensed under **CC BY-NC-SA 4.0**, Copyright © 2026
Panagiotis Smponias. Prebuilt release installers are distributed under
AGPL-3.0 because they include PyMuPDF; see [`../BINARY-LICENSING.md`](../BINARY-LICENSING.md).
This file summarizes runtime assets and dependencies that need
separate notices or a distribution decision. The authoritative component list
is [`../THIRD_PARTY_LICENSES.md`](../THIRD_PARTY_LICENSES.md), and the bundled
license texts live in [`../licenses/`](../licenses/).

## PyMuPDF / MuPDF

The Python sidecar uses **PyMuPDF 2.2** (`pymupdf==2.2`), which is licensed
under **AGPL-3.0 or the Artifex commercial license**; `pymupdf==2.2` also
requires `pymupdf-layout` and `pymupdf4llm`, which carry the same terms. The
self-contained Windows and macOS installers include standalone Python 3.12
(PSF License) and PyMuPDF 2.2 with its Python dependencies. Those prebuilt
installers are distributed as a combined work under **AGPL-3.0**
(`licenses/AGPL-3.0.txt`) and ship their pinned dependency locks and collected
Python notices under `licenses/python-stack/`. See `docs/LICENSING.md`,
`BINARY-LICENSING.md` and `licenses/PyMuPDF-AGPL-NOTICE.txt`.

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
The license text is `licenses/tessdata_fast-LICENSE.txt`. Both self-contained
installers also include the Tesseract 5 binary and its runtime libraries
(Apache-2.0/BSD-style licenses; on macOS under
`Contents/Resources/tesseract`, on Windows under `tesseract\`). Extra/custom language data can
still be fetched with `scripts/fetch-tessdata.sh` or `scripts/fetch-tessdata.ps1`.

## Engines

`llama.cpp` / `llama-server` is **MIT** licensed (Copyright (c) 2023-2026 The
ggml authors); its license text is `licenses/llama.cpp-LICENSE.txt`. The Windows
installer bundles the pinned CPU runtime under `tools\llama`; optional CUDA 13 /
CUDA 12 runtime binaries are downloaded on demand by the in-app runtime installer
from the pinned catalog in `crates/lore-core/assets/runtimes.json`. The Apple
Silicon (arm64) macOS bundle includes the pinned Metal runtime under
`Lore.app/Contents/MacOS/tools/llama`; Intel Macs are no longer supported.
Tesseract is Apache-2.0 (Leptonica BSD-2-Clause); its bundled `tessdata_fast`
language data is Apache-2.0.

## Models and source material

Lore does **not** bundle model weights, publisher PDFs, vault data or generated
media. Model weights retain their own licenses and are downloaded by the user;
the default official PaddleOCR-VL 1.8 BF16 GGUF and the legacy PaddleOCR-VL 1.6
Q8 entry are Apache-2.0. Publisher and teacher materials are private user data
and must not be committed or redistributed with Lore.

## Rust and Python dependencies

The Rust dependency audit is documented in `docs/DEPENDENCIES.md`. The Python
sidecar has one pinned required dependency (`pymupdf==2.2`, which pulls
`pymupdf-layout` and `pymupdf4llm`); the bundled installers add Docling 2.159.1
and its dependencies from the pinned `sidecar/requirements-bundle-*.txt` lock
files and collect their notices under `licenses/python-stack/`. See
`BINARY-LICENSING.md`.
