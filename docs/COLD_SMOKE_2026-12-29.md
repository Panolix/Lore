# Priority A — Unseen-Publisher Cold Generalization Smoke Study

Date: 2026-12-29 · Baseline commit: `b9535b8` · Lore 1.3.1

This is the first run of the three-archetype cold smoke suite recommended in
the research roadmap. It uses only openly licensed documents, temporary vaults,
and the unmodified baseline (no retrieval thresholds or heuristics were tuned).

Machine-readable artifacts are in
[`docs/cold-smoke-2026-12-29/`](cold-smoke-2026-12-29/):

- `cold_smoke_report.json` — full aggregated report (suite, ingest telemetry,
  health, extraction metrics, retrieval metrics, limitations)
- `cold_smoke_failures.jsonl` — 81 tagged failure/defect records using the
  F1_EXT…F9_CIT taxonomy
- `cold_eval.json` — raw per-question results for all four retrieval modes

Frozen queries were added to `eval/`:

- `eval/cold-smoke-grammar.jsonl` (28 queries: 21 positive, 7 hard negative)
- `eval/cold-smoke-stem.jsonl` (27 queries: 20 positive, 7 hard negative)
- `eval/cold-smoke-scans.jsonl` (27 queries: 20 positive, 7 hard negative)

Total: **82 queries** (61 positive, 21 hard negative). Fixtures are rebuilt
reproducibly with `scripts/build_cold_smoke_fixtures.py`; extraction metrics are
computed by `scripts/cold_smoke_extraction_metrics.py`.

## Fixtures and environment

| Archetype | Book(s) | Pages | Source (license) |
|---|---|---:|---|
| Grammar | `cold-smoke-english-grammar-worksheets` | 14 | englischtipps.com worksheets: Das Passiv, Simple past/past progressive, Adjectives/adverbs (CC BY-SA 4.0) |
| STEM | `college-physics-sample` | 7 | OpenStax Physics pages 45/59/123/179/184/210/252 (CC BY 4.0) |
| STEM | `analysis-eins-sample` | 7 | Serlo Analysis Eins pages 96/140/159/163/183/191/286 (CC BY-SA 4.0) |
| Scans | `messy-scanned-worksheets` | 12 | Deterministic PIL degradation of pages 1–4 from each clean source: noise σ=7, vignette 0.18, blur 0.35, JPEG q80, rotations including one 90° page |

Environment: macOS arm64 (M1 Pro, 16 GB), Docling 2.159.1, PyMuPDF 2.2,
Tesseract deu+eng (Docling OCR), Qwen3-Embedding 4B (ctx 4096), Qwen3-Reranker
0.6B Q8. Fixture PDFs are not committed; see the build script for pinned URLs.

## Ingest telemetry

Measured on a fresh vault with `/usr/bin/time -l` and `lore add --no-embed`
(embedding is reported separately below):

| File | Pages | Wall s | s/page | lore max RSS |
|---|---:|---:|---:|---:|
| grammar_worksheets.pdf | 14 | 16.77 | 1.198 | 93 MB |
| openstax_physics_sample.pdf | 7 | 12.21 | 1.744 | 73 MB |
| serlo_analysis_sample.pdf | 7 | 6.11 | 0.873 | 150 MB |
| messy_scans.pdf | 12 | 15.21 | 1.268 | 98 MB |
| **Total / mean** | **40** | **50.30** | **1.258** | p50 1.233 · p95 1.744 |

- Embedding all 160 chunks took **54.0 s** (lore max RSS 130 MB; the
  llama-server child RSS is separate).
- `.lore/state.sqlite` size: **1.37 MB**.
- RSS is the `lore` CLI process from `/usr/bin/time -l`; the Docling sidecar
  runs separately and is not included in that number.

## Retrieval results

Four modes, all 82 cold queries (positive recall/MRR and hard-negative
rejection):

| Mode | Recall@5 | Recall@10 | MRR | Negatives rejected |
|---|---:|---:|---:|---:|
| keyword | 0.9836 | 1.0000 | 0.9699 | 4/21 (0.1905) |
| keyword + rerank | 1.0000 | 1.0000 | 0.9713 | 17/21 (0.8095) |
| hybrid | 1.0000 | 1.0000 | 0.9617 | 3/21 (0.1429) |
| hybrid + rerank | 1.0000 | 1.0000 | 0.9713 | 15/21 (0.7143) |

By archetype (`recall@5 / MRR / negatives rejected`):

