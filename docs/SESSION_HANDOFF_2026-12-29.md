# Session handoff — 2026-12-29

## Repository state at handoff

- Repository: `/Users/pano/Documents/GitHub/Lore`
- Branch: `main`
- Base commit: `238a865` (`Release v1.3.1: zero-jitter page navigation controls`)
- All work below is in the pending commit on top of `v1.3.1`; working tree
  changes were produced and verified on temporary vault copies.
- Real vault `/Users/pano/ownCloud/Vaults/LoreVault` was **not modified** and
  does not need a migration for the code changes beyond running `lore rescan`
  when the new chunking/repair behavior is wanted on an existing library.

## What is included in this handoff

### Search, classification and retrieval

- SQLite `role` column migration and read-only fallback; front matter/contents
  excluded from ordinary search and restored for reference intent or explicit
  `role:` queries.
- Fielded query syntax (`kind:`, `role:`, `page:`/`seite:`) with filter-only
  browsing and conflict validation.
- Natural-language OR pool for direct keyword search; strict keyword branch in
  hybrid fusion.
- Title matching with inflection, compounds and framing; natural question
  ranking; `folgen` kept as a meaningful title-match term so consequence
  questions prefer the content passage over a title-only hit.
- Acronym/compound alias expansion (`DDR`, `USA`, `EU`, `FDJ`, …) only when
  strict hits are below the requested limit; dictionary-free long-compound
  splitting (`Mauerbau`).
- Reranker abstention floor `0.05`; reranking is enabled by default when the
  configured reranker is installed in MCP/CLI search. Catalog/docs updated to
  reflect the 2026-12-29 eval results.
- Spreads grouping (`best_chunk_id`, `printed_page_range`, `chunk_ids`) with
  CLI/MCP parity including `media_hits`; `health.json` refreshed on rescan.

### Teaching-material workflows

- Worksheet/workbook/answer-key classification, numbered task splitting
  (`p1.1`…), guidance-section preservation, and task-prompt heading handling.
- Cross-file metadata-only worksheet ↔ answer-key linking:
  `related_materials` on outline/search, `related_answer_key` on
  `get_exercise`.
- `answer_key_label_mismatch` health issue when paired worksheet/key label sets
  diverge.
- Slide grammar-topic classification fix: `Questions (Fragen)` no longer turns
  examples/rules into exercises.
- PPTX speaker notes extraction (`ppt/notesSlides/*`) appended to slides with
  `speaker-notes:slide-N` provenance.
- DOCX fallback extraction for text boxes, SmartArt and chart series/category
  data, with anchor-page mapping and duplicate suppression.

### Reading order and text quality

- Strict `reading_order` detector for column-interleaved pages; flags pages
  40, 56, 80, 151, 171 on the real German book, zero false positives on the
  English excerpt.
- Gated geometry-only XY-cut repair in `read_blocks` for those flagged pages
  only; clean pages keep their original order.
- `lore rescue --dry-run` lists candidate pages/reasons without loading a model;
  `reading_order` health issue and rescue candidate reason wired.
- Fused function-word repair (`DerKoreakrieg` → `Der Koreakrieg`,
  `DieFDJ` → `Die FDJ`, `OderNeiße` → `Oder-Neiße`, etc.) in chunks and reader
  page text.
- Correction hash compatibility: normalization runs after corrections/rescues
  and correction matching accepts both raw and normalized block hashes.

### Diagnostics, rescue and MCP ergonomics

- Partial-import `position_range` on `get_outline`; out-of-range `get_page`
  errors list valid source positions.
- `quality_flags` on page/unit payloads (`vision_rescue`,
  `unreviewed_ai_transcription`, `ai_transcription`, `needs_ocr`,
  `sparse_text`, `ocr_low_confidence`, `layout_fragmented`,
  `reading_order_repaired`).
- `lore rescue` prefers configured OCR model (`paddleocr-vl-1.6-q8`) when
  installed with mmproj, falling back to the configured helper vision model.
- Eval gate script `scripts/eval_gate.py` and expanded portable corpus in
  `eval/` (104 queries total):
  - `german-entdecken-40.jsonl` (37 pos / 3 neg)
  - `english-materials.jsonl` (47 pos / 4 neg)
  - `worksheet-passive-voice-3.jsonl` (7 pos / 2 neg)
  - `speaker-notes.jsonl` (3 pos / 1 neg)

## Current benchmarks

### German textbook (`eval/german-entdecken-40.jsonl`, real book)

| Mode | Recall@5 | MRR | Negatives |
|---|---:|---:|---:|
| keyword | 0.9730 | 0.9459 | 1/3 |
| keyword + rerank | 1.0000 | 0.9640 | 3/3 |
| hybrid | 1.0000 | 0.9595 | 1/3 |
| hybrid + rerank | 1.0000 | 0.9820 | 3/3 |

Keyword MRR is 0.9595 if scan page 227 is accepted as relevant to the
`Dolchstoßlegende` question; original gold gives 0.9459.

### English materials (`eval/english-materials.jsonl`, 47 pos / 4 neg)

