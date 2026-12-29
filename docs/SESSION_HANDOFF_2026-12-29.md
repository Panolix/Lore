# Session handoff — 2026-12-29

Prepared for the next agent/researcher. Everything below was verified on
temporary vault copies; the real vault at
`/Users/pano/ownCloud/Vaults/LoreVault` was never modified.

## Repository state

- Repo: `/Users/pano/Documents/GitHub/Lore`
- Branch: `main`
- Last pushed commit: `e3c9356` — *Expand eval coverage, improve rescue QC, and
  add figure label metadata* (on top of `ed6caec`).
- There are **new uncommitted working-tree changes** on top of `e3c9356`
  (structured media/figure hits, multi-book eval + diversity decay, German
  hard-negative label fix, layout health refinement, docs). Run
  `git status --short` before editing.
- Temporary verification vaults (if still present):
  `/private/var/folders/c8/53fk7_3x1lz4d1rg56cknch40000gn/T/opencode/lore-audit/`
  - `vault_rs`: German textbook, 1,247 chunks, base for 40 + 70 eval + labels
  - `vault2`: English materials (excerpt, tasks/solutions, slides, handout), 68 chunks
  - `vault4`: real `Passive Voice 3` worksheet + answer key, 19 chunks
  - `vault_notes`: slides copy with injected speaker notes, 19 chunks
  - `vault_vlm`: copy with vision rescues on pages 15/40/202 (earlier Qwen run)
  - `vault_rescue_qwen`: Qwen rescues applied through new page gate (pages 15/40/202)
  - `vault_cascade`, `vault_paddle_normal2`, `vault_paddle_force`: Paddle/Qwen cascade and benchmark copies
  - Real source vault (never edited): `.../ownCloud/Vaults/LoreVault/books/entdecken-und-verstehen-9-10`
  - Note: `paddleocr-vl-1.6-q8` (~1.1 GB weights + mmproj) was downloaded to
    `~/Library/Application Support/Lore/models/` for the benchmark. Only that
    global models folder changed; no real vault files were modified.

## What is already implemented and committed (`ed6caec`)

### Search and retrieval
- SQLite `role` column migration + read-only fallback; front matter/contents
  hidden from ordinary search unless reference intent or explicit
  `role:front_matter` / `role:contents`.
- Fielded syntax `kind:`, `role:`, `page:`, `seite:` with filter-only browsing
  and conflict validation.
- Natural-language OR pool in direct keyword search; strict keyword branch in
  hybrid fusion.
- Title matching with inflection/compounds/question framing; `folgen` kept as a
  meaningful title-match term so consequence questions prefer content over a
  title-only hit.
- Acronym/compound alias expansion (`DDR`, `USA`, `EU`, `FDJ`, …) only when
  strict hits are below requested limit; dictionary-free long-compound split
  (`Mauerbau`).
- Reranker abstention floor `0.05`; reranking enabled by default when the
  configured reranker is installed in CLI/MCP search.
- `spreads` grouping (`best_chunk_id`, `printed_page_range`, `chunk_ids`),
  CLI/MCP parity including `media_hits`, and `health.json` refreshed on rescan.

### Teaching materials / chunking
- Worksheet/workbook/answer-key classification; numbered declarative task
  splitting (`1. ...` → `p1.1`, `p1.2`, …); guidance/checklist sections stay
  explanations; task-prompt headings stay out of sections.
- Cross-file metadata-only worksheet ↔ answer-key linking:
  `related_materials` on outline/search, `related_answer_key` on
  `get_exercise`. Real `Passive Voice 3` pair yields 9 matching exercise +
  9 solution units; mixed-tenses tasks/solutions pair both directions.
- `answer_key_label_mismatch` health issue when paired worksheet/key label sets
  diverge. Real pair clean; modified temp copy reports `p1.9`.
- Slide grammar-topic fix: bilingual `Questions (Fragen)` heading no longer
  turns example/rule slides into exercises. Real deck went from
  `10 exercise / 9 explanation` to `6 exercise / 13 explanation`.