| Archetype | keyword | keyword-rerank | hybrid | hybrid-rerank |
|---|---|---|---|---|
| Grammar (21 pos, 7 neg) | 0.9524 / 0.9365 / 0/7 | 1.0000 / 0.9405 / 5/7 | 1.0000 / 0.9127 / 0/7 | 1.0000 / 0.9405 / 3/7 |
| STEM (20 pos, 7 neg) | 1.0000 / 1.0000 / 2/7 | 1.0000 / 1.0000 / 7/7 | 1.0000 / 1.0000 / 1/7 | 1.0000 / 1.0000 / 7/7 |
| Scans (20 pos, 7 neg) | 1.0000 / 0.9750 / 2/7 | 1.0000 / 0.9750 / 5/7 | 1.0000 / 0.9750 / 2/7 | 1.0000 / 0.9750 / 5/7 |

### What the retrieval run exposed

1. **STEM extraction and retrieval were clean.** MRR 1.0000 and positive
   recall@5 1.0000 in every mode; all 7 hard negatives rejected by rerank.
2. **Hard negatives on grammar remain the main retrieval weakness.** With
   rerank:
   - `future perfect passive worksheet` leaks in both rerank modes
     (score 0.975 keyword-rerank and 0.975 hybrid-rerank; p1 near-miss passive
     table).
   - `gerund and infinitive verb patterns` leaks at 0.237 (solution p10).
   - `reported speech indirect questions exercises` leaks at 0.967 on
     hybrid-rerank (p3).
   - `irregular verbs table go went gone` leaks at 0.310 on hybrid-rerank
     (solution p10).
   Hybrid adds dense near-misses and leaks two more grammar negatives than
   keyword-rerank (3/7 vs 5/7 rejected).
3. **Scans also leak two hard negatives.** `future perfect passive worksheet`
   (0.930) and `vollständige Induktion Beweis` (0.0525, barely over the 0.05
   abstention floor) pass the reranker.
4. **Answer-key/heading competition hurts grammar MRR:**
   - `past progressive Bildung was were ing`: rank 6 keyword, rank 4 rerank —
     p6's 91-token table chunk is outranked by three p10 solution chunks whose
     heading is `Lösung: Bildung des past progressive`.
   - `Lösung foundation found beneath a car park 1989 Globe`: task page p4
     ranks above answer key p5.
5. **A truncated chunk caused a reranker false positive on scans.** The
   46-character chunk `34. A commemorative coin that sells for $40 is` on
   messy p6 (problem 34 cut at a chunk boundary, not cross-page bleed) scored
   **0.9971** for `The World's A Stage Shakespeare's Globe gap text`, pushing
   the relevant p4 chunks to rank 2. This is a segmentation + reranker
   interaction (`F2_SEG`/`F8_RRK`), not just an OCR issue.
6. **Cross-lingual querying is noisy without rerank.** English queries over
   German explanations (e.g. `past progressive two actions simultaneously
   while`) rank the gold p6 chunk 2nd in keyword and 3rd in hybrid, then 1st
   after rerank.

## Extraction results

CER/WER references: raw clean PDF text layer (includes running headers, so
clean boilerplate removal inflates numbers) and clean-Lore extraction for messy
pages (pipeline-relative OCR degradation). `bag` sorts characters before
Levenshtein to separate character errors from ordering.

Messy pages (`CER vs clean Lore`, `bag CER vs PDF`, `WER`, reading-order
LCS ratio vs PDF):

| Messy page | Source | CER vs clean Lore | CER bag vs PDF | WER vs PDF | Order ratio | Notes |
|---:|---|---:|---:|---:|---:|---|
| 1 | grammar:1 | 0.2633 | 0.0552 | 0.3460 | 0.7975 | passive table flattened; missing `“` |
| 2 | grammar:2 | 0.2892 | 0.1705 | 0.2494 | 0.8329 | OCR garbage line + duplicate chunks |
| 3 | grammar:3 | 0.0000 | 0.1194 | 0.1048 | 0.8952 | matches clean extraction |
| 4 | grammar:4 | 0.2412 | 0.2247 | 0.2446 | 0.8016 | missing `“` ×6 |
| 5 | physics:1 | 0.0949 | 0.0933 | 0.2316 | 0.9474 | figure caption not linked |
| 6 | physics:2 | **0.7390** | 0.1155 | **0.8581** | **0.3548** | **90° rotated page**; number sequence `31,26,29,30,33,36,27,34,37` |
| 7 | physics:3 | 0.0222 | 0.0645 | 0.0811 | 0.9243 | near-clean |
| 8 | physics:4 | 0.1598 | 0.1405 | 0.3140 | 0.9302 | OCR errors, but recovered values clean Docling dropped |
| 9 | serlo:1 | 0.2353 | 0.2678 | 0.3968 | 0.6032 | missing `Faktorregel/Summenregel/Quotientenregel`; missing `ä`,`“` |
| 10 | serlo:2 | 0.0558 | 0.0662 | 0.3090 | 0.7682 | usable |
| 11 | serlo:3 | **0.5182** | **0.5707** | **0.7403** | **0.2597** | 434 chars vs 991 PDF chars — formula loss |
| 12 | serlo:4 | **0.3203** | **0.4146** | **0.6141** | **0.3859** | 496 chars vs 852 PDF chars — formula loss |

