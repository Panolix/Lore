# Lore — Status

_Last updated: 7 November 2026_

A plain-language snapshot of where Lore stands: what works end to end, what is
partly finished, what has not been started, and what should happen next. This
file is the project tracker; commit messages carry the same changes.

Lore turns a folder of teaching materials into a citable, searchable knowledge
base for lesson-planning agents. It runs entirely on your machine, uses
llama.cpp for local inference, and never leaves a background service running.

---

## At a glance

| Area | State | Notes |
|---|---|---|
| Desktop app (Rust + egui) | **Working** | Material library with subject/grade areas, search, catalog, review, jobs, settings, models |
| PDF ingestion | **Working** | Digital PDFs and low-text scans through a PyMuPDF sidecar |
| Text, block and figure extraction | **Working** | Blocks keep page, bounding box and reading order |
| Passages | **Working** | Page ranges, exercise/solution classification |
| Material metadata | **Working** | Subject, grade, type, language, auto tags; title editing in the app |
| Keyword search (BM25 / FTS5) | **Working** | Material and content-type filters |
| Embeddings | **Working** | 1024-dim vectors stored in SQLite; automatic after upload in the app |
| Hybrid search (BM25 + vectors) | **Working** | Fused with reciprocal rank fusion |
| Model manager | **Working** | 19-model catalog, hardware-aware setup, cancel/resume, delete |
| GPU inference (CUDA) | **Working** | Verified on an RTX 4090 |
| Corrections | **Working** | CLI only (`lore correct`); the app's source view is read-only |
| MCP server | **Working** | Read-only, keyword search, stdio transport |
| Evaluation harness | **Working** | recall@5, recall@10, MRR |
| Reranking | **Working** | Top 30 candidates scored by Qwen3-Reranker 0.6B |
| Figure captioning | **Working** | CLI stage with Qwen3-VL 8B, writes `ai_generated` descriptions |
| Chapter/section summaries | **Working** | Qwen3.5 9B; chapter overviews built from section summaries |
| Review queue | **Working** | Approve/edit AI captions and summaries in one screen |
| Cross-book catalog / topic index | **Working** | Clustered topics, manual merges, synthesized overviews, `catalog.json`, `topics.json`, `CATALOG.md` |
| OCR / scanned PDFs | **Partly done** | Tesseract fallback on low-text pages, `deu+eng` with `eng` fallback |
| Packaging and installers | **Partly done** | Portable Windows zip, Inno Setup script, Linux/macOS tarball, `lore gc` |

---

## What works today

You can run the whole loop on a normal digital PDF:

1. **Add a material** — from the app or `lore add material.pdf`. The upload form
   asks for a subject, grade and material type (book, worksheet, guide,
   curriculum, map, other) before the file picker. Drag-and-drop uses sensible
   defaults. The PDF is copied into the vault, text and layout blocks are
   extracted, page images and figure crops are written, and the material is
   chunked into passages and indexed.
2. **Automatic enrichment** — the language is detected from the extracted text
   when left on auto, structural tags are written from the subject, grade, type,
   title and chapter titles, and the selected embedding model runs immediately
   when it is installed. No extra button is needed for semantic search.
3. **Browse it** — the Library shows subject/grade **areas** with their own
   **Upload** buttons, plus a full-width table of materials. The detail screen
   has three user-facing tabs:
   - **Text** — a clean reading preview without Markdown or extraction markers
   - **Figures** — extracted image crops with page references
   - **Summaries** — chapter and section overviews with page ranges
   There is no chunk or block editor in the app; source text is read-only.
4. **Edit only the material metadata** — the **Edit** dialog changes the title,
   subject, grade, language and type. Auto tags are shown read-only. Advanced
   extraction corrections remain available through `lore correct` for
   maintainers, not in the normal UI.
5. **Search it** — keyword search works out of the box. Toggle **Semantic** to add
   vector search; the first query starts the selected embedding model. With
   **Rerank** on (the default), the local reranker scores the top 30 candidates
   and decides the order. Technical engine names stay out of the main UI.
6. **Choose models** — a new vault selects the recommended set for the detected
   hardware, replacing a missing selection with the best installed alternative.
   The Models screen (`Ctrl/⌘ 4`) and Settings → Models show the active model per
   role; **Set up for this machine** downloads what is missing.
