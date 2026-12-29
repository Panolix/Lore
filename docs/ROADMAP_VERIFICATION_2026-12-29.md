# Roadmap verification and experiment log — 2026-12-29

Audit of `Lore_Improvement___Experiment_Roadmap.md` against the current tree,
with the checks run and the improvements implemented or deliberately deferred.

## Summary of findings

| Roadmap claim | Verdict | Action taken |
|---|---|---|
| §0.1 `models.json`/docs still describe the reranker as trailing and opt-in | **Confirmed** | Updated `models.json` notes/measured value, `MODELS.md`, `BENCHMARKS.md`, `ROADMAP.md`. MCP already enables reranking when the configured reranker is installed. |
| §0.2 `textfix.rs` runs before correction hash matching | **Confirmed bug** | Removed normalization from `read_blocks`; normalization now runs after corrections/rescues, and correction matching accepts both the raw and normalized text hash. Verified on a real rescan with a raw-hash correction. |
| §0.3 PyMuPDF 2.3 in requirements vs 2.2 in docs | **Partially true** | `sidecar/requirements.txt` and `sidecar/pyproject.toml` pin 2.3, **but** both bundle lock files and the installed bundle still pin/report PyMuPDF 2.2. Docs were left describing the actual bundled version; added an explicit drift note in `docs/DEPENDENCIES.md` so locks and docs are regenerated together before shipping 2.3. |
| §0.4 Do not tune ranking further on the 40-question set | **Confirmed** | No ranking/fusion tuning in this pass. Added real-material eval sets instead. |
| §1 Expand eval corpus to 150–200 stratified queries | **Core target reached (194) + extended 18** | Core gate: **194 queries** in 5 suites (`eval/`): 40 German base, 80 German history extra (70 pos + 10 hard negatives), 61 English materials (47 pos + 14 negatives), 9 worksheet/key, 4 speaker-notes. Added extended `multi-book-competition.jsonl` (18 unscoped queries, separate from core count). Five German hard negatives were found mislabeled (topics present in the timeline appendix) and replaced with genuinely absent near-misses. Visual/figure, OCR-noise and RTL strata are still thin. |
| §2.1 De-noise `layout_fragmented` via figure-proximity labels | **Implemented (additive labels + refined health gate)** | Figure-proximate blocks are excluded from the health fragmentation check; zero-height map labels and proportional glued-token allowance are handled, and overlap false positives from large paragraphs grazing small adjacent-column boxes are ignored. Real German book after visual review: **10** flagged pages (`15, 46, 236–243`; clean prose/chart pages `102/149/177/197` cleared), rescue dry-run **16 candidates** (was 48 originally, 19 before review). Short figure-interior labels are attached to `figures.json` provenance as `extracted_labels` and indexed in `media_fts`; media search returns structured `match_source` (`figure_label` / `figure_caption` / `media_description`), separate labels and raw caption. Stripping prose labels remains **rejected** (hybrid MRR 0.9595 → 0.9404). |
| §2.2 Strip running headers/footers before chunking | **Not observed in current test books** | Scanned blocks in the top/bottom 9% of pages in the German book and English excerpt: no repeated header/footer blocks matched the `>=30% of pages` criterion. Deferred until a corpus with parsed running headers is available. |
| §2.3 Wire `paddleocr-vl-1.6-q8` into rescue; Granite-Docling V2 | **Implemented + benchmarked** | `lore rescue` prefers `config.ocr_model` (`paddleocr-vl-1.6-q8`) when installed with mmproj, falls back to the helper vision model, and retries gate-rejected pages with the helper model. PaddleOCR-VL 1.6 benchmarked on real pages: 7–12 s/page vs 24–103 s for Qwen3-VL 8B, but it missed margin/caption blocks on pages 15/40 (lower content coverage) and hyphenated line wraps; Qwen3-VL stayed complete and structured. The new coverage gate rejects incomplete Paddle rescues; Paddle rescued page 202 in 7 s. Granite V2 catalog replacement not done (needs verified V2 repository/hash metadata). |
| §2.4 Zero-OCR OOXML: DOCX text boxes, SmartArt, charts | **Implemented** | Added stdlib zip/XML extraction in `docling_worker.py` for `w:txbxContent`, `word/diagrams/data*.xml`, and `word/charts/chart*.xml` (series/category/value tables), with anchor-page mapping and duplicate suppression. Unit test covers text box, SmartArt and chart series extraction. An injected text box in the real handout was recovered (Docling captured it itself; the dedup guard prevented a second copy). |
| §2.4 PDF chart-to-table enrichment | **Not implemented** | Needs Docling chart-enrichment experiment; deferred. |
| §3 Figure dHash icon suppression, vector crops, structured media schema, approved figures in main search | **Not implemented** | Deferred; media search remains separate in `media_fts`, with figure captions/reviewed descriptions. |
| §4.1 Add `material_type`/`kind` to embedding context | **Deferred** | Verified current `embedding_input` is `title\nchapter — section\ntext`. Deferred per §0.4 until the corpus is broader; changing it invalidates all vectors. |
| §4.2 Cross-page continuation edges | **Not implemented** | Existing `get_page` already supports `page` + `end_page` ranges and units expose `prev_chunk_id`/`next_chunk_id`; explicit continuation flags remain open. |
| §4.3 Repeat table headers on split | **Already implemented** | Verified `sidecar/lore_extract/main.py::table_blocks` prefixes every continuation chunk with the header/separator rows; `split_table_text` tests cover it. No change needed. |
| §4.4 Answer-key label-set validation | **Implemented** | `health.rs` now compares labels between metadata-paired worksheet/answer-key books and emits `answer_key_label_mismatch` (with German UI text). Real `Passive Voice 3` pair is clean; a temp copy with task 9's number removed reports `p1.9` on both books. |
| §5.1 FTS5 `bm25()` column weights / `chunk_id UNINDEXED` | **Already implemented** | Verified `chunks_fts` declares `chunk_id UNINDEXED`, and `query_fts_table` already calls `bm25(chunks_fts, 0.0, 4.0, 2.0, 2.5, 2.5, 1.0, 2.0, 2.0)`. Penalty constants are additive to the title prior as noted; no change made pending broader eval. (`RERANK_TITLE_WEIGHT` is 0.08 in the tree, not 0.06.) |
| §5.2 Per-model thresholds in `models.json` | **Tested, no safe change** | Constants remain Rust-side (`MIN_HYBRID_DENSE_SIMILARITY = 0.45`, `MIN_RERANK_SCORE = 0.05`). Dense floor 0.40 dropped English negatives (9/14 → 8/14), 0.50 matched 0.45 exactly. Rerank floors cannot separate hard near-misses from positives: leaked German negatives score up to 0.986 while a positive “Was war die NATO?” has top score 0.206 and English hard misses score 0.728/0.996. Port to `models.json` deferred until another embedding/reranker is benchmarked. |
| §5.3 Low-k RRF / DBSF / query-adaptive fusion A/B | **Tested, rejected** | Baseline RRF K=60 held on all suites. DBSF dropped German extra hybrid MRR 0.9595 → 0.9452; query-adaptive weights dropped German 40 recall@5 1.0 → 0.973 and MRR 0.9595 → 0.9318 (English hybrid MRR 0.9787 → 0.9894 did not offset the German regression). Both reverted. |
| §5.4 Soft cross-material diversity decay | **Implemented + measured** | Added extended `eval/multi-book-competition.jsonl` with `"unscoped": true` support in eval (searches whole library while keeping expected book/pages as gold). `diversify_by_book` applies per-material decay `1.0 / 0.92 / 0.85 / 0.80` after reranking (single-book results unchanged) in CLI, MCP, app and eval. Multi-book rerank MRR improved `0.8194 → 0.8333`; all book-scoped suites unchanged. |
| §5.5 Conditional `chunks_trigram_fts` fallback | **Already implemented** | Verified `search_fts` calls trigram fallback only when primary hits are below `limit` (strict AND when prefix hits exist, OR only when empty). No change needed. |
| §6.1 Composite page triage score / review sorting | **Not implemented** | Deferred. |
| §6.2 Printed-page offset voter | **Not implemented** | Existing printed-page labels/gap checks remain; offset voting deferred. |
| §6.3 MCP `quality_flags` and `include_adjacent` | **`quality_flags` implemented** | `get_page`/`get_unit` (and CLI `page`/`unit`) now return `quality_flags`: `vision_rescue`, `unreviewed_ai_transcription`, `ai_transcription`, `needs_ocr`, `sparse_text`, `ocr_low_confidence`, `layout_fragmented`, `reading_order_repaired`. Verified on real German pages 15/40/202 and unit on page 40. `include_adjacent` judged unnecessary for pages (`end_page` range already exists); units already return `prev_chunk_id`/`next_chunk_id`. |

