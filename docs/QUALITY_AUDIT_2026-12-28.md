# Book extraction, classification and retrieval audit — 2026-12-28

Scope: one real German scanned textbook and a small English multi-format
teaching corpus, tested on temporary vault copies. No source PDF, page image or
OCR text left the machine, and no private vault was modified. The numbers below
are aggregate metrics; excerpts are not reproduced.

## Test corpus

| Material | Type | Pages / units | Extractor |
| --- | --- | --- | --- |
| *Entdecken und Verstehen 9/10* (260-page scan, Geschichte 9/10) | textbook | 260 pages, 1,250 final chunks, 522 figures | Docling external, RapidOCR/Docling OCR |
| *English G Access G9 Band 6* pp. 12–23 | textbook excerpt | 12 source pages, 37 chunks, 15 figures | Docling external |
| *Passive Voice – Mixed Tenses* tasks | worksheet | 5 pages, 5 chunks | Docling external |
| *Passive Voice – Mixed Tenses* solutions | answer-key | 5 pages, 6 chunks | Docling external |
| *The will-future – Overview* | handout (DOCX) | 1 section, 1 chunk | Docling external |
| *The will-future – Slides* | presentation (PPTX) | 19 slides, 19 chunks, 12 figures | Docling external |

The English corpus was ingested through `lore add` with the bundled Docling
2.159.1 sidecar; the German vault was rebuilt with `lore rescan` and embedded
with `qwen3-embedding-4b-q4` (1,250 vectors, 2,560 dims).

## What the audit found

### Extraction and source quality

- **Scanned textbook:** 706,753 characters over 260 pages; one page (`202`,
  chapter 7 opener) yielded only a fragment of the title. `health.json` already
  flags it as `needs_ocr`, but the failure is really a text-free full-page
  painting: VLM rescue or manual correction is the right fix, not another OCR
  pass. Tesseract was also tested on the page and produced nothing.
- **42 pages are flagged `layout_fragmented`.** A geometric block-order check
  found about 35 pages where left/right column blocks alternate repeatedly in
  reading order. On page 40, for example, the previous section title carried
  into the next spread and an exercise landed under the wrong section. This is
  the main remaining end-to-end quality risk for retrieval on this book.
- **OCR-garbled headings remain on some pages** (for example a poster caption
  became a 76-character pseudo-heading on page 15). Tesseract was not better on
  that page, so the practical recovery path is the existing VLM rescue /
  correction workflow, not changing the default OCR engine.
- **Privacy:** page 2 is a school loan form containing handwritten student
  names and class details. Extraction and indexing treated it as ordinary
  searchable content. It is now classified as front matter and omitted from
  normal agent search.
- **English textbook excerpt:** page 12 had 12 characters and was flagged
  `needs_ocr` (high). It is a designed unit opener, so this is a noisy health
  warning. The first ten chunks also showed how layout extraction can mislabel
  tasks, tip lists and teacher annotations.
- **Worksheet/answer-key tables:** fill-in lines were extracted as markdown
  tables. Without material-type context, the worksheet had 4 explanations + 1
  table and no `exercise` units; the answer key had 4 explanations + 2 tables
  and no `solution` units. `kind=exercise` / `kind=solution` searches therefore
  missed them completely.
- **Presentations:** slide headings become chapters rather than sections; text
  like `Exercise` / `Combined Exercise` inside a slide was not recognised
  consistently, and question-formation slides inherited an exercise label from
  a numbered bullet. Classification still works after the fixes, but slide
  labels remain a known rough edge.

### Classification and section headings

Before the changes, the German textbook had 1,245 chunks; 376 were `exercise`.
Five task prompts emitted as `layout` headings had become section headings
(e.g. `3 Beschreibt, welche Probleme die Integration…`), so following passages
inherited that prompt as their section. A table-of-contents entry ending in `?`
was detected as an exercise, and the front-matter page describing `Aufgaben`
was itself returned as the top exercise for task queries.

After the changes the same book has 1,250 chunks: 19 front-matter units, 6
contents units, 3 appendix units, 1,222 main units; 394 exercise and 783
explanation units. The five prompt-as-heading sections are gone, the TOC false
exercise is gone, and exercises on pages 112, 123, 129, 149 and 163 keep their
real sections. Some “Gewusst wie” method steps now correctly carry task labels.
(A later A/B check caught that tightening numbered-question detection had
temporarily swallowed two real question tasks on page 129; the fix protects
level-1 chapter titles separately and restored every real exercise label while
still dropping the three false positives: front-matter “Aufgaben”, the TOC
question entry, and an obituary caption.)

