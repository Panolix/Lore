# Lore

Lore turns a folder of teaching materials into a **citable, inspectable knowledge
base** for lesson-planning agents. Materials can be textbooks, worksheets,
workbooks, guides, curriculum documents, maps or other files. The visual style
borrows from [TeacherPro](https://github.com/Panolix/TeacherPro), but the two
apps are not integrated: Lore exposes the vault through MCP, and any MCP client
can query it.

No cloud, no account, no server. A vault is a normal folder you can copy, sync
or put on a USB stick.

For a plain-language snapshot of what works and what is next, see
[`docs/STATUS.md`](docs/STATUS.md).

## Status

Built for Windows, macOS and Linux; Windows is the tested production machine.

- Native Rust desktop app (egui + wgpu), with a palette inspired by TeacherPro.
- Vault with plain-file master data; SQLite is a rebuildable cache.
- PDF ingestion through a Python sidecar: text, blocks with geometry, page images,
  figure crops, repeated header/footer removal, heading detection, and a
  Tesseract fallback for low-text scans.
- Passage-based chunking with page ranges, exercise/solution classification and a
  stable `chunks.jsonl`.
- Material library with subject/grade areas, separate upload buttons, material
  types and automatic language/tag metadata.
- Automatic embeddings after upload when an embedding model is installed; no
  extra command for semantic search.
- Keyword search (SQLite FTS5 + BM25) with type and material filters, and an
  "agent context" panel showing exactly what a tool would receive.
- Embeddings plus hybrid retrieval (BM25 + vectors, fused with RRF), then local
  cross-encoder reranking of the top candidates.
- Material detail with a clean text preview, figures and summaries. The app does
  not expose a chunk or block editor; corrections stay a CLI tool.
- Per-material `stages.json` so the vault explains itself without the cache.
- Read-only **MCP server** over stdio: `list_books`, `search`, `get_chunk`,
  `get_related`, `get_figure`, `get_summaries`, `get_catalog`. `list_books`
  includes material type and tags. See `docs/MCP.md`.

Not built yet: code signing, auto-update, a macOS `.app` bundle, model-written
semantic tags, and embedding-based catalog clustering.

## Requirements

| | |
|---|---|
| Rust | 1.92+ (edition 2024) |
| Python | 3.10+ with `pymupdf` (`python -m pip install pymupdf`) |
| GPU | Optional. CUDA on Windows, Metal on Apple Silicon, Vulkan/CPU on Linux |

The app finds the sidecar automatically and falls back to a system Python.
Set `LORE_PYTHON` to force an interpreter, or create `sidecar/.venv` to isolate it.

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

Packaging files live in `packaging/` (`lore.desktop`, `lore.svg`, `lore.iss`).
A portable build is `scripts/package.sh linux-x64` or, on Windows,
`powershell -File scripts/package.ps1`; see `docs/PACKAGING.md`. A typical
system install is:

```bash
cargo build --release -p lore-app
sudo install -Dm755 target/release/lore-app /usr/local/bin/lore-app
sudo install -Dm644 packaging/lore.desktop /usr/share/applications/lore.desktop
sudo install -Dm644 packaging/lore.svg /usr/share/icons/hicolor/scalable/apps/lore.svg
```

`lore gc` trims rebuildable caches: orphaned embeddings, SQLite vacuum and stale
model download `.part` files. `lore gc --dry-run` only reports.

CI builds and tests on Ubuntu and Windows for every push; macOS runs on tags and
manual dispatches (`.github/workflows/ci.yml`).

## Quick start

```bash
# 1. Create a vault and remember it
cargo run -p lore-cli -- --vault ./vault init

# 2. Add a material (copies it into the vault, extracts, tags, indexes and embeds it)
cargo run -p lore-cli -- --vault ./vault add material.pdf \
    --subject mathematics --grade 6 --type worksheet --language auto
# add --no-embed to skip the automatic embedding step

# 3. Check the environment
cargo run -p lore-cli -- --vault ./vault doctor

# 4. Search from the terminal
cargo run -p lore-cli -- --vault ./vault search "gemeinsamer Nenner"

# 5. Summarize and build the cross-material catalog
cargo run -p lore-cli -- --vault ./vault summarize
cargo run -p lore-cli -- --vault ./vault catalog

# 6. Open the app
cargo run -p lore-app
```

`lore init` stores the vault path in the platform config
(`%APPDATA%\Lore\config.toml`, `~/Library/Application Support/Lore/config.toml`,
`~/.config/lore/config.toml`). Without it, the app uses `LORE_VAULT`, then
`~/Documents/Lore`.

You can also drag PDFs onto the window.

## Evaluation

Retrieval changes are judged against a question set, not vibes. Put one JSON
object per line in `vault/eval/questions.jsonl`:

```json
{"query":"gemeinsamer Nenner","book":"mathematik-6-brueche","kind":"exercise","expect_pages":["4"]}
{"query":"Photosynthese","book":"biologie-6-pflanzen","expect_sections":["Photosynthese"]}
```

Fields: `query` (required), optional `book` (slug), `kind`, `expect_chunks`,
`expect_pages` (`"57"` or `"57-58"`), `expect_sections`, `note`. At least one
expectation is required.

```bash
lore eval                       # human-readable report
lore eval --json                # machine-readable, for CI
lore eval --min-recall 0.9      # exit code 2 if recall@5 is below 0.9
lore eval --no-rerank           # measure the fused order instead
```

Reports **recall@5**, **recall@10** and **MRR**. A copy is in
`docs/eval.example.jsonl`.

## Models

Lore uses GGUF models through a bundled **llama.cpp** build. No Ollama, no
system service: a model is started only for the stage that needs it and stopped
afterwards.

The **Models** screen (`Ctrl/⌘ 4`) shows the catalog, recommends a set for this
machine's memory, downloads with progress, and stores one model per role.
**Settings → Models** shows the active model per role with an installed/not
downloaded marker and a **Set up for this machine** button.

```bash
lore models list
lore models dir
lore models pull qwen3-embedding-4b-q4
lore models pull --recommended               # download the set and select it
lore models pull --recommended --download-only
lore models use qwen3-embedding-4b-q4
lore models remove qwen2.5-7b-q4
```

A new vault (`lore init` or the first app run) selects the recommended set for
the detected hardware. `pull --recommended` downloads anything missing and makes
those models active; models already on disk are selected immediately, missing
ones when their download finishes. If a selected model is deleted, the app
switches to the best model still installed for that role.

Downloads are resumable: the Models screen has a **Cancel** button, and an
interrupted download keeps a `.part` file. Clicking Download again, or re-running
`lore models pull`, continues from the saved byte instead of starting over.

On a 24 GB RTX 4090 the recommended set is Qwen3-Embedding 4B, Qwen3-VL 8B,
Qwen3.5 9B and Qwen3-Reranker 0.6B. Smaller machines fall back automatically;
`lore models list` shows the full captioning ladder from Qwen3-VL 2B to
Qwen3-VL 30B-A3B. See `docs/MODELS.md` for the catalog, paths and licences.

The catalog tracks the current generation per role (Qwen3-Embedding,
EmbeddingGemma 2, Qwen3-VL, Gemma 4, Qwen3.5, Qwen3-Reranker). Older models stay
selectable at tier 0 so existing vaults keep working, but they are never
recommended.

Fetch the llama.cpp CUDA binaries (not committed, ~650 MB):

```powershell
powershell -ExecutionPolicy Bypass -File scripts/fetch-llama.ps1
```

## Embeddings and semantic retrieval

```bash
lore embed                    # all materials, selected embedding model
lore embed --book math6       # one material
lore search "Dezimalzahl" --hybrid
lore search "Dezimalzahl" --hybrid --no-rerank
lore eval --hybrid
```

Adding a material automatically embeds it when the selected embedding model is
installed. `lore add --no-embed` skips that step; `lore embed` rebuilds vectors
for existing materials. The embedder starts llama.cpp, stores vectors in SQLite,
and stops the server. Retrieval fuses BM25 and dense results with reciprocal
rank fusion.

Search then reranks: the selected cross-encoder scores the top 30 candidates and
decides the final order. The reranker is a second child process, started on first
use and killed with the app. `--no-rerank` keeps the fused order so the two can
be compared; `lore eval` reports both. If no reranker is installed, search
quietly skips this step.

Vectors are a cache: re-run `lore embed` to rebuild them, and re-embed after
changing the embedding model. Semantic search only compares vectors produced by
the selected model, so a model switch falls back to keyword results for materials
that have not been re-embedded.

The Search screen has a **Semantic** toggle. The first semantic query starts the
selected embedding model; it stays loaded for the session and is killed when
Lore exits. On Windows a job object guarantees the child dies even if the app is
force-killed — there is no daemon and nothing survives the app.

## Corrections

Extraction is never perfect. Corrections live in `books/<slug>/corrections.jsonl`,
never in SQLite, and are applied before chunking. Each entry is keyed by block id
**and** the hash of the original block text, so a re-extraction that changes the
source reports a conflict instead of applying an edit in the wrong place.

```bash
lore blocks mathematik-6-brueche --page 4
lore correct mathematik-6-brueche --block p0004_b002 --text "Aufgabe 1: Erweitere 2/3 mit 5."
lore correct mathematik-6-brueche --block p0004_b006 --delete
lore corrections mathematik-6-brueche
lore uncorrect mathematik-6-brueche --block p0004_b002
```

`lore blocks` marks corrected blocks with `*`. Every change re-chunks the
material and rebuilds its search entries. The desktop app deliberately exposes
source blocks as read-only; corrections are an advanced CLI feature so the
normal workflow stays automatic. The source PDF is never modified.

## Figure descriptions

```bash
lore caption                        # every book with uncaptioned figures
lore caption --book math6
lore caption --force                # replace existing descriptions
```

A local vision model reads each figure crop and writes a 2–3 sentence,
searchable description into `figures.json` with `ai_generated: true`, so an
agent can cite it but knows it is not publisher text. The prompt asks only for
what is visible: labels, values, and what a teacher would use the figure for.
The MCP `get_figure` tool returns the description with a verification note. The
same job runs from the **Figures** tab with progress in **Jobs**. Click a crop
to read the description, **Approve** it, or **Edit** the text; the result is
stored back in `figures.json` with `reviewed: true`, and the previous AI text is
kept as a draft with a **Restore AI draft** action. A **History** section keeps
every prior version with its timestamp and a Restore action. Unreviewed
descriptions also appear in the **Review** screen (`Ctrl/⌘ 6`).

The model ladder is hardware-aware: Qwen3-VL 2B on CPU, 4B on small GPUs,
Gemma 4 12B for natural German, Qwen3-VL 8B on a 24 GB card, and
Qwen3-VL 30B-A3B when 26 GB+ is available. Re-extracting a book preserves AI
captions by figure id.

## Summaries

```bash
lore summarize                      # every book without summaries
lore summarize --book math6
lore summarize --force              # replace existing summaries
```

The summarizer writes `summaries.json` per book: one chapter overview and one
summary for each section, with page ranges and the model id. Chapter summaries
are built from the section summaries, so a long chapter is never fed to the
model in one piece. `enable_thinking` is disabled for Qwen3.5, so the file
contains the answer rather than reasoning traces. The app's **Summaries** tab
shows the hierarchy and runs the same job with progress in **Jobs**, and the MCP
`get_summaries` tool exposes it to agents. Each card has **Approve** and
**Edit** actions; reviewed state is stored in `summaries.json`, and the original
AI text is kept as a draft with a **Restore AI draft** action. A **History**
section lists every prior version with a timestamp and Restore. Unreviewed
summaries also appear in the **Review** screen (`Ctrl/⌘ 6`).

## Cross-material catalog

```bash
lore catalog                      # writes catalog/CATALOG.md, catalog.json, topics.json
lore catalog --synthesize         # also writes cross-book topic overviews
lore catalog --merge "Brüche=Bruchrechnung"   # persist a manual topic merge
lore catalog --unmerge "Bruchrechnung"        # remove a name from the merges
lore catalog --json               # print the catalog instead
```

The catalog groups every material by subject and grade, lists its chapters with
page ranges and summaries, and builds a topic index from chapter titles.
Chapters that are exercises, solutions or a repeat of the material title are left
out of the topics, and spelling variants such as *Photosynthese* /
*Fotosynthese* are merged. `--synthesize` runs the summarizer over each topic's
chapter summaries to write a short cross-material overview into `topics.json` and
`CATALOG.md`; the app has the same **Synthesize topics** action, and an overview
is kept across rebuilds while its topic keeps the same references.

Manual merges are stored in `catalog/overrides.json`, so they survive rebuilds.
The Catalog screen's **Merge…** action on a topic offers the same operation;
**Undo** removes a group. Merging clears the affected overview, which can be
regenerated.

The **Catalog** screen (`Ctrl/⌘ 5`) shows the same hierarchy and can rebuild,
merge or synthesize it in place. The MCP `get_catalog` tool exposes it to
agents.

## Vault layout

```
vault/
  lore.toml                  # per-vault settings, models, UI scale
  books/
    <slug>/
      meta.json               # extractor metadata
      stages.json             # self-describing stage manifest
      source.pdf
      blocks.jsonl            # canonical layout blocks with bbox + order
      pages.jsonl             # per-page stats, tier, needs_ocr
      corrections.jsonl       # user corrections, applied before chunking
      book.md                 # generated view of the blocks
      pages/page-0001.png
      figures/p0002-f01.png
      figures.json            # crops and AI descriptions
      summaries.json          # chapter and section summaries
      chunks.jsonl
  catalog/                    # CATALOG.md, catalog.json, topics.json, overrides.json
  .lore/
    state.sqlite              # books, stages, jobs, FTS index — delete to rebuild
```

**The vault is the product.** `.lore/` is disposable: deleting it costs time,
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
lore/
  crates/
    lore-core/      domain, vault layout, SQLite, config, chunker, hardware
    lore-extract/   sidecar protocol, process management, ingest pipeline
    lore-cli/       headless commands (`lore`)
    lore-app/       egui desktop app
  sidecar/           Python extraction (`lore_extract`)
  docs/              architecture, review response
```

The sidecar speaks JSONL on stdout and writes files; it holds no state.

```json
{"event":"start","pages":312,"backend":"pymupdf","tool":"pymupdf 2.1"}
{"event":"progress","page":17,"total":312}
{"event":"warn","page":88,"code":"no_text","message":"only 12 characters on page 88"}
{"event":"done","pages":312,"chars":482001,"images":312,"figures":42,"markdown":"book.md"}
```

Extraction runs PyMuPDF for digital text. Pages with fewer than 40 characters
fall back to Tesseract OCR through PyMuPDF (`--ocr-language deu+eng`, retrying
`eng` when German data is missing); those blocks are tagged `tier: 1` and
`tool: "pymupdf ocr"`, and `meta.json` records `ocr_pages`. Install Tesseract
to enable this; Lore looks on `PATH` and in the default install folders on
Windows, macOS and Linux, and `lore doctor` and the app Settings screen report
whether it was found. Another OCR backend can slot in behind the same sidecar
contract; nothing above the sidecar changes.

## Interface

- Bundled **Inter** for all proportional text; the UI scale is adjustable in
  Settings → Interface (100–150%) and persists per vault.
- Table numbers use the monospace face so columns align.
- Reading panes are capped at a comfortable measure (~760 px) instead of running
  the full width of the window.
- Keyboard: `Ctrl/⌘ K` search, `Ctrl/⌘ O` add a material, `Ctrl/⌘ 1/2/3/4/5/6`
  library, jobs, settings, models, catalog, review, `↑/↓` browse materials, `Esc`
  close.
- Custom-painted rows expose accessibility labels through AccessKit.
- **Readability floor**: 11.5 px at the default 115% UI scale; body text 14 px.
  No label is smaller than that. Text colours meet the 4.5:1 contrast minimum
  (WCAG 1.4.3), including muted metadata.
- **Targets**: buttons are at least 28×32 px, above the 24×24 WCAG 2.2 minimum.
  Custom tabs, rail buttons and book rows draw a keyboard-focus ring and use a
  pointing-hand cursor.
- **Controls**: filled buttons use a lighter surface than cards, and primary or
  danger buttons use dark text on the accent/red fill; white on those fills
  would fail contrast at button sizes.
- **Layout**: 24 px page margins, an 8 px spacing grid, and a reading measure
  cap. The library sidebar appears only in the book-detail view; the overview is
  the full-width table.
- **Review screen** (`Ctrl/⌘ 6`): one queue for every AI caption or summary that
  has not been approved, ordered by material and page, with Approve, Edit, Open
  source and Restore AI draft actions.

## Platform notes

- **Windows + NVIDIA**: build machine. CUDA inference arrives with the `cuda` feature.
- **macOS Apple Silicon**: consume machine. Metal for inference; extraction is CPU-only,
  so convert large batches on the PC and sync the vault.
- **Linux**: X11 and Wayland are enabled by default in eframe 0.33; `rfd` uses the
  XDG portal, so no GTK development packages are required.
- Rendering uses wgpu (DX12 on Windows, Metal on macOS, Vulkan/GL on Linux).
- `eframe` is pinned to `0.33.3`, the last release before `App::update` was replaced
  by `App::logic`/`App::ui`. Upgrading is contained to `lore-app`.

## Roadmap

| Phase | Deliverable |
|---|---|
| 0 ✅ | Workspace, vault, SQLite, PyMuPDF sidecar, library + detail UI, jobs |
| 1 ✅ | Geometry blocks, figure crops, block-based chunking, FTS5 search |
| 2 ✅ | MCP server, eval set, correction overlay |
| 3 ✅ | llama.cpp model manager, CUDA embeddings, figure captioning |
| 4 ✅ | Hybrid retrieval, reranker, summaries, cross-book catalog |
| 5 ✅ | OCR fallback, portable packaging, installers, `lore gc` |
| 6 | Signing, auto-update, on-demand page previews, catalog embedding clustering |

See `docs/REVIEW_RESPONSE.md` for the point-by-point answer to the architecture
review.

## Development

```bash
cargo test            # core, chunker, SQLite, protocol
cargo fmt
cargo build -p lore-app
python scripts/make_sample.py testdata   # synthetic fixtures with figures
```

Debug-only entry points for UI work:

```powershell
$env:LORE_DEBUG_SCREEN="settings"      # library | jobs | search | settings
$env:LORE_DEBUG_SELECT_FIRST="1"       # open the first material
$env:LORE_DEBUG_TAB="figures"          # text | figures | summaries
$env:LORE_DEBUG_QUERY="Brüche"         # run a search on launch
```

## Licence

MIT OR Apache-2.0. Converted book content remains the copyright of its publisher;
this tool is for personal, local use.