## Changes implemented in this pass

- **Correction/textfix ordering fix** (`chunk.rs`, `textfix.rs`, `corrections.rs`, `rescan.rs`, `lookup.rs`)
  - `read_blocks` no longer applies the fused-word normalizer.
  - New `textfix::normalize_pages` runs after corrections/rescues in rescan and
    corrected page reading.
  - `corrections::text_matches_hash` accepts hashes of either raw or normalized
    block text.
  - Real temp-vault check: a raw-hash edit on `DerKoreakrieg` applied
    (`Korrigierter Text`), while an untouched `DieFDJ` block displayed as
    `Die FDJ`; no conflict.
- **Answer-key label validation** (`health.rs`, `i18n.rs`)
  - New low-severity `answer_key_label_mismatch` issue with unmatched label list.
  - Unit test covers mismatch; real pair clean; modified copy reports `p1.9`.
- **Rescue OCR model selection + quality cascade** (`lore-infer/src/server.rs`, `lore-extract/src/{enrich,rescue}.rs`, `lore-cli/src/main.rs`, `lore-core/src/rescue.rs`, `models.json`, `docs/MODELS.md`)
  - `lore rescue` prefers the configured OCR model when installed and falls back to the helper vision model; gate-rejected pages are retried once with the helper model when it differs (real check: Paddle 12 s miss → Qwen fallback accepted on page 15; Paddle accepted page 202 in 7 s).
  - Rescue transcription uses deterministic `temperature=0` (`describe_image_deterministic` / `describe_image_with_temperature`), avoiding random caption/date drops between runs.
  - Page rescue now validates content coverage against baseline OCR for layout/reading-order pages and accepts clean rescues of tiny baseline fragments (`should_accept_page_rescue`); markdown markup is ignored in scoring and cleaned from stored/chunked rescue text (`clean_rescue_markdown`).
  - Real pages: Qwen3-VL rescues pages 15/40/202 cleanly without `--force`; Paddle rescues page 202 and is rejected on 15/40 (incomplete coverage), then retried with Qwen in the CLI. Tests added for markdown scoring, layout coverage, truncation rejection, sparse fragments and retry list.