- PPTX speaker notes: stdlib zip/XML parser reads `ppt/notesSlides/*`, maps by
  slide relationships, excludes footer/slide-number placeholders, appends notes
  as blocks with `source_ref: speaker-notes:slide-N` and provenance. Tested
  end-to-end by injecting notes into slides 1/4/7 of the real deck and
  extracting a copy; 19 slides / 19 chunks and search hits on notes.
- DOCX fallback OOXML extraction for `w:txbxContent`, `word/diagrams/data*.xml`
  and `word/charts/chart*.xml` (series/category/value tables), with anchor-page
  mapping and duplicate suppression. Synthetic zip tests + real textbox
  injection check (Docling also captured injected box; dedup prevented copy).

### Reading order and text quality
- Strict `reading_order` detector for column-interleaved pages; flags real
  German pages `40, 56, 80, 151, 171`, zero false positives on 12-page English
  excerpt.
- Gated geometry-only XY-cut repair in `read_blocks` for flagged pages only;
  clean pages keep original order. Rust output matches validated Python
  prototype; chunk count `1250 → 1247`. Visible fixes: page 40 Vietnam spread,
  page 80 columns, pages 151/171 tasks separated, page 56 sidebars last.
- `lore rescue --dry-run` lists candidate pages/reasons without loading model;
  `reading_order` health issue + rescue candidate reason; German UI strings.
- Fused function-word repair (`textfix.rs`): `DerKoreakrieg` → `Der Koreakrieg`,
  `DieHugenotten` → `Die Hugenotten`, `DieFDJ` → `Die FDJ`,
  `DerKampf` → `Der Kampf`, `OderNeiße` → `Oder-Neiße`,
  `AusRegierung` → `Aus Regierung`; safe guards for URLs/brands/compounds.
  Applies to chunk text and page readers.
- Correction hash ordering fix: `read_blocks` returns raw text; normalization
  runs **after** corrections/rescues; correction matching accepts either raw
  or normalized text hash. Verified with raw-hash correction on real temp copy.

### Diagnostics / MCP / rescue
- Partial PDF imports: `get_outline` returns `position_range` from page labels
  (e.g. `{first:12,last:23}` despite `page_count=12`); `get_page` out-of-range
  errors include valid range.
- `quality_flags` on `get_page` / `get_unit` (and CLI page/unit JSON):
  `vision_rescue`, `unreviewed_ai_transcription`, `ai_transcription`,
  `needs_ocr`, `sparse_text`, `ocr_low_confidence`, `layout_fragmented`,
  `reading_order_repaired`. Verified on real page 15 (`layout_fragmented`),
  40 (`reading_order_repaired`), 202 (`needs_ocr`,`sparse_text`) and vault_vlm
  page 40 (`vision_rescue`,`unreviewed_ai_transcription`).
- `lore rescue` prefers configured `ocr_model` (`paddleocr-vl-1.6-q8`) when
  installed with mmproj, falls back to configured helper vision model. Paddle
  was downloaded and benchmarked on real pages 15/40/202: **7–18 s/page vs
  24–103 s** for Qwen3-VL 8B, but it omitted margin/caption blocks on pages
  15/40 and hyphenated line wraps. Rescue now uses deterministic sampling
  (`temperature=0`), a content-coverage-aware page gate, Markdown cleanup and a
  CLI helper-model retry for rejected pages; Qwen3-VL remains the complete
  fallback. Details in `docs/ROADMAP_VERIFICATION_2026-12-29.md` Priority 4.
- Eval gate script `scripts/eval_gate.py` + `scripts/test_eval_gate.py`.

## Uncommitted changes since `ed6caec`

1. **Reranker document window 2000 → 4000** (`crates/lore-core/src/rerank.rs`)
   - Root cause of two `keyword+rerank` misses: worksheet task text at
     characters ~1950–2150 was cut off; reranker scored task chunk `~0.0005`
     and dropped it, while solution chunk scored `~0.97`.
   - With 4000 chars both queries return task + solution at >0.97; added
     regression test `long_worksheet_tail_remains_in_reranker_document`.
2. **German extra eval suite + hard negatives** (`eval/german-history-extra-80.jsonl`, new)
   - 70 real history questions + 10 hard near-miss negatives; English suite
     gained 10 hard negatives too. Total corpus **194 queries** (164 pos /
     30 neg) across 5 suites, inside roadmap target 150–200.
