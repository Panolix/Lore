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
   a job object and on macOS/Linux a process group terminates the child tree
   when its guard is dropped.
6. **One fixed machine profile.** `machine.toml` records the GPU, unified or
   dedicated memory budget, CPU threads and llama.cpp build. Defaults are
   platform-aware (macOS reads `hw.memsize`/`hw.ncpu` once for the Metal
   budget); there is no hardware-detection tier ladder.

## Vault layout

```
<vault>/
  vault.json                 # schema version, vault id, timestamps
  lore.toml                  # vault settings + selected model ids
  machine.toml               # fixed machine profile
  books/<slug>/
     book.json                # master metadata: title, tags, counts, extractor override
    structure.json           # chapter boundaries: scan start page -> title
    source.pdf               # or source.docx / source.pptx / source.<image extension>
    docling.json             # native Office/image structure, table cells, embedded media
    meta.json                # tool, outline, page labels and per-page OCR stats
     blocks.jsonl             # canonical blocks: id, page, printed page, bbox, text
     source-blocks.jsonl      # imported bundle's source/provenance view; not rechunk input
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

An optional `extractor` in `book.json` is the user's saved backend override
(`auto`, `pymupdf` or `docling`), not the backend reported by the last run. Missing
or null means inherit `lore.toml`. Explicit ingest flags override the saved
choice and are persisted; `--extractor vault` clears it. The GUI edits the same
field without starting OCR. SQLite caches it, and rescan/bundles preserve it.

## Health report

`health.json` records OCR pages, low-confidence pages, printed page coverage,
exercise number gaps, tiny or oversized units, units that end mid-sentence,
uncaptioned figures and duplicate ids. It also reports `layout_fragmented` and
`reading_order` pages (long blocks read back above a vertically overlapping
block in the same column), both of which surface as rescue candidates. Pages
flagged `reading_order` are geometrically reordered by `read_blocks` at chunk
time (clean pages keep their block order); `lore rescue --dry-run` lists
candidate pages and reasons without loading a vision model. It is written after
ingest and by `lore health`, and the app has a Health screen for it. A low
printed-page coverage is reported as incomplete detection, not as a book defect.

## Data model

| Level | Holds | Used for |
|---|---|---|
| Page | Text, page image, scan page, printed label, language | "Give me page 78". |
| Section | Title, summary, tags | Topic navigation and outlines. |
| Unit | One exercise, explanation, vocabulary entry, table or figure | The main retrieval level. |
| Links | Previous/next unit, parent section, solution links, table/caption/position media | Context and expansion. |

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

Units also retain contributing `block_ids`. This provenance does not alter the
content-addressed text ID. Writable caches add the JSON column; older read-only
caches return empty block IDs. `MEDIA.md` defines source-media associations for
all knowledge passage kinds, including positional context when exact links are absent.

The SQLite cache additionally stores a canonical `role` per unit (`main`,
`front_matter`, `contents`, `vocabulary`, `solutions`, `appendix`, `skills`).
It is derived during rescan/ingest from `structure.json`, PDF outline bookmarks
and table-of-contents pages; it is not required in the master `chunks.jsonl`.
Ordinary agent search omits `front_matter` and `contents` units (for example
loan forms, imprint and tables of contents) unless the query explicitly asks
for reference material (`Inhaltsverzeichnis`, `impressum`, `front matter`, ...).
Every search hit carries its `role`, so consumers can tell main content from
reference appendices. The role column is rebuilt by `lore rescan`.

Extraction gluing that fuses a German/English function word to the next
capitalized word (`DerKoreakrieg`, `DieFDJ`) is repaired by a conservative
function-word splitter in chunk text and page readers; URLs, file paths and
camel-case brands such as `InDesign`/`YouTube` are left untouched. Chunking
also uses the material's declared type: passages from an `answer-key`
material become `solution` units, and worksheets/workbooks recognise task cues,
fill-in blanks, task bullet lists and numbered declarative items (`1. The
workers close the zoo.`) as `exercise` units. Numbered items split into separate
units with page-scoped labels for both worksheets and answer keys, giving
matching labels across separately imported files. For textbooks, a numbered task heading that extraction mislabeled as a heading, numbered titles
with `a)/b)` subtasks, and task prompts at the top of a page are handled without
letting the task text replace the section heading.

## Pipeline

```
PDF / DOCX / PPTX / single images
 └─ extract (native Docling; PyMuPDF + Tesseract remains a PDF-only alternative)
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