- **DOCX OOXML fallback** (`sidecar/lore_extract/docling_worker.py`, `test_materials.py`)
  - Extracts text boxes, SmartArt text and chart series/category/value data.
  - Anchors each block to the page containing its nearest preceding paragraph
    text, fallback page 1; skips content Docling already captured.
  - Synthetic zip test passes; real text-box injection produced no duplicate.
- **Safe `layout_fragmented` de-noising and figure label metadata** (`health.rs`, `media.rs`, `db/media.rs`, `rescan.rs`, `pipeline.rs`)
  - Clears a flagged page only when non-figure blocks no longer show
    fragmentation (branch/overlap heuristic) and remaining text has <=1 glued
    token signal.
  - Real German book: 42 → 13 `layout_fragmented` pages; rescue dry-run
    candidate count 48 → 19. English/worksheet check books stay at zero.
  - Short figure-interior labels are stored as
    `figure.provenance.extracted_labels` (188 figures on the real book) and
    indexed in `media_fts`; media search `Königsberg` returns the page-10 map.
  - Stripping those labels from prose was simulated and **rejected** because
    hybrid MRR on the 70-positive history suite dropped 0.9595 → 0.9404; prose
    remains unchanged, chunks stay at 1,247.
  - Added a unit test covering figure-explained clear vs garbled-prose keep and
    figure label attachment/media search.
- **MCP/CLI quality flags** (`lookup.rs`, `docs/MCP.md`)
  - Added `quality_flags` to page and unit payloads; existing rescue/correction
    provenance remains intact.
