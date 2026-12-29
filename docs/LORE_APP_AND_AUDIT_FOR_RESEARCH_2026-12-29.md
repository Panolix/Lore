# Lore — Application Overview, Audit, and Research Handoff

**Snapshot date:** 2026-12-29  
**Audience:** another AI agent or researcher working **without access to the Lore
repository or vault files**. Everything needed to reason about the application,
its current quality status and the open research questions is summarized here.

**Code snapshot:** branch `main` through commit `5dfb066` (*Add structured
figure hits, multi-book diversity, and layout health fixes*) on top of
`e3c9356`, `ed6caec` and v1.3.1 (`238a865`).

---

## 1. Executive summary

Lore is a local-first desktop application and read-only agent interface that
turns a folder of teaching materials (PDF textbooks, worksheets, answer keys,
slides, handouts, scans, images) into a searchable, citable knowledge base.

Core properties:

- **Files are the source of truth.** A vault contains plain files
  (`vault.json`, per-book `book.json`, `chunks.jsonl`, `figures.json`, etc.);
  SQLite in `.lore/state.sqlite` is a rebuildable cache.
- **No cloud or daemon.** The desktop app owns local child processes; models run
  locally through `llama.cpp`; optional extraction runs through a bundled Python
  Docling/PyMuPDF/Tesseract stack.
- **Every retrieved unit is citable.** Units are content-addressed chunks with
  source locations distinguishing PDF pages, Word sections, PowerPoint slides
  and images. Exact text, table or image bytes can be returned.
- **AI is optional, local and reviewed.** Captions, summaries, media
  descriptions, topic synthesis and rescue transcriptions are proposed locally
  and remain labelled/reviewable rather than silently trusted.
- **Agents consume the vault read-only** through CLI JSON and a stdio MCP server.

Current state in one paragraph: extraction, worksheet/answer-key workflows,
speaker notes, reading-order repair, fused-word repair, health/rescue
diagnostics and a 194-query regression gate are implemented and passing tests.
The main textbook corpus reaches recall@5 1.0 / MRR 0.9865 in
hybrid+rerank mode; PaddleOCR-VL 1.6 was benchmarked as a fast rescue OCR with
content-coverage gating and Qwen helper fallback; the main remaining weaknesses
are figure/media integration, OCR rescue gain on complex layouts, remaining
English hard-negative rejection (German rerank negatives now reject 10/10)
and remaining low-priority roadmap items. Multi-book evaluation and diversity
decay are implemented and measured.

---

## 2. What Lore is — and what it is not

**It is:**

- a local library for teacher/student teaching materials;
- an extraction + chunking + retrieval system;
- a desktop review UI (Library, Reader, Search, Review, Catalog, Health, Jobs,
  Models, Settings);
- a scriptable CLI with JSON output;
- an MCP server exposing read-only retrieval tools to lesson-planning agents;
- a backup/export system for portable vault bundles.

**It is not:**

- a chat app or lesson planner (those belong to the consuming agent/UI);
- a generic PDF reader/editor;
- a cloud service or sync daemon;
- a tool that sends publisher material to remote services.

Typical consumer flow: a lesson-planning agent asks for material by subject,
grade, topic, exercise label or page, receives passages with typed citations,
and may fetch original images or tables. Teachers can review AI captions,
repair pages with vision models, correct OCR and inspect extraction health.

---

## 3. Architecture and data model

### 3.1 Components

- **Rust workspace**
  - `lore-core`: domain model, chunking, retrieval/SQLite, health, media,
    corrections, structure/roles, export, evaluation, figures, relations.
  - `lore-extract`: extraction/indexing pipeline hooks, rescue workflow,
    enrichment stages (captions, summaries, media descriptions) and sidecar
    runner.
  - `lore-infer`: local llama.cpp server/router wrapper for embeddings,
    reranker, chat/vision models.
  - `lore-cli`: library management, import, search, page/unit/exercise/media
    retrieval, health, rescue, eval, MCP server.
  - `lore-app`: Rust/egui native desktop UI and background worker threads.
- **Python sidecar** (`sidecar/lore_extract`): Docling conversion,
  PyMuPDF/Tesseract fallback, OCR block handling, table splitting, text clean,
  DOCX/PPTX/Office/image extraction. Bundled in release installers with
  Docling 2.159.1 and PyMuPDF 2.2 (source requirements currently say 2.3; see
  known drift).