7. **Describe figures** — `lore caption` or the **Describe figures** button in
   the Figures tab runs the selected vision model over the crops and writes
   searchable descriptions into `figures.json`.
8. **Summarize it** — `lore summarize` or the **Write summaries** button in the
   Summaries tab writes a chapter overview and one summary per section into
   `summaries.json`. The job appears in Jobs and rebuilds the catalog.
9. **Build the catalog** — `lore catalog` groups materials by subject and grade,
   lists their chapters, and derives a topic index from chapter titles into
   `catalog/`. The Catalog screen (`Ctrl/⌘ 5`) shows and rebuilds it without a
   model.
10. **Review AI text** — the Review screen (`Ctrl/⌘ 6`) collects every unapproved
    caption and summary with Approve, Edit and Open source actions.
11. **Let an agent use it** — `lore serve` exposes `list_books`, `search`,
    `get_chunk`, `get_related`, `get_figure`, `get_summaries` and `get_catalog`
    over MCP stdio. `list_books` includes `material_type` and `tags`.

### The important guarantee

There is **no daemon, no Ollama, no always-running service**. A model is started
only when a stage needs it and is stopped afterwards. On Windows a job object
guarantees the child process dies even if Lore is force-killed. This was tested:

```
before_kill=1   after_kill=0
```

### Where the data lives

The **vault is the product**. Materials, extracted blocks, corrections and
passages are plain files. SQLite (`.lore/state.sqlite`) is a rebuildable cache:
deleting it costs time, never data. A vault can be copied, synced or put on a USB
stick.

---

## What is partly done

These features exist but are not finished enough to call complete:

- **Semantic retrieval** — keyword and dense vectors are fused with RRF and then
  reranked, but:
  - similarity is a brute-force cosine scan over all vectors (fine for thousands
    of passages, not millions);
  - the app starts the embedding and reranker servers on the UI thread, so the
    first semantic query pauses for about a second;
  - switching embedding models requires re-embedding, otherwise search falls
    back to keyword results for that material.
- **Material metadata and tags** — subject, grade, type, language and title are
  editable; tags are generated automatically from the area, type, title and
  chapter structure and shown read-only. Semantic AI tags (a model-written
  vocabulary) are not generated yet.
- **Model manager** — downloading, cancel/resume, deletion and disk usage work,
  and "Set up for this machine" downloads the recommended set and makes it
  active. A selected model that is missing is replaced by the best installed
  alternative. The recommended set may include models that are not downloaded
  until setup runs; automatic embeddings wait until one is available.
- **Captions** — generated captions are stored in `figures.json` and can be
  produced from the Figures tab or `lore caption`. The figure modal and Review
  queue can approve or edit a description; the AI draft and every prior version
  are kept with timestamps and can be restored. A running job cannot be
  cancelled.
- **Summaries** — stored in `summaries.json` and produced from the Summaries tab
  or `lore summarize`; approving or editing keeps the AI draft and a revision
  history with restore, both per item.
- **Catalog** — topics are clustered lexically from chapter titles (exact,
  spelling variants and token overlap), can be merged by hand through
  `catalog/overrides.json` or the Catalog screen, and can be synthesized into
  cross-book overviews that survive an unchanged rebuild. There is no
  embedding-based clustering or per-topic editing yet.
- **Corrections** — conflicts are detected by block id plus original-text hash.
  The app's source view is read-only; corrections are CLI-only (`lore correct`)
  and there is no side-by-side conflict resolution screen.
- **MCP server** — read-only and keyword-only. It exposes summaries, captions,
  material types and tags, but not hybrid search.
- **Extraction** — PyMuPDF handles digital PDFs well. Pages with fewer than 40
  characters fall back to Tesseract OCR through PyMuPDF; the text is tagged
  `tier: 1` and `tool: "pymupdf ocr"`. OCR needs Tesseract on `PATH` or in a
  default install location and the matching traineddata (`deu+eng`, falling
  back to `eng`). Vector diagrams without a raster image are still skipped, and
  OCR confidence is not scored.