- **Evaluation corpus** (`eval/`)
  - Added `german-entdecken-40.jsonl`, `german-history-extra-80.jsonl`,
    `english-materials.jsonl`, `worksheet-passive-voice-3.jsonl`,
    `speaker-notes.jsonl` and `README.md` (**194 queries total**: 164 positive,
    10 negative).
  - Gate baselines recorded in `eval/README.md`; German base metrics unchanged.

## Test and check results

```text
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
python3 -m unittest lore_extract.test_materials   # sidecar/
python3 -m unittest scripts/test_eval_gate.py
python3 scripts/eval_gate.py ...
```

Final checks passed:

- `cargo fmt --all --check`
- `cargo clippy --workspace --all-targets --locked -- -D warnings`
- `cargo test --workspace --locked`: 89 app (1 ignored), 20 CLI, **336 core**,
  47 extract (3 ignored), 7 other workspace tests
- `python3 -m unittest lore_extract.test_materials` (from `sidecar/`): 10/10
- `python3 -m unittest scripts/test_eval_gate.py`: pass

Gate baselines:

- German textbook (37 pos / 3 neg): keyword recall@5 0.9730 / MRR 0.9459 /
  neg 1/3; hybrid 1.0000 / 0.9595 / 1/3; keyword-rerank 1.0000 / 0.9730 / 3/3;
  hybrid-rerank 1.0000 / 0.9865 / 3/3.
- German history extra 70 (`german-history-extra-80.jsonl`): keyword 1.0000 /
  0.9088; keyword-rerank 1.0000 / 0.9536; hybrid 0.9857 / 0.9595; hybrid-rerank
  1.0000 / 0.9536 (recall@5 / MRR).
- English materials (47 pos / 4 neg): keyword 1.0000 / 0.9379 / 4/4; hybrid
  1.0000 / 0.9787 / 4/4; keyword-rerank 1.0000 / 0.9787 / 4/4; hybrid-rerank
  1.0000 / 0.9787 / 4/4.
  Follow-up: reranker `MAX_DOCUMENT_CHARS` raised from 2000 to 4000 after the
  earlier two worksheet misses (`photography club will clothe and primp guests`,
  `social studies students news programme text`) proved to be caused by task
  text beyond the 2000-char cutoff being scored ~0.0005. The 4000 window fixed
  both and improved German/English rerank MRR with all negatives still rejected
  (keyword-rerank German 0.9640→0.9730, hybrid-rerank 0.9820→0.9865; English
  keyword-rerank 0.9362→0.9787).
- Worksheet pair (7 pos / 2 neg): 1.0000 / 1.0000 in all four modes.
- Speaker-notes deck (3 pos / 1 neg): keyword recall@5 1.0, MRR 1.0, neg 1/1.

The real vault remains untouched; all file checks used temporary vault copies.

## Deep research follow-up (2026-12-29)

### Priority 1 — reranker structural header injection (tried, rejected)
- Implemented compact `[Book | Ch | Sec | Kind | Role]` header in
  `rerank::document`; tested rerank modes on German 40, German extra-70, English
  51.
- German 40: unchanged (keyword+rerank 0.9730, hybrid+rerank 0.9865).
- German extra-70: MRR improved `0.9536 → 0.9592`, but recall@5 regressed
  `1.0000 → 0.9857` (`Wer war Erich Honecker?` fell to rank 7); English
  keyword-rerank MRR improved `0.9787 → 0.9894`.
- Rejected under the no-regression rule because of the German recall@5 drop;
  reverted to the previous section/book/kind header. Baseline restored.

### Priority 2 — query-adaptive Qwen3 embedding prefixes (implemented, neutral)
- Added `QueryIntent` (`General`, `Exercise`, `Solution`) and detection from
  explicit `kind:` filters or task/solution words; added
  `query_prefix_exercise` / `query_prefix_solution` fields to `ServerSettings`
  and Qwen3-Embedding-4B catalog entry; wired CLI search, eval, MCP `embed_query`
  and app search worker. Document embeddings/vectors unchanged (zero reindex).
- First exercise wording (`Retrieve student exercises, tasks, or worksheet
  questions matching this topic.`) lowered English hybrid MRR `0.9787 → 0.9752`
  (one slide exercise query rank 2→3); rejected.
