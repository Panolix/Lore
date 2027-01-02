# Lore

<p align="center">
  <img src="crates/lore-app/assets/lore.png" width="120" alt="Lore icon">
</p>

Lore turns a folder of teaching materials into a local, citable knowledge base for lesson-planning agents. You manage the library in a native desktop app; an AI agent searches it through a read-only CLI or MCP server and retrieves original passages, tables and images with their source position.

Local files are the master copy and SQLite is a rebuildable cache. No account, cloud service or daemon is required.

[![Source: CC BY-NC-SA 4.0](https://img.shields.io/badge/Source-CC_BY--NC--SA_4.0-blue.svg)](https://creativecommons.org/licenses/by-nc-sa/4.0/)
[![Installers: AGPL-3.0](https://img.shields.io/badge/Installers-AGPL--3.0-blue.svg)](BINARY-LICENSING.md)
[![CI](https://github.com/Panolix/Lore/actions/workflows/ci.yml/badge.svg)](https://github.com/Panolix/Lore/actions/workflows/ci.yml)
![Platform](https://img.shields.io/badge/Platform-Windows%20%7C%20macOS%20%28Apple%20Silicon%29%20%7C%20Linux-blue.svg)

**[Download the latest release](https://github.com/Panolix/Lore/releases/latest)**

**Current release: v1.5.5** — [release notes](docs/releases/v1.5.5.md)

## Screenshots

<p align="center">
  <img src="docs/screenshots/library.webp" width="880" alt="Lore Library view showing six demo teaching materials with subject, grade and status tags">
</p>

**Library** — every material appears as a cover card with page and passage counts, a Ready status pill, subject, grade and language tags, and a quick-actions menu.

<table align="center">
  <tr>
    <td align="center" width="50%">
      <img src="docs/screenshots/search.webp" alt="Lore search results for ambition with source snippets and the selected passage" width="100%"><br>
      <b>Search &amp; citations</b><br>
      <sub>Keyword + semantic search with reranking: hit cards show the source material, page position and match strength, while the reading pane keeps the full passage and citation at hand.</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/screenshots/book-detail.webp" alt="Lore book detail view showing the original source page beside extracted OCR text for Macbeth: Power and Ambition" width="100%"><br>
      <b>Book detail &amp; page reader</b><br>
      <sub>Read pages beside the original <b>Source image</b>, browse extracted text and figures, review summaries, and edit chapter boundaries in the <b>Structure</b> tab.</sub>
    </td>
  </tr>
</table>

<p align="center">
  <img src="docs/screenshots/catalog.webp" width="720" alt="Lore catalog view grouping chapters from six demo materials by subject and grade">
</p>

**Cross-book catalog** — group chapters from every material into one browsable catalog by subject and grade, with page ranges and optional topic summaries.

*(Screenshots use a fictional demo library of six original teaching materials.)*

## What it does

- **Native desktop app.** English/German interface with cover-card Library, quick-actions menu, full-text/semantic Search, Book view, review queue, cross-book Catalog, Health, Jobs, Models and Settings, in a Rust/egui window matching the Charcoal Studio suite UI (FolioScan & TeacherPro).
- **Book reader, structure and review.** Open any material to read pages beside the original **Source image**, browse extracted text and figures, review summaries, tags and metadata suggestions, and edit chapter boundaries in the **Structure** tab. Source overlays reflect current rescue and correction data, and saved corrections keep embeddings in sync.
- **PDF, Office and image import.** PDF/text extraction with Docling or PyMuPDF + Tesseract, plus native DOCX, PPTX and PNG/JPEG/TIFF/BMP import through Docling, and optional **FolioScan** sidecar handoff (accepts both `folioscan` and legacy `textbook-scanner` producers). Original formats and table structure are preserved.
- **Citable retrieval.** Content-addressed passages with citations that distinguish PDF pages, Word sections, slides and images; exercise labels, deterministic outline section hints (`get_outline`) and solution links when detected; source media (figures, tables, captions, numbered cues and photo credits) delivered with context.
- **Search and organization.** Keyword or hybrid retrieval, optional reranking with out-of-domain abstention, fielded query tokens (`kind:`, `role:`, `page:`), spread/page bundles, filters for subject, grade, material type, curriculum nodes and book, virtual subject/grade categories, and export of subject/grade-scoped bundles. Material-type-aware unit classification (textbook, worksheet, answer key, slides), canonical section roles, title-aware ranking for natural-language questions, acronym/compound expansion, and omission of front-matter, table-of-contents and form noise from ordinary agent searches.
- **Cross-book catalog.** Group chapters from every material into one browsable catalog by subject and grade, with page ranges and optional topic summaries.
- **OCR rescue & grounded enrichment.** **PaddleOCR-VL 1.8 BF16** default rescue OCR (with PaddleOCR-VL 1.6 Q8 selectable), **formula-loss rescue** enabled by default, OCR-only triage signals for degraded scans, grounded **Inventory / Visible text / Search use** figure descriptions, and reviewable tags, captions and summaries. Corrections and vector text hashes prevent stale embeddings.
- **Local models.** Optional embedding, reranker, rescue OCR and enrichment models run through llama.cpp with a **hardware-adaptive router memory budget** (`Auto` / `Custom` / `Unlimited`, or `LORE_ROUTER_MEMORY_BUDGET_MB`). An in-app runtime installer handles pinned CUDA 13, CUDA 12 and CPU builds on Windows and Metal builds on macOS (Apple Silicon only; Intel Macs are not supported) with resumable verified downloads.
- **Read-only CLI and MCP.** Scriptable JSON commands and a stdio MCP server for lesson-planning agents, with the same filters and citation guarantees.
- **Backups and safety.** Checksummed export/import, manifest-verified backups, journaled proposal decisions, path-confined vault storage, persistent extraction checkpoints and explicit recovery for interrupted operations.

## Requirements

- Rust 1.92+ (edition 2024)
- **macOS bundle (Apple Silicon):** `Lore.app` is self-contained. It bundles standalone Python 3.12 with PyMuPDF 2.2 and Docling 2.159.1 (the pinned `sidecar/requirements-bundle-macos-arm64.txt` lock), Tesseract 5 with relocatable dylibs, Apache-2.0 `tessdata_fast` language data (`deu`, `eng`, `osd`, configs in `sidecar/tessdata`), and the pinned llama.cpp Metal runtime. You only need to download GGUF model weights from the **Models** screen; Docling model weights download on first Office/image import.
- **Windows installer:** also self-contained for the extraction stack — `package-windows.ps1` bundles standalone Python 3.12 with PyMuPDF 2.2 + Docling 2.159.1 (the pinned `sidecar/requirements-bundle-win-x64.txt` lock), Tesseract 5.5.3 with DLLs (language data ships in `sidecar/tessdata`), and the pinned llama.cpp CPU runtime under `tools\llama`. Optional CUDA 13/CUDA 12 llama.cpp builds and GGUF models are downloaded from the **Models** screen.
- **Source runs:** Python 3.11+ for the sidecar (`python -m pip install -r sidecar\requirements.txt`, or `bash scripts/setup-macos.sh` on macOS), Tesseract 5 for OCR (`brew install tesseract` on macOS or the UB Mannheim installer on Windows), and optional Docling (`scripts/install-docling.ps1 -Persist` or `bash scripts/install-docling.sh`). The llama.cpp runtime and GGUF models are managed from the **Models** screen.
- Linux builds need X11/Wayland/GL development headers (see the `Linux build dependencies` step in `.github/workflows/ci.yml`).

## Installation

Prebuilt installers are attached to [Releases](https://github.com/Panolix/Lore/releases):

| Platform | Installer |
| --- | --- |
| Windows x64 | `Lore-<version>-windows-x64-setup.exe` — per-user Inno Setup wizard |
| macOS (Apple Silicon) | `Lore-<version>-macos-arm64.dmg` — drag `Lore.app` into Applications |

Both packages bundle the extraction stack: the Windows installer includes Python, PyMuPDF, Docling, Tesseract and the llama.cpp CPU runtime and downloads optional CUDA 13/CUDA 12 runtimes from **Models**; the Apple Silicon macOS bundle includes its Python/PyMuPDF/Docling/Tesseract/llama.cpp Metal stack. GGUF models are downloaded from **Models** on both platforms. Linux can be built from source.

Builds are unsigned or ad-hoc signed, so Windows SmartScreen and macOS Gatekeeper may request confirmation on first launch. The prebuilt installers bundle PyMuPDF and are distributed under AGPL-3.0; see [docs/LICENSING.md](docs/LICENSING.md) and [BINARY-LICENSING.md](BINARY-LICENSING.md), plus the [v1.5.3 release notes](docs/releases/v1.5.3.md).

## Quick start

### macOS

```bash
bash scripts/setup-macos.sh
cargo run -p lore-cli -- --vault ./vault init
cargo run -p lore-cli -- --vault ./vault doctor
cargo run -p lore-cli -- --vault ./vault add material.pdf --subject English --grade 7 --type worksheet
cargo run -p lore-app
```

Build the self-contained app bundle and DMG with `bash scripts/package-macos.sh`; it writes `dist/Lore-<version>-macos-arm64.dmg` (drag Lore.app to Applications). Move `Lore.app` to Applications, open it, and download GGUF models from **Models**. No Python, Tesseract or Homebrew setup is needed on the target Mac.

### Windows

```powershell
cargo run -p lore-cli -- --vault ./vault init
cargo run -p lore-cli -- --vault ./vault doctor
cargo run -p lore-cli -- --vault ./vault add material.pdf --subject English --grade 7 --type worksheet
cargo run -p lore-app
```

Optional hybrid search (same syntax on macOS and Windows):

```bash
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
cargo audit # optional local check (blocking in CI)
```

Sidecar tests: `PYTHONPATH=sidecar python -B -m unittest discover -s sidecar/lore_extract -p 'test_*.py'` (in PowerShell, set `$env:PYTHONPATH = 'sidecar'` first).

Benchmarks: `scripts/extraction_benchmark.py` (Docling/PyMuPDF/OCR A/B over PDF page ranges) and `scripts/ocr_scan_benchmark.py` (ground-truth OCR scan scoring). See [docs/BENCHMARKS.md](docs/BENCHMARKS.md) for methodology, results and findings, and [docs/VALIDATION.md](docs/VALIDATION.md) for end-to-end format/workflow/scale validation. Retrieval regression gate: put `*.jsonl` evaluation sets in `<vault>/eval/` and run `python3 scripts/eval_gate.py --vault <vault> --min-recall 0.95 --min-mrr 0.9 --min-negative-accuracy 0.8` (tests: `python3 -m unittest scripts/test_eval_gate.py`).

## Documentation

- [Product overview](docs/PRODUCT.md) · [Formats and citations](docs/FORMATS.md) · [MCP](docs/MCP.md) · [Models](docs/MODELS.md) · [Media](docs/MEDIA.md)
- [Architecture](docs/ARCHITECTURE.md) · [OCR tuning](docs/OCR_TUNING.md) · [Benchmarks](docs/BENCHMARKS.md) · [Model upgrade audit 2026-12-30](docs/MODEL_UPGRADE_AUDIT_2026-12-30.md) · [Figure grounding](docs/FIGURE_GROUNDING_2026-12-30.md) · [Sealed holdout](docs/SEALED_HOLDOUT_2026-12-30.md) · [Reranker cascade](docs/RERANKER_CASCADE_2026-12-30.md) · [Quality audit 2026-12-28](docs/QUALITY_AUDIT_2026-12-28.md) · [Release process](docs/RELEASE.md) · [Licensing](docs/LICENSING.md) · [History](docs/HISTORY.md)
- [Release notes v1.5.5](docs/releases/v1.5.5.md) · [Release notes v1.5.4](docs/releases/v1.5.4.md) · [Release notes v1.5.3](docs/releases/v1.5.3.md) · [Release notes v1.5.2](docs/releases/v1.5.2.md) · [Release notes v1.5.1](docs/releases/v1.5.1.md) · [Release notes v1.5.0](docs/releases/v1.5.0.md) · [Release notes v1.4.2](docs/releases/v1.4.2.md) · [Release notes v1.4.1](docs/releases/v1.4.1.md) · [Release notes v1.4.0](docs/releases/v1.4.0.md)
- [Future improvement roadmap](docs/ROADMAP.md)
- [Third-party notices](docs/THIRD_PARTY_NOTICES.md) · [Third-party licenses](THIRD_PARTY_LICENSES.md)

## License

Source code is licensed under **CC BY-NC-SA 4.0**; see [LICENSE](LICENSE), [NOTICE](NOTICE), [COMMERCIAL.md](COMMERCIAL.md) and [CLA.md](CLA.md). Copyright © 2026 Panagiotis Smponias. Third-party license texts are in [`licenses/`](licenses/). Prebuilt Windows and macOS installers bundle PyMuPDF 2.2, `pymupdf-layout` and `pymupdf4llm` (AGPL-3.0 or Artifex commercial) and are distributed as a combined work under **AGPL-3.0** — see [BINARY-LICENSING.md](BINARY-LICENSING.md) and [docs/LICENSING.md](docs/LICENSING.md). Releases published up to and including v1.0.12 keep MIT OR Apache-2.0 for anyone who received them.