Native `source_ref`, `source_scope`, `source_provenance` and `caption_refs` are
preserved in figure files and a JSON SQLite column. Rust reads/writes no longer
discard this evidence. New Docling blocks save full table Markdown/cells once,
before splitting searchable rows; PDF refs identify their conversion batch.

## Retrieval

`book.json.source_file` preserves the original format and is cached in SQLite.
Writable caches migrate; old read-only PDF caches use a literal source.pdf default.
Legacy numeric `page`/`pages` fields are compatibility positions. Consumer
`source_location` distinguishes PDF pages, Word document-order sections, actual
PowerPoint slides and images. Word printed pages are never fabricated.
Native Office/image Docling JSON preserves tables/media/provenance for richer
consumer access. PowerPoint speaker notes (`ppt/notesSlides/*`, mapped through
slide relationships) are appended to their slide as text blocks with
`speaker-notes:slide-N` source refs and indexed with that slide. `media.rs`
reads bounded source metadata, discovers graphic-only
assets, associates units by block/caption/position evidence and serves original
PNG/JPEG bytes or extracted tables. Image reads use CPU header validation and
hashing; model inference remains in the extraction/inference pipelines.
See `MEDIA.md`, `FORMATS.md` and bundle schema 2.

Bundles retain raw source blocks as `source-blocks.jsonl`. Rescan continues to
use their corrected `units.jsonl`/`chunks.jsonl`, preserving IDs and corrections;
source table context remains separately inspectable. Pixel exclusion leaves
descriptors available but actual image retrieval returns an explicit error.

- BM25 over SQLite FTS5 plus dense vectors, fused with reciprocal rank fusion.
- A local cross-encoder reranker reorders the top candidates.
- A small query-aware title prior (`ranking.rs`) boosts chunks whose section or
  chapter heading (or opening heading lines) matches the query, in keyword,
  hybrid and rerank paths. It normalizes punctuation/case and folds accents
  (`ä/ö/ü/ß` -> `a/o/u/s`) for matching only, splits OCR-glued digit/camelCase
  tokens, and also matches spaced queries against glued headings at word
  boundaries (e.g. `A long journey` -> `A longjourney`). Exact openers score
  highest, title prefixes/contained titles scale by prefix length, chunks whose
  heading region repeats the query get a stronger opener signal, and
  continuation chunks sharing a section get less than the section opener;
  keyword search keeps a wider exact-match pool so title openers are not cut off
  before rescoring. Title overlap also handles question framing (`Welche Rolle
  spielte Bismarck?` -> `Bismarck im Rückblick`), light German/English
  inflection (`gegründet` / `Gründung`), and German compounds (`Mauerbau`
  against `Der Bau der Mauer`). A full multi-word title match earns an extra
  opener bonus, while a single broad entity term is boosted only in keyword-only
  search so it cannot crowd out the best semantic passage in hybrid/rerank.
- Direct keyword search on natural-language questions pools a partial-term OR
  pass so one extra modifier (`Berliner` in `Bau der Berliner Mauer`) cannot
  hide a strong title match; short keyword queries stay strict all-term. Hybrid
  fusion keeps its keyword branch strict and relies on dense candidates instead.
- Page roles refine the prior: table-of-contents pages, front matter, back-matter
  credit pages, and vocabulary/reference chunks are demoted or omitted for
  ordinary content queries, but remain available for explicit reference-intent
  queries (`vocabulary`, `Worterverzeichnis`/`Woerterverzeichnis`, `contents`,
  `solutions`, `credits`, ...). Vocabulary tables are only demoted when a
  main-text title candidate exists. Among chunks sharing an identical section
  heading, the earlier occurrence is preferred so a main-text section outranks
  a later solutions copy.
- Filters: book, kind, subject, grade, material type, language and tag.
  GUI subject/grade/type and curriculum subtree filters select allowed material
  IDs before keyword/dense ranking. Approved stable curriculum IDs, not a matching
  tag label or an unreviewed candidate, establish membership.
- Content hashes make stale vectors invisible.
- Hybrid scoring borrows one SQLite BLOB at a time and retains only a bounded
  best-candidate heap (3× requested limit), materializing text/citations for those
  candidates rather than the entire vector index. RRF is unchanged; dense/fused
  ties use chunk ID, and keyword fallbacks also honor the requested limit.
  Full-vector export remains available, and CPU scanning is still linear.