Averages by language (grammar / physics / serlo):

| Metric | grammar | physics | serlo |
|---|---:|---:|---:|
| CER vs PDF | 0.2429 | 0.2874 | 0.3439 |
| CER bag vs PDF | 0.1425 | 0.1035 | 0.3298 |
| WER vs PDF | 0.2362 | 0.3712 | 0.5151 |
| CER vs clean Lore | 0.1984 | 0.2540 | 0.2824 |

Additional findings:

- **Born-digital formula text is already corrupted on Serlo.** Clean pages
  1, 3, 4, 5, 6, 7 have bag CER 0.124, 0.249, 0.253, 0.153, 0.189, 0.204 and
  WER 0.375–0.602. This is not an OCR-only problem; display and superscript
  math is linearised into garbled text (`limn 0 5`, `LiMn 5 = 5`). Formula
  probes show `F4_FRM` on both clean and messy Serlo pages.
- **Clean physics extraction drops inline numeric values.** On clean page 4
  the probe tokens `53.0 m` and `34.0 m` are absent (probe metric fails clean),
  while messy OCR page 8 recovers them. That is an `F1_EXT`/`F4_FRM` value-drop
  risk in the default Docling path.
- **Table structure is fragile.** Clean grammar p1 table markdown has a merged
  cell row (`going-to-future | him. | |`); messy p1 has no table block at all and
  flattens column pairs into two independent sentence lists (`F5_TBL`).
- **Chunk hygiene is poor on worksheets.** 24/65 grammar chunks are under 30
  tokens; 13/65 end without terminal punctuation; health reports 16 units end
  mid-sentence. Messy p6 (60 blocks) produced 11 chunks, including the 46-char
  truncated chunk that caused the reranker false positive.
- **Page audit passed:** no missing or duplicate pages (14/7/7/12). Figures:
  2/2/0/3 extracted; messy p5's bank-stack figure lost its caption link
  (`F6_FIG`), and grammar's Storyboard image has OCR junk labels (`yunr`).

## Health / rescue triage

`lore rescue --dry-run` candidates:

| Book | Candidate pages | Reason |
|---|---|---|
| `cold-smoke-english-grammar-worksheets` | 2, 8 | `layout_fragmented` |
| `messy-scanned-worksheets` | 2, 6 | `layout_fragmented` |

- Raising the bar to "messy page has CER vs clean Lore > 15%" gives eight
  truly degraded pages (1, 2, 4, 6, 8, 9, 11, 12). Dry-run catches only 2 and 6:
  **recall 0.25**. It misses the formula-loss pages 9/11/12 and OCR-heavy 1/4/8.
- The two clean grammar pages are born-digital and have coherent text; they
  enter as layout false positives. Counting them, candidate precision is
  **0.50** (2/4). No low-confidence OCR candidates were raised because Docling
  reported OCR text for every messy page.
- This confirms the roadmap's Priority D/E concern: current health heuristics
  are geometry-heavy and do not detect formula corruption or character-level
  OCR loss, while flagging clean worksheet layouts.

## Failure taxonomy totals (`cold_smoke_failures.jsonl`)

81 records:

| Code | Count | Main sources |
|---|---:|---|
| F8_RRK | 52 | 45 hard-negative leaks across modes + reranker/exact ranking issues |
| F2_SEG | 9 | tiny/truncated chunks, answer-key heading competition |
| F4_FRM | 9 | Serlo formula corruption (clean + messy) |
| F3_OCR | 4 | messy OCR/diacritic errors, 90° rotation |
| F9_CIT | 3 | exercise gaps, printed-page coverage |
| F5_TBL | 2 | table flattening/merged-cell issue |
| F1_EXT | 1 | physics p4 inline value drop |
| F6_FIG | 1 | messy p5 caption link lost |
| F7_RET | 0 | no gold passage absent from top pools |

