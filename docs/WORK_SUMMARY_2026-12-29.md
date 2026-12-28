# Lore work summary — 28–29 December 2026

All work below was done on temporary vault copies. The real vault at
`/Users/pano/ownCloud/Vaults/LoreVault` was not modified. Changes remain
uncommitted in the working tree.

For the detailed audit narrative see
[`QUALITY_AUDIT_2026-12-28.md`](QUALITY_AUDIT_2026-12-28.md).

## 1. Material roles and search gating

- Added a SQLite `role` column with migration and a read-only fallback for
  older caches, plus `SectionRole` classification.
- Front matter and table-of-contents sections (`role:front_matter`,
  `role:contents`) are hidden from ordinary search unless the query asks for
  reference material or explicitly filters with `role:`.
- Explicit `role:front_matter` / `role:contents` filters bypass the
  ordinary-search gate.
- Fielded search syntax added: `kind:exercise`, `role:main`,
  `page:58` / `page:58-59`, `seite:...`; filter-only queries browse matching
  units; conflicting structured filters are rejected.

## 2. Teaching-material classification and chunking

- Material-type classification improved for worksheets, workbooks, answer
  keys, handouts and slides.
- `answer-key` is now a suggested/inferred material type from names such as
  `… Answer Key`, `Lösungen`, `Loesungsblatt`.
- Passages from answer-key materials become `solution` units.
- Worksheets/workbooks recognise task cues, fill-in blanks, task bullet lists
  and numbered declarative items (`1. The workers close the zoo.`) as
  exercises.
- Numbered worksheet/answer-key items split into separate units with
  page-scoped labels. Misdetected level-2 "headings" after a numbered item stay
  inside that answer instead of splitting the answer away.
- Classification runs before tiny-fragment merging, so tasks are not merged
  into discardable fragments.
- Guidance/checklist sections (`Text layout`, `Text formatting`, checklists)
  stay explanations rather than being split into exercises.
- Task-prompt headings are prevented from becoming sections.
- Slide grammar headings such as `Questions (Fragen)` no longer turn examples
  and rules into exercises; true `Exercise` / `Combined Exercise` slides remain
  exercises.

### Verified on real files

- `the_passive_voice_3` worksheet + answer key:
  - 9 exercise units labelled `p1.1`–`p1.9`
  - 9 matching solution units labelled `p1.1`–`p1.9`
  - `get_exercise passive-voice-3-worksheet p1.4` returns the exercise plus
    the matched answer unit from the separate key
- English `Passive Voice – Mixed Tenses` tasks ↔ solutions pair still links
  across files.
- `The will-future - Slides`: classification changed from
  `10 exercise / 9 explanation` to `6 exercise / 13 explanation`; slides 12,
  13, 15, 16 are explanations and slides 7, 10, 11, 14, 17, 18 are exercises.
- English textbook excerpt remains `28 explanation / 9 exercise` with 8 real
  labelled tasks.
- German test book after reading-order repair: 1,247 chunks.

## 3. Cross-file answer-key linking (metadata only)

New module `crates/lore-core/src/relations.rs`:

- Pairs materials when normalized base titles match after removing punctuation,
  umlaut/ß variants and type words (`Tasks`, `Worksheet`, `Solutions`,
  `Answer Key`, `Lösungsblatt`, …), subjects match and grades overlap.
- Conservative: mismatched subjects/grades or ambiguous titles do not pair; no
  embeddings or content inference.
- `get_outline` and search payloads expose `related_materials`.
- `get_exercise` adds additive `related_answer_key` with:
  - companion book slug/title/material type
  - all solution `unit_ids`
  - units matching the same exercise label
  - citations, pages, provenance and truncation metadata
- Existing same-book `solution` links remain unchanged and take precedence.

Verified on real `Passive Voice 3` worksheet/key files and on the mixed-tenses
tasks/solutions pair in both directions.

## 4. Retrieval, ranking and noise control

- Natural-language keyword queries use an OR fallback pool while hybrid keyword
  branches remain strict.
- Title matching handles inflection, compounds and question framing.
- Acronym/compound expansion covers `DDR`, `USA`, `EU`, `UNO`, `NATO`, `KSZE`,
  `EWG`, `NSDAP`, `FDJ`, `RGW`, `GATT`, etc., and dictionary-free splits of
  long closed compounds (`Mauerbau` → `Mauer` + `Bau`).
- Alias expansion only runs when strict matches are fewer than the requested
  result count, avoiding overreach on `DDR` / `Was ist die DDR?`.
- Reranker abstention floor `MIN_RERANK_SCORE = 0.05` drops low-scoring
  negatives; validated across 40 German + 8 English positives and 6 negatives.
- `folgen` is no longer ignored as a title-only query word: a question like
  `Welche Folgen hatte der Koreakrieg?` no longer lets a title-only match
  outrank the passage that actually discusses consequences.