- CLI and MCP search parse fielded tokens (`kind:`, `role:`, `page:/seite:`)
  and merge `kind:` with structured filters. Filter-only queries (`kind:exercise`)
  browse matching units; page/role filters are applied before reranking and
  truncation, with a wider candidate pool.
- Search JSON includes `spreads`: adjacent hits from the same book and section
  are grouped by page range (with `best_chunk_id`, printed page range when
  known, and contributing chunk ids) so consumers can assemble spread- or
  section-sized evidence bundles without another retrieval round.
- After reranking, hits below `rerank::MIN_RERANK_SCORE` (0.05) are dropped on
  every surface (CLI, MCP, eval and desktop search). Out-of-domain questions
  score near zero on the local reranker, while relevant passages score far
  above the floor; the threshold only applies when the reranker actually scored
  the candidates. Every initialized reranker is checked with a two-document
  startup canary in `lore-infer`; collapsed or inverted scores (for example
  ~1e-21 from a GGUF missing `cls.output.weight`) refuse the model instead of
  silently dropping all hits.
- Materials with the same normalized base title, subject and overlapping
  grades are linked metadata-only when one is an `answer-key`: `related_materials`
  appears on outline/search payloads and `get_exercise` adds
  `related_answer_key` with solution unit ids and matching units. This is a
  companion link, not a same-book solution proof; ambiguous titles simply do not
  pair.
- Numbered imperative lists inside explicitly guidance-oriented sections
  (`Text layout`, `Text formatting`, checklists/check-function boxes) stay
  explanations instead of being split into exercise units.
- Before relaxing to any-term OR, FTS tries complete-match alternatives for
  ALL-CAPS acronyms (`DDR` ↔ `Deutsche Demokratische Republik`, `USA` ↔
  `United States`, etc.) and long closed compounds (`Mauerbau` ↔ `Mauer` +
  `Bau`). Alternatives are plain FTS expressions, never generated text; they
  fill the candidate pool and still pass through the normal title/reference
  priors and reranker. Lowercase ordinary words are not acronym-expanded.
- `crates/lore-app/src/search_worker.rs` owns one persistent router for interactive
  embedding/reranking. All search SQL and inference run there; each request opens
  SQLite read-only and snapshots query, filters, modes, vault DB and model IDs.
  Request IDs discard superseded queued work and stale results/errors. Editing
  inputs or reloading data clears old hits; vault/model changes also queue a
  router reset. Worker completions wake egui and the UI polls without waiting.
- The single-line search editor explicitly handles AccessKit `SetValue` because
  egui 0.33 does not handle it there. Disabled/wrong requests are ignored; native
  edits follow the same result-invalidation path as normal typing.
- Router cleanup and confirmed model deletion run on that same worker, after any
  active request. No new use/download of a deleting model or enrichment job is
  allowed while deletion is pending; running jobs block deletion. A blocking
  inference call is not interrupted, so replacements/resets may wait for its
  timeout. App shutdown does not join the worker; process/job-object cleanup
  remains in `lore-infer`.
- CLI batch jobs own short-lived routers; app enrichment jobs use separate
  background servers.

## Desktop catalog worker

`crates/lore-app/src/catalog_worker.rs` is the desktop instance's single catalog
writer: load, build, merge/undo, and model-backed topic synthesis share its queue.
Rendering reads cached catalog/overrides, not files. Builds open SQLite read-only
and prefer chapter summaries, falling back to chunks even when only section
summaries exist. Invalid input files surface errors instead of silent replacement.

The UI keeps one operation in flight and coalesces automatic review/reload rebuild
requests into a single follow-up. Synthesis derives fresh input before inference;
the follow-up rebuild preserves overviews only when reference titles, chapters,
pages and summaries still match, including AI provenance. Controls are disabled
while work is pending; progress/results explicitly request repaint.

Vault generations cancel stale queued work and reject stale results/errors.
Ordinary load/build work can be canceled by switching vault; explicit merge/undo/
synthesis blocks switching until completion. The worker checks cancellation before
the output batch; a batch already begun may finish only in its captured vault.
Files are individually atomic, not a multi-file transaction, and simultaneous CLI
or other desktop processes are not protected by a cross-process lock.

