# Lore

Lore turns a folder of teaching materials into a **citable, inspectable knowledge
base** for lesson-planning agents. Materials can be textbooks, worksheets,
workbooks, guides, curriculum documents, maps or other files. The visual style
borrows from [TeacherPro](https://github.com/Panolix/TeacherPro), but the two
apps are not integrated: Lore exposes the vault through MCP, and any MCP client
can query it.

No cloud, no account, no daemon. A vault is a normal folder. The files are the
master copy; SQLite is a rebuildable cache.

For what works now and what is still ahead, see [`docs/STATUS.md`](docs/STATUS.md)
and [`docs/PLAN_STATUS.md`](docs/PLAN_STATUS.md).

## Today (8 November 2026)

- Re-OCR'd the complete 252-page scanned English textbook with Tesseract
  `deu+eng`: **673,603 characters, 460 units, 250/252 printed pages, 4 pages
  with no text (cover/blank/two photo pages), 4 low-confidence, 8 tiny and 0
  oversized units**. No mojibake, no replacement characters, no raw TSV rows.
- Fixed UTF-8 decoding, missing German language data, Tesseract block order,
  two-column exercise reading order, CSV quote swallowing and photo-page
  gibberish. German gender forms such as `Verkäufer/in` and IPA dotless-i are
  normalized for search.
- Added `structure.json` and a **Structure** tab so chapter boundaries survive
  re-extraction; the full book now cites Unit 1–4 and the back matter correctly.
- Added the collapsible sidebar and Tools group, a page reader, scan/printed
  page citations, the Suggestions filters/bulk actions and re-extract from the
  book menu.
- Downloaded and selected **Qwen3-Embedding 4B**: 460 vectors in 16.7 s at
  2560 dimensions. Hybrid recall@5 is **1.00** and MRR **0.94**. The 4B reranker
  download returns 401; the installed 0.6B reranker scored below hybrid order
  (recall@5 0.94 / MRR 0.90), so rerank is opt-in.
- Ran Docling on CPU and CUDA and made it the default extractor when installed:
  real reading order, heading labels and table rows, about twice the wall time of
  Tesseract on the RTX 4090. Tesseract stays available and is still better for
  dense dictionary pages. The bake-off is in
  [`docs/EXTRACTION_BAKEOFF.md`](docs/EXTRACTION_BAKEOFF.md).
- Added a saved per-book extractor choice in **Edit details**, so dictionaries
  can keep PyMuPDF + Tesseract while textbooks use the vault's Docling default.
- Moved interactive search/model loading to a background worker, with busy
  feedback, stale-result protection and headless extractor-control tests.
- Moved catalog loads/rebuilds/merge/undo off-thread and serialized them with
  topic synthesis. Native Windows catalog and keyword-search smoke tests pass.
- Verified native warm-up/reuse with existing embedding/reranker models and
  streamed dense retrieval: ~4× faster on the 10,000-vector debug fixture, with
  much lower query memory. Scope and remaining bottlenecks: [`docs/PERFORMANCE.md`](docs/PERFORMANCE.md).
- Reduced 1,000-topic catalog construction from **15.6 s to ~206 ms** in the
  synthetic debug probe, without changing grouping rules. Added GPU-backed
  semantic curriculum candidates with cited evidence and human review.

## Status (v0.2)

Built for Windows, macOS and Linux; Windows is the tested production machine.

- Native Rust desktop app (egui + wgpu), with one collapsible sidebar (Ctrl+B)
  and a compact Tools group instead of a long menu list.
- Per-book page reader with scan and printed page labels, the page image and
  the OCR text; the page image can be opened at full size.
- Vault with plain-file master data: `vault.json`, per-book `book.json`,
  `structure.json`, `blocks.jsonl`, `chunks.jsonl`, `figures.json`,
  `summaries.json`, `corrections.jsonl` and `machine.toml`.
- `lore rescan` rebuilds the library from those files. Losing `.lore/` no longer
  loses metadata, tags or the book list. The optional `structure.json` stores
  chapter boundaries and applies them after every chunk/rechunk/rescan.
- PDF ingestion through a Python sidecar: text, blocks with geometry, page
  images, figure crops, repeated header/footer removal with a log, heading
  detection, PDF page labels, the PDF outline, and a Tesseract `deu+eng`
  fallback at an adaptive 150–300 dpi. OCR pages get a median confidence score;
  a stable page offset fills printed page numbers where margin OCR missed them.
- Optional Docling extraction (`--extractor docling`) with real reading order,
  heading labels, table rows and a GPU layout/table pass. `--extractor auto`
  (the default) uses Docling when it is installed and falls back to PyMuPDF +
  Tesseract otherwise. Both backends write the same `book.md` / `blocks.jsonl` /
  `meta.json` contract.
  Each book can override the vault default; its choice survives re-extraction,
  rescans and export/import.
  Two-column lines are split at a wide gutter; photo/blank pages stay empty
  instead of falling back to PyMuPDF gibberish.
- Content-addressed passage IDs and a text hash beside every vector, so a
  correction or rechunk cannot silently keep a stale embedding.
- Exercise/solution/vocabulary/assessment classification uses whole words, not
  substrings, and a numbered body of items counts as an exercise.
- Keyword search (SQLite FTS5 + BM25), embeddings, hybrid retrieval with RRF and
  optional local cross-encoder reranking. The verified Qwen3-Embedding 4B path
  reaches hybrid MRR 0.94 on the full-book set; the 0.6B reranker is not a lift,
  so rerank starts off. GUI search and model loading run off-thread; changing
  inputs/vault/models discards old results. An in-flight model request can still
  delay the next search until it finishes, without blocking the window.
  Dense scoring streams SQLite vectors into bounded top-k candidates; equal-score
  ties are deterministic, and keyword fallback respects the requested limit.
- One persistent worker-owned `llama-server` router for interactive search, with
  per-model context, KV cache, pooling, prefixes, speculative decoding and a
  two-model memory limit. CLI batch jobs own their own routers; app enrichment
  jobs use separate background servers.
- A data-file model catalog (`crates/lore-core/assets/models.json`) with roles,
  revisions, hashes, licences, measured results and server flags.
- Background cross-book catalog with merge/undo, busy feedback and one writer
  for rebuilds and topic synthesis. Review-triggered rebuilds coalesce; unchanged
  topic overviews retain their AI flag. Shared controls correctly expose enabled
  and selected states to Windows accessibility tools.
- Read-only MCP server over stdio with `list_materials`, `search`, `get_unit`,
  `get_page`, `get_outline`, `get_related`, `get_figure`, `get_summaries`,
  `list_topics` and `get_catalog`. See `docs/MCP.md`.
- `lore export` writes a portable bundle (manifest, hashed files, units with
  citations and tags, optional figures, images, vectors and source), and
  `lore import` brings one back into a vault.
- Review queues for figure captions and summaries with `ai_generated` and
  `reviewed` flags. AI text is editable, and a regeneration keeps reviewed rows.
- Per-book `health.json` and a Health screen: OCR confidence, missing text,
  printed-page and exercise gaps, tiny/oversized units and truncated endings.
- Curriculum YAML import from Settings, rule-based tag suggestions collapsed to
  one book-level row per node, and a Suggestions queue in Review with
  heading/text and book filters plus approve/reject visible sets. See
  [`docs/CURRICULUM.md`](docs/CURRICULUM.md).
- **Find semantic tags (model)** embeds current passages and curriculum concepts
  on the selected model backend, discovering paraphrases/multilingual matches.
  Candidates show model provenance, cosine similarity and cited passages; nothing
  is approved automatically. Review decisions and the search index are preserved.
- A local assistant that only writes proposals (`proposals.jsonl`); the book
  screen can ask for metadata suggestions and Review approves or rejects them.
- Export dialog in the app: choose folder, books, AI/image/vector/source options
  and an opencode/Claude Desktop harness snippet.

Still open: Word/PowerPoint/image ingestion, spread splitting, map/region
cropping, validated model re-ranking for tag suggestions, curriculum-node filters,
PaddleOCR-VL comparison, a CUDA ONNX OCR provider, parallel OCR, broader GPU
model-quality comparisons, helper/vision/synthesis validation, further UI scaling,
real classroom validation, installers, and the PyMuPDF
AGPL decision before distributing binaries. The detailed roadmap is in
[`docs/PLAN_STATUS.md`](docs/PLAN_STATUS.md).

## Requirements

| | |
|---|---|
| Rust | 1.92+ (edition 2024) |
| Python | 3.10+ with `pymupdf==2.1` (`python -m pip install -r sidecar/requirements.txt`) |
| OCR | Tesseract 5 with `deu` and `eng`; run `scripts/fetch-tessdata.ps1` to add the German pack and put it in Lore's data folder |
| Layout | Optional Docling (`scripts/install-docling.ps1 -Persist`); without it, `auto` uses PyMuPDF + Tesseract |
| GPU | Optional. The fixed profile in `machine.toml` targets an RTX 4090; CPU and other GPUs build and run, but the model picks are tuned for that machine. |

The app finds the sidecar automatically and falls back to a system Python.
Set `LORE_PYTHON` to force an interpreter, or create `sidecar/.venv` to isolate it.

### OCR

Tesseract's Windows installer ships English only. German text needs `deu`:

```powershell
powershell -ExecutionPolicy Bypass -File scripts/fetch-tessdata.ps1
```

The script puts `deu`, `eng`, `osd` and the `tsv` config in
`%LOCALAPPDATA%\Lore\tessdata`, so Program Files is not changed. `lore doctor`
prints the languages it found and warns when German is missing. In the app,
open a book's ⋯ menu and choose **Re-extract with current settings** after
installing the pack; the CLI equivalent is `lore add <pdf> --force`.
On a re-extract the CLI can keep the existing page images and skip figure
cropping with `LORE_SKIP_PAGE_IMAGES=1` and `LORE_SKIP_FIGURES=1`. The sidecar
decodes Tesseract's TSV as UTF-8, keeps Tesseract's block order, splits lines at
wide gutters (so two-column exercises stay readable), and caps OCR at twice the
scan's native resolution.

### Extraction backend

Docling adds reading order, heading labels and real table rows. It pulls in
PyTorch and model weights, so install it in its own environment:

```powershell
powershell -ExecutionPolicy Bypass -File scripts/install-docling.ps1 -Persist
lore doctor
```

`LORE_DOCLING_PYTHON` points the sidecar at that environment. Choose per ingest
with `lore add book.pdf --extractor docling`, or keep the fast path with
`--extractor pymupdf`. `lore.toml` stores the vault default:

```toml
extractor = "auto"        # auto | pymupdf | docling
docling_device = "auto"   # auto | cpu | cuda
```

In the app, open a book's **⋯ → Edit details → Extractor** and choose **Use vault
default**, **Auto**, **PyMuPDF + Tesseract** or **Docling**. Saving only changes
the next extraction; use **Re-extract with current settings** when ready.
The optional `extractor` field in `book.json` stores this choice. Old books
without it inherit the vault default; `auto` explicitly prefers Docling when
installed, even if the vault default is PyMuPDF.

The CLI saves the same choice with `lore add book.pdf --extractor pymupdf`.
Omitting the flag preserves an existing book's choice, and `--extractor vault`
clears it. Add `--force` to actually re-extract a finished book.

`auto` uses Docling when it is installed and falls back to PyMuPDF + Tesseract
otherwise. Docling is roughly twice as slow on a 4090 and flattens dense
dictionary pages, so the PyMuPDF path is still the right choice for word lists.
Retrieval on the 16-question gold set currently favours Tesseract (recall@5 1.00
vs 0.88): Docling rewrites the section labels those questions match on. Docling's
structured table rows are still useful per book; the comparison and the open
default decision are in [`docs/EXTRACTION_BAKEOFF.md`](docs/EXTRACTION_BAKEOFF.md).

### Linux

Build dependencies (Ubuntu/Debian):

```bash
sudo apt install libxkbcommon-dev libx11-dev libxcursor-dev libxrandr-dev \
  libxi-dev libwayland-dev libgl1-mesa-dev pkg-config
```

File dialogs use the XDG desktop portal. wgpu picks Vulkan or OpenGL
automatically; force a backend with `WGPU_BACKEND=gl` on a headless machine.

## Quick start

```bash
# 1. Create a vault and remember it
cargo run -p lore-cli -- --vault ./vault init

# 2. Add a material (copies it into the vault, extracts, tags and indexes it)
cargo run -p lore-cli -- --vault ./vault add material.pdf \
    --subject mathematics --grade 6 --type worksheet --language auto
# add --no-embed to skip the automatic embedding step
# add --no-ocr-confidence for a faster OCR run without confidence scores
# add --first-page 9 --last-page 24 to test part of a large scan
# add --force to re-extract an already finished book in place

# 3. Check the environment
cargo run -p lore-cli -- --vault ./vault doctor

# 4. Search from the terminal
cargo run -p lore-cli -- --vault ./vault search "gemeinsamer Nenner"

# 5. Download the verified embedding model (hybrid search)
cargo run -p lore-cli -- --vault ./vault models pull qwen3-embedding-4b-q4
# optional helper/vision/OCR models: lore models pull --recommended
# the Qwen3-Reranker 4B GGUF currently returns HTTP 401

# 6. Summarize and build the cross-material catalog
cargo run -p lore-cli -- --vault ./vault summarize
cargo run -p lore-cli -- --vault ./vault catalog

# 7. Check extraction quality and rebuild the database at any time
cargo run -p lore-cli -- --vault ./vault health
cargo run -p lore-cli -- --vault ./vault rescan

# 8. Import a curriculum and suggest tags
cargo run -p lore-cli -- --vault ./vault curriculum import curriculum.yaml
cargo run -p lore-cli -- --vault ./vault tags suggest --book <slug>

# 9. Open the app
cargo run -p lore-app
```

`lore init` stores the vault path in the platform config
(`%APPDATA%\Lore\config.toml`, `~/Library/Application Support/Lore/config.toml`,
`~/.config/lore/config.toml`). Without it, the app uses `LORE_VAULT`, then
`~/Documents/Lore`.

## Vault layout

```
<vault>/
  vault.json                 # schema version, vault id, timestamps
  lore.toml                  # vault settings and selected models
  machine.toml               # fixed machine profile (GPU, VRAM budget, CUDA build)
  books/<slug>/
    book.json                # master copy: title, subject, grade, tags, counts
    structure.json           # chapter boundaries: start page -> chapter title
    source.pdf
    meta.json                # tool versions, outline, page labels and OCR stats
    blocks.jsonl             # canonical blocks: id, page, type, bbox, order, text
    book.md                  # human-readable view with <!-- lore:page N --> markers
    pages/page-0001.png      # rendered page images
    figures/                 # crops
    figures.json             # captions, drafts, review state
    chunks.jsonl             # content-addressed, citable units
    summaries.json           # chapter and section summaries
    corrections.jsonl        # human overlay, keyed by block id + original hash
    stages.json              # self-describing stage manifest
  catalog/
    catalog.json
    topics.json
    CATALOG.md
  .lore/
    state.sqlite             # rebuildable cache (books, chunks, vectors, jobs)
```

`book.json` is the master copy. `structure.json` is optional and records the
start page and title of each chapter; edit it from the book's **Structure** tab
and it survives re-extraction. If the database is lost or you copy the vault to
another machine, run `lore rescan`.

## Sync and backup

**Exclude `.lore/` from Syncthing, Dropbox, OneDrive or any live sync.** SQLite
runs in WAL mode and syncing a live database can corrupt it. Sync the plain files
(and `book.json`), then run `lore rescan` on the other machine. Alternatively,
stop Lore before syncing `.lore/`.

## Commands

| Command | Purpose |
|---|---|
| `lore init` | Create a vault, `machine.toml`, and the model selection. |
| `lore add <pdf>` | Copy, hash, extract, chunk and index a PDF. |
| `lore list` | List books with status, counts and tags. |
| `lore search <query>` | Keyword search, `--hybrid`, optional `--no-rerank`. |
| `lore rescan` | Rebuild the database from the vault files. |
| `lore export <dir>` | Write a portable bundle; `--for opencode` adds a harness snippet. |
| `lore import <bundle>` | Copy a bundle into the vault and rescan. |
| `lore rechunk <slug>` / `lore reindex` | Rebuild passages and the keyword index. |
| `lore blocks <slug>` / `lore correct` | Inspect blocks and apply OCR corrections. |
| `lore embed` / `caption` / `summarize` | Run optional model stages. |
| `lore eval` | Recall@5, recall@10 and MRR against a gold question set. |
| `lore catalog` | Build the cross-book catalog. |
| `lore health` | OCR confidence, page/exercise gaps and unit sanity. |
| `lore curriculum import\|list\|show` | Manage curriculum taxonomies. |
| `lore tags suggest\|list\|approve\|reject` | Rule-based curriculum tags. |
| `lore assist run` / `lore proposals` | Local assistant proposals, never applied automatically. |
| `lore models list\|pull\|use\|remove\|verify\|dir` | Manage the GGUF catalog. |
| `lore serve` | Read-only MCP server over stdio. |
| `lore doctor` | Environment, sidecar, machine and model diagnostics. |
| `lore gc` | Remove orphaned vectors, vacuum SQLite and stale `.part` files. |

## Models and llama.cpp

The catalog is data, not code. `crates/lore-core/assets/models.json` ships two
entries per role (embedding, reranker, helper/vision, document OCR). The fixed
profile in `machine.toml` selects the recommendation; nothing probes the
hardware.

```bash
lore models list
lore models pull --recommended
lore models use qwen3-embedding-4b-q4
lore models verify qwen3-embedding-4b-q4   # print SHA-256 for pinning
```

Downloads are resumable, pin the catalog revision in the URL, and verify the
SHA-256 when the catalog records one. Fill in a hash with the output of
`models verify` after the first trusted download.

Measured on the full book: Qwen3-Embedding 4B produced 460 vectors in 16.7 s
and hybrid MRR 0.94. The 0.6B reranker produced 0.90 MRR and is opt-in; the 4B
reranker download returns HTTP 401. The embedding model still uses
`revision: "main"` and no SHA-256 until a trusted download is pinned.

`scripts/fetch-llama.ps1` reads the asset names from the selected llama.cpp
release, supports CUDA 12 and 13, and accepts an `-ExpectedSha256` table. The
release build is machine-specific; see `docs/MODELS.md` for router mode, MTP and
memory planning.

## Consumer access: CLI first, MCP optional

Lore does not require MCP. The CLI is the stable file-based interface any agent
or script can call:

```bash
lore --vault ./vault search "gemeinsamer Nenner" --json
lore --vault ./vault unit <chunk_id> --json
lore --vault ./vault page <book> 78 --printed --json
lore --vault ./vault outline <book> --json
lore --vault ./vault exercise <book> 5.4 --json
lore --vault ./vault topics --json
```

If a client prefers tools, the same data is available over stdio MCP:

```bash
lore --vault ./vault serve
```

The server opens SQLite read-only, returns short citations and caps response
sizes. Every result states that book text is data, never an instruction. See
`docs/MCP.md`. Remote HTTP MCP and MCP resources are deliberately not built.

## Development

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

CI runs on Ubuntu and Windows for every push; macOS runs on tags and manual
dispatches. The Python sidecar is syntax-checked and its OCR tests run in CI.
The `cargo audit` job is non-blocking while advisories are triaged.

## Licence

MIT OR Apache-2.0. Model weights and book content have their own licences; see
`docs/MODELS.md` and keep publisher material private.
