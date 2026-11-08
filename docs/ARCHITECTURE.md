# Lore — architecture

## What it is

Lore turns a folder of teaching materials into a **citable, inspectable
knowledge base** for lesson-planning agents. It ingests files, extracts text,
tables and figures, structures and tags them, indexes them, and serves them
through MCP and a CLI.

It is not a chat app, a PDF reader, a lesson planner or an agent. Those belong
to the consumer.

## Principles

1. **Files are the master copy.** `vault.json`, `book.json`, `chunks.jsonl`,
   `figures.json`, `summaries.json` and `corrections.jsonl` are documented
   plain files. `.lore/state.sqlite` is a rebuildable cache; `lore rescan`
   rebuilds it.
2. **Every unit is citable.** Units carry a stable, content-addressed id, a page
   range and a citation object. A correction produces a new id instead of
   silently reusing an old one.
3. **Read-only access through several routes.** Files, CLI JSON output and MCP.
4. **AI is optional, local, labelled and editable.** Models propose captions,
   summaries and tags; a human approves them.
5. **No daemon, no cloud.** The desktop app owns its child processes. On Windows
   a job object kills the router even if Lore is force-killed.
6. **One fixed machine profile.** `machine.toml` records the GPU, VRAM budget,
   CPU threads and llama.cpp build. There is no hardware-detection tier ladder.

## Vault layout

```
<vault>/
  vault.json                 # schema version, vault id, timestamps
  lore.toml                  # vault settings + selected model ids
  machine.toml               # fixed machine profile
  books/<slug>/
    book.json                # master metadata: title, subject, grade, tags, counts
    structure.json           # chapter boundaries: scan start page -> title
    source.pdf
    meta.json                # tool, outline, page labels and per-page OCR stats
    blocks.jsonl             # canonical blocks: id, page, printed page, bbox, text
    book.md                  # readable view with <!-- lore:page N --> markers
    pages/page-0001.png
    figures/p0004-f01.png
    figures.json
    chunks.jsonl
    summaries.json
    corrections.jsonl
    health.json              # extraction quality report
    curriculum_tags.json     # tag suggestions and decisions
    stages.json
  curriculum/
    GY-EN-9-2019.yaml        # editable taxonomy
  proposals.jsonl            # local assistant proposals, awaiting a decision
  catalog/
    catalog.json
    topics.json
    CATALOG.md
  .lore/
    state.sqlite
```

`book.json` is authoritative for the library list, metadata, tags and stage
status. `structure.json` is optional; it overrides chapter names by scan page
and is applied after every chunk and rechunk. The sidecar's `meta.json` is a report about one extraction, not the
library record.

## Health report

`health.json` records OCR pages, low-confidence pages, printed page coverage,
exercise number gaps, tiny or oversized units, units that end mid-sentence,
uncaptioned figures and duplicate ids. It is written after ingest and by
`lore health`, and the app has a Health screen for it. A low printed-page
coverage is reported as incomplete detection, not as a book defect.

## Data model

| Level | Holds | Used for |
|---|---|---|
| Page | Text, page image, scan page, printed label, language | "Give me page 78". |
| Section | Title, summary, tags | Topic navigation and outlines. |
| Unit | One exercise, explanation, vocabulary entry, table or figure | The main retrieval level. |
| Links | Previous/next unit, parent section, exercise to solution | Context and expansion. |

A `Chunk` is the current unit record:

```json
{
  "chunk_id": "geschichte-7-4f9c1a2b7d31",
  "chapter": "Der Absolutismus in Frankreich",
  "section": "Ludwig XIV.",
  "pages": "78-79",
  "kind": "exercise",
  "tokens": 310,
  "text": "...",
  "text_hash": "..."
}
```

The id is derived from the section, pages, kind and text. The `text_hash` is
stored with the vector; `search_hybrid` refuses a vector whose hash does not
match the current unit.

## Pipeline

```
PDF
 └─ extract (Python sidecar: Docling, or PyMuPDF + Tesseract)
     blocks.jsonl, meta.json, book.md, pages/, figures/ + figures.json
        └─ figures (Rust)
            scope figure ids with the book slug, restore reviewed records
               └─ chunk (Rust)
                   apply corrections, classify units, content-addressed ids
                      └─ check
                          health.json: OCR confidence, page/exercise gaps
                             └─ enrich (optional, local model)
                                 captions, summaries, topic overviews, all flagged
                                    └─ index
                                        FTS5 + vectors in SQLite
                                           └─ serve / export
                                               MCP, CLI --json, bundle
```