3. **Safe `layout_fragmented` de-noising** (`crates/lore-core/src/health.rs`)
   - Figure-proximate blocks excluded from fragmentation decision (center within
     16 pt of figure bbox or ≥60% overlap); remaining prose must not trigger
     fragmentation heuristic and contain ≤1 suspicious glued-token signal.
   - Real German book: `layout_fragmented` pages **42 → 13**; rescue dry-run
     candidates **48 → 19**.
   - Remaining flagged: `15, 102, 149, 177, 197, 236, 237, 238, 239, 240, 241,
     242, 243`. English/worksheet test books stay at zero.
   - Unit test `rescue_candidates_ignore_figure_label_fragmentation_but_keep_garbled_prose`.
4. **Figure `extracted_labels` metadata + media indexing**
   - `SourceProvenance.extracted_labels` (serde default/skip empty);
     `media::collect_figure_labels` attaches short (≤60 chars) non-table blocks
     inside figure boxes, excluding captions/tables, deduped ≤200 per figure.
   - Called during rescan, pipeline ingest and rechunk; figures.json and SQLite
     provenance updated; `media_fts` caption search includes labels.
   - Real German rescan: **188 figures labelled**, chunks unchanged at 1,247;
     media search `Königsberg` returns page-10 map with labels in snippet.
   - Added media test `figure_interior_short_labels_attach_to_figure_and_media_search`.
5. **Query-adaptive Qwen3 embedding prefixes** (`query_fields.rs`, `models.rs`,
   CLI/MCP/app search/eval, `models.json`)
   - `QueryIntent` (`General`, `Exercise`, `Solution`) from explicit
     `kind:` or task/solution words; `query_prefix_exercise` /
     `query_prefix_solution` in catalog; zero reindex.
   - First exercise wording lowered English hybrid MRR `0.9787 → 0.9752`; used
     alternative wording. Current prefixes leave all hybrid no-rerank suites
     equal to baseline (German 40 0.9595, extra-70 0.9595, English 0.9787,
     worksheet 1.0) and all 13 intent-classified rerank checks rank 1 except
     `will future statements exercise` rank 2 (unchanged baseline).
6. **Deep research follow-up (rejected/tried)**
   - Structural reranker header injection was tried and reverted: German
     extra-70 MRR improved `.9536→.9592` but recall@5 dropped `1.0→.9857`
     (Honecker query rank 7); no-regression rule rejected it.
   - Query-adaptive embedding prefixes tested: solution-only neutral; alternate
     exercise wording keeps all hybrid suites equal to baseline; no lift measured
     yet.
   - Figure-label stripping + `figure_terms` FTS column implemented and tested
     but rejected: best variant held German 40 hybrid 0.9595 but extra-80 hybrid
     fell 0.9595 → 0.9404; reverted to additive labels only.
   - Priority 4 PaddleOCR-VL 1.6 benchmark: **done** — 7–18 s vs 24–103 s per
     page, but lower content coverage on pages 15/40 (missing margin/caption);
     deterministic OCR, coverage-aware page gate, markdown cleanup and helper
     fallback cascade implemented. Real Qwen rescues now accepted on pages
     15/40/202 without `--force`; Paddle rescues page 202 and is rejected on
     15/40 then retried with Qwen.
   - Priority 6 DBSF and query-adaptive fusion: tried, **rejected** (DBSF
     German extra-80 hybrid MRR 0.9595 → 0.9452; adaptive German 40 recall@5
     1.0 → 0.973, MRR 0.9595 → 0.9318). Reverted.
   - Priority 7 dense floor tested: 0.40 dropped English negatives 9/14→8/14,
     0.50 equal to 0.45. Rerank threshold unsafe (leaked negatives score up to
     0.986 while lowest positive top score is 0.206); per-model thresholds,
     diversity decay and MRL two-stage deferred. Eval JSON now includes
     `top_score` / `top_dense_score` diagnostics.
   - 20 hard negatives added (`eval/README.md`): German extra-80 keyword/hybrid
     negatives 1/10, rerank 5/10; English 61-query negatives 9/14 keyword/hybrid,
     12/14 rerank. Remaining failures listed in roadmap verification.