- **Packaging** — `scripts/package.ps1` builds a portable Windows zip,
  `packaging/lore.iss` builds an Inno Setup installer, and
  `scripts/package.sh` builds a Linux/macOS tarball. There is no code signing,
  auto-update or macOS `.app` bundle. See `docs/PACKAGING.md`.
- **Cross-platform** — Windows is the tested build machine. CI compiles and
  tests on Ubuntu and Windows; macOS runs on tags/manual. The force-kill
  guarantee is Windows-specific, and `scripts/fetch-llama.ps1` is PowerShell
  only.
- **GPU inference** — CUDA is verified on the RTX 4090. Metal and CPU paths are
  implemented but have not been exercised on real hardware here.

---

## What is not started

- **Signing and distribution**: code signing, auto-update, a macOS `.app`
  bundle and a first-run wizard.
- **Semantic AI tags**: a local model pass that writes a richer tag vocabulary
  and topic labels; the current tags are structural.
- **Polish**: light theme, localization, window position persistence,
  incremental re-embedding.

---

## UI audit — 7 November 2026

What changed in the interface:

- Screen titles all use the same display size; Search and Jobs no longer use a
  smaller heading.
- Library columns use fixed positions, so PAGES, PASSAGES, FIGURES and STATUS
  line up with their headers at every width.
- The material detail has three tabs only: **Text**, **Figures**, **Summaries**.
  The technical Chunks and Source/Blocks tabs were removed from the app; source
  text is read-only and corrections are a CLI feature.
- The Text tab renders headings and page breaks as readable content instead of
  showing Markdown, HTML comments or `h1` block badges.
- Body copy is 14 px again in the text preview and chunk reader; the 11.5 px
  floor is respected by badges and table headers.
- Every clickable row (search result, figure card, source block) shows a pointer
  cursor and a hover outline; primary actions use the accent fill.
- Empty states use the platform modifier key (`Ctrl+O` on Windows) instead of a
  hard-coded ⌘.
- Settings → Keyboard lists Catalog (`Ctrl+5`) and Review (`Ctrl+6`).
- The Upload dialog chooses subject, grade, material type, language and title
  before the file picker, and the Library shows subject/grade areas with their
  own Upload buttons.

Still open in the UI audit:

- Verify every screen at the minimum 1100×700 window size.
- Check long subject and material titles in the area cards and table.
- Decide whether the stage strip should stay visible or collapse behind a
  "Details" disclosure.

---

## Measured state

Fixture vault: 2 materials, 12 passages, 2 figures, 12 embeddings.

| Check | Result |
|---|---|
| Core tests | 50 passed |
| Extract tests | 5 passed |
| Protocol tests | 3 passed |
| Clippy (workspace, all targets) | Clean, and now enforced in CI with `-D warnings` |
| `cargo fmt --check` | Clean, and now enforced in CI |
| Keyword retrieval | recall@5 1.00 · recall@10 1.00 · MRR 0.89 |
| Keyword + rerank | recall@5 1.00 · recall@10 1.00 · MRR 1.00 |
| Hybrid retrieval | recall@5 1.00 · recall@10 1.00 · MRR 0.92 |
| Hybrid + rerank | recall@5 1.00 · recall@10 1.00 · MRR 1.00 |
| Embedding speed | 12 passages in 0.2 s |
| Captioning (fixtures) | 2 figures in 1.5 s · Qwen3-VL 8B on CUDA |
| Summaries (fixtures) | 17 summaries in 14.8 s · Qwen3.5 9B on CUDA |
| Catalog (fixtures) | 2 materials · 5 chapters · 3 topics · 3 synthesized overviews |
| OCR (synthetic scan) | 1 page · 67 chars · `tier: 1` · Tesseract 5.4 |
| Windows package | 11.1 MB zip · app + CLI + sidecar + docs |
| `lore gc --dry-run` | 156 KB database · 0 orphan embeddings · 0 partial downloads |
| App semantic query | ~1.0 s including query embedding |
| GPU | `CUDA0: NVIDIA GeForce RTX 4090 (24563 MiB)` |
| Embedding dimension | 1024 |

