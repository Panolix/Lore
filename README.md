# Lore

<p align="center">
  <img src="crates/lore-app/assets/lore.png" width="120" alt="Lore icon">
</p>

Lore turns a folder of teaching materials into a local, citable knowledge base for lesson-planning agents. You manage the library in a native desktop app; an AI agent searches it through a read-only CLI or MCP server and retrieves original passages, tables and images with their source position.

Local files are the master copy and SQLite is a rebuildable cache. No account, cloud service or daemon is required.

**Current release: v1.8.4** — [release notes](docs/releases/v1.8.4.md)

## What it does

- **Native desktop app** — library browsing, page reader, search, review queue, catalog, health, jobs, models and settings in a Rust/egui window.
- **PDF, Office and image import** — PDF/text extraction with Docling or PyMuPDF + Tesseract, plus native DOCX, PPTX and PNG/JPEG/TIFF/BMP import through Docling. Original formats and table structure are preserved.
- **Citable retrieval** — content-addressed passages with citations that distinguish PDF pages, Word sections, slides and images; exercise labels and solution links when detected; source media (figures, tables, captions) delivered with context.
- **Search and organization** — keyword or hybrid retrieval, optional reranking, filters for subject, grade, material type, curriculum nodes and book, virtual subject/grade categories, and export of subject/grade-scoped bundles.
- **Reviewable enrichment** — optional tags, captions, summaries and media-description drafts reviewed in the app before use; corrections and vector text hashes prevent stale embeddings.
- **Local models** — optional embedding, reranker and enrichment models run through llama.cpp; an in-app runtime installer handles pinned CUDA 13, CUDA 12 and CPU builds with resumable verified downloads.
- **Read-only CLI and MCP** — scriptable JSON commands and a stdio MCP server for lesson-planning agents, with the same filters and citation guarantees.
- **Backups and safety** — checksummed export/import, manifest-verified backups, journaled proposal decisions, path-confined vault storage and explicit recovery for interrupted operations.

## Requirements

- Rust 1.92+ (edition 2024)
- Python 3.11+ with sidecar dependencies (`python -m pip install -r sidecar/requirements.txt`)
- Tesseract 5 with `deu` and `eng` language data (`scripts/fetch-tessdata.ps1` on Windows)
- Optional: Docling for Office/image import (`scripts/install-docling.ps1 -Persist`), and local GGUF models via the in-app llama.cpp runtime installer
- Windows is the primary tested platform; Linux builds need X11/Wayland/GL development headers (see the `Linux build dependencies` step in `.github/workflows/ci.yml`).

## Installation

Windows installers are built by the `v*` tag workflow and attached to [Releases](https://github.com/Panolix/Lore/releases). Builds are unsigned; verify `SHA256SUMS.txt` where provided. The installer does not bundle Python or PyMuPDF; PDF extraction needs a locally installed Python with `pymupdf` (see [docs/LICENSING.md](docs/LICENSING.md)). See the [v1.8.4 release notes](docs/releases/v1.8.4.md).

## Quick start

```powershell
cargo run -p lore-cli -- --vault ./vault init
cargo run -p lore-cli -- --vault ./vault doctor
cargo run -p lore-cli -- --vault ./vault add material.pdf --subject English --grade 7 --type worksheet
cargo run -p lore-app
```

Optional hybrid search:

```powershell
cargo run -p lore-cli -- --vault ./vault models pull qwen3-embedding-4b-q4
cargo run -p lore-cli -- --vault ./vault embed
cargo run -p lore-cli -- --vault ./vault search "passive voice" --hybrid --no-rerank --json
```

PDF extraction uses Docling when installed and PyMuPDF/Tesseract otherwise; the extractor can be chosen per book. DOCX, PPTX and images always use Docling. See [docs/FORMATS.md](docs/FORMATS.md) for the citation contract and limits.

## Agent access

CLI JSON is the simple local interface; MCP is optional and read-only.

```bash
lore --vault ./vault search "passive voice" --book <slug> --json
lore --vault ./vault unit <chunk_id> --json
lore --vault ./vault media <book> --id <media_id> --json
lore --vault ./vault serve
```

MCP search accepts filters such as `{"query":"passive voice","subject":"English","grade":7,"kind":"exercise","limit":8}`. Keyword search is the default; pass `"hybrid": true` to use the installed embedding model. See [docs/MCP.md](docs/MCP.md).

## Storage and safety

A vault contains `vault.json`, per-material `book.json`, extracted blocks/chunks, sources/images and optional reviews/summaries/tags. `.lore/state.sqlite` is derived and can be rebuilt with `lore rescan` — exclude `.lore/` from live sync. Backups copy only master files with a `manifest.sha256`. Keep publisher materials private.

## Development

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build -p lore-app --locked
```

Sidecar tests: `PYTHONPATH=sidecar python -B -m unittest discover -s sidecar/lore_extract -p 'test_*.py'` (in PowerShell, set `$env:PYTHONPATH = 'sidecar'` first).

## Documentation

- [Product overview](docs/PRODUCT.md) · [Formats and citations](docs/FORMATS.md) · [MCP](docs/MCP.md) · [Models](docs/MODELS.md) · [Media](docs/MEDIA.md)
- [Architecture](docs/ARCHITECTURE.md) · [OCR tuning](docs/OCR_TUNING.md) · [Release process](docs/RELEASE.md) · [Licensing](docs/LICENSING.md) · [History](docs/HISTORY.md)
- [Release notes v1.8.4](docs/releases/v1.8.4.md)
- [Third-party notices](docs/THIRD_PARTY_NOTICES.md) · [Third-party licenses](THIRD_PARTY_LICENSES.md)

## License

Source code is dual-licensed under **MIT OR Apache-2.0**; see [LICENSE](LICENSE), [LICENSE-MIT](LICENSE-MIT) and [LICENSE-APACHE](LICENSE-APACHE). Copyright © 2026 Panagiotis Smponias. Third-party license texts are in [`licenses/`](licenses/). The optional PyMuPDF dependency is not bundled in the Windows installer and is governed by AGPL-3.0 or the Artifex commercial license when installed separately — see [docs/LICENSING.md](docs/LICENSING.md) before redistributing modified builds that bundle it.
