# Third-party notices and release constraints

Lore's own source code is **MIT OR Apache-2.0**, Copyright © 2026 Panagiotis
Smponias. This file summarizes runtime assets and dependencies that need
separate notices or a distribution decision. The authoritative component list
is [`../THIRD_PARTY_LICENSES.md`](../THIRD_PARTY_LICENSES.md), and the bundled
license texts live in [`../licenses/`](../licenses/).

## PyMuPDF / MuPDF

The Python sidecar uses **PyMuPDF 2.2** (`pymupdf==2.2`), which is licensed
under **AGPL-3.0 or the Artifex commercial license**. Lore's release installers
do not bundle a Python interpreter or PyMuPDF/MuPDF; PyMuPDF is installed
separately by the user, who is responsible for complying with its license. If a
future build bundles PyMuPDF, choose a compliant AGPL-3.0, commercial, or
replacement route first. See `docs/LICENSING.md` and
`licenses/PyMuPDF-AGPL-NOTICE.txt`.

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
Inno Setup installer installs them with the app. Preserve these notices and the
applicable font licenses when distributing a binary.

## Engines

`llama.cpp` / `llama-server` is **MIT** licensed (Copyright (c) 2023-2026 The
ggml authors); its license text is `licenses/llama.cpp-LICENSE.txt`. The
Windows runtime binaries are downloaded on demand by the in-app runtime
installer from the pinned catalog in `crates/lore-core/assets/runtimes.json` and
are not committed or bundled in the installer.

## Models and source material

Lore does **not** bundle model weights, publisher PDFs, vault data or generated
media. Model weights retain their own licenses and are downloaded by the user.
Publisher and teacher materials are private user data and must not be committed
or redistributed with Lore.

## Rust and Python dependencies

The Rust dependency audit is documented in `docs/DEPENDENCIES.md`. The Python
sidecar has one pinned required dependency (`pymupdf==2.2`); Docling and its
model/runtime dependencies are installed separately and retain their own terms.
