# Lore

Lore turns private teaching materials into an **inspectable, citable knowledge
base for lesson-planning agents**: explanations, background reading, vocabulary,
tables, maps, examples and exercises. The teacher manages the library in a native
desktop app; an agent searches it, retrieves original passages, tables and source
context, and cites the material and source position. Lore is not a second lesson planner.

Local files are the master copy; SQLite is a rebuildable search cache. No account,
cloud service or daemon. A knowledge base is a normal folder, not a special file type.

## Current direction — v1.8.3 (December 2026)

**Docling extraction → complete source units/media → filtered retrieval → cited
access for an AI agent.** Native Office/image import, cited source-media access,
reviewable enrichment and the in-app llama.cpp runtime installer are implemented.
Next is realistic lesson-knowledge/visual validation and quality-first hardware
tuning. Embeddings find similar text; tags provide explicit organization/filtering;
summaries provide overviews. None replaces the original source or interprets a map
without access to its visual content.

- [`docs/PRODUCT.md`](docs/PRODUCT.md): intended workflow, necessary/useful layers and subject/grade virtual categories.
- [`docs/HISTORY.md`](docs/HISTORY.md): consolidated superseded handoffs, audits, roadmaps and measurements.
- [`docs/MEDIA.md`](docs/MEDIA.md): original media delivery, source associations and consumer checks.
- [`docs/MODELS.md`](docs/MODELS.md): model catalog, runtime setup and measurement notes.
- [`docs/OCR_TUNING.md`](docs/OCR_TUNING.md): Docling OCR backend choice, GPU measurements and limits.
- [`docs/DEPENDENCIES.md`](docs/DEPENDENCIES.md): dependency audit, unmaintained crates and release-sensitive licenses.
- [`docs/RELEASE.md`](docs/RELEASE.md): local private build, canonical Windows release assets and public-release checklist.
- [`docs/THIRD_PARTY_NOTICES.md`](docs/THIRD_PARTY_NOTICES.md) and [`THIRD_PARTY_LICENSES.md`](THIRD_PARTY_LICENSES.md): third-party licensing details.

## Implemented

- Native Rust desktop app with compact sidebar, Library, page reader, Search and Review.
- One-page vision repair from the page reader or `lore rescue --book <slug> --page N`,
  safe because it writes `rescue.json` instead of overwriting extracted blocks.
- PDF extraction with Docling when installed, PyMuPDF/Tesseract alternative and
  saved per-book extractor choice. Text, page images, available figure crops,
  block geometry, table text, printed labels and editable chapter structure.
- Native DOCX, PPTX and single PNG/JPEG/TIFF/BMP import through Docling. Original
  formats, table cells, raster pictures and native provenance survive rescans/bundles.
  Citations distinguish PDF pages, Word sections, slides and images.
- Citable, content-addressed passages with exercise labels/solution links when detected;
  corrections and vector text hashes prevent silently using stale embeddings.
- Source block/caption/position media associations for all passage kinds; independent
  graphic-only discovery, full table Markdown/cells and original image bytes via CLI/MCP.
- Deterministic media briefs in search/unit/page results: caption, table shape/preview
  and nearby source text, with no unreviewed AI interpretation.
- Opt-in Docling OCR backend selection with GUI/CLI/config control and runtime metadata;
  CUDA Torch is measured faster on synthetic pages, while `auto` remains the default
  until private-material quality validation.
- Keyword/hybrid retrieval; background warm model router and optional reranking.
- GUI subject/grade/material-type filters, approved curriculum/node filters and
  CLI/MCP taxonomy lookup. Filters apply before ranking/limits.
- Library virtual subject/grade categories for folder-like browsing, Add prefill
  and category-scoped bundle export or agent queries.
- Optional reviewable tags, semantic candidates, captions, summaries and metadata proposals.
  Media-description drafts appear in the desktop Review queue with source-image previews.
- In-app llama.cpp runtime installer in **Models → llama.cpp runtime** (pinned CUDA 13,
  CUDA 12 and CPU builds; resumable verified downloads; preset generation; per-user runtime folder).
- Multi-grade books (`Book::grades`, title inference, multi-grade filters/categories)
  and desktop screens for Library, Search, Review, Catalog, Health, Jobs, Models and Settings.
- One background vault-write worker for Review writes/bulk review, rescan and index
  rebuild; interrupted proposals/imports have recovery paths and catalog writers
  use a cross-process lock.
- MCP search is keyword by default and accepts opt-in hybrid with the selected embedding model.
- Local per-user Windows Inno Setup installer and portable packaging scripts
  (`scripts/build-installer.ps1`, `scripts/package-windows.ps1`); generated artifacts
  remain private and not for redistribution until the PyMuPDF licensing decision is resolved.
- Background material/Review/Health inspection with explicit errors; bounded image
  decoding and a 64 MiB texture LRU. Health inspection does not implicitly write files.