- **Storage**: plain-file vault + rebuildable SQLite FTS5/embedding cache.
- **Models**: local GGUF files via llama.cpp — Qwen3-Embedding 4B Q4_K_M
  (2560 dims), Qwen3-Reranker 0.6B Q8, Qwen3-VL 8B Q4_K_M helper/vision;
  PaddleOCR-VL 1.6 Q8 (downloaded, benchmarked fast rescue OCR: 7–18 s/page
  vs 24–103 s for Qwen3-VL, but incomplete on pages 15/40 and gated/retried
  with Qwen); Granite-Docling 258M entry exists but V2 metadata is not yet updated.

### 3.2 Vault layout (conceptual)

```
<vault>/
  vault.json, lore.toml, machine.toml
  books/<slug>/
    book.json            # master metadata, tags, counts, extractor override
    structure.json       # chapter/section boundaries by scan page
    source.pdf|docx|pptx|image
    docling.json         # native Office/image structure and table cells
    meta.json            # outline, page labels (printed pages), OCR stats
    blocks.jsonl         # canonical blocks: id, page, printed_page, bbox,
                         # type/heading/level, text, provenance
    book.md              # readable page-marked view
    pages/page-0001.png  # optional rendered previews
    figures/ + figures.json
    chunks.jsonl         # the retrieval units
    corrections.jsonl    # human edits/deletes keyed by block id + text hash
    summaries.json, health.json, stages.json
    curriculum_tags.json, media_descriptions.json
  curriculum/, proposals.jsonl, catalog/
  .lore/state.sqlite     # rebuildable cache (FTS, vectors, roles, figures)
```

### 3.3 Units, roles and citations

A `Chunk` contains a content-addressed `chunk_id` derived from section, pages,
kind and text, plus chapter/section, page range, printed pages, `kind`, text,
text hash, optional `exercise_label` and `solution_unit_id`, and contributing
`block_ids`. Kinds include `explanation`, `exercise`, `solution`, `summary`,
`vocabulary`, `assessment`, `table`.

Unit roles (`structure.rs` / SQLite `role` column): `main`, `front_matter`,
`contents`, `vocabulary`, `solutions`, `appendix`, `skills`. Ordinary search
hides `front_matter`/`contents` unless the query asks for reference material
(e.g. Inhaltsverzeichnis, imprint, front matter) or explicitly uses `role:`.
Search hits expose `role`.

Page labels from `meta.json` map scan/source positions to printed page numbers;
partial PDF imports preserve original PDF page positions (e.g. imported pages
12–23 have `position_range` 12–23 even if `page_count` is 12). Word uses
logical section positions; PowerPoint uses slide positions; images use image
positions.

Corrections are stored separately from source blocks and require a hash of the
original block text; changed source creates a conflict rather than silently
applying an edit.

### 3.4 Processing pipeline

1. **Import/extract**
   - PDF: Docling (preferred when available) or PyMuPDF + Tesseract options.
   - DOCX/PPTX/images: Docling; native formats preserve sections/slides.
   - PDF extraction yields blocks with geometry, text, headings, tables,
     figures, page labels, OCR confidence.
   - PPTX speaker notes are parsed from `ppt/notesSlides/*` via slide
     relationships and appended as blocks with `speaker-notes:slide-N`.
   - DOCX supplemental parsing recovers text boxes (`w:txbxContent`), SmartArt
     (`word/diagrams/data*.xml`) and chart series/category/value data; blocks are
     anchored to the page containing their anchor text and duplicate Docling
     captures are suppressed.
   - Figures are extracted as PNGs plus `figures.json` (caption, page, bbox,
     provenance); figure ids are book-scoped.
2. **Chunking** (`lore-core/src/chunk.rs`)
   - Applies material-type logic (worksheet/workbook → exercises, answer-key →
     solutions, slides/task headings).
   - Splits numbered declarative tasks in worksheets/answer keys, groups
     paragraphs, protects headings/captions, prevents tiny tasks being merged,
     keeps guidance/checklist sections as explanations.
   - `read_blocks` applies gated geometric reading-order repair (strict
     detector only) and text normalization happens after corrections/rescue.
   - `textfix` repairs fused function words and page text; output chunk ids
     are content-addressed.
3. **Health** (`health.rs`): writes `health.json` with OCR needs, low OCR
   confidence, printed page issues, layout/reading-order pages, exercise label
   gaps/duplicates, tiny/oversized/mid-sentence units, figure caption coverage,
   duplicate ids, answer-key label mismatches, etc.
4. **Indexing**
   - SQLite `chunks` table + `chunks_fts` (FTS5 unicode61, fields: chunk_id
     UNINDEXED, title, subject, chapter, section, text, tags, exercise_label)
     and `chunks_trigram_fts` (FTS5 trigram fallback).
   - `media_fts` indexes figure captions/reviewed descriptions (and now
     figure `extracted_labels`).
   - Optional embeddings table stores model id, dim, text_hash/input_hash and
     context fingerprint; stale hashes are refused/re-embedded.
