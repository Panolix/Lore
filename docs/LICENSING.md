# Licensing and distribution

Lore's source code remains **MIT OR Apache-2.0**, at the recipient's option.
`LICENSE`/`LICENSE-MIT` contain the standard MIT text; `LICENSE-APACHE` contains
the Apache alternative. Cargo manifests retain the SPDX expression.

Unless explicitly stated otherwise, contributions intentionally submitted for
inclusion are dual-licensed as above, without additional terms or conditions.
Publisher material and model weights are not covered by Lore's source license.

## Open release decision

PyMuPDF/MuPDF use AGPL or commercial licensing. A permissive license for Lore's
own code does not remove obligations attached to a distributed application that
uses them. Private local development is not a decision to ship an installer.

Before distribution choose a compliant AGPL distribution approach, a commercial
license, or a replacement, and check the actual bundled dependency graph. Using
Docling does not by itself establish that every PDF dependency is permissively
licensed. Obtain appropriate legal guidance for the intended distribution.

No AGPL conversion, commercial purchase or replacement was authorized/performed
in this continuation. Model card/source licenses must also be checked before sharing.

## Current release candidate

`scripts/package-windows.ps1` builds a Windows portable folder and zip. It copies
the binaries, sidecar source, docs and notices, but **no Python interpreter,
llama.cpp runtime, models, vault or publisher material**. The generated
`RELEASE-CANDIDATE.txt` marks it **private, not for redistribution** until this
decision is resolved. The release artifact has been smoke-tested locally; that is
not a licensing decision.

The three public-release paths remain:

1. distribute under AGPL-3.0 with complete corresponding source and notices;
2. obtain an Artifex commercial license for PyMuPDF/MuPDF;
3. replace PyMuPDF with a permissive PDF/rendering stack and revalidate extraction.

The source repository itself remains MIT OR Apache-2.0. See
[`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md) and
[`DEPENDENCIES.md`](DEPENDENCIES.md).