| Mode | Recall@5 | MRR | Negatives |
|---|---:|---:|---:|
| keyword | 1.0000 | 0.9379 | 4/4 |
| hybrid | 1.0000 | 0.9787 | 4/4 |
| keyword + rerank | 0.9574 | 0.9362 | 4/4 |
| hybrid + rerank | 1.0000 | 0.9787 | 4/4 |

Two `keyword + rerank` worksheet queries currently return zero hits after the
`0.05` abstention floor: `photography club will clothe and primp guests` and
`social studies students news programme text`; `hybrid + rerank` returns both
at rank 1. This is the leading candidate for the next corpus-gated tuning pass.

### Other suites

- `worksheet-passive-voice-3.jsonl`: recall@5 1.0, MRR 1.0, negatives 2/2 in all
  four modes.
- `speaker-notes.jsonl` (deck copy with injected notes): keyword recall@5 1.0,
  MRR 1.0, negatives 1/1.

### Test counts

Passing at handoff:

```text
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

- 89 app (1 ignored), 20 CLI, 331 core, 47 extract (3 ignored), 7 other
  workspace tests
- Sidecar material tests: 10/10 (`cd sidecar && python3 -m unittest lore_extract.test_materials`)
- Eval gate tests: `python3 -m unittest scripts/test_eval_gate.py`

## Known findings / open issues

1. **Keyword+rerank abstention on worksheet queries**: two English suite
   positives return empty after the 0.05 floor; do not change the floor from
   the 40-question set — re-evaluate on the expanded corpus and more negatives.
2. **`layout_fragmented` noise**: 42 pages flagged on the German book; naive
   figure-proximity filtering cleared 34 including genuinely garbled pages
   102/108/223, so it was intentionally not enabled. Needs label attachment/
   text-quality gate before shipping.
3. **PyMuPDF pin drift**: `sidecar/requirements.txt`/`pyproject.toml` say 2.3;
   bundle lock files and installed app still report 2.2. Regenerate locks and
   release docs together before shipping 2.3.
4. **PaddleOCR runtime not benchmarked**: selection/fallback is wired and unit
   tested, but the local model bundle does not contain `paddleocr-vl-1.6-q8`.
5. **Granite-Docling V2 catalog**: not replaced; requires verified V2 repository
   and hash metadata.
6. **PDF chart-to-table enrichment** (`enrich_chart_extraction`) not wired.
7. **Figure workstream (§3)** not started: dHash recurring-icon suppression,
   vector/overlay page crops, structured media descriptions, approved figure
   descriptions in main search.
8. **Ranking experiments (§5.2–5.4)** not started: per-model thresholds, low-k
   RRF/DBSF/query-adaptive fusion, cross-material diversity decay. Per roadmap,
   gate these on a larger corpus (target 150–200 queries; currently 104).
9. **Composite page triage score / printed-page offset voter** (§6.1–6.2) not
   started.
10. **LLM contextual headers / reviewed media in ordinary search / OCR quote
    restoration** remain deferred from the prior audit.

## Where to pick up next

1. Expand `eval/` toward 150–200 queries: add visual/figure-dependent queries,
   hard near-miss negatives, multi-book competition, OCR-noise/STEM/RTL cases.
2. Investigate the two keyword+rerank abstention misses with the expanded
   negative set; only change the floor/threshold if it improves aggregate
   metrics and negatives.
3. Try a safe `layout_fragmented` refinement: attach figure-interior short labels
   to `figures.json` as `extracted_labels` and add a prose text-quality check
   before downgrading the health issue.
4. Start the figure/media workstream (§3) with dHash icon suppression and
   vector/overlay bbox crops; verify visually on real page previews.
5. Then consider embedding context (`material_type`/`kind`), per-model
   thresholds, and fusion experiments, gated on the larger corpus.

## Important files

- New modules: `crates/lore-core/src/reading_order.rs`,
  `crates/lore-core/src/textfix.rs`, `crates/lore-core/src/relations.rs`,
  `crates/lore-core/src/query_fields.rs`
- Eval harness/corpus: `scripts/eval_gate.py`, `scripts/test_eval_gate.py`,
  `eval/`
- Reports: `docs/QUALITY_AUDIT_2026-12-28.md`,
  `docs/WORK_SUMMARY_2026-12-29.md`,
  `docs/ROADMAP_VERIFICATION_2026-12-29.md`
- Sidecar: `sidecar/lore_extract/docling_worker.py`,
  `sidecar/lore_extract/test_materials.py`
- Core changes: `chunk.rs`, `health.rs`, `lookup.rs`, `ranking.rs`,
  `rerank.rs`, `corrections.rs`, `rescan.rs`, `db/search.rs`,
  `db/query_helpers.rs`, `db/media.rs`
- CLI/MCP: `crates/lore-cli/src/main.rs`, `mcp.rs`, `cli.rs`, `helpers.rs`
- UI: `crates/lore-app/src/i18n.rs`, `inspection_worker.rs`,
  `search_worker.rs`, `views/search.rs`