5. **Enrichment (optional, local models)**: captions for figures, chapter/
   section summaries, topic overviews, media descriptions, proposed tags.
   Human review controls what is trusted.
6. **Serve/export**: read-only CLI JSON, MCP stdio server, portable bundles.

### 3.5 Retrieval in detail

- **Keyword search** is FTS5 with weighted `bm25(chunks_fts, 0,4,2,2.5,2.5,1,2,2)`
  (title/subject/chapter/section/tags/label weighted above text).
- Query pipeline: exact all-term AND → orthographic variants (ß/ss,
  umlauts) → acronym/compound alias expansion (DDR, USA, EU, FDJ, Mauerbau,
  etc.) → trigram fallback only when primary hits are below limit → stemming.
  Direct keyword search expands natural-language questions with an OR pool;
  hybrid's keyword branch stays strict.
- **Title/section priors** recognize question framing, inflection, compounds;
  `folgen` is treated as meaningful so “Welche Folgen hatte der Koreakrieg?”
  prefers passages discussing consequences over a title-only hit. Contents/
  appendix/vocabulary/ref-section penalties are applied; roles/front matter are
  gated.
- **Hybrid**: keyword hits + dense cosine similarities (Qwen3-Embedding 4B),
  RRF-style fusion with a conservative dense floor (`MIN_HYBRID_DENSE_SIMILARITY
  = 0.45`), optional reranking.
- **Reranker**: Qwen3-Reranker 0.6B Q8 cross-encoder; default on when installed
  in CLI, MCP and desktop search. Candidates up to 30, passage document capped
  at **4000 characters** (raised from 2000), title-prior weight 0.08,
  abstention floor **0.05**. Missing/failed/non-finite scores sink,
  deterministic fallback. The desktop path now applies the same abstention
  floor as CLI/MCP/eval, and `lore-infer` verifies every reranker with a
  two-document startup canary (rejecting collapsed `~1e-21` scores).
- **Fielded filters** in query text: `kind:exercise`, `role:main`, `page:58`,
  `page:58-59` / `seite:...`; filter-only queries browse units. Structured
  filters exist for book, subject, grade, material type, curriculum node, kind,
  language, tag, etc. Conflicts are rejected.
- **Spreads** group adjacent hits from same book/section into page ranges with
  `best_chunk_id` and `chunk_ids`. Search JSON also returns `media_hits` from
  `media_fts` (figure captions, reviewed descriptions, extracted labels).
- **Relation linking**: worksheet/workbook materials pair with separate
  answer-key materials when normalized base title (punctuation/umlauts/type
  words ignored), subject and overlapping grades match. `related_materials`
  appears on outline/search; `get_exercise` adds `related_answer_key` with
  solution unit ids and same-label matches.

### 3.6 Diagnostics, rescue and MCP

- **Rescue**: candidate pages come from OCR needs/low confidence/sparse text/
  layout fragmentation/reading order (`lore rescue --dry-run` lists pages and
  reasons without a model). `lore rescue` selects configured OCR model
  (`paddleocr-vl-1.6-q8`) when installed with mmproj; otherwise falls back to
  helper vision model (Qwen3-VL 8B). Transcriptions are written to
  `rescue.json`, re-chunked, marked `ai_generated=true, reviewed=false`, and
  remain reviewable. Quality gating compares with baseline OCR.
- **Quality flags** in page/unit payloads: `vision_rescue`,
  `unreviewed_ai_transcription`, `ai_transcription`, `needs_ocr`, `sparse_text`,
  `ocr_low_confidence`, `layout_fragmented`, `reading_order_repaired`.
- **MCP tools** (read-only): `list_books`, `list_materials`, `list_categories`,
  `search`, `get_unit`/`get_chunk`, `get_units`, `get_exercise`, `get_page`
  (with optional `end_page` range), `get_outline`, `get_related`, `list_media`,
  `get_media`, `get_figure`, `get_summaries`, `list_topics`, `get_catalog`.
  Every result carries citation rules; page/unit returns provenance and quality
  flags; media returns original bytes or complete tables.

---

## 4. Audit methodology and test corpora

All verification used **temporary vault copies**; the real vault
(`/Users/pano/ownCloud/Vaults/LoreVault`) was untouched.

- **German history textbook** `entdecken-und-verstehen-9-10`: 260 pages,
  522 figures, page labels/printed pages, real Docling extraction; used for
  reading order, fused words, layout health, figure labels; 1,247 chunks after
  repair.