## What to do next (evidence-ranked)

1. **Priority D — rescue hardening & orientation/crop pipeline.**
   - Add orientation/rotation handling for 90°/±3.5° scans (p6 is catastrophic:
     CER 0.739, order ratio 0.35, scrambled exercise numbers) before any model
     retry ladder.
   - Score rescue candidates using text-quality/coverage signals (character
     confidence, formula/char diffs) in addition to layout flags; current
     recall is 0.25 and clean worksheets are false positives.
   - Add a guard for truncated/tiny chunks (or skip reranking chunks below a
     minimum token/complete-sentence threshold) to stop 0.997 false positives
     like the 46-char coin fragment.
   - Two-stage cropped-region OCR remains valuable for formula-heavy pages
     9–12, where PaddleOCR/Docling lose 32–43% of characters.
2. **Priority C — STEM formula and value fidelity.**
   - Page-scoped formula enrichment is justified by Serlo's born-digital
     formula corruption (F4_FRM on six of seven clean pages) and messy formula
     loss.
   - Preserve inline numeric values and table cells in the default extraction
     path (physics p4 value drop; grammar p1 merged-cell table).
3. **Retrieval / reranker follow-up.**
   - Benchmark `Qwen3-Reranker 4B (High Precision)` and the 0.6B→4B top-30/10
     cascade on these cold grammar negatives; do not raise thresholds from the
     cold suite alone. `future perfect passive` is a semantic near-miss, not a
     threshold problem.
4. **Priority E — geometry self-calibration (proof of concept only after A).**
   - The clean-worksheet `layout_fragmented` false positives and poor rescue
     triage justify scale-invariant layout/health thresholds; acronym mining
     has no evidence in this run and stays deferred.
5. **Before C–E code changes:** reserve a sealed holdout (4–5 pages per
   archetype or an unseen OER book such as Schulbuch-O-Mat Biology) and freeze
   it. This run did not create a holdout yet.

## Limitations

- CDM/TRM/TEDS/FATA were not computed with the upstream reference tools.
  `order_ratio` is a word-LCS reading-order proxy; formula probes are
  token-presence checks. Manual review of the 12 degraded pages backs the
  qualitative conclusions.
- Degradation used deterministic PIL noise/rotation rather than Augraphy
  (not installed in the bundled runtime).
- CER vs raw PDF text includes header/footer differences; the clean-Lore
  reference column is the better pipeline-relative degradation signal.
- No product code changed in this study, so the shipped 194+18 core gate was
  not re-run.
- Fixture PDFs are rebuilt from public URLs and are not committed; page labels
  in `eval/cold-smoke-*.jsonl` match the builder's slices.

## Reproduction

```bash
# 1. Build fixtures (needs pymupdf, Pillow, numpy; use the bundled Python)
python3 scripts/build_cold_smoke_fixtures.py --out /tmp/lore-cold-fixtures

# 2. Ingest into a temporary vault with the titles used by the frozen queries
lore init /tmp/lore-cold-vault
for spec in \
  "grammar_worksheets.pdf|Cold Smoke English Grammar Worksheets|English|8|en|worksheet" \
  "openstax_physics_sample.pdf|College Physics Sample|Physics|11|en|book" \
  "serlo_analysis_sample.pdf|Analysis Eins Sample|Mathematics|12|de|book" \
  "messy_scans.pdf|Messy Scanned Worksheets|English|8|auto|worksheet"; do
  IFS='|' read -r file title subject grade lang type <<< "$spec"
  lore --vault /tmp/lore-cold-vault add "/tmp/lore-cold-fixtures/$file" \
    --title "$title" --subject "$subject" --grade "$grade" \
    --language "$lang" --type "$type" --no-embed
done
lore --vault /tmp/lore-cold-vault embed

# 3. Run all four retrieval modes
python3 scripts/eval_gate.py --vault /tmp/lore-cold-vault --lore ./target/debug/lore \
  --file eval/cold-smoke-grammar.jsonl \
  --file eval/cold-smoke-stem.jsonl \
  --file eval/cold-smoke-scans.jsonl \
  --modes keyword,keyword-rerank,hybrid,hybrid-rerank \
  --out /tmp/lore-cold-smoke/eval.json

# 4. Extraction metrics
python3 scripts/cold_smoke_extraction_metrics.py \
  --vault /tmp/lore-cold-vault --fixtures /tmp/lore-cold-fixtures \
  --out /tmp/lore-cold-smoke/extraction_metrics.json
```