On the English material:

| Material | Before | After |
| --- | --- | --- |
| Passive tasks | 4 explanation, 1 table, 0 exercise | 1 explanation, 4 exercise |
| Passive solutions | 4 explanation, 2 table, 0 solution | 6 solution |
| English textbook excerpt | 30 explanation, 7 exercise; 5 labeled units | 28 explanation, 9 exercise; 8 labeled units (real tasks incl. numbered question tasks; writing-tip false labels removed) |
| Will-future slides | 12 explanation, 7 exercise | 9 explanation, 10 exercise |

`lore search "passive voice mixed tenses" --kind exercise --grade 8` now
returns only the worksheet tasks; `--kind solution` returns only the answer key.
`lore search "will future exercise" --kind exercise` finds the slide exercises.

Remaining false positives in the English excerpt: writing-tip lists under
“Text layout” / “Text formatting” still look like numbered tasks (labels
`17.1`–`17.4`, including a duplicate `17.4`). This is a layout/context problem
rather than a missing verb: those list items are single imperative sentences.

### Search and sorting evaluation

The built-in `lore eval` was run on a new 40-question German set (37 positive,
3 negative). It deliberately includes natural-language questions, paraphrases,
task requests with `kind=exercise`, and vocabulary with `kind=vocabulary`; it is
harder than the existing 20-question Entdecken set in `ROADMAP.md`.

| Mode | Found | Recall@5 | Recall@10 | MRR | Negatives correct |
| --- | ---: | ---: | ---: | ---: | ---: |
| Keyword, no rerank — before | 34/37 | 0.892 | 0.919 | 0.783 | 1/3 |
| Keyword, no rerank — after (final) | 37/37 | 0.973 | 1.000 | 0.946 | 1/3 |
| Keyword + rerank — after (final) | 37/37 | 1.000 | 1.000 | 0.964 | **3/3** |
| Hybrid, no rerank — before | 37/37 | 1.000 | 1.000 | 0.932 | 1/3 |
| Hybrid, no rerank — after (final) | 37/37 | 1.000 | 1.000 | 0.959 | 1/3 |
| Hybrid + rerank — before | 37/37 | 1.000 | 1.000 | 0.982 | 1/3 |
| Hybrid + rerank — after (final) | 37/37 | 1.000 | 1.000 | 0.982 | **3/3** |

Final keyword MRR is 0.946 under the original gold label; the one extra
non-top-1 positive is `Was war die Dolchstoßlegende?`, whose new rank 1
(`Heutige Bewertungen der Dolchstoßlegende`, printed page 225/scan 227) is a
genuine relevant section that the original 40-question gold list had omitted.
Counting that page lowers no other query and would restore keyword MRR 0.959.

Typical before/after cases:

- `Wie kam es zum Bau der Berliner Mauer?` returned no relevant chunk in
  keyword mode; `Der Bau der Mauer 1961` is now rank 1.
- `Welche Rolle spielte Bismarck?` put an unrelated Europe-unification passage
  first and Bismarck only at rank 9; `Bismarck im Rückblick` is now rank 1.
- `Warum wurde die NATO gegründet?` missed the NATO-founding section in keyword
  mode; it is in the top results after title matching recognised
  `gegründet` ↔ `Gründung`.
- `Aufgaben zum Mauerbau` returned the front-matter “Aufgaben” explanation
  first. It is no longer indexed as an exercise hit and the real tasks rank
  first.
- Hybrid + rerank did not regress: the single remaining non-top-1 positive is
  the spread-ambiguity case `Was war die friedliche Revolution in der DDR?`
  (answer at rank 3), already present in the baseline.