- **English materials** (`vault2`): 12-page textbook excerpt; `Passive Voice –
  Mixed Tenses` tasks + answer key (PDF); `The will-future` DOCX handout;
  19-slide PPTX deck. 68 chunks total.
- **Worksheet/key pair** (`vault4`): `the_passive_voice_3` worksheet + answer
  key, 19 chunks.
- **Speaker-notes deck** (`vault_notes`): copy of 19-slide deck with injected
  notes on slides 1/4/7.
- **Vision rescue vaults**: `vault_vlm` (Qwen rescues on pages 15/40/202),
  `vault_rescue_qwen`, `vault_cascade` (Paddle/Qwen cascade), plus Paddle
  benchmark copies.
- **Eval corpus** in `eval/`: **194 queries** (164 positive / 30 negative):
  - German base 40 (37 pos / 3 neg)
  - German history extra 80 (70 pos / 10 hard neg)
  - English materials 61 (47 pos / 14 neg, including 10 hard neg)
  - Passive Voice 3 worksheet/key 9 (7 pos / 2 neg)
  - Speaker notes 4 (3 pos / 1 neg)
- **A/B against installed v1.3.1** on 79 real queries (earlier pass) checked
  keyword and hybrid+rerank changes.

Tools/checks used: `cargo fmt --check`, `cargo clippy --workspace
--all-targets -- -D warnings`, `cargo test --workspace`, sidecar unittest
suite, synthetic zip/XML fixtures, live CLI/MCP queries, UI-less inspection of
`health.json`/`chunks.jsonl`/`figures.json` and selected page images visually.

---

## 5. Audit findings — what is working and measured

### 5.1 Retrieval benchmarks (2026-12-29)

German base 40 (37 pos / 3 neg):

| Mode | Recall@5 | MRR | Negatives |
|---|---:|---:|---:|
| keyword | 0.9730 | 0.9459 | 1/3 |
| keyword + rerank | 1.0000 | 0.9730 | 3/3 |
| hybrid | 1.0000 | 0.9595 | 1/3 |
| hybrid + rerank | 1.0000 | 0.9865 | 3/3 |

- Keyword MRR is 0.9595 if page 227 (Heutige Bewertungen der
  Dolchstoßlegende) is accepted as relevant to the Dolchstoßlegende question;
  original gold gives 0.9459.
- The 3 negatives are out-of-domain/near-miss queries; keyword/hybrid without
  rerank retrieves 1 of 3 as non-empty, rerank rejects all 3.

German history extra 80 (70 positive / 10 hard negatives):

| Mode | Recall@5 | MRR | Negatives |
|---|---:|---:|---:|
| keyword | 1.0000 | 0.9088 | 2/10 |
| keyword + rerank | 1.0000 | 0.9536 | 10/10 |
| hybrid | 0.9857 | 0.9595 | 2/10 |
| hybrid + rerank | 1.0000 | 0.9536 | 10/10 |

Five German hard negatives were corrected after finding the book timeline
appendix actually covered those topics; the replacement near-miss topics are
genuinely absent and now reject 10/10 after rerank.

English materials 61 (47 pos / 14 neg, including 10 hard negatives):

| Mode | Recall@5 | MRR | Negatives |
|---|---:|---:|---:|
| keyword | 1.0000 | 0.9379 | 9/14 |
| keyword + rerank | 1.0000 | 0.9787 | 12/14 (hard subset 8/10) |
| hybrid | 1.0000 | 0.9787 | 9/14 |
| hybrid + rerank | 1.0000 | 0.9787 | 12/14 (hard subset 8/10) |

- Worksheet 9: recall@5 1.0 / MRR 1.0 / negatives 2/2 in all four modes.
- Speaker-notes 4 (keyword): recall@5 1.0 / MRR 1.0 / negative 1/1.
- Extended multi-book competition (18 unscoped queries): keyword 0.9444/0.8250;
  hybrid 0.9444/0.8333; keyword+rerank and hybrid+rerank 1.0000/0.8333
  (rerank MRR 0.8194 before diversity decay).
- Earlier 79-query A/B vs v1.3.1: keyword 26 top-3 lists changed mostly
  intended; hybrid+rerank 21 changed; only 4 became empty (2 out-of-domain +
  Schuljahr/Huckepack front-matter queries); no content-positive query lost a
  relevant top result.

### 5.2 Extraction, teaching workflows and quality checks