The gains are small on a 12-passage fixture, and the current reranker is sharper
than the one it replaced: Qwen3-Reranker lifts keyword search from MRR 0.89 to
1.00 and hybrid from 0.92 to 1.00, where BGE-Reranker stayed at 0.92. The
meaningful test is a real vault with hundreds or thousands of chunks; that is
why the evaluation set matters. `lore eval`, `lore eval --hybrid` and
`lore search` rerank by default; pass `--no-rerank` to compare against the fused
order.

The fixture figures are synthetic gradients, so the two generated captions prove
the pipeline runs but say nothing about quality on maps or diagrams. Run
`lore caption` on a real book before judging the model.

The fixture summaries are real German prose and read correctly, but the fixture
text is synthetic, so they are a pipeline and format check, not a content
benchmark.

---

## How to try it

```bash
# 1. Build
cargo build --release -p lore-app -p lore-cli

# 2. Create a vault and add a PDF
cargo run -p lore-cli -- --vault ./vault init
cargo run -p lore-cli -- --vault ./vault add book.pdf \
    --subject mathematics --grade 6 --language de

# 3. Check the environment
cargo run -p lore-cli -- --vault ./vault doctor

# 4. Get a model, embed, describe figures, summarize
cargo run -p lore-cli -- --vault ./vault models pull --recommended
cargo run -p lore-cli -- --vault ./vault embed
cargo run -p lore-cli -- --vault ./vault caption
cargo run -p lore-cli -- --vault ./vault summarize
cargo run -p lore-cli -- --vault ./vault catalog

# 5. Search, evaluate, or open the app
cargo run -p lore-cli -- --vault ./vault search "gemeinsamer Nenner" --hybrid
cargo run -p lore-cli -- --vault ./vault eval --hybrid
cargo run -p lore-app
```

Search reranks by default; add `--no-rerank` to see the fused order instead.

On this machine the installed models are **Qwen3-Embedding 0.6B**,
**Qwen3-VL 8B**, **Qwen3.5 9B** and **Qwen3-Reranker 0.6B** (the older BGE
reranker is still on disk). The 4090 recommendation is **Qwen3-Embedding 4B**,
**Qwen3-VL 8B**, **Qwen3.5 9B** and **Qwen3-Reranker 0.6B**; download them from
the Models screen. Qwen3-VL 30B-A3B is the maximum-quality captioning option on
26 GB+ cards.

llama.cpp binaries are not committed. Fetch them once with:

```powershell
powershell -ExecutionPolicy Bypass -File scripts/fetch-llama.ps1
```

---

## Recommended next steps

In order of value per unit of work:

1. **Semantic tags.** Run the local summarizer over a short excerpt to add
   model-written topic tags alongside the structural ones, then expose them in
   filters and MCP.
2. **Distribution.** Code signing, auto-update and a macOS `.app` bundle once
   there is a release channel.
3. **Catalog polish.** Embedding-based topic clustering once a real collection
   shows where lexical grouping and manual merges are not enough.
4. **Polish.** Light theme, localization, window position persistence and
   incremental re-embedding.

---

## Decisions that shape the project

These are deliberate and should not be undone casually:

- **Local first, no cloud.** No account, no upload, no telemetry.
- **No daemon.** llama.cpp runs as a child process owned by Lore and is killed
  with it. No Ollama, no background service, no startup entry.
- **Files are master data.** SQLite and vectors are caches. A vault must remain
  portable and rebuildable.
- **Corrections live outside the database**, keyed by block id and original-text
  hash, so re-extraction reports conflicts instead of corrupting edits.
- **Evaluate retrieval changes** against a question set instead of guessing.
- **Never commit book content.** `vault/`, `testdata/`, model files and
  screenshots are gitignored.
- **Pin egui/eframe to 0.33.3** until the app is ready for the 0.34 API change.

---

## Where to look next

| Document | Contents |
|---|---|
| `README.md` | Setup, commands, vault layout, platform notes |
| `docs/ARCHITECTURE.md` | Crate boundaries, data flow, storage model |
| `docs/MODELS.md` | Model catalog, paths, licences, embedding workflow |
| `docs/MCP.md` | MCP tools, schemas and agent examples |
| `docs/REVIEW_RESPONSE.md` | Point-by-point answer to the architecture review |
| `docs/eval.example.jsonl` | Example evaluation questions |