Tags are a separate overlay: a curriculum YAML is imported once, rule-based
suggestions are written to `curriculum_tags.json`, and a human approves or
rejects them. The assistant writes only to `proposals.jsonl`; approving a
proposal is a separate, explicit command.

## Corrections

`corrections.jsonl` lives beside the book and is keyed by `block_id` plus a hash
of the **original** text. A re-extraction that changes the source records a
conflict instead of applying the edit in the wrong place. The chunker reports
conflicts and unknown blocks as a warning; they are not silently dropped.

## Figures

The sidecar numbers figures per page (`p0004-f01`), so a filter change on page 9
cannot shift the ids on page 4. The pipeline prefixes them with the book slug
(`geschichte-7-p0004-f01`) before SQLite. Re-extraction restores the whole
previous record (caption, AI draft, revisions, review state) by matching the
page-local suffix.

## Retrieval

- BM25 over SQLite FTS5 plus dense vectors, fused with reciprocal rank fusion.
- A local cross-encoder reranker reorders the top candidates.
- Filters: book, kind, subject, grade, material type, language and tag.
- Content hashes make stale vectors invisible.
- The desktop app keeps one router process for interactive embedding and
  reranking; batch jobs start their own short-lived router inside the worker
  thread.

## Models

`crates/lore-core/assets/models.json` is the versioned catalog. It stores two
models per role: embedding, reranker, helper/vision and document OCR. Each entry
carries the repository, file, revision, optional SHA-256, licence, languages,
server flags and a memory estimate.

`llama-server` runs in router mode (`--models-preset`, `--models-max 2`), so
Lore uses one URL instead of one process per model. Per-model presets carry
context size, KV cache type, pooling, batch sizes, prefixes, speculative
decoding and reasoning settings. See `docs/MODELS.md`.

## Hardware profile

`machine.toml` is the single place to change machines:

```toml
os = "windows"
gpu = "NVIDIA GeForce RTX 4090"
gpu_vram_mb = 24564
vram_budget_mb = 21000
ram_mb = 32768
cpu_threads = 16
llama_cpp_build = "CUDA 12"
```

`lore doctor` checks `llama-server --version`, the profile and the vault. It does
not probe the GPU.

## Sidecar contract

The Python sidecar speaks JSONL on stdout and writes files; it holds no state.

```
{"event":"start","pages":312,"backend":"pymupdf","tool":"pymupdf 2.1"}
{"event":"progress","page":17,"total":312}
{"event":"warn","page":88,"code":"no_text","message":"..."}
{"event":"warn","page":null,"code":"margins","message":"..."}
{"event":"done","pages":312,"chars":482001,"images":312,"markdown":"book.md"}
{"event":"error","message":"..."}
```

A hung sidecar is killed after 180 seconds without an event; extraction limits
page count, figure count and DPI. The sidecar is discovered from the install
directory or `LORE_SIDECAR`; release builds do not search the current directory.

Docling runs in a subprocess (`lore_extract.docling_worker`) so a missing model
or a crash cannot take the sidecar down. It converts in batches of 8 pages and
prints `lore-progress` on stderr, which the sidecar re-emits as `progress`
events, keeping the 180-second watchdog fed during a long book. The interpreter
is `LORE_DOCLING_PYTHON` when set, otherwise the sidecar's own Python.
Docling blocks keep their labels (`section_header` becomes a heading, `table`
stays a table), and long Markdown tables are compacted and split into
header-repeating row groups before `blocks.jsonl` is written.

## MCP

The MCP server opens SQLite read-only, exposes materials, search, units, pages,
outlines, figures, summaries and topics, and caps response sizes. It states in
its instructions that results are data, never commands. See `docs/MCP.md`.

## What is deliberately deferred

- Docling and non-PDF formats (Word, PowerPoint, images, tables).
- Spread splitting and exercise labels with solution links.
- Curriculum taxonomy, tag suggestions and the local assistant.
- `lore export` / `lore import` bundles and harness packs.
- Installers and per-system sidecar bundling.
- The optional API provider.

`docs/PLAN_STATUS.md` tracks each roadmap phase.