- Alternative wording (`Retrieve exercises, worksheet tasks or practice
  questions matching the topic.`) + solution wording (`Retrieve answer keys or
  model solutions for this exercise.`) gives equal baselines on all suites:
  German 40 hybrid MRR 0.9595, German extra-70 0.9595, English 51 0.9787,
  worksheet 9 1.0000; negatives unchanged. Targeted rerank checks on the 13
  intent-classified queries: all rank 1 except `will future statements exercise`
  at rank 2 (same as baseline). Kept as configurable/no-regression support; no
  measured MRR lift yet — expand hard queries before further prompt tuning.

### Priority 3 — figure_terms FTS5 column + prose stripping (tried, rejected)
- Implemented `chunks.figure_terms` + `chunks_fts.figure_terms` (BM25 weight
  0.5), stripped 2,835 short labels before chunking (chunks 1,247 → 1,198) and
  attached terms to page chunks; tested real German suites:
  - terms on all page chunks, weight 0.5: German 40 hybrid MRR `0.9414`
    (baseline 0.9595), extra-80 hybrid `0.9214` (baseline 0.9595)
  - terms on first chunk per page, weight 0.5: German 40 `0.9595`, extra-80
    `0.9404`
  - weight 1.0 on first chunk: same `0.9595 / 0.9404`
- Chunk-boundary changes also shifted RGW/Adenauer/Honecker ranks (e.g. “Was war
  der RGW?” 1→5, Adenauer 1→2). Reverted schema/stripping; additive
  `extracted_labels` in figures.json + media_fts remain. Do not retry naive
  stripping; preserve baseline chunk boundaries or implement first-class figure
  candidates/fusion before reconsidering.

### Priority 5 — hard-negative evaluation expansion (implemented)
- Added 20 hard near-miss negatives: 10 to `eval/german-history-extra-80.jsonl`
  (file renamed from -70; now 70 pos / 10 neg) and 10 to
  `eval/english-materials.jsonl` (now 47 pos / 14 neg). Corpus total **194
  queries** (164 positive / 30 negative), inside the 150–200 target.
- Baseline: German extra keyword/hybrid negatives 1/10, rerank 5/10; English
  keyword/hybrid 9/14, rerank 12/14 (8/10 hard).
- Remaining German misses: Dreißigjähriger Krieg, Französische Revolution, Erster
  Weltkrieg, Weimarer Republik, Martin Luther. Remaining English misses:
  `past perfect continuous passive worksheet`, `passive voice past perfect
  exercises`. These are the concrete targets for future threshold/fusion work.

### Priority 4 — PaddleOCR-VL 1.6 benchmark + rescue quality gates (implemented)
- Downloaded `paddleocr-vl-1.6-q8` (498 MB weights + 570 MB mmproj) and ran
  `lore rescue` on real German scan pages 15, 40 and 202, comparing with the
  Qwen3-VL 8B helper on temporary vault copies.
- Speed (wall, including CLI startup):
  - PaddleOCR-VL 1.6: ~7–18 s/page (page 15 ~12 s, page 40 ~11–15 s, page 202 ~7–8 s)
  - Qwen3-VL 8B: ~24–103 s/page (page 202 ~24–30 s, page 40 ~63–77 s, page 15 ~74–103 s)
- Content/layout quality (visual + token coverage against baseline OCR):
  - Page 15: Paddle output is clean main text but omits the `Internettipp`
    margin block and keeps line-wrap hyphenation; Qwen includes the sidebar,
    headings and joined lines (raw 3,603 chars; cleaned 3,561). Token coverage
    Qwen 0.917 / kind coverage 0.873 vs Paddle 0.862 / 0.787.
  - Page 40: Paddle keeps hyphenated line breaks and at deterministic sampling
    omits the photo caption; Qwen includes caption + headings with joined lines.
    Coverage Qwen 0.991 / 0.986 vs Paddle 0.828 / 0.748.
  - Page 202 is a nearly blank chapter-divider scan: baseline OCR has only
    `Tyrann?` (7 chars). Both VLMs recover the heading; Paddle `7. Fallbeispiel
    - Held oder Tyrann? 1827.` in ~7 s, Qwen `# 7. Fallbeispiel – Held oder
    Tyrann?` in ~30 s.