- Spread grouping (`spreads`) preserved with `best_chunk_id`,
  `printed_page_range`, `chunk_ids`, and CLI/MCP parity (`media_hits` too).
- `health.json` refreshed on `lore rescan`.

### Regression found and fixed during A/B

- Page 129 tasks `4 Aus wessen Perspektive…?` and
  `5 In welchen Situationen…?` were restored by protecting level-1 chapter
  titles separately from task detection.
  - 371 old labels preserved; 385 labels now
  - only removed old label was the false TOC label `5.8`
- Alias overreach restoring `DDR` / `Was ist die DDR?` ranking was fixed.
- Explicit archive-role queries now bypass the ordinary-search gate.

## 5. Reading-order detection and gated geometric repair

New module `crates/lore-core/src/reading_order.rs`:

- Detects column-interleaved extraction from block geometry: a long non-table
  prose block read after another long block more than 100 pt higher in the
  same column that still overlaps vertically.
- On the real German book it flags exactly pages **40, 56, 80, 151, 171**
  (including the Vietnam spread whose text was interleaved).
- The 12-page English excerpt produces zero false positives.
- Reported as a separate `reading_order` health issue with German UI text, and
  included in `rescue_candidate_report`.
- `lore rescue --dry-run` lists candidate pages and reason codes without loading
  a vision model.

### Gated repair shipped in `read_blocks`

- Only pages passing the strict detector are reordered.
- Geometry-only XY-cut: spanning top title, vertical columns with narrow
  sidebars last, horizontal bands, centre-gap fallback.
- Clean pages keep their original block order.
- Rust output matches the validated Python prototype byte-for-byte on the real
  book (`1250 → 1247` chunks).
- Visible improvements:
  - page 40: headline → caption → body columns; tasks separated
  - page 80: left/right columns ordered correctly
  - pages 151/171: tasks separated from body text
  - page 56: sidebar tables moved after main text
- All four German eval modes remained exactly unchanged.
- Existing `layout_fragmented` and VLM rescue workflow remain; a current
  page-40 rescue removes the new reading-order flag automatically.
- Vision rescue spot-checks on temp vault `vault_vlm`:
  - page 40: 63 s, 2,677 chars; reading order matched the page image
  - page 15: 74 s, 3,603 chars; garbled poster text repaired
  - page 202: 24 s, 37 chars; title recovered; `ai_generated=true`,
    `reviewed=false`

Broad XY-cut over all pages was tested and **rejected**: hybrid no-rerank MRR
dropped `0.9595 → 0.9228`, and even restricted to `layout_fragmented` pages
dropped to `0.9459`. Only the strict gate is enabled.

## 6. Fused function-word repair

New module `crates/lore-core/src/textfix.rs`:

- Splits extraction-gluing artifacts where a German/English function word is
  followed directly by a capitalized word:
  - `DerKoreakrieg` → `Der Koreakrieg`
  - `DieHugenotten` → `Die Hugenotten`
  - `DieFDJ` → `Die FDJ`
  - `DerKampf` → `Der Kampf`
  - `OderNeiße` → `Oder-Neiße`
  - `AusRegierung` → `Aus Regierung` (garbled page)
- Guards avoid URLs, file paths, ordinary compounds and camel-case brands such
  as `InDesign` and `YouTube`.
- Applied to chunk text/sections during extraction/rescan and to page-reader
  text in `lookup::page_text` and the app reader.
- Real German book changed only 6 chunk ids; total chunks stayed 1,247.
- Verified page payloads contain the corrected strings and search queries hit
  the corrected sections (`FDJ`, `Koreakrieg`, `Hugenotten`,
  `Der Kampf gegen den Terrorismus`, `Oder-Neiße-Linie`).
- After the ranking adjustment for `folgen`, all four German eval modes stayed
  unchanged.

## 7. PPTX speaker notes

In `sidecar/lore_extract/docling_worker.py`:

- Reads `ppt/notesSlides/*` from the PPTX zip using only standard-library
  zip/XML parsing.
- Maps notes to slides through `presentation.xml` / slide relationships,
  excluding header/footer/slide-number/image placeholders.
- Appends non-empty notes to their slide as blocks with
  `source_ref: speaker-notes:slide-N` and provenance
  `{"slide": N, "speaker_notes": true}`.
- Notes stay in the slide unit and become searchable; decks without notes are
  unchanged.

End-to-end verification:

- Injected notes into the real 19-slide `The will-future` deck on slides 1, 4
  and 7.
- Extracted the modified deck through the full sidecar/Docling pipeline into a
  temporary vault:
  - 19 slides, 19 chunks
  - all three notes blocks present
  - `Lehrerhinweis` → slide 1
  - `Merke will-future` → slide 4
  - `Lösung Exercise` → slide 7