- **Worksheet/answer-key**
  - Passive Voice 3: worksheet yields 9 `exercise` units `p1.1..p1.9`; answer
    key yields 9 matching `solution` units; `lore exercise ... p1.4` returns
    task + matched answer unit from the other file.
  - Mixed-tenses tasks/solutions pair both directions via metadata.
  - Numbered declarative items split into units; misdetected level-2 headings
    inside answer items stay in item; tasks no longer merged by tiny-fragment
    cleanup.
  - `answer_key_label_mismatch` health issue added: real pair clean; a copy with
    task 9 number removed reports `p1.9`.
- **Slides/notes**
  - Slide classification on real deck: `10 exercise / 9 explanation` →
    `6 exercise / 13 explanation` after recognizing `Questions (Fragen)` as a
    grammar topic while keeping true Exercise/Combined Exercise slides.
  - PPTX speaker notes on injected deck appear on slides 1/4/7; 19 slides /
    19 chunks; keyword queries for note phrases hit correct slides.
- **DOCX OOXML**: text boxes, SmartArt text, chart series/category/value data
  extracted; synthetic XML test; real injected textbox was deduped against
  Docling capture.
- **Reading order**:
  - Strict detector flags real German pages 40, 56, 80, 151, 171 (zero false
    positives on English 12-page excerpt).
  - Gated XY-cut repair in `read_blocks` only on flagged pages: chunks
    1250 → 1247; Rust output matches Python prototype; page 40 Vietnam spread
    fixed (text flows headline/caption/columns, tasks separated), page 80
    columns fixed, pages 151/171 tasks separated, page 56 sidebars last.
  - Broad XY-cut was tested and rejected: hybrid no-rerank MRR dropped
    0.9595 → 0.9228; restricted to `layout_fragmented` pages still fell to
    0.9459.
- **Fused function words**: real German tokens `DerKoreakrieg`,
  `DieHugenotten`, `DieFDJ`, `DerKampf`, `OderNeiße`, `AusRegierung` repaired
  to spaced/hyphenated forms in chunks and page readers; test guard leaves
  URLs/brands/ordinary compounds. Chunk count unchanged.
- **Corrections hash ordering fixed**: a real raw-hash correction on
  `DerKoreakrieg` applied (`Korrigierter Text`) while untouched `DieFDJ` became
  `Die FDJ`; both raw and normalized hashes accepted.
- **Reranker window bug fixed**: 2000-char passage cap truncated two worksheet
  tasks (task text at chars ~1950–2150; scorer gave ~0.0005 vs solution ~0.97,
  both dropped by 0.05 floor). Raising cap to 4000 fixed both and improved
  rerank MRR (German keyword+rerank 0.9640→0.9730, hybrid+rerank
  0.9820→0.9865; English keyword+rerank 0.9362→0.9787); negatives unchanged.
- **`layout_fragmented` de-noising**: figure-proximate blocks excluded from
  fragmentation assessment; remaining prose must pass glued-token check.
  Real German flagged pages after visual review **42 → 10**; rescue dry-run
  candidates **48 → 16** (clean chart/prose pages 102/149/177/197 cleared;
  boxed method pages 236–243 retained; page 46 newly surfaced as figure-heavy
  but visually normal, low priority). Remaining pages: **15, 46, 236–243**.
  English/worksheet 0.
- **Figure labels**: 2,835 short non-table blocks inside figure boxes on 149
  pages; 188 German figures now carry deterministic `extracted_labels`
  provenance (short ≤60 chars, captions/tables excluded) and `media_fts`
  indexes them. Prose chunks unchanged (1,247). Media search `Königsberg`
  returns the page-10 map figure.
- **Partial import diagnostics**: `get_outline` exposes `position_range` from
  page labels (12–23 for 12-page excerpt); out-of-range `get_page` errors list
  valid positions.
- **Quality flags** verified on real pages 15 (`layout_fragmented`), 40
  (`reading_order_repaired`), 202 (`needs_ocr`,`sparse_text`) and rescued page
  40 (`vision_rescue`,`unreviewed_ai_transcription`).
- **Rescue dry-run** works without model; **VLM rescue spot checks**:
  page 40 63s/2,677 chars order fixed; page 15 74s/3,603 chars poster fixed;
  page 202 24s/37 chars title recovered; all flagged ai_generated,
  unreviewed.
- **Source/hygiene**: PPTX speaker notes and DOCX OOXML implemented; catalog
  models notes updated to new reranker reality; `pyproject`/requirements say
  PyMuPDF 2.3 but bundle locks and installed app still 2.2 (documented drift).

### 5.3 Tests and checks at snapshot

```text
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cd sidecar && python3 -m unittest lore_extract.test_materials
python3 -m unittest scripts/test_eval_gate.py
```