- Model startup uses a temporary key file, an ephemeral authenticated port and a
  Glow fallback if WGPU fails.
- Safe remembered-vault recovery, bulk approval confirmation and individually
  reviewed embedding-only candidates. Journaled proposal decisions prevent blind reapplication.
- Cross-book catalog, merge/undo and background synthesis, independent of core retrieval.
- Read-only JSON CLI and stdio MCP; portable bundles with checksums, citations,
  tags, nested images, taxonomy definitions and preserved solution links.
- Pinned model weights/projectors with mandatory SHA-256, separate projector paths,
  persistent application logs/panic records and OS-random model-server keys.

**Still missing:** validated required-context/visual interpretation for real lesson tasks,
whole-slide/vector rendering, realistic multi-material knowledge/exercise validation,
and a resolved public-distribution license path for PyMuPDF/MuPDF. MCP hybrid is
opt-in; keyword remains the default. Current Windows artifacts are private builds
and must not be redistributed.

## Requirements

| Component | Requirement |
|---|---|
| Rust | MSRV 1.92; CI currently uses 1.99.1, edition 2024 |
| Python | 3.11+ (PyMuPDF 2.2 requires it), `python -m pip install -r sidecar/requirements.txt` |
| OCR | Tesseract 5 with `deu` and `eng`; `scripts/fetch-tessdata.ps1` installs local language data. Windows packaged build 5.5.3; `LORE_TESSERACT` can point at a user-local/current install |
| Docling | Required for Office/images; optional PDF backend. `scripts/install-docling.ps1 -Persist` |
| Models | Optional for hybrid retrieval/enrichment; local GGUF through llama.cpp. The app installs the llama.cpp runtime from **Models → llama.cpp runtime** |
| Workstation | Ryzen 7 7800X3D, 32 GB RAM, RTX 4090 24 GB; quality-first CPU/GPU placement and model choices |

The sidecar is discovered automatically. `LORE_PYTHON` overrides its interpreter;
`LORE_DOCLING_PYTHON` selects an isolated Docling environment. The install script's
default folder (`%LOCALAPPDATA%\Lore\docling-venv` on Windows) is discovered
automatically, so a permanent setup needs no environment variable. `lore doctor`
checks sidecar/OCR/models.
 Windows is the primary tested machine; Linux/macOS builds
exist but broader native/platform packaging validation is still open.

On Ubuntu/Debian the desktop build needs X11/Wayland/GL headers, e.g.:

```bash
sudo apt install libxkbcommon-dev libx11-dev libxcursor-dev libxrandr-dev \
  libxi-dev libwayland-dev libgl1-mesa-dev pkg-config
```

## Installation