The rerank modes now reject all three out-of-domain negatives (3/3) via the
0.05 abstention floor. Without reranking, 1/3 remains rejected in both keyword
and hybrid modes: partial keyword matches always exist and the dense gate only
applies when keyword is empty. A/B against the original v1.3.1 binary on 79
real queries (40-question set + 39 extra keyword/acronym/negative probes) found
no content-positive query where the new hybrid+rerank build lost a relevant
top hit; the only four newly empty queries were the two out-of-domain maths/football
questions plus `Schuljahr` and `Huckepack`, whose old hits were the excluded
front-matter loan form. The A/B did catch one real classification regression —
two question-shaped tasks on page 129 (`4 Aus wessen Perspektive…?`,
`5 In welchen Situationen…?`) had been swallowed by the question-mark
tightening; the fix protects level-1 chapter titles separately and restores all
371 old labels except the false TOC label `5.8` (new total: 385 labels).

## Changes made

1. **Canonical unit roles, persisted and enforced.**
   `SectionRole` is stored per chunk in the rebuildable SQLite cache (`role`
   column, migrated in place) and returned on every search hit. `structure.json`
   / PDF outline roles win; TOC pages are detected from section headings and
   page labels. When the outline begins with the book's own root bookmark,
   everything before the first teaching chapter is `front_matter`.
   `FrontMatter` and `Contents` are omitted from ordinary searches and restored
   for explicit reference queries (`Inhaltsverzeichnis`, `impressum`,
   `front matter`, ...). This removes TOC entries, imprint pages and the
   student loan form from agent-facing results. Older read-only caches without
   the column fall back to `main` until the next writable open or `lore rescan`.
2. **Material-type-aware unit classification.**
   `ChunkOptions` now carries `material_type`: answer-key materials produce
   `solution` units; worksheets/workbooks promote task-cue passages, fill-in
   blanks and continued task bullet lists to `exercise`. Slides and loose
   materials also recognise standalone `Exercise` / `Combined Exercise`
   headings.
3. **Better textbook task/section detection.**
   - A heading that is itself a numbered task prompt is treated as task body,
     not as the next section title.
   - Numbered task headings with `a)/b)` subtasks (`3 Identity – two
     perspectives`) are recognised as exercises without turning numbered poems
     (`2 Theme for English B`) into tasks.
   - A numbered line ending in `?` only counts as a task when it starts with a
     question word or auxiliary; TOC entries no longer trigger.
   - TOC page-reference detection requires a majority of lines to look like
     page-reference entries, so poem line numbers do not suppress task
     detection.
   - Front-matter/task false positives are normalised before solution linking.
4. **Search ranking and indexing.**
   - Title candidates now match through light German/English inflection
     (`gegründet` / `Gründung`, `gebaut` / `Bau`) and German compounds
     (`Mauerbau` against `Der Bau der Mauer`).
   - Question framing (`Welche Rolle spielte …`, `Wie entstand …`) is ignored
     for title overlap, and a full multi-word title match earns an extra opener
     boost. Single broad entity terms (`DDR`, `Koreakrieg`) are boosted only in
     keyword-only search: in hybrid/rerank they otherwise displace the best
     semantic passage (verified on `Wie entstand die DDR?`).
   - Direct keyword search on natural-language questions pools a partial-term
     OR pass, so a missing modifier cannot hide a title match. Short keyword
     queries and hybrid's keyword branch stay strict all-term.
   - Rerank title-prior weight was raised from 0.06 to 0.08 so a full title
     match breaks near-ties (the NATO query) without changing rank-1 results.
5. **Regression coverage:** new unit tests cover roles, migration,
   material-type classification, task/heading handling, OR pooling, role
   gating and title matching. Full core, extract and CLI test suites pass;
   `cargo clippy --workspace --all-targets --locked -- -D warnings` is clean.

## Comparison with similar tools and techniques

