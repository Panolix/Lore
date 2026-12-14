# Licensing and distribution

Lore's source code is **MIT OR Apache-2.0**, at the recipient's option.
`LICENSE` and `LICENSE-MIT` contain the standard MIT text; `LICENSE-APACHE`
contains the Apache alternative. Cargo manifests retain the SPDX expression;
see `NOTICE` and `THIRD_PARTY_LICENSES.md`.

Copyright © 2026 Panagiotis Smponias.

Unless explicitly stated otherwise, contributions intentionally submitted for
inclusion are dual-licensed as above, without additional terms or conditions.
Publisher material and model weights are not covered by Lore's source license.

## Current private-release policy (v1.8.2)

Lore is a **private local application** owned by the user, kept on a private
GitHub repository. Private Windows installers and builds are released on that
private repository for the owner's use only; they are **not for redistribution**
and must not be published outside the private repository. PyMuPDF/MuPDF AGPL
obligations are accepted for that private use.

The generated `RUN.txt`/`PRIVATE-BUILD.txt` and the installer continue to mark
the artifact as **private, not for redistribution**. If Lore is ever shared,
sold or published publicly, revisit the options below first.

## Open public-distribution decision

PyMuPDF/MuPDF use AGPL or commercial licensing. A permissive license for Lore's
own code does not remove obligations attached to a distributed application that
uses them. Private local development and private owner releases are not a
decision to publish publicly.

Before public distribution choose a compliant AGPL distribution approach, a
commercial license, or a replacement, and check the actual bundled dependency
graph. Using Docling does not by itself establish that every PDF dependency is
permissively licensed. Obtain appropriate legal guidance for the intended
distribution.

No AGPL conversion, commercial purchase or replacement was authorized/performed.
Model card/source licenses must also be checked before sharing.

## Bundled licensing files

`scripts/package-windows.ps1` copies `LICENSE`, `LICENSE-APACHE`, `LICENSE-MIT`,
`NOTICE`, `THIRD_PARTY_LICENSES.md`, `licenses/` (Inter OFL, egui default-font
licenses, llama.cpp MIT, PyMuPDF AGPL notice), and the `docs/` notices into the
Windows stage; the Inno Setup installer installs them with the app and shows
`LICENSE` on its license page. The installer and staged folder contain **no
Python interpreter, bundled llama.cpp runtime, model weights, Tesseract, vault
or publisher material**; the llama.cpp runtime is downloaded on demand from the
pinned runtime catalog.

Public distribution would require one of the license paths above. The source
repository itself remains MIT OR Apache-2.0. See
[`THIRD_PARTY_LICENSES.md`](../THIRD_PARTY_LICENSES.md),
[`licenses/`](../licenses/), [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md),
and [`DEPENDENCIES.md`](DEPENDENCIES.md).
