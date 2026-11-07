# Folio

Folio turns a folder of teaching PDFs into a **citable, inspectable knowledge base**
for lesson-planning agents. It is the source layer underneath
[TeacherPro](https://github.com/Panolix/TeacherPro): TeacherPro plans lessons,
Folio supplies the material and the page references.

No cloud, no account, no server. A vault is a normal folder you can copy, sync
or put on a USB stick.

## Status

Working end to end on Windows, macOS and Linux:

- Native Rust desktop app (egui + wgpu), styled as a sibling of TeacherPro.
- Vault with plain-file master data; SQLite is a rebuildable cache.
- PDF ingestion through a Python sidecar: text, blocks with geometry, page images,
  figure crops, repeated header/footer removal, heading detection.
- Block-based chunking with page ranges, exercise/solution classification and a
  stable `chunks.jsonl`.
- Keyword search (SQLite FTS5 + BM25) with type and book filters, and an
  "agent context" panel showing exactly what a tool would receive.
- Library table with per-book counts and sorting, book detail with text, chunk
  and figure inspectors, live jobs, and a sectioned settings screen.
- Per-book `stages.json` so the vault explains itself without the cache.

Not built yet: figure captioning, summaries, embeddings, reranking, MCP serving.

## Requirements

| | |
|---|---|
| Rust | 1.88+ (edition 2024) |
| Python | 3.10+ with `pymupdf` (`python -m pip install pymupdf`) |
| GPU | Optional. CUDA on Windows, Metal on Apple Silicon, Vulkan/CPU on Linux |

The app finds the sidecar automatically and falls back to a system Python.
Set `FOLIO_PYTHON` to force an interpreter, or create `sidecar/.venv` to isolate it.

### Linux

Build dependencies (Ubuntu/Debian):

```bash
sudo apt install libxkbcommon-dev libx11-dev libxcursor-dev libxrandr-dev \
  libxi-dev libwayland-dev libgl1-mesa-dev pkg-config
```

Runtime notes:

- File dialogs use the XDG desktop portal (`xdg-desktop-portal`, usually already
  installed with your desktop).
- wgpu picks a Vulkan or OpenGL adapter automatically. If the window fails to
  start on a headless or VM setup, force a backend with `WGPU_BACKEND=gl`.
- "Open folder" uses `xdg-open`.

Packaging files live in `packaging/` (`folio.desktop`, `folio.svg`). A typical
install is:

```bash
cargo build --release -p folio-app
sudo install -Dm755 target/release/folio-app /usr/local/bin/folio-app
sudo install -Dm644 packaging/folio.desktop /usr/share/applications/folio.desktop
sudo install -Dm644 packaging/folio.svg /usr/share/icons/hicolor/scalable/apps/folio.svg
```

CI builds and tests on Ubuntu, Windows and macOS (`.github/workflows/ci.yml`).

## Quick start

```bash
# 1. Create a vault and remember it
cargo run -p folio-cli -- --vault ./vault init

# 2. Add a PDF (copies it into the vault, extracts, chunks and indexes it)
cargo run -p folio-cli -- --vault ./vault add book.pdf \
    --subject mathematics --grade 6 --language de

# 3. Check the environment
cargo run -p folio-cli -- --vault ./vault doctor

# 4. Search from the terminal
cargo run -p folio-cli -- --vault ./vault search "gemeinsamer Nenner"

# 5. Open the app
cargo run -p folio-app
```

`folio init` stores the vault path in the platform config
(`%APPDATA%\Folio\config.toml`, `~/Library/Application Support/Folio/config.toml`,
`~/.config/folio/config.toml`). Without it, the app uses `FOLIO_VAULT`, then
`~/Documents/Folio`.

You can also drag PDFs onto the window.

## Vault layout

```
vault/
  folio.toml                  # per-vault settings, models, UI scale
  books/
    <slug>/
      meta.json               # extractor metadata
      stages.json             # self-describing stage manifest
      source.pdf
      blocks.jsonl            # canonical layout blocks with bbox + order
      pages.jsonl             # per-page stats, tier, needs_ocr
      book.md                 # generated view of the blocks
      pages/page-0001.png
      figures/p0002-f01.png
      figures.json
      chunks.jsonl
  catalog/                    # later: CATALOG.md, catalog.json, topics.json
  .folio/
    state.sqlite              # books, stages, jobs, FTS index — delete to rebuild
```

**The vault is the product.** `.folio/` is disposable: deleting it costs time,
never data. Chunk files are written atomically (temp file, then rename), and
`blocks.jsonl` keeps the geometry that `book.md` cannot.

## What stays out of Git

Only the application belongs in this repository. Never commit:

- `vault/` — your books, page images and extracted publisher content
- `testdata/` — fixtures derived from real books
- window screenshots, which can contain whole pages
- `sidecar/.venv`

`.gitignore` enforces these. `.gitattributes` normalises line endings to LF so a
vault written on Windows reads identically on macOS and Linux.

Sync the **source** with Git; sync the **vault** with Syncthing, a USB drive or a
plain folder copy. They have different size, privacy and conflict properties.

## Architecture

```
folio/
  crates/
    folio-core/      domain, vault layout, SQLite, config, chunker, hardware
    folio-extract/   sidecar protocol, process management, ingest pipeline
    folio-cli/       headless commands (`folio`)
    folio-app/       egui desktop app
  sidecar/           Python extraction (`folio_extract`)
  docs/              architecture, review response
```

The sidecar speaks JSONL on stdout and writes files; it holds no state.

```json
{"event":"start","pages":312,"backend":"pymupdf","tool":"pymupdf 2.1"}
{"event":"progress","page":17,"total":312}
{"event":"warn","page":88,"code":"no_text","message":"only 12 characters on page 88"}
{"event":"done","pages":312,"chars":482001,"images":312,"figures":42,"markdown":"book.md"}
```

Extraction runs PyMuPDF today. PaddleOCR-VL slots in behind the same contract for
scans; nothing above the sidecar changes.

## Interface

- Bundled **Inter** for all proportional text; the UI scale is adjustable in
  Settings → Interface (100–150%) and persists per vault.
- Table numbers use the monospace face so columns align.
- Reading panes are capped at a comfortable measure (~760 px) instead of running
  the full width of the window.
- Keyboard: `Ctrl/⌘ K` search, `Ctrl/⌘ O` add a book, `Ctrl/⌘ 1/2/3` library,
  jobs, settings, `↑/↓` browse books, `Esc` close.
- Custom-painted rows expose accessibility labels through AccessKit.

## Platform notes

- **Windows + NVIDIA**: build machine. CUDA inference arrives with the `cuda` feature.
- **macOS Apple Silicon**: consume machine. Metal for inference; extraction is CPU-only,
  so convert large batches on the PC and sync the vault.
- **Linux**: X11 and Wayland are enabled by default in eframe 0.33; `rfd` uses the
  XDG portal, so no GTK development packages are required.
- Rendering uses wgpu (DX12 on Windows, Metal on macOS, Vulkan/GL on Linux).
- `eframe` is pinned to `0.33.3`, the last release before `App::update` was replaced
  by `App::logic`/`App::ui`. Upgrading is contained to `folio-app`.

## Roadmap

| Phase | Deliverable |
|---|---|
| 0 ✅ | Workspace, vault, SQLite, PyMuPDF sidecar, library + detail UI, jobs |
| 1 ✅ | Geometry blocks, figure crops, block-based chunking, FTS5 search |
| 2 | MCP server (`rmcp`), eval set with recall@5, correction overlay |
| 3 | `llama-cpp-2` behind `cuda`/`metal` features, VLM figure captioning |
| 4 | Hybrid retrieval + reranker, embedding-model guard, summaries and catalog |
| 5 | Packaging, signing, on-demand page previews, `folio gc` |

See `docs/REVIEW_RESPONSE.md` for the point-by-point answer to the architecture
review.

## Development

```bash
cargo test            # core, chunker, SQLite, protocol
cargo fmt
cargo build -p folio-app
python scripts/make_sample.py testdata   # synthetic fixtures with figures
```

Debug-only entry points for UI work:

```powershell
$env:FOLIO_DEBUG_SCREEN="settings"      # library | jobs | search | settings
$env:FOLIO_DEBUG_SELECT_FIRST="1"       # open the first book
$env:FOLIO_DEBUG_TAB="chunks"           # text | chunks | figures
$env:FOLIO_DEBUG_QUERY="Brüche"         # run a search on launch
```

## Licence

MIT OR Apache-2.0. Converted book content remains the copyright of its publisher;
this tool is for personal, local use.