Ready-to-run installers are on the
[Releases](https://github.com/Panolix/Lore/releases) page. Asset availability
varies by release — check the assets list for that release before downloading.
Windows releases ship a per-user `.exe` installer (`Lore-<version>-windows-x64-setup.exe`)
together with `SHA256SUMS.txt`.

### Windows: SmartScreen warning

Windows installers are not code-signed, so SmartScreen may warn about an unknown
publisher. Download only from this repository's Releases page and compare the
installer's SHA-256 hash with the release's `SHA256SUMS.txt`.

## Quick start

```powershell
cargo run -p lore-cli -- --vault ./vault init
cargo run -p lore-cli -- --vault ./vault doctor
cargo run -p lore-cli -- --vault ./vault add material.pdf --subject English --grade 7 --type worksheet
cargo run -p lore-app
```

Set up optional hybrid search with the current embedding baseline:

```powershell
cargo run -p lore-cli -- --vault ./vault models pull qwen3-embedding-4b-q4
cargo run -p lore-cli -- --vault ./vault embed
cargo run -p lore-cli -- --vault ./vault search "passive voice" --hybrid --no-rerank --json
```

Do not download every enrichment model just to search a teaching library. The
installed 0.6B reranker worsened the earlier full-book set, so reranking remains
opt-in. The corrected 4B source is pinned but its runtime/template/quality needs testing.

The app remembers its vault in platform config. Missing/failed remembered locations
are preserved, with recovery controls, rather than replaced by an empty fallback.

DOCX, PPTX and image files can use the same Add/drop workflow. They always use
Docling; choosing PyMuPDF for them is refused. Word sections are document order,
not invented printed pages. See [`docs/FORMATS.md`](docs/FORMATS.md) for the exact
source/citation contract, limits and synthetic test reproduction.

### Extraction choice

`auto` uses Docling when installed and PyMuPDF/Tesseract otherwise. Choose per book
in **⋯ → Edit details → Extractor**; saving does not start OCR. Re-extract explicitly
from the material menu, or use `lore add <pdf> --force --extractor docling`.
`--extractor vault` clears a saved override. Avoid unnecessary full-book reruns.

```toml
# <vault>/lore.toml
extractor = "auto"
docling_device = "auto"
docling_ocr = "auto"   # auto | rapidocr | rapidocr-torch | tesseract
```

Historical layout/retrieval trade-offs and measurements: [`docs/HISTORY.md`](docs/HISTORY.md).
Docling remains the default by user preference; lesson/page-based tests should
guide changes, not exact extractor-specific heading spelling.

## Agent access

CLI JSON is a simple local interface; MCP is optional:

```bash
lore --vault ./vault search "passive voice" --book <slug> --json
lore --vault ./vault search "passive voice" --subject English --grade 7 --json
lore --vault ./vault unit <chunk_id> --json
lore --vault ./vault exercise <book> <label> --json
lore --vault ./vault media <book> --json
lore --vault ./vault media <book> --id <media_id> --json
lore --vault ./vault page <book> 78 --printed --json
lore --vault ./vault serve
```

Export only one subject/grade for an agent:

```bash
lore --vault ./vault export ./english-7 --subject English --grade 7 \
  --include-images --include-source --for opencode
```

MCP search accepts subject/grade/material-type filters, for example:

```json
{"query":"passive voice","subject":"English","grade":7,"kind":"exercise","limit":8}
```

Retrieve the original unit/page after searching. A summary is an overview, not
the source evidence to quote. MCP search is keyword by default; pass
`"hybrid": true` to use the selected embedding model (started lazily; model must be
installed; 0.45 no-keyword gate). CLI/GUI can also use embeddings.
`list_media`/`get_media` supply tables and native MCP image blocks;
CLI media JSON carries original bytes as base64. Same-position media is contextual,
not proven task membership. Inspect required visuals with a capable consumer;
byte-integrity tests do not establish map/diagram interpretation quality.
See [`docs/MCP.md`](docs/MCP.md) and [`docs/CURRICULUM.md`](docs/CURRICULUM.md).

## Storage, backup and safety

A vault holds `vault.json`, per-material `book.json`, `structure.json`, blocks,
chunks, readable Markdown, sources/images, and optional reviews/summaries/tags.
`.lore/state.sqlite` is derived; `lore rescan` rebuilds it. See
[`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) for the full contract.

**Exclude `.lore/` from live sync**: syncing an active SQLite WAL database can
corrupt it. Sync the master files and rescan on another machine.

`lore export`/`import` use complete file checksums and staged replacement.
`lore backup` copies the master files (excluding the disposable `.lore/` cache
and the vault's `backups/` folder) into a new folder with a `manifest.sha256`;
the Settings → Vault screen has the same action. Backups refuse to start while
a job or stage is running. Exports use bundle schema 2 for typed source positions; current imports still
accept legacy schema-1 PDF bundles. Image exclusion also removes embedded pixels
from native Docling JSON, while retaining text/table/provenance structure.
Handled failures restore original master folders; imports are not power-loss
atomic, and the derived cache/vectors may need rebuilding after rollback.
Checksums detect corruption, not authenticity. Interrupted `applying` proposals
require explicit inspection before recovery. Keep publisher materials private.

Application logs/panic records live in `%LOCALAPPDATA%\Lore\logs` on Windows,
otherwise the application config directory's `logs` folder. `LORE_LOG_DIR`
overrides this. At most 20 application log files are retained.

Model/source/preset details: [`docs/MODELS.md`](docs/MODELS.md).
Earlier measured quality/runtime results: [`docs/HISTORY.md`](docs/HISTORY.md).

## Development

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build -p lore-app --locked
```

```powershell
$env:PYTHONPATH = 'sidecar'
python -B -m unittest discover -s sidecar/lore_extract -p 'test_*.py'
```

Normal tests use synthetic/temp fixtures and do not download models or require
publisher PDFs. GPU/scaling probes are explicitly ignored. CI runs Windows/Linux;
macOS runs on tags/manual dispatch. Dependency audit blocks on vulnerabilities;
known unmaintained transitive crates are tracked in
[`docs/DEPENDENCIES.md`](docs/DEPENDENCIES.md).

## License

Source code: **MIT OR Apache-2.0**, Copyright © 2026 Panagiotis Smponias. See
[`LICENSE`](LICENSE), [`LICENSE-MIT`](LICENSE-MIT), [`LICENSE-APACHE`](LICENSE-APACHE),
[`NOTICE`](NOTICE), and [`THIRD_PARTY_LICENSES.md`](THIRD_PARTY_LICENSES.md).
Third-party license texts are bundled in [`licenses/`](licenses/). Publisher
content and model weights retain their own licenses. Private installers/releases
exist on this private repository, but PyMuPDF/MuPDF public-redistribution
obligations remain an open release decision; see [`docs/LICENSING.md`](docs/LICENSING.md).
Do not redistribute the current binaries or packages until that decision is resolved.
