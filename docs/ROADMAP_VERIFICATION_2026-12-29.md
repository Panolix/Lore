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
| §1 Expand eval corpus to 150–200 stratified queries | **Partially done** | Expanded from 40 to **104** queries in 4 suites (`eval/`): 40 German textbook, 51 English materials, 9 worksheet/key, 4 speaker-notes. Remaining strata (visual/figure queries, more OCR-noise/STEM/RTL) still open. |
| §2.1 De-noise `layout_fragmented` via figure-proximity labels | **Experimented; not enabled** | Simulated the filter on the real German book (blocks whose centre is inside/within 16 pt of a figure bbox). It cleared 34 of 42 flagged pages (including 10, 34, 36, 41, 112, 118, 138, 140, 197), leaving 8 (including page 15); however it also cleared pages 102, 108 and 223 whose text is genuinely garbled figure OCR. Without stripping/attaching those labels and a text-quality gate this is unsafe. |
| §2.2 Strip running headers/footers before chunking | **Not observed in current test books** | Scanned blocks in the top/bottom 9% of pages in the German book and English excerpt: no repeated header/footer blocks matched the `>=30% of pages` criterion. Deferred until a corpus with parsed running headers is available. |
| §2.3 Wire `paddleocr-vl-1.6-q8` into rescue; Granite-Docling V2 | **Partially done** | `lore rescue` now selects `config.ocr_model` (`paddleocr-vl-1.6-q8`) when installed with its mmproj and falls back to the helper vision model; error messages name both. Unit test covers preference/fallback. Paddle is not installed locally, so no real speed/quality benchmark yet. Granite V2 catalog replacement not done (needs verified V2 repository/hash metadata). |
| §2.4 Zero-OCR OOXML: DOCX text boxes, SmartArt, charts | **Implemented** | Added stdlib zip/XML extraction in `docling_worker.py` for `w:txbxContent`, `word/diagrams/data*.xml`, and `word/charts/chart*.xml` (series/category/value tables), with anchor-page mapping and duplicate suppression. Unit test covers text box, SmartArt and chart series extraction. An injected text box in the real handout was recovered (Docling captured it itself; the dedup guard prevented a second copy). |
| §2.4 PDF chart-to-table enrichment | **Not implemented** | Needs Docling chart-enrichment experiment; deferred. |
| §3 Figure dHash icon suppression, vector crops, structured media schema, approved figures in main search | **Not implemented** | Deferred; media search remains separate in `media_fts`, with figure captions/reviewed descriptions. |
| §4.1 Add `material_type`/`kind` to embedding context | **Deferred** | Verified current `embedding_input` is `title\nchapter — section\ntext`. Deferred per §0.4 until the corpus is broader; changing it invalidates all vectors. |
| §4.2 Cross-page continuation edges | **Not implemented** | Existing `get_page` already supports `page` + `end_page` ranges and units expose `prev_chunk_id`/`next_chunk_id`; explicit continuation flags remain open. |
| §4.3 Repeat table headers on split | **Already implemented** | Verified `sidecar/lore_extract/main.py::table_blocks` prefixes every continuation chunk with the header/separator rows; `split_table_text` tests cover it. No change needed. |
| §4.4 Answer-key label-set validation | **Implemented** | `health.rs` now compares labels between metadata-paired worksheet/answer-key books and emits `answer_key_label_mismatch` (with German UI text). Real `Passive Voice 3` pair is clean; a temp copy with task 9's number removed reports `p1.9` on both books. |
| §5.1 FTS5 `bm25()` column weights / `chunk_id UNINDEXED` | **Already implemented** | Verified `chunks_fts` declares `chunk_id UNINDEXED`, and `query_fts_table` already calls `bm25(chunks_fts, 0.0, 4.0, 2.0, 2.5, 2.5, 1.0, 2.0, 2.0)`. Penalty constants are additive to the title prior as noted; no change made pending broader eval. (`RERANK_TITLE_WEIGHT` is 0.08 in the tree, not 0.06.) |
| §5.2 Per-model thresholds in `models.json` | **Confirmed missing** | Constants remain Rust-side (`MIN_HYBRID_DENSE_SIMILARITY = 0.45`, `MIN_RERANK_SCORE = 0.05`). Deferred with fusion experiments until multiple embedding models are evaluated. |
| §5.3 Low-k RRF / DBSF / query-adaptive fusion A/B | **Not implemented** | Deferred until the expanded corpus is larger. |
| §5.4 Soft cross-material diversity decay | **Not implemented** | Deferred pending corpus and multi-book eval. |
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
- **Rescue OCR model selection** (`lore-cli/helpers.rs`, `main.rs`, `models.json`, `docs/MODELS.md`)
  - Prefer configured OCR model when installed; fall back to helper vision.
  - Added unit test; local Paddle model is not installed so runtime benchmark is
    still pending.
- **DOCX OOXML fallback** (`sidecar/lore_extract/docling_worker.py`, `test_materials.py`)
  - Extracts text boxes, SmartArt text and chart series/category/value data.
  - Anchors each block to the page containing its nearest preceding paragraph
    text, fallback page 1; skips content Docling already captured.
  - Synthetic zip test passes; real text-box injection produced no duplicate.
- **MCP/CLI quality flags** (`lookup.rs`, `docs/MCP.md`)
  - Added `quality_flags` to page and unit payloads; existing rescue/correction
    provenance remains intact.
- **Evaluation corpus** (`eval/`)
  - Added `german-entdecken-40.jsonl`, `english-materials.jsonl`,
    `worksheet-passive-voice-3.jsonl`, `speaker-notes.jsonl` and `README.md`
    (104 queries total).
  - Gate baselines recorded in `eval/README.md`; German metrics unchanged.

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
- `cargo test --workspace --locked`: 89 app (1 ignored), 20 CLI, 331 core,
  47 extract (3 ignored), 7 other workspace tests
- `python3 -m unittest lore_extract.test_materials` (from `sidecar/`): 10/10
- `python3 -m unittest scripts/test_eval_gate.py`: pass

Gate baselines:

- German textbook (37 pos / 3 neg): keyword recall@5 0.9730 / MRR 0.9459 /
  neg 1/3; hybrid 1.0000 / 0.9595 / 1/3; keyword-rerank 1.0000 / 0.9640 / 3/3;
  hybrid-rerank 1.0000 / 0.9820 / 3/3.
- English materials (47 pos / 4 neg): keyword 1.0000 / 0.9379 / 4/4; hybrid
  1.0000 / 0.9787 / 4/4; keyword-rerank 0.9574 / 0.9362 / 4/4; hybrid-rerank
  1.0000 / 0.9787 / 4/4. The two keyword-rerank misses are worksheet queries
  `photography club will clothe and primp guests` and `social studies students
  news programme text`, both empty after the rerank floor while hybrid-rerank
  returns them at rank 1.
- Worksheet pair (7 pos / 2 neg): 1.0000 / 1.0000 in all four modes.
- Speaker-notes deck (3 pos / 1 neg): keyword recall@5 1.0, MRR 1.0, neg 1/1.

The real vault remains untouched; all file checks used temporary vault copies.
