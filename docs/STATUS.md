# Lore — Status

_Last updated: 7 November 2026_

A plain-language snapshot of where Lore stands: what works end to end, what is
partly finished, what has not been started, and what should happen next.

Lore turns a folder of teaching PDFs into a citable, searchable knowledge base
for lesson-planning agents. It runs entirely on your machine, uses llama.cpp for
local inference, and never leaves a background service running.

---

## At a glance

| Area | State | Notes |
|---|---|---|
| Desktop app (Rust + egui) | **Working** | Library, book detail, search, catalog, review, jobs, settings, models |
| PDF ingestion | **Working** | Digital PDFs through a PyMuPDF sidecar |
| Text, block and figure extraction | **Working** | Blocks keep page, bounding box and reading order |
| Chunking | **Working** | Page ranges, exercise/solution classification |
| Keyword search (BM25 / FTS5) | **Working** | Book and content-type filters |
| Embeddings | **Working** | 1024-dim vectors stored in SQLite |
| Hybrid search (BM25 + vectors) | **Working** | Fused with reciprocal rank fusion |
| Model manager | **Working** | 19-model catalog, hardware-aware setup, cancel/resume, delete |
| GPU inference (CUDA) | **Working** | Verified on an RTX 4090 |
| Corrections | **Working** | CLI and visual Blocks tab; hash-guarded overlay |
| MCP server | **Working** | Read-only, keyword search, stdio transport |
| Evaluation harness | **Working** | recall@5, recall@10, MRR |
| Reranking | **Working** | Top 30 candidates scored by Qwen3-Reranker 0.6B |
| Figure captioning | **Working** | CLI stage with Qwen3-VL 8B, writes `ai_generated` descriptions |
| Chapter/section summaries | **Working** | Qwen3.5 9B; chapter overviews built from section summaries |
| Review queue | **Working** | Approve/edit AI captions and summaries in one screen |
| Cross-book catalog / topic index | **Working** | `catalog.json`, `topics.json`, `CATALOG.md`; Catalog screen and MCP tool |
| OCR / scanned PDFs | **Not started** | PyMuPDF text layer only |
| Packaging and installers | **Not started** | Icons and desktop file exist |

---

## What works today

You can run the whole loop on a normal digital PDF:

1. **Add a book** — from the app or `lore add book.pdf`. The PDF is copied into
   the vault, text and layout blocks are extracted, page images and figure crops
   are written, and the book is chunked and indexed.
2. **Browse it** — the Library shows every book with chunk and figure counts.
   The detail screen has five tabs:
   - **Text** — the reconstructed readable text
   - **Chunks** — exactly what search and agents will see
   - **Blocks** — the visual correction editor
   - **Figures** — extracted image crops with page references
   - **Summaries** — chapter and section overviews with page ranges
3. **Search it** — keyword search works out of the box. Toggle **Hybrid** to add
   semantic search; the first query starts the selected embedding model. With
   **Rerank** on (the default), the local reranker then scores the top 30
   candidates and decides the order.
4. **Correct extraction mistakes** — select a block in the Blocks tab, edit or
   delete it, and save. The correction is stored in `corrections.jsonl` and the
   book is re-chunked. The source PDF is never modified.
5. **Choose models** — a new vault selects the recommended set for the detected
   hardware. The Models screen (`Ctrl/⌘ 4`) and Settings → Models show the active
   model per role with installed/recommended markers; **Set up for this machine**
   downloads what is missing and activates the set. The same is available as
   `lore models list/pull/use`.
6. **Describe figures** — `lore caption` or the **Describe figures** button in
   the Figures tab runs the selected vision model over the crops and writes
   searchable descriptions into `figures.json`. The app shows them with an
   "AI · verify" marker while the job appears in Jobs.
7. **Summarize it** — `lore summarize` or the **Write summaries** button in the
   Summaries tab writes a chapter overview and one summary per section into
   `summaries.json`. Chapter summaries are built from the section summaries, so
   long chapters are never sent in one piece. The job appears in Jobs and
   rebuilds the catalog when it finishes.
8. **Build the catalog** — `lore catalog` groups books by subject and grade,
   lists their chapters, and derives a topic index from chapter titles into
   `catalog/`. The Catalog screen (`Ctrl/⌘ 5`) shows and rebuilds it without a
   model.
9. **Review AI text** — the Review screen (`Ctrl/⌘ 6`) collects every unapproved
   caption and summary with Approve, Edit and Open source actions.
10. **Let an agent use it** — `lore serve` exposes `list_books`, `search`,
    `get_chunk`, `get_related`, `get_figure`, `get_summaries` and `get_catalog`
    over MCP stdio.

### The important guarantee