- 342 core tests, 89 app (1 ignored), 47 extract (3 ignored), 20 CLI,
  7 other workspace; sidecar material tests 10/10; eval-gate tests pass.

---

## 6. Audit findings — bugs found and fixed

- Page 129 question tasks `4 Aus wessen Perspektive…?` and
  `5 In welchen Situationen…?` were swallowed after question-mark tightening;
  fixed by protecting level-1 chapter titles separately from task detection
  (371 old labels preserved vs 385 new; only false TOC label `5.8` removed).
- Alias expansion over-boosted exercises for `DDR` / `Was ist die DDR?`; now
  only runs when strict hits < requested result count.
- Explicit `role:front_matter` / `role:contents` queries bypass ordinary gate
  correctly after fix.
- `DerKoreakrieg` normalization initially pushed title-only page 36 above the
  consequences passage for `Welche Folgen hatte der Koreakrieg?` (keyword MRR
  0.9459→0.9324); fixed by treating `folgen` as meaningful title-overlap term
  rather than ignored framing (keyword MRR restored).
- Alias/compound expansion and title priors added carefully to avoid
  overreach; reranker abstention floor 0.05 validated on 40 German + 8 English
  positives and 6 negatives.
- Older audit fixes: unit roles/read-only migration; answer-key material type
  inference; task-prompt heading leakage; guidance sections misclassified as
  exercises; front matter excluded from normal search; stale `health.json` on
  rescan; partial-import position confusion.

---

## 7. Failed, rejected or deferred experiments (avoid repeating)

1. **Broad automatic XY-cut reading-order repair** — rejected (stats above).
2. **Stripping figure-interior labels from prose chunks** — simulated removal
   of 2,864 label blocks (1,247 → 1,198 chunks) reduced German extra-70 hybrid
   MRR 0.9595 → 0.9404 and keyword MRR 0.9088 → 0.9017, German base keyword
   0.9459 → 0.9448 (other base metrics unchanged). Not shipped; labels are
   attached/media-indexed only. Needs main-search label fusion before retry.
3. **Naive `layout_fragmented` figure filter** — cleared 34/42 pages including
   genuinely garbled pages 102/108/223; replaced by the stricter
   figure+glued-token gate (10 pages remain: 15, 46, 236–243, after visual
   review cleared 102/149/177/197).
4. **dHash recurring-icon suppression** — 522 real German figures had no
   duplicate clusters at Hamming ≤4 (nearest distance 5/6 between distinct
   figures; no repeated publisher icon evidence in current corpus). Not
   implemented.
5. **Reranker 2000-char assumption** — old note said 2000 outperformed 4000;
   disproved on 194-query suite. Current 4000 is better on both rerank suites
   with all negatives rejected.
6. **PyMuPDF doc-drift trap** — docs claiming 2.3 would be false for shipped
   bundles; actual installed app/package is 2.2 while source requirements say
   2.3. Locks/docs must be regenerated together.