- Rescue gate changes:
  - Deterministic OCR sampling (`temperature=0.0` via new
    `describe_image_deterministic` / `describe_image_with_temperature`); at
    the old 0.1 Paddle output varied between runs (one run dropped the caption,
    another changed 1870/1821 to 1827).
  - `should_accept_page_rescue` now accepts clean layout/reading-order rescues
    when content coverage holds (token coverage ≥0.85, distinct kind coverage
    ≥0.80) and handles tiny sparse baselines by readable growth instead of
    ratio-dominated scores (the old gate scored 7-char `Tyrann?` at 0.7556 and
    rejected real transcriptions scoring 0.61–0.70).
  - Markdown markup (`**`, `__`, horizontal rules) is ignored in scoring and
    removed from stored/chunked rescue text (`clean_rescue_markdown`); headings
    and pipe tables are preserved. Existing rescue.json files are cleaned on
    rescan.
  - CLI rescue retries gate-rejected pages once with the configured helper
    vision model when it differs from the OCR model. Real check: page 15
    Paddle rejected → Qwen fallback accepted in 91 s total; page 202 Paddle
    accepted in 7 s without fallback.
- Result: Paddle stays the fast preferred OCR pass; incomplete outputs are
  rejected by coverage and retried with Qwen when installed, so rescue quality
  is not reduced by the faster model.

### Priority 6 — fusion experiments (tried, rejected)
- Baseline hybrid (no rerank) RRF K=60:
  - German 40: recall@5 1.0000 / MRR 0.9595 / neg 1/3
  - German extra-80: 0.9857 / 0.9595 / neg 1/10
  - English 61: 1.0000 / 0.9787 / neg 9/14
  - Worksheet 9: 1.0000 / 1.0000 / neg 2/2
- DBSF (`μ ± 3σ` per-arm normalization): German 40 unchanged, German extra-80
  MRR **0.9595 → 0.9452**, English/worksheet unchanged → rejected.
- Query-adaptive weights/sharper RRF (`k=20` for exact/acronym/short queries,
  dense-favoring for long questions): German 40 recall@5 **1.0000 → 0.9730**,
  MRR **0.9595 → 0.9318**, German extra-80 MRR 0.9571, English 61 MRR
  0.9894, worksheet unchanged → rejected because German regressed.
- All experimental fusion code reverted; baseline RRF remains.

### Priority 7 — thresholds, diversity and diagnostics (partially tested/deferred)
- Dense floor test (`--dense-floor`, hybrid no-rerank):
  - 0.40: English negatives 9/14 → 8/14 (regression); others unchanged.
  - 0.45 (current): all baselines above.
  - 0.50: identical metrics to 0.45 (no gain).
  - Keep `MIN_HYBRID_DENSE_SIMILARITY = 0.45`.
- Reranker floor diagnostics added to eval output (`top_score`,
  `top_dense_score` in each `QuestionResult`; additive JSON fields). Observed
  rerank scores show no safe threshold lift for hard near-misses:
  - German extra-80 leaked negatives score 0.554 (`Dreißigjähriger Krieg`),
    0.680 (`Französische Revolution`), 0.986 (`Erster Weltkrieg`), 0.820
    (`Weimarer Republik`), 0.128 (`Martin Luther`).
  - Lowest positive top score is 0.206 (`Was war die NATO?`, rank 2); raising
    the floor above 0.05 would drop positive hits before catching those
    near-misses. English lowest positive 0.763; leaked English hard negatives
    0.728 and 0.996.
  - Keep `MIN_RERANK_SCORE = 0.05`; per-model threshold plumbing in
    `models.json` deferred until another model is benchmarked. Hard-negative
    rejection needs a better model or query-aware evidence, not a threshold.
- Soft cross-material diversity decay deferred: positive eval queries are all
  book-scoped, so decay is unmeasurable on positives. Need multi-book eval
  competition queries first. MRL 512d coarse scan deferred: current
  SQLite blob scan is allocation-free and fast at 1.2k chunks; only worth
  measuring on a 15k+ chunk vault.

## Follow-up implementation pass (2026-12-29, after initial deep-research report)