| Tool / technique | What it does well | How Lore compares / what to borrow |
| --- | --- | --- |
| **NotebookLM / Gemini Notebook** | Source-grounded answers with inline citations that jump to exact passages and images; strong overview/study artifacts. | Lore is the retrieval substrate, not the chat app: local files are master, citations are typed (page / printed page / Word section / slide / image), and the agent can filter by subject, grade, material type, kind and curriculum. NotebookLM's click-through citation UX is a good bar for Lore's CLI/MCP consumers; Lore should not become an autonomous lesson generator. |
| **Paperless-ngx** | Full-text search over OCR content plus metadata; explicit `AND`/`OR`/`NOT`, phrases, fielded searches (`type:`, `tag:`, `created:`), fuzzy matches ranked below exact. | Lore already indexes title, subject, chapter, section, text, tags and labels. Natural-language handling is friendlier, but explicit field syntax (`kind:exercise`, `page:58`, `role:main`, `grade:8`) would make agent queries more precise and debuggable. Keep exact > relaxed > fuzzy ordering as Paperless does. |
| **Zotero** | Disciplined bibliographic metadata, collections/tags, saved searches, full-text PDF index. | Lore's virtual subject/grade categories and portable JSON/Markdown vault serve a similar organisation role, and add chunk-level citations. The audit confirms metadata-driven page roles are worth keeping first-class and visible in API output (now `role`). |
| **RAGFlow** | Deep document parsing, template-based chunking per document type, weighted keyword/vector hybrid, reranking, optional GraphRAG. | RAGFlow's document-type chunking aligns with what we added for worksheets/answer keys/slides. Lore's advantage is zero-server portability and an explicit citation contract. Do not add GraphRAG or LLM-generated context yet: fix reading order and build a broader eval first. |
| **Onyx (Danswer)** | Hybrid search plus connectors, permissions and knowledge graph; strong enterprise access control. | Lore's local read-only MCP and metadata/category filters fill the same “bounded scope” role for one teacher's vault. Permission-aware filtering has a local analogue in role-based omission; adding per-document visibility is unnecessary for a single-user vault. |
| **Anthropic Contextual Retrieval** | Prepends document/chunk context before embedding and BM25; reports 49% fewer top-20 retrieval failures (35% from contextual embeddings alone) and 67% with reranking. | Lore already includes title, subject, chapter and section context in embeddings and FTS columns. The next evidence-based experiment is a short per-chunk context header generated locally for ambiguous chunks (not blanket summaries), accepted only if the held-out eval improves. |
| **Jina Late Chunking** | Embeds a long context first, then pools token vectors per chunk; preserves cross-chunk references (e.g. “the city” → Berlin) and improved nDCG on longer documents. | Lore embeds chunks independently; the local Qwen3 embedding path does not expose token-level pooling. Chapter/section context is the current mitigation. Worth revisiting only if the inference layer can provide pooled embeddings without breaking the rebuildable cache. |

Sources:
- Google NotebookLM Help, “Use chat in NotebookLM” / “Learn about NotebookLM”:
  https://support.google.com/notebooklm/answer/16179559 and
  https://support.google.com/notebooklm/answer/16164461
- Paperless-ngx, “Searching”:
  https://docs.paperless-ngx.com/searching/
- Zotero, “PDF Full-Text Indexing” and “Searching”:
  https://www.zotero.org/support/pdf_fulltext_indexing and
  https://www.zotero.org/support/searching
- RAGFlow documentation and retrieval test docs:
  https://ragflow.io/docs/ and https://ragflow.io/docs/run_retrieval_test
- Onyx:
  https://onyx.app/
- Anthropic, “Introducing Contextual Retrieval” (2024-09-19):
  https://www.anthropic.com/news/contextual-retrieval
- Jina AI, “Late Chunking in Long-Context Embedding Models” (2024-08-22):
  https://jina.ai/news/late-chunking-in-long-context-embedding-models/

## What is still open

- Re-run the full five-book and bilingual evaluation sets from `ROADMAP.md`
  after merging these changes; this audit added only a 40-question German set
  and a qualitative English multi-format pass.
- Re-extract/rescue the remaining column-interleaved pages (starting with the
  page 39–40 spread) and the scanned chapter openers (`202`, etc.). The current
  fix prevents several bad section assignments but does not repair the block
  order inside the extracted text.
- Add a TOC/outline-based section map from manual `structure.json` where the
  PDF outline is coarse (the current outline has only 8 chapter-level entries
  plus front matter).
- Add fielded query syntax and a reranker abstention/confidence signal for
  out-of-domain questions.
- Review the writing-tip false positives in the English textbook excerpt and
  the `p12.1`/`p15.2` labels on question-formation slides.
- To apply this to a real vault: run `lore rescan`, then `lore embed` for the
  changed chunks. The existing master `chunks.jsonl` will be rewritten on
  rescan, so keep a backup first (`lore backup <folder>`).

## Follow-up pass: bundles, abstention, fielded search and guidance sections

This pass remained material-agnostic and tested every change against both the
German book and the English multi-format corpus.

### Added and verified

