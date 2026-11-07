# Review response

Response to the 7 Nov 2026 architecture review. This records what changed, what
is accepted but not built, and what is deliberately deferred. It is a working
document, not a promise.

## Accepted and implemented

### Geometry blocks are the source of truth (review 3.1)

`blocks.jsonl` now exists per book: one record per block with `block_id`, `page`,
`type`, `bbox`, `reading_order`, `text`, `size`, `tier`, `tool`, `confidence`.
`book.md` and the chunker both derive from the same block list, so Markdown is a
view rather than the only copy. `structure.jsonl` remains as a page-grouped
compatibility view for books extracted before this change; new books write both
and the chunker prefers `blocks.jsonl`.

Still open: per-page tiering (text layer / layout VLM / scan model) and a
printed-page-number field. The sidecar already records `tier: 0` per block so the
field is in place when the VLM backends land.

### Keyword retrieval from day one (review 3.4)

SQLite FTS5 with BM25, weighted toward title and section, is live. It filters by
book and content type and handles German compounds through prefix queries. This
is deliberately not Tantivy: one embedded store instead of two, with the same
observable behaviour for desktop-scale corpora. Vector search landed next, and
the reranker now sits on top of the fused list.

### Local reranking (review 3.4)

The selected cross-encoder runs as a second llama.cpp child on llama.cpp's
`/rerank` endpoint. Search takes the top 30 candidates from either keyword or
hybrid retrieval, scores them, and reorders. Scores travel with the results so
the printed order always explains itself, and `--no-rerank` restores the fused
order for comparison. No reranker installed means no cost and no error.

### Chunks are block-derived and citable

Chunks keep chapter, section, page range, kind, token estimate and text. The
chunker never splits a block and starts a new chunk at every heading. Solutions
and exercises are classified from section names, with German and English terms.

### Self-describing vault (review 3.9)

Each book now gets `stages.json` with stage, status, tool, message and timestamps,
written from the same state as SQLite. `.lore/` remains disposable. `chunks.jsonl`
is written atomically (temp file, then rename), so an interrupted run cannot leave
a half-written chunk file.

### Linux and cross-platform use (review 3.11)

eframe 0.33 already enables X11 and Wayland by default; `rfd` uses the XDG portal,
so there is no GTK build dependency. CI now builds and tests on Ubuntu, Windows and
macOS. `xdg-open` is wired for "open folder". The sidecar resolves `python3` and
`.venv/bin/python` before falling back.

### MCP serving (review 3.7)

`lore serve` exposes the vault read-only over MCP stdio with seven tools:
`list_books`, `search`, `get_chunk`, `get_related`, `get_figure`,
`get_summaries`, `get_catalog`. Every search
result carries `chunk_id`, book, section and pages; `get_chunk` marks text as
verbatim, and `search` returns a citation rule for the agent. The server name is
`lore`, so clients can distinguish it from other servers. See `docs/MCP.md`.

### Readability and review ergonomics (review 3.6, UI)

A type scale, bundled Inter, a UI-scale setting and a sortable library table with
per-book chunk and figure counts. The review UI exposes stage state per book,
the extracted text, the chunk list with provenance, and the figure crops.

### Evaluation (review 3.8)

`lore eval` reads `vault/eval/questions.jsonl` and reports recall@5, recall@10
and MRR. It supports `--json` for CI and `--min-recall` for a failing exit code.
On its first run it caught a real chunker defect: short pages were dropped by an
over-aggressive minimum length, losing an entire chapter. Fixing that moved
recall@5 from 0.83 to 1.00 on the fixture set. See `docs/eval.example.jsonl`.

### Corrections (review 3.6)

`corrections.jsonl` per book, keyed by `block_id` + the hash of the original text.
`lore correct` / `lore uncorrect` apply edits and deletes, re-chunk the book, and
report conflicts when the source changed. The desktop app's **Blocks** tab exposes
the same operations visually. The overlay lives in the vault, not SQLite, so review
decisions survive a rebuild.

### Hybrid retrieval (review 3.4)