There is **no daemon, no Ollama, no always-running service**. A model is started
only when a stage needs it and is stopped afterwards. On Windows a job object
guarantees the child process dies even if Lore is force-killed. This was tested:

```
before_kill=1   after_kill=0
```

### Where the data lives

The **vault is the product**. Books, extracted blocks, corrections and chunks are
plain files. SQLite (`.lore/state.sqlite`) is a rebuildable cache: deleting it
costs time, never data. A vault can be copied, synced or put on a USB stick.

---

## What is partly done

These features exist but are not finished enough to call complete:

- **Hybrid retrieval** — BM25 and dense vectors are fused with RRF and then
  reranked, but:
  - similarity is a brute-force cosine scan over all vectors (fine for thousands
    of chunks, not millions);
  - the app starts the embedding and reranker servers on the UI thread, so the
    first hybrid query pauses for about a second;
  - switching embedding models requires re-running `lore embed`, otherwise
    search falls back to keyword results for that book.
- **Model manager** — downloading, cancel/resume, deletion and disk usage work,
  and "Set up for this machine" downloads the recommended set and makes it
  active. A selected model that is missing is replaced by the best installed
  alternative. The recommended set may include models that are not downloaded
  until setup runs.
- **Captions** — generated captions are stored in `figures.json` and can be
  produced from the Figures tab or `lore caption`. The figure modal and Review
  queue can approve or edit a description and keep the previous AI text as a
  draft for comparison and restore; there is no multi-step version history, and
  a running job cannot be cancelled.
- **Summaries** — stored in `summaries.json` and produced from the Summaries tab
  or `lore summarize`; approving or editing keeps the AI draft for comparison
  and restore, but there is no multi-step version history.
- **Catalog** — topics are grouped from chapter titles and skip exercise or
  solution chapters. There is no embedding-based clustering, manual topic
  editing, or per-topic synthesis yet.
- **Corrections** — conflicts are detected by block id plus original-text hash,
  but there is no side-by-side conflict resolution screen yet.
- **MCP server** — read-only and keyword-only. It exposes summaries and captions,
  but not hybrid search.
- **Extraction** — PyMuPDF handles digital PDFs well. There is no OCR tier for
  scans, and vector diagrams without a raster image are skipped.
- **Cross-platform** — Windows is the tested build machine. CI compiles and
  tests on Ubuntu and Windows; macOS runs on tags/manual. The force-kill
  guarantee is Windows-specific, and `scripts/fetch-llama.ps1` is PowerShell
  only.
- **GPU inference** — CUDA is verified on the RTX 4090. Metal and CPU paths are
  implemented but have not been exercised on real hardware here.

---

## What is not started

- **OCR tier** for scanned books and image-only pages.
- **Packaging**: installers, code signing, auto-update, `lore gc`.
- **Polish**: light theme, localization, window position persistence,
  background embedding jobs with progress, incremental re-embedding.

---

## Measured state

Fixture vault: 2 books, 12 chunks, 2 figures, 12 embeddings.

| Check | Result |
|---|---|
| Core tests | 45 passed |
| Protocol tests | 3 passed |
| Clippy (workspace, all targets) | Clean, and now enforced in CI with `-D warnings` |
| `cargo fmt --check` | Clean, and now enforced in CI |
| Keyword retrieval | recall@5 1.00 · recall@10 1.00 · MRR 0.89 |
| Keyword + rerank | recall@5 1.00 · recall@10 1.00 · MRR 1.00 |
| Hybrid retrieval | recall@5 1.00 · recall@10 1.00 · MRR 0.92 |
| Hybrid + rerank | recall@5 1.00 · recall@10 1.00 · MRR 1.00 |
| Embedding speed | 12 chunks in 0.2 s |
| Captioning (fixtures) | 2 figures in 1.5 s · Qwen3-VL 8B on CUDA |
| Summaries (fixtures) | 17 summaries in 14.8 s · Qwen3.5 9B on CUDA |
| Catalog (fixtures) | 2 books · 5 chapters · 3 topics · no model |
| App hybrid query | ~1.0 s including query embedding |
| GPU | `CUDA0: NVIDIA GeForce RTX 4090 (24563 MiB)` |
| Embedding dimension | 1024 |

The gains are small on a 12-chunk fixture, and the current reranker is sharper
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

1. **Multi-step version history.** The AI draft is kept beside an edit and can
   be restored; keeping every revision with timestamps is the next step.
2. **Topic clustering and synthesis.** The catalog groups chapter titles; using
   embeddings or the summarizer to merge near-duplicate topics and write a
   cross-book topic page is the next quality step.
3. **OCR tier.** Add PaddleOCR-VL behind the existing sidecar contract for
   scanned books. Nothing above the sidecar should change.
4. **Packaging.** Installers, signing and a first-run experience.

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
