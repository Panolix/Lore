# Folio

Folio turns a folder of teaching PDFs into a **citable, inspectable knowledge base**
for lesson-planning agents. It is the source layer underneath
[TeacherPro](https://github.com/Panolix/TeacherPro): TeacherPro plans lessons,
Folio supplies the material and the page references.

No cloud, no account, no server. A vault is a normal folder you can copy, sync
or put on a USB stick.

## Status

Phase 0 (foundation) is working end to end:

- Native Rust desktop app (egui + wgpu, Metal/DX12), styled as a sibling of TeacherPro.
- Vault with plain-file master data; SQLite is a rebuildable cache.
- PDF ingestion through a Python sidecar: text, per-page stats, rendered page images.
- Library, book detail with pipeline stages and editable metadata, live job list,
  hardware/sidecar diagnostics.
- CLI for headless ingestion and diagnostics.

Not built yet: figure captioning, chunking, summaries, embeddings, retrieval, MCP.

## Requirements

| | |
|---|---|
| Rust | 1.88+ (edition 2024) |
| Python | 3.10+ with `pymupdf` (`python -m pip install pymupdf`) |
| GPU | Optional. CUDA on Windows, Metal on Apple Silicon, CPU everywhere |

The app finds the sidecar automatically and falls back to a system Python.
Set `FOLIO_PYTHON` to force an interpreter, or create `sidecar/.venv` to isolate it.

## Quick start

```bash
# 1. Create a vault and remember it
cargo run -p folio-cli -- --vault ./vault init

# 2. Add a PDF (copies it into the vault, extracts text + page images)
cargo run -p folio-cli -- --vault ./vault add book.pdf \
    --subject mathematics --grade 6 --language de

# 3. Check the environment
cargo run -p folio-cli -- --vault ./vault doctor

# 4. Open the app
cargo run -p folio-app
```

`folio init` stores the vault path in the platform config
(`%APPDATA%\Folio\config.toml`, `~/Library/Application Support/Folio/config.toml`).
Without it, the app uses `FOLIO_VAULT`, then `~/Documents/Folio`.

You can also drag PDFs onto the window.

## Vault layout

```
vault/
  folio.toml                  # per-vault settings and model choices
  books/
    <slug>/
      meta.json               # produced by the extractor
      source.pdf
      book.md                 # page markers: <!-- folio:page N -->
      pages.jsonl             # per-page chars, needs_ocr, dimensions
      pages/page-0001.png
  catalog/                    # later: CATALOG.md, catalog.json
  .folio/
    state.sqlite              # books, stages, jobs — delete to rebuild
    index/                    # later: LanceDB + Tantivy
```

**The vault is the product.** `.folio/` is disposable: deleting it costs time,
never data. Every chunk will carry book, page and source hash.

## Architecture

```
folio/
  crates/
    folio-core/      domain, vault layout, SQLite state, config, hardware detection
    folio-extract/   sidecar protocol, process management, ingest pipeline
    folio-cli/       headless commands (`folio`)
    folio-app/       egui desktop app
  sidecar/           Python extraction (`folio_extract`)
docs/ARCHITECTURE.md  product brief and design principles
```

The sidecar speaks JSONL on stdout and writes files; it holds no state.

```json
{"event":"start","pages":312,"backend":"pymupdf","tool":"pymupdf 2.1"}
{"event":"progress","page":17,"total":312}
{"event":"warn","page":88,"code":"no_text","message":"only 12 characters on page 88"}
{"event":"done","pages":312,"chars":482001,"images":312,"markdown":"book.md"}
```

Extraction runs PyMuPDF today. PaddleOCR-VL slots in behind the same contract for
scans; nothing above the sidecar changes.

## Platform notes

- **Windows + NVIDIA**: build machine. CUDA inference arrives with the `cuda` feature.
- **macOS Apple Silicon**: consume machine. Metal for inference; extraction is CPU-only,
  so convert large batches on the PC and sync the vault.
- Rendering uses wgpu (DX12 on Windows, Metal on macOS).
- `eframe` is pinned to `0.33.3`, the last release before `App::update` was replaced
  by `App::logic`/`App::ui`. Upgrading is a contained change in `folio-app`.

## Roadmap

| Phase | Deliverable |
|---|---|
| 0 ✅ | Workspace, vault, SQLite, PyMuPDF sidecar, library + detail UI, jobs |
| 1 | Figure crops, chunking with exercise boundaries, `chunks.jsonl` |
| 2 | LanceDB + Tantivy index, search screen, MCP server (`rmcp`) |
| 3 | `llama-cpp-2` backend behind `cuda`/`metal` features, VLM captioning |
| 4 | TOC-based summary tree, catalog, evaluation set |
| 5 | Packaging, signing, Mac sync, review workflow for flagged pages |

## Development

```bash
cargo test            # core + protocol tests
cargo fmt
cargo build -p folio-app
```

Debug-only entry points for UI work:

```powershell
$env:FOLIO_DEBUG_SCREEN="settings"      # library | jobs | settings
$env:FOLIO_DEBUG_SELECT_FIRST="1"       # open the first book
```

## Licence

MIT OR Apache-2.0. Converted book content remains the copyright of its publisher;
this tool is for personal, local use.