- **Spread/evidence bundles.** CLI and MCP `search` now return `spreads`:
  adjacent hits from the same book/section grouped into page ranges with
  `best_chunk_id`, optional `printed_page_range`, `best_score` and all
  contributing `chunk_ids`. Existing single-hit groups remain valid. Tested on
  German task queries and in the MCP fixture (`page_range`, `best_chunk_id`).
- **Fielded search syntax.** CLI/MCP queries accept `kind:exercise`,
  `role:main`, and `page:58` / `page:58-59` (source positions). Filter-only
  queries such as `kind:solution` browse matching units. Structured `--kind`
  and `kind:` conflicts are rejected explicitly. Verified on German textbook
  and English worksheet/slide materials, including conflict errors via MCP.
- **Reranker abstention.** After reranking, hits below the conservative 0.05
  score floor are dropped. Positives scored 0.755–1.0 while negatives scored
  0.000–0.0017 on the 40-question German set; negatives correct improved
  1/3 → 3/3 with MRR unchanged (keyword+rerank 0.964, hybrid+rerank 0.982).
  Eight English positive queries all scored ≥0.983; three out-of-domain
  English questions returned no hits. The floor only runs when the reranker
  actually scored the candidates; keyword/hybrid-without-rerank are unchanged.
- **Guidance-section classification.** Numbered imperative tips under explicit
  guidance headings (`Text layout`, `Text formatting`, check-function boxes)
  are no longer split into exercises. On the English textbook excerpt this
  removed the false `17.1`–`17.4` exercise labels and duplicate `17.4` warning
  while preserving real tasks (`3 Identity`, `4 A poetry circle`, `5 Painting
  with words`, `6 Create your own images`, plus the numbered revision questions
  `3`, `4`, `5` on page 22): 9 exercise / 28 explanation units.
  A dedicated unit test covers the rule.
- **Acronym and compound expansion.** FTS now adds complete-match
  alternatives for ALL-CAPS acronyms (`DDR` ↔ Deutsche Demokratische Republik,
  `USA` ↔ United States, `EU`, `UNO`, `NATO`, `KSZE`, `EWG`, `NSDAP`, `FDJ`,
  `RGW`, `GATT`, etc.) and dictionary-free splits of long closed compounds
  (each part ≥4 characters with a vowel, at most three splits, e.g. `Mauerbau`
  → `Mauer` + `Bau`). Lowercase ordinary words are not acronym-expanded; no
  generated text is indexed. On the 40-question set all metric rows were
  unchanged (keyword MRR 0.9595, hybrid no-rerank 0.9595, rerank MRR 0.982,
  recall@5 1.0 in hybrid); `DDR` now also surfaces the full-name chapter
  passages. Unit tests cover both paths.
- **Separate answer-key linking (metadata-only).** Materials with the same
  normalized base title, subject and overlapping grades are paired when one is
  an answer-key material. Punctuation, umlauts/ß variants and type words
  (`Tasks`, `Worksheet`, `Solutions`, `Answer Key`, `Lösungsblatt`, …) are
  ignored; no content model or embedding inference involved. `get_outline` and
  search payloads expose `related_materials`; `get_exercise` adds
  `related_answer_key` with the key's `unit_ids`, matching units for the same
  exercise label, citations and provenance. Verified on real files:
  `Passive Voice 3` worksheet ↔ answer key (matched `p1.1`, both key units
  listed) and `Passive Voice – Mixed Tenses` (tasks ↔ solutions) works in both
  directions.
- **Task-level split for worksheets and answer keys.** Numbered declarative
  items (`1. The workers close the zoo.`) in worksheet/answer-key materials now
  start separate units with page-scoped labels; misdetected level-2 "headings"
  after a numbered item stay inside that answer instead of splitting it. Real
  `Passive Voice 3` worksheet/key pair now yields nine `p1.1`–`p1.9` exercise
  units and nine matching `p1.1`–`p1.9` solution units; `get_exercise
  p1.4` returns the exercise plus its matched answer unit. Classification runs
  before tiny-fragment merging so tasks are no longer merged into pairs.
- **Regression gate script.** `scripts/eval_gate.py` runs all `*.jsonl` files
  in `<vault>/eval/` (or explicit `--file` arguments) across selected retrieval
  modes, aggregates weighted metrics, writes a JSON report and enforces
  recall/MRR/negative-accuracy floors. Tested with a fake CLI fixture
  (`scripts/test_eval_gate.py`) and on the real 40-question German set.