7. **Already implemented** (don't reinvent): table header repetition on split;
   FTS5 `chunk_id UNINDEXED` + weighted bm25; conditional trigram fallback;
   `get_page` page range via `end_page`; unit `prev_chunk_id`/`next_chunk_id`.
8. **Deferred pending corpus/model validation**: per-model dense/rerank
   thresholds in `models.json`; low-k RRF / DBSF / query-adaptive fusion
   (tested and reverted); embedding context including `material_type`/`kind`
   (would invalidate all vectors); LLM contextual headers; reviewed media in
   ordinary chunk search; OCR quote restoration; composite page triage;
   printed-page offset voter. Cross-material diversity decay is **not**
   deferred: it is implemented (`1.0/0.92/0.85/0.80` after reranking) and
   measured on the 18-query unscoped competition suite (rerank MRR
   0.8194 → 0.8333, core suites unchanged).

---

## 8. Known limitations / open questions

- **Figure-label main-search integration**: `extracted_labels` exist in
  `figures.json` provenance and `media_fts`, but label tokens still remain in
  prose chunks (2,835 short blocks on 149 German pages). Stripping hurts recall
  unless label terms are surfaced in main search or figure/media hits are
  scored/fused in a controlled way.
- **Remaining 10 `layout_fragmented` pages** (15, 46, 236–243) after visual
  review: clean chart/prose spreads 102/149/177/197 were cleared; page 15 is a
  genuinely garbled poster/cartoon spread, page 46 is figure-heavy (captions/
  heading only outside figures) but visually normal and low priority, and
  236–243 are boxed method pages whose extracted chunks genuinely interleave
  columns. Health warning semantics vs rescue quality still needs a decision
  for the genuine cases.
- **OCR/rescue model economics**: Qwen3-VL rescue costs ~24–103 s/page and
  produces structured Markdown; PaddleOCR-VL 1.6 was benchmarked at 7–18 s/page
  but omitted margin/caption blocks on pages 15/40 and kept hyphenated line
  breaks. Rescue now uses deterministic sampling, content-coverage gating,
  Markdown cleanup and CLI retry with Qwen when the fast OCR is rejected;
  Granite-Docling V2 swap not done.
- **Figure/media workstream partly advanced**: structured `media_hits` now
  separate raw `caption`, `extracted_labels` and `match_source`
  (`figure_label` / `figure_caption` / `media_description`), with 188 figures
  labelled on the German book and `Königsberg` label queries returning the
  owning figure. Still open: recurring icon suppression (needs
  real icon corpus), vector/overlay bbox crops from page previews, structured
  media descriptions (`figure_type`, `verbatim_text`, `entities`, `summary`),
  approved figure descriptions fused into main passage search, and PDF chart
  tables (`enrich_chart_extraction`).
- **Figures**: extracted figure labels/bboxes may be empty or figure-laden pages
  may have 0 figures (e.g. pages 15/239/240/243); figure bbox quality depends on
  extractor. Some objects are vector/overlay and need page-preview crops.
- **Page-level health heuristics** remain heuristic: `layout_fragmented` gate
  uses 16 pt margin/60% overlap, glued-token allowlist; `reading_order` uses
  strict same-column geometry; neither is a general layout model. Remaining
  `units_end_mid_sentence` flags include false positives on vocab notes/emails.
- **Answer keys**: mixed-tenses tasks/solutions have no exercise labels
  (`None`) so `related_answer_key` lists all key unit ids without per-label
  matches; real worksheet/key pair works only when labels can be extracted.
- **PyMuPDF**: version drift above; matters for reproducibility and licences.
- **Model threshold portability**: thresholds 0.45 dense and 0.05 rerank are
  hardcoded Rust constants. Dense floor 0.40 regressed English negatives, 0.50
  matched 0.45; rerank floor changes are unsafe (leaked German negatives score
  up to 0.986 while a positive top score is 0.206). Another embedding model
  (BGE-M3 1024-dim, cls pooling) may need different thresholds; defer per-model
  config until benchmarked.
- **Eval composition**: 194 core queries (164 pos / 30 neg) + 18 extended
  unscoped multi-book competition queries; visual/figure, OCR-noise/STEM and
  RTL strata are still thin; one English suite uses a synthetic notes deck.
  Five German hard negatives were corrected after finding the timeline
  appendix actually covers those topics; German rerank negatives now 10/10
  (English hard 8/10). Test corpus is private teaching material, so exact
  pages/ids belong to specific vaults.
- **Commit state**: all 29 Dec code changes are committed/pushed through
  `5dfb066` (after `e3c9356` and `ed6caec`): rerank window, layout de-noise,
  figure labels + structured media branch, query prefixes, rescue
  gate/determinism/cascade, multi-book eval/diversity, eval diagnostics and
  docs. Detailed change log: `docs/WORK_SUMMARY_2026-12-29.md` §13–17.

---

## 9. Research agenda / where to go next

### A. Main-search figure-label integration (highest leverage)
Research how to remove figure label noise from prose without recall loss:
- current state: 2,835 figure-contained short labels across 149 pages; labels
  in `figures.json` + `media_fts`, prose chunks still contain them.
- experiment: design figure/media hits or a fused candidate branch (e.g.
  `figure_label` units with page/book/section citation, or document expansion
  by extracted labels at search time) so labels remain retrievable; then test
  stripping. Acceptance: 194-query gate ≥ current metrics; map-label/media
  queries still retrieve owning figure/page; negatives unchanged; chunk count
  and visual prose quality checked.

### B. Remaining layout/OCR quality triage
- Decide rescue vs clean for the 10 pages still flagged after visual review
  (15, 46, 236–243); clean chart/prose pages 102/149/177/197 were already
  cleared.
- Consider a composite page risk score (OCR confidence, sparse text, glued
  tokens, layout geometry, reading-order, figure labels) for Review worst-first;
  avoid overfitting to this book.
- Define text-quality signal for page-level rescue gates.

### C. Eval strata expansion
Add 20–40 queries in thin strata without exceeding 200 total or duplicating
base 40: figure-dependent (cartoons/maps/timelines), hard near-miss negatives
(cross-subject + same-domain wrong-page), multi-book competition (same topic
across textbook/worksheet/slides), OCR-noise/STEM/RTL. Keep each query
portable with expected pages/sections.

### D. Ranking/fusion experiments (tested on 194 queries; do not tune on 40 alone)
- per-model thresholds in `models.json` (dense floor 0.40/0.45/0.50 tested;
  rerank floor unsafe due positive/negative score overlap; port after another
  model is benchmarked);
- fusion alternatives: lower-k RRF, DBSF (German extra MRR 0.9595→0.9452),
  query-adaptive BM25/dense weighting (German 40 recall/MRR regression) — both
  rejected and reverted; baseline RRF K=60 kept;
- soft cross-material diversity decay — implemented (`1.0/0.92/0.85/0.80`
  after reranking) and measured on new 18-query unscoped
  `eval/multi-book-competition.jsonl`: rerank MRR 0.8194 → 0.8333, core
  book-scoped suites unchanged;
- verify no regression on German 40 + extra 80 + English 61 + worksheet 9 +
  notes 4 before keeping any change.

### E. Figure/media workstream
- Validate recurring-icon dHash on a corpus with actual repeated icons before
  implementing suppression.
- Crop rendered page previews for vector/overlay figures (maps/timelines/
  speech bubbles).
- Structured media description JSON schema; index `verbatim_text` (speech
  bubbles, map legends) in FTS.
- Allow human-approved figure captions/descriptions/labels into main search
  with `match_source` provenance.
- Wire PDF chart extraction (`enrich_chart_extraction`) to figures data.

### F. Rescue/model/runtime
- PaddleOCR-VL 1.6 Q8 benchmark done on real pages 15/40/202 (7–18 s/page vs
  24–103 s for Qwen3-VL; 3.5–6× faster but incomplete on complex layouts);
  coverage gate + Qwen helper cascade prevents quality loss. Wire
  Granite-Docling V2 with verified metadata; regenerate PyMuPDF 2.3 bundle
  locks/docs; consider GLM-OCR / Qwen3-Reranker-4B profiles later.

### G. Lower-priority UX/agent features
- `include_adjacent` / `get_spread` convenience (though `get_page` supports
  `end_page` ranges and units expose prev/next ids);
- composite page triage score in Review, bulk approve clean born-digital pages;
- printed-page offset voter for scanned PDFs without `/PageLabels`;
- LLM contextual chunk headers (only if shown to improve expanded corpus).

---

## 10. Important vocabulary / rules of thumb

- **Block**: raw extracted text/table/heading with geometry and provenance.
- **Chunk/unit**: retrieval unit with stable id, section/pages/kind/text;
  corrections produce new ids.
- **Unit roles**: `main`, `front_matter`, `contents`, `vocabulary`, `solutions`,
  `appendix`, `skills`.
- **Quality flags**: `vision_rescue`, `unreviewed_ai_transcription`,
  `ai_transcription`, `needs_ocr`, `sparse_text`, `ocr_low_confidence`,
  `layout_fragmented`, `reading_order_repaired`.
- **Rescue candidate reasons**: `needs_ocr`, `sparse_text`,
  `layout_fragmented`, `reading_order`, `low_confidence`, scanner glare/edge
  flags.
- **No quality regressions default**: any change that lowers measured retrieval
  metrics must be rejected, gated, or opt-in; never edit eval gold just to hide
  a regression; verify on real files, not only synthetic tests.
- **Real vault is sacred**: run experiments on temp copies; never mutate
  `/Users/pano/ownCloud/Vaults/LoreVault`.
- **Citations are product**: page/printed page/section/slide distinctions and
  provenance (AI vs source) must stay honest.

---

## 11. Quick reproduction / commands (if file access becomes available)

```bash
# tests
cd /Users/pano/Documents/GitHub/Lore
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cd sidecar && python3 -m unittest lore_extract.test_materials
cd ..
python3 -m unittest scripts/test_eval_gate.py

# eval gate (example English vault, explicit file)
python3 scripts/eval_gate.py --vault /path/to/vault2 \
  --lore ./target/debug/lore --file eval/english-materials.jsonl \
  --modes keyword,keyword-rerank,hybrid,hybrid-rerank \
  --min-recall 0.95 --min-mrr 0.90 --min-negative-accuracy 1.0

# German base 40
python3 scripts/eval_gate.py --vault /path/to/vault_rs \
  --lore ./target/debug/lore --file eval/german-entdecken-40.jsonl \
  --modes keyword,keyword-rerank,hybrid,hybrid-rerank
```

Vault/test paths used during this audit are listed in section 4; temporary
vaults may not persist, but the eval JSONL sets are portable and only contain
queries/book slugs/expected pages (no copyrighted text).