BM25 and dense retrieval are fused with reciprocal rank fusion. `lore embed`
stores vectors with the model id and dimension; hybrid search only compares
vectors from the selected model, so a model change degrades to keyword search
until re-embedding. On the fixture, hybrid improved MRR from 0.89 to 0.92. The
desktop Search screen has a Hybrid toggle; the embedding server starts on first
use, is owned by the app, and is killed on exit (Windows job object).

The reranker now runs in the query path. `lore search`, `lore eval` and the
desktop Search screen take the top 30 candidates and score them with the
selected cross-encoder before cutting to the requested number of results. Each
result carries the score that placed it, the reranker starts on first use and
dies with the app, and `--no-rerank` restores the fused order for comparison.
On the fixture, reranking with Qwen3-Reranker 0.6B lifts plain keyword search
from MRR 0.89 to 1.00 and hybrid from 0.92 to 1.00; the older BGE reranker
stayed at 0.92. The effect is expected to matter more on a real vault.

### Figure captioning (review 3.2)

`lore caption` runs the selected vision model over the crops with llama.cpp's
`mtmd` projector and writes a 2-3 sentence description into `figures.json` with
`ai_generated: true`. The catalog now carries a Qwen3-VL ladder (2B/4B/8B/
30B-A3B) plus Gemma 4 12B and keeps the older Qwen2.5-VL 3B and Gemma 3 4B for
existing vaults. Captions are restored by figure id after re-extraction, and the
MCP `get_figure` tool marks them as AI-generated.

### Summaries (review 3.5)

`lore summarize` groups chunks by chapter and section, writes one summary per
section, then builds each chapter overview from its section summaries so a long
chapter is never sent to the model in one piece. Summaries go to
`summaries.json` with page ranges, `ai_generated` and the model id. The app's
Summaries tab renders the hierarchy; MCP exposes `get_summaries`. Thinking is
disabled for Qwen3.5 (`chat_template_kwargs.enable_thinking = false`).

### Cross-book catalog (review 3.5)

`lore catalog` groups books by subject and grade, lists each book's chapters
with page ranges and summaries, and derives a topic index from chapter titles
with lexical clustering: exact matches, spelling variants and strong token
overlap merge. Exercise, solution and book-overview chapters are skipped. A
`--synthesize` pass (or the Catalog screen button) writes a cross-book topic
overview from the chapter summaries. It writes `catalog/catalog.json`,
`topics.json` and `CATALOG.md`; MCP exposes it as `get_catalog`.

## Accepted, not built yet

| Review item | Why it is next | Blocker |
|---|---|---|
| Embedding-model guard (3.4.6) | Vectors are model-tagged; a switch falls back to keyword until re-embed | Full guard UI |
| `eval/` CI gate | Run `lore eval --min-recall` in CI | Needs a real question set per vault |
| Tiered extraction (3.1) | Handles scans and complex layouts | Needs bake-off and model packaging |

## Deliberately deferred

- **GraphRAG / LightRAG.** Still not justified before hybrid retrieval is
  measured. The reviewer agrees.
- **Tantivy + LanceDB in v1.** Two embedded stores add operational surface for a
  desktop app. SQLite FTS5 is the honest first index; adding vectors later can
  live in the same SQLite file or in LanceDB without changing the vault format.
- **One universal binary for CUDA and Metal.** Build-time features per platform,
  as the reviewer recommends.
- **WebP page previews.** PyMuPDF's encoder support is platform-dependent; PNG at
  140 DPI is predictable. Revisit when `lore gc` and on-demand rendering exist.
- **Light theme.** The palette intentionally matches TeacherPro (dark). A light
  variant needs its own contrast pass, not a colour inversion.

## Corrections to the review

- The review lists "no reranker" and "keyword search later"; both were already
  planned, and the reranker now runs in the query path.
- `structure.jsonl` was never intended as the only copy of geometry; it already
  carried `bbox` per block. The change to `blocks.jsonl` makes that explicit and
  adds stable block ids.
- The review suggests prototyping retrieval in Python. The vault format is the
  contract, so the current Rust implementation is already testable with the CLI
  (`lore search`, `lore reindex`) without a notebook detour.