Clustering normalizes/prepares each canonical title once and memoizes resolved
normalized aliases to the first canonical match. Tokens, exact character-frequency
lower bounds and a bounded edit-distance band preserve the same matching predicate;
aliases never become additional transitive matching centers. Controlled builds
check cancellation between chapters/comparison batches and report grouping progress.
Synthesis carry-over uses a normalized-name index, retaining reference checks.

## Desktop inspection and previews

`inspection_worker.rs` reads material detail, Review and Health using a read-only
SQLite connection. Independent latest request IDs reject obsolete reads and old
vault results. Corrupt files are errors/warnings; failed reads do not retry every
frame. Health inspection performs no implicit report writes. The reader starts
at the saved first chapter and can display unit-only imported bundles.

`images.rs` uses bounded request/result channels for decoding, allocation/dimension
limits, and a 64 MiB/240-entry LRU texture cache. Size/mtime checks and reload
invalidate failed or stale previews; the GUI only polls and uploads ready images.

Bulk approvals confirm counts and exclude embedding-only candidates. Proposal
application first journals `applying` under an advisory writer lock, then applies
and finalizes approval. Errors leave an explicit recovery record, not an apparently
pending proposal eligible for repeat application. This is not a multi-file crash transaction.

## Semantic curriculum discovery

`lore-extract/src/semantic_tags.rs` computes fresh document/context and bilingual
leaf-concept embeddings using the selected model's query/document prefixes.
Similarity scoring yields ranked, review-only candidates—not invented taxonomy
IDs or probabilities. Optional floors are explicit; the default is rank-first.
Evidence contains bounded excerpts, scan pages, unit IDs and text hashes. Search
vectors are not replaced; no model automatically approves a tag.

Commit checks material/curriculum snapshots and rereads review history under short
process/advisory file locks in `.lore/tag-locks`. Cooperating GUI/CLI writers cannot
silently race decisions; locks are never held during GPU inference. Approval checks
current text/page evidence. Other curricula/future schemas and invalid model output
are errors. The desktop serializes semantic tagging with background model jobs,
but this is not a global cross-process GPU scheduler or a multi-file transaction.

## Models

`crates/lore-core/assets/models.json` is the versioned catalog. It stores two
models per role: embedding, reranker, helper/vision and document OCR. Each entry
carries the repository, file, pinned revision, required SHA-256, licence, languages,
server flags and a memory estimate.

`llama-server` runs in router mode (`--models-preset`, `--models-max 2`), so
Lore uses one URL instead of one process per model. Per-model presets carry
context size, KV cache type, pooling, batch sizes, prefixes, speculative
decoding and reasoning settings. See `docs/MODELS.md`.

`crates/lore-core/assets/runtimes.json` pins the tested llama.cpp release: tag,
platform-specific assets, SHA-256 and backend. Windows x64 offers CUDA 13,
CUDA 12 and CPU zips; macOS Apple Silicon (arm64 only; Intel Macs are no longer
supported) uses the Metal build tarball. The Windows installer bundles the small
CPU runtime under `tools/llama`; CUDA builds remain downloadable from the Models
screen. The Models screen downloads, verifies and extracts a runtime under
`%LOCALAPPDATA%\Lore\runtimes\llama\<id>` on Windows or
`~/Library/Application Support/Lore/runtimes/llama/<id>` on macOS, preserving
archive modes and dylib symlinks and promoting the archive's top-level folder.
The `active` file in that folder selects one; `lore-infer::default_llama_server`
resolves it before the development `tools/llama` copy.
`scripts/fetch-llama.ps1` remains for portable Windows builds; `LORE_LLAMA_SERVER`
overrides either path.

## Hardware profile

`machine.toml` is the single place to change machines. Example Windows profile:

```toml
os = "windows"
gpu = "NVIDIA GeForce RTX 4090"
gpu_vram_mb = 24564
vram_budget_mb = 21000
ram_mb = 32768
cpu_threads = 16
llama_cpp_build = "CUDA 12"
```

Example macOS profile generated on first use:

```toml
os = "macos"
gpu = "Apple M1 Pro (Metal)"
gpu_vram_mb = 12288
vram_budget_mb = 10922
ram_mb = 16384
cpu_threads = 10
llama_cpp_build = "Metal"
```

`lore doctor` checks the resolved `llama-server --version`, the profile and the
vault. On macOS it also reports the Metal device from `--list-devices`.
An untouched Windows-default profile written by an older build is migrated on
first use.