7. **Docs updated**: `eval/README.md`, `docs/ROADMAP_VERIFICATION_2026-12-29.md`,
   `docs/SESSION_HANDOFF_2026-12-29.md`, `docs/MEDIA.md`, `docs/MODELS.md`,
   `docs/BENCHMARKS.md`, `crates/lore-core/assets/models.json`,
   `docs/LORE_APP_AND_AUDIT_FOR_RESEARCH_2026-12-29.md`.

Uncommitted files currently:
```
M crates/lore-app/src/search_worker.rs
 M crates/lore-app/src/views/search.rs
 M crates/lore-cli/src/helpers.rs
 M crates/lore-cli/src/main.rs
 M crates/lore-cli/src/mcp.rs
 M crates/lore-core/src/db.rs
 M crates/lore-core/src/db/search.rs
 M crates/lore-core/src/eval.rs
 M crates/lore-core/src/health.rs
 M crates/lore-core/src/media_tests.rs
 M crates/lore-core/src/rerank.rs
 M docs/LORE_APP_AND_AUDIT_FOR_RESEARCH_2026-12-29.md
 M docs/MEDIA.md
 M docs/ROADMAP_VERIFICATION_2026-12-29.md
 M docs/SESSION_HANDOFF_2026-12-29.md
 M eval/README.md
 M eval/german-history-extra-80.jsonl
?? eval/multi-book-competition.jsonl
```

## Current benchmarks (all measured 2026-12-29)

### German textbook base — `eval/german-entdecken-40.jsonl` (37 pos / 3 neg)

| Mode | Recall@5 | MRR | Negatives |
|---|---:|---:|---:|
| keyword | 0.9730 | 0.9459 | 1/3 |
| keyword + rerank | 1.0000 | 0.9730 | 3/3 |
| hybrid | 1.0000 | 0.9595 | 1/3 |
| hybrid + rerank | 1.0000 | 0.9865 | 3/3 |

Keyword MRR is `0.9595` if scan page 227 (`Heutige Bewertungen der
Dolchstoßlegende`) is accepted as relevant to the Dolchstoßlegende question;
original gold gives `0.9459`.

### German history extra — `eval/german-history-extra-80.jsonl` (70 pos / 10 hard neg)

| Mode | Recall@5 | MRR | Negatives |
|---|---:|---:|---:|
| keyword | 1.0000 | 0.9088 | 2/10 |
| keyword + rerank | 1.0000 | 0.9536 | 10/10 |
| hybrid | 0.9857 | 0.9595 | 2/10 |
| hybrid + rerank | 1.0000 | 0.9536 | 10/10 |

### English materials — `eval/english-materials.jsonl` (47 pos / 14 neg)

| Mode | Recall@5 | MRR | Negatives |
|---|---:|---:|---:|
| keyword | 1.0000 | 0.9379 | 9/14 |
| keyword + rerank | 1.0000 | 0.9787 | 12/14 (hard subset 8/10) |
| hybrid | 1.0000 | 0.9787 | 9/14 |
| hybrid + rerank | 1.0000 | 0.9787 | 12/14 (hard subset 8/10) |

### Other suites
- `worksheet-passive-voice-3.jsonl` (7 pos / 2 neg): recall@5 1.0 / MRR 1.0 /
  negatives 2/2 in all four modes.
- `speaker-notes.jsonl` (3 pos / 1 neg, keyword): recall@5 1.0 / MRR 1.0 /
  negative 1/1.
- Total core eval corpus: **194 queries** (164 positive / 30 negative) plus
  extended `eval/multi-book-competition.jsonl` (18 unscoped queries) where
  rerank MRR improved 0.8194 → 0.8333 after book-diversity decay.
- German hard-negative labels were corrected: 5 queries were mislabeled because
  the book timeline/appendix actually covers those topics; replaced with absent
  near-miss topics; German rerank negatives now 10/10 (English 8/10 hard).