### Figure/media branch — structured provenance and display
- `MediaHit` now separates raw caption from `extracted_labels`, and adds
  `match_source` (`figure_label`, `figure_caption` or `media_description`).
  Media search joins `figures` for raw caption/provenance instead of showing
  the merged caption+labels blob; `media_hits` in CLI/MCP/app JSON expose the
  structured fields.
- CLI non-JSON search prints figure/media hits (with match source and up to 8
  labels); desktop Search prefers the FTS highlight snippet when present so
  map-label hits are not hidden after the first 140 chars of a long caption.
- Real check: `search "Königsberg"` now returns figure hit
  `...-p0010-f01` with `match_source: figure_label`, raw caption “1 Die
  Aufteilung des Deutschen Reiches.” and 29 separated labels (including
  `Königsberg`), while the highlight remains visible. Tests updated.

### Multi-book evaluation + diversity decay
- Added optional `unscoped` to `EvalQuestion` (default false) and `eval`
  support so expected book/pages still validate relevance while search runs
  without a book filter. Added 18-query `eval/multi-book-competition.jsonl`.
- Added `rerank::diversify_by_book` (per-book factors `1.0, 0.92, 0.85,
  0.80`; no-op for single-book result sets) and wired it after reranking in
  CLI, MCP, desktop worker and eval. Multi-book extended suite rerank MRR
  `0.8194 → 0.8333`, recall@5 1.0; core book-scoped metrics unchanged.
- Remaining multi-book misses are substantive: worksheet answer-key chunks
  outrank the task prompt for the same sentence, and ambiguous “will future”
  queries match both slides and handout.

### Hard-negative integrity + Qwen3-Reranker 4B attempt
- **Eval label bug found:** five German “hard near-miss negatives” were
  actually covered by the book: timeline appendix sections `Der Erste
  Weltkrieg`, `Weimarer Republik`, `Französische Revolution/Napoleon`, a
  `Luther` timeline entry and a `Dreißigjähriger Krieg` exercise paragraph.
  Returning them was correct, not a reranker failure. Replaced with genuinely
  absent same-domain topics (Peloponnesian War, Crimean War, Paris Commune,
  Johannes Calvin, Boxer Rebellion) after verifying zero corpus matches.
  German extra negatives now: keyword/hybrid **2/10**, keyword+rerank and
  hybrid+rerank **10/10**.
- Downloaded `qwen3-reranker-4b-q4` (2.3 GiB) for an A/B: manual `/rerank`
  returned collapsed relevance scores (~1e-21 for both relevant and unrelated
  documents) with the pinned third-party quant and current llama.cpp build;
  `lore eval` dropped all hits. Rejected as incompatible and removed the
  model file. `qwen3-reranker-0.6b-q8` remains the default; English hard
  negatives remain 8/10.
- Remaining English hard misses: `past perfect continuous passive worksheet`
  and `passive voice past perfect exercises` (rerank scores 0.73 / 1.00;
  worksheet has past participle/simple tenses but no past-perfect continuous
  content).

### Layout health visual review and gate refinement
- Visually reviewed remaining flagged pages (`102, 149, 177, 197, 236–243`
  contact sheets): 102/149/177/197 are clean textbook spreads with charts,
  tables and captions — **not** rescue targets; 236–243 are boxed “Gewusst
  wie / arbeiten mit Methode” infographic pages whose extracted chunks
  genuinely interleave columns, so they stay flagged.
- Fixed `figure_explained_fragmented_page` to tolerate zero-height/zero-width
  map labels, allow glued tokens proportional to remaining prose
  (`1 + chars/1200`) and ignore overlap pairs with >4× area mismatch (large
  paragraph box grazing small adjacent-column task boxes). Added regression
  test for zero-height map labels.
- Result: `layout_fragmented` pages `13 → 10`; rescue candidates `19 → 16`.
  Pages 102/149/177/197 cleared; page 237/239/46 etc. kept. One page (46)
  surfaced because its prose blocks are all tightly surrounded by
  figure-heavy boxes (captions/heading remain only) — visually normal
  spread, low-priority review.
- Existing English/worksheet/slides rescue dry-runs remain 0 candidates.

### PPTX/DOCX notes
- No new implementation in this pass; DOCX OOXML chart/textbox/SmartArt and
  PPTX speaker notes from earlier pass remain. Slide title fallback for decks
  without a title placeholder remains open.
