# Third-party notices and release constraints

Lore's own source code is **MIT OR Apache-2.0**. This file covers runtime assets
and dependencies that need separate notices or a distribution decision.

## PyMuPDF / MuPDF

The Python sidecar uses **PyMuPDF 2.2** (`pymupdf`), which is licensed under
**AGPL-3.0 or the Artifex commercial license**. A distributed application that
includes or depends on PyMuPDF may carry AGPL obligations. **Do not redistribute
a Lore binary or portable package containing or requiring PyMuPDF until that
decision is resolved.** See `docs/LICENSING.md`.

The same applies to any MuPDF shared libraries installed alongside it.

## Fonts

- `InterVariable.ttf` is licensed under the **SIL Open Font License 1.1**.
- egui's default fonts bundle Ubuntu Light (**Ubuntu Font License 1.0**),
  Noto Emoji (OFL), Hack (MIT) and emoji-icon-font (MIT).

Preserve these notices and the applicable font licenses when distributing a
binary. The source repository includes the Inter font asset under its license.

## Models and source material

Lore does **not** bundle model weights, publisher PDFs, vault data or generated
media. Model weights retain their own licenses and are downloaded by the user.
Publisher and teacher materials are private user data and must not be committed
or redistributed with Lore.

## Rust and Python dependencies

The Rust dependency audit is documented in `docs/DEPENDENCIES.md`. The Python
sidecar has one pinned required dependency (`pymupdf==2.2`); Docling and its
model/runtime dependencies are installed separately and retain their own terms.