- Re-verified after rescue/eval changes: all baseline modes above unchanged.
  On the Qwen-rescued copy (`vault_rescue_qwen`, pages 15/40/202) keyword
  de40 MRR improved 0.9459 → 0.9640 with recall/negatives unchanged; de80
  keyword unchanged (0.9088); cascade copy matched.

## Checks status

Passing at handoff:

```text
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cd sidecar && python3 -m unittest lore_extract.test_materials
python3 -m unittest scripts/test_eval_gate.py
```

- Rust: **342 core**, 89 app (1 ignored), 47 extract (3 ignored), 20 CLI,
  7 other workspace tests
- Eval baselines re-verified after rescue/eval diagnostics changes (all suites
  unchanged; see benchmarks above).
- Sidecar material tests: 10/10
- Eval gate tests: pass

## Work already tried, tested and rejected/deferred (do not repeat blindly)

1. **Broad XY-cut reading-order repair** — rejected as default earlier:
   179 pages reordered, hybrid no-rerank MRR fell `0.9595 → 0.9228`; even
   restricted to `layout_fragmented` pages it fell to `0.9459`. Only the strict
   `reading_order` detector (5 pages) is enabled.
2. **Stripping figure-interior labels from prose chunks** — simulated on real
   German book (removed 2,864 blocks, chunks 1,247 → 1,198):
   - German 40 keyword MRR `0.9459 → 0.9448`, hybrid MRR `0.9595` unchanged
   - German extra-70 keyword MRR `0.9088 → 0.9017`, hybrid MRR
     `0.9595 → 0.9404`
   - Therefore stripping is **not shipped**; labels are attached/media-searchable
     only. Main-search fusion of figure labels is needed before retrying strip.
3. **Naive `layout_fragmented` figure-proximity filter** — cleared 34/42 pages
   including genuinely garbled pages 102/108/223; replaced by the stricter
   de-noising gate above.
4. **dHash recurring-icon suppression scan** — 522 real German figures had no
   duplicate clusters at Hamming ≤4 (nearest pairs distance 5/6 across distinct
   figures). No code added; need a corpus that actually contains repeated
   publisher icons before investing.
5. **Reranker 2000-char cap belief** — old note said 2000 outperformed 4000;
   the 194-query suite disproved that for long worksheet tasks. 4000 is better
   on both German and English rerank suites with negatives unchanged.
6. **Already implemented claims from roadmap** (do not redo):
   - table header repetition on split (`table_blocks`/`split_table_text`)
   - FTS5 `chunk_id UNINDEXED` + explicit weighted `bm25(chunks_fts, ...)`
   - conditional `chunks_trigram_fts` fallback only when primary hits < limit
   - `get_page` already supports `page` + `end_page` ranges; unit payload has
     `prev_chunk_id`/`next_chunk_id`
7. **PyMuPDF doc drift** — `sidecar/requirements.txt` and `pyproject.toml` pin
   `pymupdf==2.3`, but both bundle lock files and installed app still use
   `pymupdf==2.2` (verified `pymupdf.__doc__` = 2.2). Docs currently match the
   actual bundle; added drift note in `docs/DEPENDENCIES.md`. Regenerate both
   bundle locks and release docs together before shipping 2.3 (do not just
   edit docs to 2.3).
8. **PaddleOCR rescue** — downloaded and benchmarked locally (see Priority 4
   above); fast but incomplete on pages 15/40, protected by coverage gate +
   helper fallback. Granite-Docling V2 catalog swap not done (needs verified
   repo/hash metadata); PDF chart extraction enrichment not wired.

## Where to pick up next (research directions)

1. **Figure/media integration (partially advanced):** structured `media_hits`
   now expose raw caption, separated `extracted_labels` and `match_source`
   (`figure_label`/`figure_caption`/`media_description`), CLI prints media
   hits and Search shows the FTS highlight snippet. Still open: first-class
   figure candidates fused/reranked with passage hits, clean display text that
   preserves chunk boundaries/prose FTS, structured `media_description` JSON
   (`figure_type`, `verbatim_text`, `entities`, `summary`) and reviewed-media
   main-search integration. Naive prose label stripping remains rejected.