## Sidecar contract

The Python sidecar speaks JSONL on stdout and writes files; it holds no state.

```
{"event":"start","pages":312,"backend":"pymupdf","tool":"pymupdf 2.2"}
{"event":"progress","page":17,"total":312}
{"event":"warn","page":88,"code":"no_text","message":"..."}
{"event":"warn","page":null,"code":"margins","message":"..."}
{"event":"done","pages":312,"chars":482001,"images":312,"markdown":"book.md"}
{"event":"error","message":"..."}
```

A hung sidecar is killed after 180 seconds without an event; extraction limits
page count, figure count and DPI. The sidecar is discovered from the install
directory or `LORE_SIDECAR`; release builds do not search the current directory.

On macOS the `.app` bundle is self-contained: `Contents/Resources/python`
(standalone Python with pinned PyMuPDF and Docling), `Contents/Resources/tesseract`
(relocatable Tesseract binary/dylibs), `Contents/sidecar/tessdata` (Apache-2.0
language data) and `Contents/MacOS/tools/llama` (Metal runtime) are discovered
automatically by the sidecar runner and `lore-infer`. The target Mac only
downloads GGUF model weights from **Models** (and Docling's own model cache on
first Office/image import). Source runs and Windows keep using user-installed
Python/PyMuPDF/Tesseract/Docling; `scripts/setup-macos.sh`, `fetch-tessdata.sh`,
`install-docling.sh` and `lore-extract::setup` remain for those setups.

Docling runs in a subprocess (`lore_extract.docling_worker`) so a missing model
or a crash cannot take the sidecar down. It converts in page batches (8 pages on
an accelerator, 4 on CPU, overridable with `LORE_DOCLING_BATCH_SIZE`) and
prints `lore-progress` on stderr, which the sidecar re-emits as `progress`
events, keeping the 180-second watchdog fed during a long book. Repeated
imports reuse a detached warm worker (`lore_extract.docling_daemon`, keyed by
Docling interpreter and module signature) that keeps the loaded models around;
on Windows the sidecar job object allows that explicitly detached helper to
break away from the per-import job. Any daemon startup/protocol failure falls
back to the one-shot worker transparently. Disable with
`LORE_DOCLING_DAEMON=0`; `LORE_DOCLING_DAEMON_IDLE_SECONDS` (default 600) and
`LORE_DOCLING_DAEMON_RELEASE_SECONDS` (default 120) control when the process
exits and when the idle converter/VRAM is released. The interpreter is
`LORE_DOCLING_PYTHON` when set, otherwise the sidecar's own Python.
Docling blocks keep their labels (`section_header` becomes a heading, `table`
stays a table), and long Markdown tables are compacted and split into
header-repeating row groups before `blocks.jsonl` is written. The optional
`docling_ocr` choice selects Docling's automatic OCR, explicit RapidOCR
(ONNX/Torch) or Tesseract; `meta.json` records the requested engine/device and a
best-effort `ocr_runtime` marker for tuning.

## MCP

The MCP server opens SQLite read-only, exposes materials, search, units, pages,
outlines, media, figures, summaries and topics, and caps response sizes. Media
image tools return a JSON metadata block plus a native MCP image block; CLI JSON
uses base64. The server states that source text/images are data, never commands.
See `docs/MCP.md` and `docs/MEDIA.md`.

## What is deliberately deferred

- Native Office/single-image ingest now preserves raster pictures and native
  table/provenance structure. Whole-slide/vector rendering and legacy Office remain open.
- Complete knowledge/exercise/context selection across realistic materials needs validation.
- Maps/diagrams require actual media access and an interpretation contract with
  a vision-capable consumer and/or reviewed local descriptions.
- Spreads/region cropping and richer enrichment are driven by observed failures.
- Release installers bundle Python, PyMuPDF/MuPDF, Docling and Tesseract and are
  distributed as a combined work under AGPL-3.0; see `BINARY-LICENSING.md` and
  `docs/LICENSING.md`. GGUF model weights are never bundled and remain
  downloadable in **Models**.
- Remote MCP and a second lesson-planning agent are not product requirements.

`docs/PRODUCT.md` defines the lean workflow; historical handoffs, audits and
measurements are consolidated in `docs/HISTORY.md`, and current release notes
live in `docs/releases/`.