- Added sidecar unit test for note XML parsing, placeholder exclusion and
  appending.

## 8. Partial-import diagnostics and rescue tooling

- `get_outline` now reports `position_range` from page labels.
  - Real 12-page excerpt imported from PDF pages 12–23 reports
    `position_range: {first: 12, last: 23}` while `page_count` is 12.
  - `lore page … 1` now returns
    `no source position 1; valid source positions are 12–23`.
  - `lore page … 12` succeeds with typed page citation.
- `lore rescue --dry-run` lists candidate pages and exact reasons
  (`needs_ocr`, `sparse_text`, `layout_fragmented`, `reading_order`,
  `low_confidence`, scanner flags) without starting a model.
- New `reading_order` health issue with German UI translation.
- Health/rescue candidate tests cover interleaved geometry detection and
  clean-page preservation.

## 9. Evaluation and regression harness

Added:

- `scripts/eval_gate.py`
- `scripts/test_eval_gate.py`

Features:

- Discovers `*.jsonl` eval sets in `<vault>/eval/` or accepts explicit
  `--file` arguments.
- Runs `keyword`, `keyword-rerank`, `hybrid`, `hybrid-rerank` modes.
- Aggregates recall/MRR/negative accuracy weighted by question counts.
- Writes a JSON report and exits with code 2 if configured floors are missed.
- Tested with fake-CLI fixture tests and on the real 40-question German set.

### Final German retrieval metrics

| Mode | Recall@5 | MRR | Negatives |
|---|---:|---:|---:|
| Keyword, no rerank | 0.973 | 0.9459 | 1/3 |
| Keyword + rerank | 1.000 | 0.964 | 3/3 |
| Hybrid, no rerank | 1.000 | 0.9595 | 1/3 |
| Hybrid + rerank | 1.000 | 0.982 | 3/3 |

- 37 positive questions, 3 negative questions.
- Keyword MRR is `0.9459` on the original gold set; it is `0.9595` if scan
  page 227 (`Heutige Bewertungen der Dolchstoßlegende`) is accepted as relevant.
- A/B against the installed original v1.3.1 binary on 79 real queries:
  - Keyword: 26 top-3 lists changed, mostly intended improvements
  - Hybrid+rerank: 21 changed; only four became empty = 2 out-of-domain
    negatives + `Schuljahr`/`Huckepack` (old hits were excluded front matter);
    no content-positive query lost its relevant top result.

## 10. Verification run at the end

```text
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
python3 -m unittest lore_extract.test_materials  # from sidecar/
python3 -m unittest scripts/test_eval_gate.py
```

- Rust tests:
  - 328 core
  - 89 app (1 ignored)
  - 47 extract (3 ignored)
  - 19 CLI
  - 7 remaining workspace tests
- Sidecar material tests: 9/9 pass
- Eval gate tests: pass

## 11. Files changed / added

### New files

- `crates/lore-core/src/query_fields.rs`
- `crates/lore-core/src/reading_order.rs`
- `crates/lore-core/src/relations.rs`
- `crates/lore-core/src/textfix.rs`
- `scripts/eval_gate.py`
- `scripts/test_eval_gate.py`
- `docs/QUALITY_AUDIT_2026-12-28.md`
- `docs/WORK_SUMMARY_2026-12-29.md` (this file)

### Modified areas

- Core chunking, classification, lookup, health, ranking, reranking, search,
  media, DB schema/migration, rescan, structure
- CLI search/list/exercise/page/rescue/health/fielded filters and MCP parity
- App i18n, search UI/worker, inspection/page reader
- Extraction pipeline and sidecar Docling worker/tests
- Docs: `README.md`, `docs/ARCHITECTURE.md`, `docs/MCP.md`,
  `docs/ROADMAP.md`, `docs/QUALITY_AUDIT_2026-12-28.md`

## 12. Still open / not shipped

- **LLM-generated per-chunk contextual headers**: not added; no evidence yet
  that a local-model header improves over existing title/chapter/section
  context.
- **Broad automatic reading-order repair**: rejected as a default; only the
  strict gated repair is shipped.
- **Reviewed media descriptions in ordinary chunk hits**: still separate in
  `media_fts`; review-only multimodal descriptions are not mixed into ordinary
  chunk search without review.
- **OCR quote restoration**: not added; function-word prefix splitting only.
- **DOCX title-style fallback / chart & SmartArt cropping**: not implemented.
- **Health `layout_fragmented` precision**: the heuristic still flags map and
  label-heavy pages on the German book (42–43 pages); many may be real label
  noise but rescue candidates are noisier than the new `reading_order` signal.
- **Broader persistent regression corpus**: eval gate script exists, but
  multi-corpus eval fixtures (more scanned worksheets, STEM pages, DOCX/PPTX
  notes cases, RTL, etc.) remain to be added to the repo.