2. **Layout/OCR follow-up:** visual review cleared clean chart/prose pages
   102/149/177/197; boxed method pages 236–243 keep genuine interleaving and
   remain `layout_fragmented` (consider structured OCR/crop rescue, not plain
   layout heuristics). Page 46 newly surfaced as figure-heavy with captions
   only; check if desired. Remaining rescue work: selective cropped-region VLM
   OCR for suspicious blocks/regions (PaddleOCR-VL vs Qwen3-VL bakeoff),
   Docling-path checkpoint/resume (PyMuPDF path already checkpoints),
   running headers/footers on a corpus that has them, PDF chart-to-table
   (`enrich_chart_extraction`), DOCX visual-heading fallback, PPTX slide-title
   fallback/crops, composite page triage score, printed-page offset voter.
3. **Eval strata:** core 194 + extended 18-query unscoped
   `eval/multi-book-competition.jsonl` (diversity decay improves rerank MRR
   0.8194 → 0.8333). Still thin: visual/figure-dependent queries, OCR-noise/
   STEM/formula/table pages, RTL fixtures, more scanned worksheets/DOCX/PPTX.
4. **Ranking remaining:** per-model thresholds in `models.json` only after a
   workable alternate embedding/reranker is benchmarked; MRL 512d→2560d
   two-stage dense scan only on a 15k+ chunk vault. DBSF/query-adaptive fusion
   rejected. `qwen3-reranker-4b-q4` pinned quant produced collapsed 1e-21
   scores with this llama.cpp build and was removed; find a compatible
   stronger reranker before another hard-negative attempt.
5. **Hard negatives:** German extra set corrected (five mislabeled queries were
   actually covered by the timeline/appendix; replaced with genuinely absent
   topics) and now rejects 10/10 after rerank (2/10 keyword/hybrid). English
   still leaks `past perfect continuous passive worksheet` and `passive voice
   past perfect exercises` (scores 0.73/1.00; material lacks that tense).
   Needs a better reranker or query-aware evidence/abstention validated on all
   positives and 30 negatives.
6. **Figure/media workstream remaining (§3):** dHash recurring-icon suppression
   only after finding a real repeated-icon corpus; crop rendered page previews
   for vector/overlay figures (maps, timelines, speech bubbles); structured
   media description schema + indexing `verbatim_text`; approve/cite figure
   descriptions in main search with `match_source` provenance.
7. **Remaining roadmap items:** OCR quote/value cleanup on OCR prose only;
   margin/sidebar-aware reading order beyond strict detector; LLM contextual
   headers only if corpus supports; ingestion parallel pipeline beyond existing
   PyMuPDF checkpoint.
8. **Model/runtime hygiene:** Granite-Docling V2 catalog update with verified
   metadata; regenerate PyMuPDF 2.3 bundle locks when ready; optional
   GLM-OCR/OvisOCR2 and EmbeddingGemma 2/Qwen3-Embedding-0.6B profile after
   verified catalog metadata. PaddleOCR-VL 1.6 is installed and benchmarked.

## Key files

- New core modules: `crates/lore-core/src/reading_order.rs`,
  `textfix.rs`, `relations.rs`, `query_fields.rs`
- Core touched: `chunk.rs`, `health.rs`, `lookup.rs`, `ranking.rs`,
  `rerank.rs`, `corrections.rs`, `rescan.rs`, `db/search.rs`,
  `db/query_helpers.rs`, `db/media.rs`, `media.rs`
- CLI/MCP: `crates/lore-cli/src/{main.rs,mcp.rs,cli.rs,helpers.rs}`
- UI: `crates/lore-app/src/{i18n.rs,inspection_worker.rs,search_worker.rs,views/search.rs}`
- Sidecar: `sidecar/lore_extract/{docling_worker.py,test_materials.py}`
- Eval: `scripts/eval_gate.py`, `scripts/test_eval_gate.py`, `eval/`
- Reports: `docs/QUALITY_AUDIT_2026-12-28.md`,
  `docs/WORK_SUMMARY_2026-12-29.md`,
  `docs/ROADMAP_VERIFICATION_2026-12-29.md`,
  `docs/SESSION_HANDOFF_2026-12-29.md` (this file)