- **Partial-import diagnostics.** `get_outline` now reports `position_range`
  from page labels (for a PDF imported from pages 12–23: `first=12`, `last=23`,
  even though `page_count=12`). Out-of-range `get_page` calls include the valid
  range. Verified on the 12-page English excerpt: requesting position 1 now
  returns `no source position 1; valid source positions are 12–23`, while
  position 12 succeeds with typed page citation.
- **PPTX speaker notes.** Presentation extraction now reads speaker notes from
  the PPTX package (`ppt/notesSlides/*`, ordered through slide relationships)
  and appends non-empty notes to their slide page as blocks with
  `source_ref: speaker-notes:slide-N`. Footer/header/slide-number placeholders
  are excluded; notes stay in the same slide unit and become searchable.
  End-to-end verified by injecting notes into the real 19-slide
  `The will-future` deck and extracting a copy through Docling: slide notes
  appeared in blocks 1/4/7, stayed within 19 chunks, and queries for
  `Lehrerhinweis`, `Merke will-future` and `Lösung Exercise` all hit the
  right slides. The original deck without notes is unchanged.
- **Slide grammar topics and exercise classification.** Bilingual grammar headings
  such as `Questions (Fragen)` no longer turn every slide under them into an
  exercise. On the real `The will-future - Slides` deck, examples/rules on
  slides 12, 13, 15 and 16 are now explanations while the true `Exercise` /
  `Combined Exercise` slides (7, 10, 11, 14, 17, 18) stay exercises:
  `10 exercise / 9 explanation` → `6 exercise / 13 explanation`.
- **Fused function-word repair.** Extraction occasionally glues a function word
  to the next capitalized word (`DerKoreakrieg`, `DieHugenotten`, `DieFDJ`,
  `DerKampf`, `OderNeiße`). A narrow splitter repairs these tokens in chunk
  text (with URL, brand-name and ordinary-compound guards) and in reader page
  text, fixing headings/sections and search tokens: the real German book now
  shows `Der Koreakrieg`, `Die Hugenotten`, `Die FDJ`,
  `Der Kampf gegen den Terrorismus` and `Oder-Neiße`. All four German eval
  metrics remain unchanged after also keeping `Folgen` as a meaningful query
  term for title matching (a title-only hit no longer outranks a passage that
  actually discusses consequences).
- **Reading-order rescue candidates, gated repair and dry-run listing.** Health
  and rescue candidate reports detect column-interleaved reading order from
  block geometry: a long prose block read after a block more than 100pt higher
  in the same column that still overlaps it vertically. On the real 260-page
  German book this flags exactly pages 40, 56, 80, 151 and 171 (including the
  Vietnam spread whose text was interleaved); the 12-page English excerpt
  produces zero false positives, and a current page-40 rescue removes the flag.
  `read_blocks` now applies a strictly gated geometry-only XY-cut repair to
  those flagged pages (title strip, vertical column split with narrow sidebars
  last, horizontal bands, centre-gap fallback); every other page keeps its
  original order. Health reports this as the separate `reading_order` issue
  (with German UI text) and `lore rescue --dry-run` lists candidate pages and
  reason codes without loading a model; verified on the German and English test
  vaults.
- **Material inference and stale health.** `answer-key` is now a suggested
  material type and inferred from names such as `… Answer Key` or
  `Loesungsblatt`. `lore rescan` refreshes `health.json` after re-chunking; the
  English excerpt's health report now shows 37 chunks matching the rescan (35
  during the intermediate pass) and the stale duplicate-label warning is gone.

### Reading-order experiment — tested, rejected as a default

A geometry-only XY-cut prototype (no book-specific rules) was evaluated on the
260-page scan. It splits horizontal header bands, clean vertical columns and
overlapping two-column OCR boxes by centre gap, reads the widest body column
before narrow sidebars, and leaves tables/no-cut pages untouched.

- Broad pass: 179 pages reordered; chunks 1,235 → 1,196; keyword MRR
  0.9595 → 0.9633 (recall@5 0.973) but hybrid no-rerank MRR fell
  0.9595 → 0.9228 and recall@5 1.000 → 0.973.
- Conservative pass restricted to the 39 `layout_fragmented` pages it changed:
  chunks 1,235 → 1,224; keyword MRR unchanged at 0.9595, but hybrid no-rerank
  MRR fell 0.9595 → 0.9459.

Because it regressed hybrid retrieval, broad XY-cut is **not enabled**. A
strict per-page gate was derived from the reading-order detector above and is
now wired into `read_blocks` (so both new extraction and `lore rescan` use it):

- On a temporary copy, reordering only the five flagged pages (40, 56, 80,
  151, 171) left all four German eval modes exactly unchanged (keyword MRR
  0.9459 / recall@5 0.973, keyword+rerank 0.964 / 1.0, hybrid 0.9595 / 1.0,
  hybrid+rerank 0.982 / 1.0).
- Chunk text visibly improved on those pages: page 40's Vietnam spread now
  flows headline → caption → left/right body columns with the two tasks as
  separate exercise units; page 80's left/right columns are ordered correctly;
  pages 151/171 separate tasks from body paragraphs; page 56 moves sidebar
  tables after the main text.
- The Rust implementation produces byte-for-byte the same chunks as the Python
  prototype on the real book (`1250 → 1247` chunks); unit tests cover the gate,
  XY-cut order, and that clean pages keep their original block order.
- These pages still appear as `reading_order` rescue candidates so a user can
  run vision rescue for a full layout-aware transcription where wanted. The
  page-40 section leak is fixed by the geometric repair, and the earlier
  vision-rescued page remains cleaner still as shown below.

### VLM rescue spot-check (existing workflow, real files)

Using the existing helper vision model on a temporary copy:

- Page 40 (column-interleaved Vietnam spread): 63 s, 2,677 chars; reading
  order became title → margin note → photo caption → left column → right column
  → margin notes, matching the page image. Re-chunking removed the previous
  section leak; the photo caption and both tasks now sit under
  `Der Vietnamkrieg 1964–1973`. The rescue is marked `ai_generated=true,
  reviewed=false` and carries provenance.
- Page 15 (garbled poster/caption page): 74 s, 3,603 chars; the garbled
  pseudo-heading and broken poster text were replaced by readable prose.
- Page 202 (chapter 7 opener): 24 s, 37 chars; recovered only the title, which
  is the only real text on the painting page.

These rescues were not applied to the real vault and need the normal review
step before being treated as verified text. Page 15 was already flagged by
`layout_fragmented`; page 202 is flagged `needs_ocr` + `sparse_text`; page 40
is now caught by the new `reading_order` detector, so all three
visually-verified rescue cases are surfaced automatically.

### A/B regression check against the original v1.3.1 binary

Compared the installed original v1.3.1 CLI on a saved pre-change cache (1,245
chunks, 1,245 vectors) with the current build on the same real book:

- **Keyword (79 real queries):** 26 top-3 lists changed, dominated by intended
  improvements (natural-question title hits, front-matter removal, task
  queries, `Was geschah 1989?`). One real classification regression was found
  and fixed: page 129 question tasks `4 Aus wessen Perspektive…?` and
  `5 In welchen Situationen…?` had been swallowed by question-mark tightening.
  Level-1 chapter titles are now protected separately; all old labels except the
  false TOC `5.8` are present. A later A/B check on the English corpus likewise
  confirmed real tasks replaced the false writing-tip labels.
- **Hybrid + rerank (79 real queries):** 21 result lists changed. Only four
  queries became empty: two out-of-domain negatives (now correctly rejected)
  and `Schuljahr`/`Huckepack` (old hits were the excluded loan form). No content
  query lost its relevant top hit. No loss of valid positive answers.
- **Alias expansion** was initially too eager (full-name matches pushed exercise
  chunks above chapter explanations for `Was ist die DDR?`). It now runs only
  when strict complete matches are fewer than the requested page, restoring
  `DDR`/`Was ist die DDR?` to their earlier tops while still adding rare-acronym
  matches. Explicit `role:front_matter`/`role:contents` requests now bypass the
  ordinary-search gate as intended (verified in keyword, hybrid and rerank).

### Not changed this pass

- LLM-generated per-chunk contextual headers were not added; the existing
  embedding context already includes book title, chapter and section, and no
  evidence yet shows a local-model header passes the quality gate.
- Review-only multimodal descriptions still stay in the separate media index;
  they are not mixed into ordinary chunk hits without review.
