# Lore — complete work report for 29 December 2026

**Scope:** generalization, retrieval quality, OCR/rescue, page orientation,
STEM/formula handling, evaluation hardening, and memory budgets.

**Final commit for this workstream:** `0f7c895` (pushed to `origin/main`).
This covers 21 commits from `ed6caec` (00:54) through `0f7c895` (21:36).
A later same-day repository commit, `8c664b4` (v1.3.2 UI release), belongs to a
separate UI workstream and is not claimed as part of this report.

**Method and constraints**

- Every experiment ran on temporary vault copies. The real vault at
  `/Users/pano/ownCloud/Vaults/LoreVault` was never modified.
- All inference was local (Apple M1 Pro, 16 GB): Qwen3-Embedding 4B,
  Qwen3-Reranker 0.6B Q8 / opt-in 4B, PaddleOCR-VL 1.6, Qwen3-VL 8B fallback,
  CodeFormulaV2 on CPU. No paid APIs or external flagship agents were used.
- Retrieval quality was guarded by the 194-query core suite plus the 18-query
  extended multi-book suite. No pass was accepted with a Recall@5, MRR, or
  negative-accuracy regression without explicit evidence.
- Frozen eval sets were not tuned to flatter results. One validated corpus
  integrity correction was needed: five “hard negatives” in the German history
  set were actually answered by the book's timeline appendix and exercise text;
  they were replaced with genuinely absent same-domain topics after checking
  zero corpus matches (documented below).
- New-default promotions are gated on a sealed 20–24 page / 55–60 query
  holdout that has still not been built. Consequently every quality-sensitive
  new path in this report remains opt-in unless it is a guarded correctness fix.

---

## 0. Executive summary

| Area | What changed | Measured outcome | Status |
|---|---|---|---|
| Answer-key / solution ranking | Exp2: deterministic solution-key detection + intent-aware penalties; later removed stacked double penalty | Multi-book MRR **0.8333 → 0.9167**; Dev-Cold grammar MRR **0.9405 → 0.9762**; German/English/worksheet/notes core suites **0.0000 delta** | Shipped default |
| Evaluation infrastructure | 194-query core + 18-query extended suite, 82-query cold smoke suite, paired bootstrap CI gate, process-tree RSS harness | Reproducible gates, 10,000-resample CIs, peak RSS measurement | Shipped (scripts/eval) |
| Orientation | 90°/180°/270° scan preflight + rotated-page two-column reorder | 90° page ordered CER **0.6835 → 0.5277**; reading-order ratio **0.355 → 0.636** | Shipped default |
| Small-angle deskew | Projection-variance deskew for tilted scans | Bag CER **0.216 → 0.255** (18% worse), p12 prose loss | **Opt-in only** (`LORE_ENABLE_DESKEW=1`) |
| Vision rescue hardening | Streaming loop abort, 3-attempt retry ladder in 90 s page budget, deterministic sampling, coverage gate, markdown cleanup, de-hyphenation, header dedupe, daemon shutdown before VLM | Page rescue typically **7–15 s**; incomplete Paddle outputs rejected and retried with Qwen; duplicate headers **0** in persisted Exp4b output | Shipped default rescue behavior |
| Formula-loss triage (Exp4a) | Tightened two-sided preflight signals + `--formula-loss` opt-in candidate set | German 260-page FP **0/260**, clean grammar **0/14**, messy STEM p9–12 **4/4 flagged** | Opt-in (`--formula-loss`) |
| STEM full-page rescue (Exp4b) | Full-page PaddleOCR-VL rescue with persisted header dedupe, `<|end_of_sentence|>` stop token, Qwen fallback | Born-digital numeric retention **0.686 → 0.976**; scanned **0.448 → 1.000**; Physics p4 probes **4/10 → 10/10**; aggregate order **0.561 → 0.599** | **Go as opt-in**; default unchanged |
| Cropped-region patching (Exp4b) | Two-tier formula bbox crops + inline-vector paragraph crops | Numeric retention only **0.771** born-digital / **0.747** scanned vs **0.976 / 1.000** full-page | **No-Go**, stop condition triggered; no product code added |
| CodeFormulaV2 enrichment | Opt-in formula enrichment with compact LaTeX formatting and noise-filter retention | Recovers all 6 display formulas/values, but **118.9 s/page** warm on M1 CPU; misses inline prose | **Opt-in only** (`LORE_DOCLING_FORMULA_ENRICHMENT=1`) |
| Memory right-sizing | Embedding context 32768 → 4096; reranker prompt cache RAM 0 | ~**3.94 GiB FP16 KV** saved; zero eval delta | Shipped default |
| Memory budgets | Process-tree `mem_bench.py` around add / embed / rescue / search | Add **2.94 GB**, embed **3.15 GB**, rescue **1.46–8.62 GB** (≤9.5 GB), search **1.69 GB** default / **4.71 GB** hybrid (≤5.5 GB) | **All PASS** |
| 4B reranker | Verified `Voodisss/Qwen3-Reranker-4B-GGUF-llama_cpp` Q4_K_M profile | English 61 MRR **0.9787 → 0.9894**, negatives unchanged, several times slower | **Opt-in only**; 0.6B default |

**Bottom line**

- **Real quality gains:** solution/answer-key ranking; 90° scan recovery; opt-in
  full-page STEM formula rescue; rescue robustness and triage precision; memory
  headroom; evaluation trustworthiness.
- **Protected defaults:** default extraction and retrieval paths did not
  regress; failed or incomplete ideas (deskew default, cropped patching,
  CodeFormula default, bad 4B quant, structural reranker headers, fusion tuning)
  were rejected or kept opt-in.
- **Not yet improved by default:** formula-heavy pages still need opt-in
  `lore rescue --formula-loss`; rescue triage recall is still below its 0.75
  target; the sealed holdout required for any new default promotion is still
  pending.

---

## 1. Commit timeline (29 December 2026)

| Time | Commit | Change |
|---|---|---|
| 00:54 | `ed6caec` | Morning foundation: extraction, worksheet workflows, reading order, eval corpus, material roles/classification, answer-key linking, fielded search, fused-word repair, PPTX notes |
| 12:56 | `e3c9356` | Eval coverage, rescue QC, figure label metadata, DOCX OOXML fallback, `quality_flags`, answer-key label validation |
| 13:42 | `5dfb066` | Structured figure/media hits, multi-book diversity decay, layout-health fixes, extended multi-book eval |
| 13:45 | `94c0aae` | Documentation of 29 Dec changes, experiments, rejected trials |
| 15:58 | `20676fe` | Priority 1 fixes: desktop rerank floor parity, `media_fts` orthography/stemming, bilingual OCR `deu+eng` default, reranker batch/ubatch + startup canary, UTF-8 guards |
| 17:04 | `822f346` | B1 memory right-sizing: embedding ctx 4096, reranker `cache_ram: 0` |
| 17:31 | `b9535b8` | Rescue truncation/loop rejection + verified opt-in 4B reranker profile |
| 18:04 | `fbfd6eb` | Priority A cold-smoke suite (82 queries) + baseline report + fixtures scripts |
| 18:21 | `3ed7891` | Priority D streaming rescue loop-abort + retry ladder |
| 18:21 | `13408e6` | Documentation of streaming rescue findings |
| 19:01 | `1f7597d` | Truncated-fragment rerank guard + conservative rescue de-hyphenation |
| 19:07 | `a1bbf27` | Orientation preflight for sideways scans + rotated-page column reorder |
| 19:09 | `0058505` | Orientation preflight diagnostics and guards |
| 19:23 | `e5fdccc` | Opt-in CodeFormulaV2 hardening: compact formula text + noise-filter preservation |
| 19:31 | `c7be8e7` | Documentation of PaddleOCR-VL vs CodeFormulaV2 comparison |
| 20:07 | `4f4da64` | Exp1: paired bootstrap CI in `eval_gate.py` + process-tree `mem_bench.py` |
| 20:26 | `997dffd` | Exp3: rescue triage overhaul + small-angle deskew |
| 20:29 | `1666c6b` | Exp2: answer-key / solution ranking priors separation |
| 20:37 | `fe1db77` | Exp4a: formula-loss triage hardening + opt-in formula rescue pipeline |
| 21:16 | `96dd385` | External-review surgical fixes, Exp3 verification, deskew moved to opt-in |
| 21:36 | `0f7c895` | Exp4b: EOS stop token, rescue cleanup, Docling-daemon shutdown, 3-way A/B results |

Detailed chronological notes also live in
[`FINDINGS_AND_EXPERIMENTS.md`](FINDINGS_AND_EXPERIMENTS.md); the cold-smoke
baseline is in [`COLD_SMOKE_2026-12-29.md`](COLD_SMOKE_2026-12-29.md).

---

## 2. Improvements in detail

### 2.1 Retrieval and ranking

#### What was already in place at the start of the day

The early commits (`ed6caec` → `5dfb066`) established the retrieval foundation:

- Material roles and search gating: `front_matter` / `contents` hidden from
  ordinary search unless requested; explicit field filters such as `kind:`,
  `role:`, `page:`/`seite:`.
- Teaching-material classification and chunking for worksheets, workbooks,
  answer keys, handouts, and slides; exercise labels such as `p1.1`–`p1.9`.
- Cross-file answer-key linking via `relations.rs` metadata pairing (no
  embeddings or content inference).
- Natural-language keyword OR fallback, title inflection/compound handling,
  acronym expansion (`DDR`, `USA`, `NATO`, `FDJ`, `RGW`, …) with alias expansion
  only when strict matches are insufficient.
- Reranker abstention floor `MIN_RERANK_SCORE = 0.05`; reranker document window
  raised **2000 → 4000 chars**, fixing two worksheet misses past the old cutoff
  (worksheet pair 1.0/1.0 in all modes; German keyword-rerank
  0.9640→0.9730, hybrid-rerank 0.9820→0.9865; English 0.9362→0.9787).
- Multi-book diversity decay `1.0 / 0.92 / 0.85 / 0.80` after rerank with a new
  18-query unscoped multi-book suite; rerank MRR **0.8194 → 0.8333**.
- Structured figure/media branch: `extracted_labels`, raw caption,
  `match_source` (`figure_label` / `figure_caption` / `media_description`);
  “Königsberg” returns the page-10 map figure with separated labels.
- Query-adaptive Qwen3 embedding prefixes implemented with zero reindex; final
  wording kept as neutral configurable support (no MRR lift yet).

#### Exp2 — answer-key / solution ranking separation (`1666c6b`)

**Problem:** answer-key / solution chunks competed with task/exercise chunks for
ordinary (non-solution) queries, especially in grammar materials; some
solution hits also suffered a stacked double penalty. An external review later
ruled Exp2 a **PASS** and explicitly advised keeping it rather than reverting.

**Changes:**

- Deterministic solution-key detection in `ranking.rs` / `rerank.rs` and
  `QueryIntent` propagation through keyword, hybrid, rerank, CLI, MCP, and app
  search.
- Non-solution queries: soft `0.85` keyword/hybrid multiplier and `-0.05`
  rerank penalty for `kind=solution` / `role=solutions` hits, clamped so
  surviving non-solution hits are not dropped below the rerank floor when
  alternatives exist.
- `QueryIntent::Solution` queries waive the reference/solution penalty and get
  a `+0.05` positive tie-break.
- External-review fix (`96dd385`): removed the stacked
  `REFERENCE_PENALTY` + solution penalty for `SectionRole::Solutions`; unit
  test added.

**Gate results (temporary vault copies):**

| Suite | Baseline | With Exp2 | Verdict |
|---|---|---|---|
| German core (107 pos / 13 neg aggregate) | keyword-rerank `1.0000 / 0.9603 / 1.0000`; hybrid-rerank `1.0000 / 0.9650 / 1.0000` | identical | PASS, zero delta |
| English core (47 pos / 14 neg) | both modes `1.0000 / 0.9787 / 0.8571` | identical | PASS, zero delta |
| Multi-book (18 unscoped) | MRR `0.8333` | MRR **`0.9167`** | ΔMRR **+0.0833**, 95% CI `[+0.0000, +0.1667]`, Recall@5 1.0 both modes; PASS |
| Worksheet (7 pos / 2 neg) | `1.0000 / 1.0000 / 1.0000` | identical | PASS (incl. `worksheet-passive-voice-3`) |
| Speaker notes (3 pos / 1 neg) | `1.0000 / 1.0000 / 1.0000` | identical | PASS |
| Dev-Cold grammar | MRR `0.9405` | MRR **`0.9762`** | ΔMRR **+0.0357** both modes (target ≥ +0.015); PASS |
| Dev-Cold aggregate (61 pos / 21 neg) | keyword MRR `0.9795`; hybrid MRR `0.9795` | keyword MRR **`0.9918`**; hybrid MRR `0.9787` | Recall@5 1.0; negatives unchanged (17/21, 15/21) |

One accepted Dev-Cold tradeoff: the hybrid scans query
`Grenzwertsätze Konvergenz der Folgen Beweis` moved page 9 solution from rank 1
to rank 5; the core and worksheet gates were unaffected.

#### Final retrieval verification (after Exp2 + external-review fixes)

`eval_gate.py --compare` against the Exp2 baseline reported **EXIT 0** for all
suites in both keyword-rerank and hybrid-rerank modes:

- German core (107 pos / 13 neg): zero delta, `1.0000 / 0.9603 / 1.0000`
  (keyword-rerank) and `1.0000 / 0.9650 / 1.0000` (hybrid-rerank).
- English core (47 pos / 14 neg): zero delta, `1.0000 / 0.9787 / 0.8571` both.
- Worksheet (7 pos / 2 neg) and notes (3 pos / 1 neg): zero delta, all 1.0.
- Multi-book (18): Recall@5 `1.0000`, MRR `0.9167`; ΔMRR `+0.0833`, 95% CI
  `[+0.0000, +0.1667]`.

**Remaining ranking weakness:** grammar hard negatives still leak after rerank
(`future perfect passive worksheet` ~0.975, `gerund and infinitive` ~0.237,
`reported speech` ~0.967, `irregular verbs` ~0.310 depending on mode); English
hard-negative rejection stays 8/10 (misses: `past perfect continuous passive
worksheet`, `passive voice past perfect exercises`). Thresholds cannot solve
this (see §4); it needs a stronger reranker/cascade or query-aware evidence.

---

### 2.2 Evaluation infrastructure and corpus integrity

#### Baselines and suites

- **194-query core suite:** German 40, German history extra 80 (70 pos + 10
  hard negatives), English 61 (47 pos + 14 negatives, 10 hard), worksheet 9,
  speaker notes 4.
- **Extended suite:** 18 unscoped multi-book competition queries, kept separate
  from the 194 core.
- **Cold-smoke suite (Priority A):** 82 queries (61 positive, 21 hard negative)
  across three archetypes:
  - grammar (`cold-smoke-grammar.jsonl`, 28 queries: 21 pos / 7 neg),
  - STEM (`cold-smoke-stem.jsonl`, 27: 20 / 7),
  - scans (`cold-smoke-scans.jsonl`, 27: 20 / 7).
  Fixtures are rebuilt reproducibly by `scripts/build_cold_smoke_fixtures.py`
  (CC-licensed grammar worksheets, OpenStax Physics pages, Serlo Analysis pages,
  deterministic PIL-degraded scans with one 90° page). Extraction metrics are
  computed by `scripts/cold_smoke_extraction_metrics.py`.

**Cold-smoke baseline (82 queries, 61 pos / 21 neg):**

| Mode | Recall@5 | MRR | Hard negatives rejected |
|---|---:|---:|---:|
| keyword | 0.9836 | 0.9699 | 4/21 |
| keyword + rerank | 1.0000 | 0.9713 | 17/21 |
| hybrid | 1.0000 | 0.9617 | 3/21 |
| hybrid + rerank | 1.0000 | 0.9713 | 15/21 |

- STEM: perfect positives in every mode, 7/7 negatives rejected by rerank;
  formula/OCR quality is the STEM issue, not retrieval.
- Grammar: reranker reaches recall 1.0 but leaks semantics near-misses; answer
  key chunks outrank task pages on some queries.
- Scans: 1.0 recall/MRR 0.975; leaks `future perfect passive` and
  `vollständige Induktion`; a 46-char truncated chunk scored 0.9971 for an
  unrelated Globe query (fixed later by the fragment guard).

**Cold-smoke ingest/extraction telemetry (40 pages, fresh vault):**

- Ingest: 50.3 s total (1.258 s/page mean, 1.233 p50, 1.744 p95);
  `state.sqlite` 1.37 MB; embedding 160 chunks 54.0 s.
- Messy pages vs clean PDF: CER grammar 0.243, physics 0.287, serlo 0.344.
- 90°-rotated messy p6: ordered CER 0.6835, WER 0.8581, reading-order ratio
  0.355, scrambled exercise sequence `31,26,29,30,33,36,27,34,37`.
- Born-digital Serlo formula text is already corrupted: clean pages 1,3,4,5,6,7
  have bag CER 0.124–0.253, WER 0.375–0.602; formula loss is not OCR-only.
- Clean Physics p4 drops inline numeric values (`53.0 m`, `34.0 m`) that messy
  OCR recovers.
- Chunk hygiene: 24/65 grammar chunks <30 tokens; 13/65 end without terminal
  punctuation; health reports 16 mid-sentence units; messy p6 produced 11 chunks.
- Rescue dry-run triage at baseline: candidates only clean grammar p2/p8 and
  messy p2/p6 → recall 0.25 on the 8 truly degraded messy pages, precision
  ~0.50 (later triage work improved precision, not yet target recall).
- Failure taxonomy: 81 records in four modes collapse to **28 unique
  `(query, book)` failures**; the 52 `F8_RRK` records collapse to 22 unique
  pairs. Counts: F8_RRK 52, F2_SEG 9, F4_FRM 9, F3_OCR 4, F9_CIT 3, F5_TBL 2,
  F1_EXT 1, F6_FIG 1, F7_RET 0.

#### Evaluation hardening (Exp1, `4f4da64`)

- `scripts/eval_gate.py` gained `--compare <baseline-report.json>` with
  10,000-resample paired bootstrap 95% CIs for ΔMRR, ΔRecall@5, ΔNegAcc, plus
  `--max-recall-drop` (0.0), `--max-negative-accuracy-drop` (0.0),
  `--max-mrr-ci-drop` (0.005), `--bootstrap-samples`, `--bootstrap-seed`.
- `scripts/mem_bench.py` samples observed process-tree RSS via `ps` and reports
  peak RSS, duration, return code, status, and peak processes; budgets used
  were **9.5 GB ingest+embed/rescue** and **5.5 GB search**.
- Tests: `scripts/test_eval_gate.py`, `scripts/test_mem_bench.py` pass
  (identical reports, paired deltas, CI gate failures, CLI exit behavior, real
  short child-process sampling).

#### Corpus integrity correction

Five German history “hard negatives” were actually covered by the book:
`Der Erste Weltkrieg`, `Weimarer Republik`, `Französische Revolution/Napoleon`,
`Luther`, `Dreißigjähriger Krieg` (timeline appendix pp. 228–233 and a page-184
exercise paragraph). Returning them was correct behavior. They were replaced
with genuinely absent topics (`Peloponnesischer Krieg`, `Krimkrieg`,
`Pariser Kommune`, `Johannes Calvin`, `Boxeraufstand`); German extra hard
negatives now reject **10/10 after rerank** (2/10 keyword/hybrid). This is the
only gold-set edit and it was validated against zero corpus matches.

---

### 2.3 Extraction, document structure, and health

Early-day improvements carried into the final state:

- **Material typing/roles:** answer keys, worksheets, workbooks, handouts,
  slides; exercise labels (`p1.1`–`p1.9`) linked across paired files via
  `relations.rs`; `related_materials` / `related_answer_key` surfaced in
  `get_outline`, search, and `get_exercise`.
- **Reading-order detector + strict gated XY-cut repair:** only pages passing
  the strict column-interleave detector are reordered (German book pages 40,
  56, 80, 151, 171); clean pages untouched. Gated repair produced visible
  improvements and byte-identical Rust/Python output on the real book
  (1250→1247 chunks); all four German eval modes unchanged.
- **Fused function-word repair (`textfix.rs`):** splits extraction gluing such
  as `DerKoreakrieg` → `Der Koreakrieg`, `DieFDJ` → `Die FDJ`,
  `OderNeiße` → `Oder-Neiße` with URL/compound/camel-case guards; only 6 chunk
  IDs changed on the German book, total chunks stayed 1,247.
- **Correction/textfix ordering fix:** normalization now runs after
  corrections/rescues; correction hashes match raw or normalized text.
- **PPTX speaker notes:** standard-library OOXML parsing, notes mapped to
  slides, appended as searchable blocks (`speaker-notes:slide-N`, provenance
  `speaker_notes: true`), verified on an injected 19-slide deck.
- **DOCX OOXML fallback:** text boxes (`w:txbxContent`), SmartArt
  (`word/diagrams/data*.xml`), and chart series/category/value tables
  (`word/charts/chart*.xml`) recovered with anchor-page mapping and duplicate
  suppression.
- **Partial-import diagnostics:** `get_outline.position_range`; invalid page
  requests name the valid source range (e.g. `12–23` for a 12-page excerpt from
  PDF pp. 12–23); `lore rescue --dry-run` lists candidates and reasons without
  loading a model.
- **Layout health de-noising:** figure-proximity filters, zero-height map label
  handling, area-mismatch overlap handling, proportional glued-token allowance;
  after visual review of contact sheets, `layout_fragmented` dropped **42 → 10
  pages** (15, 46, 236–243), rescue candidates **48 → 16**; clean chart spreads
  102/149/177/197 cleared. English/worksheet/slides candidates remain zero.
- **Figure/media provenance:** 188 short labels on the German book stored in
  `figures.json` provenance and indexed in `media_fts`; raw caption and
  `extracted_labels` kept separate; UI highlight snippet shows map-label hits.
- **DOCX/PPTX/answer-key validation:** `answer_key_label_mismatch` low-severity
  health issue; verified on a modified copy (`p1.9` reported).
- **`quality_flags`:** `get_page`/`get_unit` expose `vision_rescue`,
  `unreviewed_ai_transcription`, `ai_transcription`, `needs_ocr`, `sparse_text`,
  `ocr_low_confidence`, `layout_fragmented`, `reading_order_repaired`.

Later correctness fixes from the external review (`96dd385`):

- Tesseract fallback pages now count as OCR; formula-only pages keep formula
  stats in `page_labels`.
- `crates/lore-core/src/chunk.rs`: UTF-8 **character** count guard
  (`probe.chars().count()`) and duplicate fill-blank check removed.
- `label_signature` extended with `has_text_layer`, `ocr_confidence_mean`,
  `ocr_confidence_p10`, `ocr_low_conf_char_ratio`, and `formula_loss`, so
  rescue decisions invalidate correctly when page context changes.

**Known limits:** table structure remains fragile (clean grammar p1 merged-cell
row, messy p1 loses table structure); messy p5 loses its figure-caption link;
tilted ±3.5° scans and difficult non-rotated multi-column layouts remain open.

---

### 2.4 OCR, page orientation, and vision rescue

#### Bilingual OCR default (`20676fe`)

`deu+eng` is the unconditional default for `auto`/unset OCR language unless
explicitly overridden. Tested against the 194+18 gate and standalone/router
llama-server checks.

#### Orientation preflight (`a1bbf27`, `0058505`)

- New `sidecar/lore_extract/orientation.py`: Tesseract OSD on 200 dpi grayscale
  renders for low-text image pages (<40 native chars); accepts only
  90/180/270 rotations with confidence ≥3.0; disable with
  `LORE_DISABLE_ORIENTATION_PREFLIGHT=1`.
- Runs before both Docling and PyMuPDF extractors; one temporary rotated PDF is
  shared by Docling and page/figure renderers; original source metadata is
  unchanged.
- `reorder_two_column_blocks`: on rotated pages only, clean non-overlapping
  column clusters are ordered left column top-down then right column;
  ambiguous/spanning blocks keep Docling order.
- Real `messy_scans.pdf`: only page 6 detected (`Rotate: 90`, confidence 5.78);
  all 12 pages preflight in ~6.8 s; real `lore add` produced 12 pages, 15,069
  chars, 47 chunks, 3 figures, 47 vectors in 15.1 s.

**Page 6 vs clean PDF:**

| Variant | Blocks | Chars | Ordered CER | Order ratio (LCS) |
|---|---:|---:|---:|---:|
| baseline Docling scan | 60 | 2,218 | 0.6835 | 0.3548 |
| orientation only | 30 | 2,392 | 0.5887 | 0.5854 |
| orientation + two-column reorder | 30 | 2,392 | **0.5277** | **0.6364** |

Bag-of-chars CER after reorder is **0.0808**; the coin exercise became an
80-token chunk instead of an 11-token fragment. Cold-smoke scan retrieval after
re-ingest matched the post-fragment baseline exactly (20 pos / 7 neg: keyword
1.0/0.975/2/7; keyword-rerank 1.0/1.0/5/7; hybrid 1.0/0.975/2/7; hybrid-rerank
1.0/1.0/5/7).

#### Small-angle deskew (Exp3, `997dffd`, demoted in `96dd385`)

Projection-profile variance deskew for 1.5°–12° tilted scans, 150 dpi coarse-to-
fine search, minimum peak/upright variance ratio 1.25, skipped on rotated or
born-digital pages. It was implemented and measured, then failed its default
quality gates (see §4); it is **opt-in** via `LORE_ENABLE_DESKEW=1`.

#### Rescue hardening through the day

- **Priority D streaming rescue (`3ed7891`):** `ImageSampling` (temperature,
  top_p, repeat penalty, DRY fields, timeout); streaming SSE
  `describe_image_streaming`; online abort on repeated 12–120-char tails (≥4×),
  5+ repeated non-separator lines, or LZ77 compression ratio <0.18 on the
  trailing 400 chars once >600 chars; immediate rejection of
  `finish_reason == "length"`. Three-attempt per-page retry ladder inside a
  cumulative 90 s budget: attempt 1 deterministic (`temperature=0`, max 3072);
  attempt 2 `temperature=0.15`, `top_p=0.90`, hardened DRY; attempt 3 two
  overlapping horizontal page halves (0–55% / 45–100%) at `temperature=0.25`,
  `top_p=0.95`, max 1024 tokens each; glare-crop time counts toward the page
  budget. Failed pages are skipped, not book-fatal. Chatter-prefix rejection
  (“Here is”, “The image”, “Auf dieser Seite”, …) and >2% CJK/Cyrillic script
  drift guard for `de`/`en` books.
  Real checks: grammar page 3 rescued in 8.8 s; rotated messy page 6 rescued in
  14.6 s (3,199 chars vs 2,218 old OCR), CER 0.6835→0.5518 and WER
  0.8581→0.6674 (better content, but reading order still needed orientation
  preflight).
- **Coverage gate and rescue acceptance:** `should_accept_page_rescue`
  validates layout/reading-order/sparse pages with token coverage ≥0.85 and
  distinct-kind coverage ≥0.80; tiny baselines accept readable growth;
  markdown markup is ignored in scoring and cleaned before storage
  (`clean_rescue_markdown`), preserving headings/tables. CLI retries a
  gate-rejected page once with the configured helper vision model when it
  differs (PaddleOCR-VL 1.6 fast first pass, Qwen3-VL 8B fallback). On real
  pages 15/40/202: Paddle fast but incomplete on 15/40 → rejected → Qwen
  fallback accepted; page 202 Paddle accepted in ~7 s.
- **Truncated-fragment rerank guard (`1f7597d`):** `rerank::document` drops
  chapter/section context for tiny numbered fragments (≤90 chars, starts `N.`/
  `N)`, ends with a function word) while keeping book title/kind/exercise
  label. The 46-char coin fragment no longer scores 0.997 for an unrelated
  query; cold-smoke rerank MRR **0.9713 → 0.9795** (scans MRR 0.975 → 1.0),
  negatives unchanged (17/21, 15/21).
- **Conservative de-hyphenation (`1f7597d`):** soft hyphens removed; hyphenated
  line wraps joined only when the joined word is in the book's clean vocabulary
  (or stem absent, lowercase right part, non-common prefix); uppercase/numeric/
  coordination/known mid-line compounds keep the hyphen. Applied before the
  rescue quality gate using vocabulary from existing clean OCR blocks.
- **External-review rescue fixes (`96dd385`):** page context read from
  `meta.json` (`docling_empty_formula_items`, baseline OCR flag); degraded-OCR
  baselines use readability/improvement gates plus hallucination/loop caps;
  running-header/footer dedupe applied before persistence and unit-tested;
  formula-only acceptance requires at least one new numeric token; acceptance
  signature expanded as noted in §2.3.
- **Exp4b rescue hardening (`0f7c895`):** image chat payload sends
  `"stop": ["<|end_of_sentence|>"]`; `clean_rescue` strips stray literal
  markers; `Sidecar::shutdown_docling_daemon()` shuts down the warm Docling
  daemon before CLI or app page rescue starts a VLM server (measured daemon RSS
  was 2.4–2.9 GB; after wiring, daemon was gone during rescue).
- **Triage results:** fresh cold vault deskew-off default mode: 1 candidate
  (messy p2); `--formula-loss`: messy 8 (p2,5,7,8,9,10,11,12), Serlo 7,
  Physics 6, clean grammar 0/14. Legacy 8 degraded-messy recall: **1/8 default,
  5/8 formula-loss** — precision fixed, recall gate ≥0.75 not met. German
  260-page dry-run: 16 candidates retaining garbled pages 15, 236–243; clean
  grammar FP 0/14.

---

### 2.5 STEM and formula handling

#### Step 1 — CodeFormulaV2 experiment and opt-in hardening (`e5fdccc`)

- Clean OpenStax Physics page 4 has 6 display formula items that default
  extraction leaves empty.
- CodeFormulaV2 cold conversion **133.2 s** (including first model download);
  warm conversion **118.9 s** on Apple M1 CPU.
- It recovered all display formulas and key values (`53.0 m`, `34.0 m`,
  `49.8 m`, `15.4 m`, `18.1 m`, `30.3 m`, `65.2 m`, `48.4 m`) and trig
  equations, but raw output was token-spaced (`( 5 3 . 0 \ m )`) and inline
  prose formulas were still missing.
- Hardening: tightened crop preset (`expansion_factor=0.08`,
  `stop_on_repetition=True`), `format_formula_text` compacts token-spaced LaTeX
  into searchable math text, `text_of` applies it to formula items, and the
  photo-noise symbol-soup filter now preserves formula blocks with
  sub/superscript, degree, or math symbols (previously lost 3 of 6 formulas).
- Result: **opt-in only** via `LORE_DOCLING_FORMULA_ENRICHMENT=1`; ~2 min/page
  CPU is too expensive for default.

#### Step 2 — PaddleOCR-VL rescue vs CodeFormula (experiment, `c7be8e7`)

- Rescue on clean Physics page 4 (`lore rescue --book college-physics-sample
  --page 4 --force`, PaddleOCR-VL 1.6, 3-attempt ladder): **12.7 s**, 1,945
  chars vs 926 default clean blocks; recovered **all 10** checked key values
  (`53.0, 34.0, 49.8, 15.4, 18.1, 30.3, 65.2, 48.4, 20.0, 63.0`) and inline
  prose equations; default Docling contained none of the 8 display values.
- Caveat at the time: duplicated running header and loose figure labels (fixed
  by later header dedupe/cleanup).
- Implication: ~9× faster than CPU CodeFormulaV2 and recovers inline formulas
  too → build formula-loss triage and an opt-in page-scoped rescue path.

#### Step 3 — Formula-loss triage (Exp4a, `fe1db77`)

- New `sidecar/lore_extract/formula_preflight.py`:
  - vector-outline clusters exclude figure/raster boxes, require font-relative
    glyph heights `0.35×–2.2×` median, width/stroke limits, ≥4 baseline-aligned
    glyphs, thin strokes;
  - bare `lexical_coverage < 0.85` no longer triggers; loss requires
    empty/short Docling formula items, numeric retention `<0.75`, or
    math-symbol retention `<0.60` outside figures;
  - non-math punctuation `–`, `—`, `§`, standalone `°` excluded (degree marks
    only count attached to a digit);
  - scanned-STEM OCR branch: empty/short formula items or ≥2 equation cues with
    low OCR confidence / garbled-symbol ratio.
- `docling_worker.py` records `docling_formula_items`,
  `docling_empty_formula_items`, `docling_short_formula_items`;
  `main.py` passes OCR confidence, figure bboxes, OCR flag into preflight and
  writes `formula_loss` into `meta.json`.
- `health.rs` reports `formula_loss`; `rescue_candidate_report_with_options(…,
  include_formula_loss)` and CLI `lore rescue --formula-loss` added while
  default candidates stay unchanged.
- `should_accept_page_rescue` formula branch: strips running header/footer
  duplicates, requires ≥3 distinct new numeric/math tokens and ≥90% baseline
  multi-digit number preservation, caps rescued length at ≤2.5× baseline
  (unless baseline <200 chars or ≥3 empty formulas), rejects >15% repeated
  lines or repeated 6-grams, accepts clean shorter rescues.
- **FP audit:** German 260-page history **0/260 (0.0%)**; clean grammar
  **0/14**; Physics page 4 flagged; messy STEM p9–12 **4/4 flagged**.
- **Post-review tightening (`96dd385`):** `_EQUATION_CUE_RE` only matches
  math-context cues (no bare `sin`/`log` words or `word = meaning`); short
  formula items require a confidence signal; conservative inline vector-only
  loss check. FP audit remained **0/260**, **0/14**, with **4/4** messy STEM
  still flagged.

#### Step 4 — Exp4b: 3-way full-page vs cropped-region A/B (`0f7c895`)

**Setup (11 target pages, temp vault copies):**

- OpenStax Physics p4 (born-digital), Serlo clean p1/3/4/5/6/7 (born-digital),
  messy scanned STEM p9–12 (scanned Serlo-derived).
- Paths: **default Docling** (fresh temp vault `vault_cold_nodeskew`),
  **full-page PaddleOCR-VL rescue** (normal physics p4 run; Serlo and messy
  forced on temp vault to persist all target pages), **two-tier cropped-region
  patch** (45 empty/short formula bbox crops with `Formula Recognition:` +
  `format_formula_text`; 2 inline-vector paragraph crops with `OCR:`; harness
  kept outside repo).
- Metrics: Physics p4 uses 10 curated numeric/unit probes; other pages use
  numeric-token retention vs clean PDF text layers; reading order is word-LCS
  ratio; duplicate running headers are repeated edge (first/last two) lines.

| Page | Numeric baseline | Numeric full | Numeric cropped | Order baseline | Order full | Order cropped |
|---|---:|---:|---:|---:|---:|---:|
| physics-p4 | 0.400 | 1.000 | 1.000 | 0.936 | 0.919 | 0.930 |
| serlo-p1 | 0.875 | 1.000 | 0.875 | 0.644 | 0.746 | 0.702 |
| serlo-p3 | 0.857 | 1.000 | 0.857 | 0.524 | 0.550 | 0.550 |
| serlo-p4 | 0.667 | 1.000 | 0.667 | 0.533 | 0.500 | 0.554 |
| serlo-p5 | 0.333 | 1.000 | 0.333 | 0.518 | 0.471 | 0.518 |
| serlo-p6 | 0.833 | 1.000 | 0.833 | 0.481 | 0.523 | 0.551 |
| serlo-p7 | 0.833 | 0.833 | 0.833 | 0.519 | 0.491 | 0.525 |
| messy-p9 | 0.125 | 1.000 | 0.750 | 0.603 | 0.746 | 0.718 |
| messy-p10 | 0.857 | 1.000 | 0.857 | 0.768 | 0.687 | 0.777 |
| messy-p11 | 0.143 | 1.000 | 0.714 | 0.260 | 0.476 | 0.446 |
| messy-p12 | 0.667 | 1.000 | 0.667 | 0.386 | 0.484 | 0.505 |

**Aggregate results:**

| Path | Mean numeric retention | Born-digital mean | Scanned mean | Bag CER | Order ratio | Dup-header pages |
|---|---:|---:|---:|---:|---:|---:|
| baseline | 0.5991 | 0.686 | 0.448 | 0.2293 | 0.5611 | 0 |
| full-page rescue | **0.9848** | **0.976** | **1.000** | **0.5954** | 0.5992 | **0** |
| cropped patching | 0.7624 | 0.771 | 0.747 | 0.4150 | 0.6160 | **0** |

- **Gate — numeric/unit probe retention:** full-page born-digital mean **0.976**
  (min 0.833; Physics p4 1.000) ≥0.95 **PASS**; scanned mean **1.000** ≥0.85
  **PASS**. Cropped patching fails both (0.771 / 0.747) and loses inline values
  relative to full-page rescue → **stop condition triggered**: keep full-page
  opt-in rescue with persisted header dedupe; do **not** add crop-orchestration
  complexity to the product.
- **Gate — duplicate running headers:** **0** across all 11 full-page and
  cropped persisted page texts; `<|end_of_sentence|>` literal **0** in persisted
  rescue JSON. (An earlier assembler metric counted any repeated edge line
  anywhere in the body and falsely reported 3 full-page / 2 cropped pages; it
  was corrected to edge-vs-edge duplicates, matching the product's running
  header/footer definition.)
- **Gate — reading order:** aggregate mean **0.561 → 0.599** full-page /
  0.616 cropped (≥ baseline met). Per-page regressions exist on full-page rescue
  in 5/11 pages (Physics p4, Serlo p4/p5/p7, messy p10) and cropped 1/11
  (Physics p4); noted as a residual weakness.
- **Gate — wall time:** forced Paddle rescue **80.3 s / 7 = 11.5 s/page**
  (Serlo), **88.1 s / 8 = 11.0 s/page** (messy); single-page Physics p4 rescue
  **11.4–12.7 s** → median ≤15 s/page **PASS**. One normal book-wide Physics run
  took **302.7 s** for 6 candidates (4 rescued, 2 skipped) because rejected
  pages triggered Qwen3-VL 8B fallback retries with timeouts; this is fallback
  behavior, not the Paddle median. Cropped patching median page query total
  **8.209 s** (max 11.841 s; 47 crops, median 0.91 s/crop) was within ≤10 s but
  rejected on quality.
- **Gate — process-tree peak RSS (`mem_bench.py`):** see §2.6; all budgets
  passed.
- **Verdict:** **Go for full-page opt-in `--formula-loss` rescue**; **No-Go for
  cropped-region patching**. Default extraction/retrieval paths unchanged; real
  vault untouched.

---

### 2.6 Memory, latency, and resource budgets

#### B1 right-sizing (`822f346`)

- `Qwen3-Embedding-4B` context lowered **32768 → 4096** (≈**3.94 GiB** FP16 KV
  saved).
- Reranker prompt cache disabled (`cache_ram: 0`) in catalog presets and
  standalone server; verified with real llama-server (`--cache-ram 0`, ctx
  4096).
- Full 194+18 gate matched baseline **bit-for-bit (0.0000 delta)**.

#### Process-tree peak RSS (`scripts/mem_bench.py`)

| Operation | Peak RSS | Duration | Budget | Result |
|---|---:|---:|---:|---|
| `lore add` Physics sample (no embed) | 2,941.1 MB | 20.13 s | ≤9.5 GB | PASS |
| `lore embed` Physics sample | 3,150.1 MB | 11.58 s | ≤9.5 GB | PASS |
| Rescue single Physics p4 page (Paddle) | 1,461.9 MB | 13.99 s | ≤9.5 GB | PASS |
| Rescue Physics p4 with warm daemon shutdown wiring | 1,581.5 MB | 12.02 s | ≤9.5 GB | PASS |
| Rescue full Physics normal (6 candidates, Qwen fallback) | 8,622.9 MB | 302.7 s | ≤9.5 GB | PASS |
| Rescue Serlo forced (7 pages) | 1,833.3 MB | 80.3 s | ≤9.5 GB | PASS |
| Rescue messy forced (8 pages) | 1,958.7 MB | 88.1 s | ≤9.5 GB | PASS |
| Search default rerank | 1,690.1 MB | 1.96 s | ≤5.5 GB | PASS |
| Search hybrid (no rerank) | 4,712.2 MB | 4.09 s | ≤5.5 GB | PASS |

The warm Docling daemon measured 2.4–2.9 GB RSS while idle; the new
`shutdown_docling_daemon()` call terminates it before CLI/app page rescue loads
the VLM server, verified by process check and the 1.58 GB rescue measurement.

**Other timing/reference points:** cold-smoke ingest 1.258 s/page mean; 160-chunk
embed 54.0 s; deskew preflight 165.3 ms/page; orientation preflight ~6.8 s for
12 pages; CodeFormulaV2 118.9 s/page warm; Paddle rescue 11–13 s/page typical;
cropped experiment 8.209 s median page query total (47 crops, 0.91 s median per
crop).

**Residual memory risk:** `lore-infer` still uses count-based `models_max=2`
rather than RAM-weighted eviction; Paddle + Qwen rescue can reach 8.6 GB, within
the 9.5 GB budget but close enough that RAM-weighted eviction remains worth
doing.

---

## 3. What did not work — and why

| # | Experiment / attempt | Measured result | Decision and reason |
|---:|---|---|---|
| 1 | **Small-angle deskew as default** (Exp3) | Tilted `messy_scans.pdf` p1/2/8/9/12 bag CER deskew off→on: `.055→.100`, `.171→.168`, `.171→.172`, `.268→.254`, `.415→.582`; mean **0.216→0.255** (18% worse). Lost p12 prose (`konvergente Reihe` probe); p2 reading order worsened `.833→.761`. | **Opt-in only** (`LORE_ENABLE_DESKEW=1`). Gate required ≥15% bag-CER drop; quality got worse. Preflight timing 165.3 ms/page (gate met) did not offset quality loss. |
| 2 | **Rescue triage recall target ≥0.75** | Fresh cold vault: default **1/8** degraded-messy recall; `--formula-loss` **5/8** deskew-off; deskew-on **0/8** and **4/8**. Precision improved (clean grammar FP 0/14; German 260p 0/260), but recall gate failed. | Triage stays precision-first; recall remains an open Work item. |
| 3 | **Two-tier cropped-region patching** (Exp4b) | Numeric retention born-digital **0.771** and scanned **0.747** vs full-page **0.976 / 1.000**; full-page bag CER `.5954` vs cropped `.4150`; inline Serlo values lost. | **Rejected / stop condition.** No crop-orchestration code added; keep full-page opt-in rescue. |
| 4 | **CodeFormulaV2 as default formula enrichment** | Warm CPU **118.9 s/page** (cold 133.2 s), ~9× slower than Paddle page rescue; raw token-spaced output; inline prose formulas still missing. | **Opt-in only** (`LORE_DOCLING_FORMULA_ENRICHMENT=1`). Too expensive; inline gap remains. |
| 5 | **PaddleOCR-VL as sole rescue model** | 3.5–6× faster than Qwen3-VL 8B, but on real pages 15/40 omitted `Internettipp` margin block / photo caption and kept line-wrap hyphens. | Kept as fast first pass **behind coverage gate + Qwen helper fallback**, not sole model. |
| 6 | **4B reranker as default** | First quant (`qwen3-reranker-4b-q4` 2.3 GB) collapsed to ~1e-21 scores and dropped all eval hits — removed. Verified `Voodisss/Qwen3-Reranker-4B-GGUF-llama_cpp` Q4_K_M (rev `1b452c80…`, SHA-256 `2a693b22…`) canary 0.9902 vs 2.4e-6; English 61 MRR **0.9787→0.9894**, Recall@5 1.0, negatives 12/14 unchanged; several times slower; German run too slow and stopped. | **Opt-in only**; 0.6B stays default. Cascade 0.6B→4B top-30/10 still open. |
| 7 | **Reranker structural header** `[Book \| Ch \| Sec \| Kind \| Role]` | German extra MRR `.9536→.9592`, but Recall@5 `1.0→.9857` (`Wer war Erich Honecker?` rank 7); English keyword-rerank MRR `.9787→.9894`. | **Reverted** — recall regression forbidden. |
| 8 | **Strip figure labels from prose + `figure_terms` FTS column** | All page chunks: German 40 hybrid `.9414` (base `.9595`), extra-80 `.9214`; first chunk/page `.9595/.9404`; chunks 1,247→1,198 shifted RGW/Adenauer/Honecker ranks. | **Reverted** — extra-80 MRR dropped; labels kept additive in `figures.json` + `media_fts`. |
| 9 | **DBSF fusion** (`μ ± 3σ`) | German extra-80 hybrid MRR `.9595→.9452`; others equal. | **Reverted**; RRF K=60 baseline retained. |
| 10 | **Query-adaptive BM25/dense weights + sharper RRF** | German 40 Recall@5 `1.0→.9730`, MRR `.9595→.9318`; extra-80 `.9571`; English `.9894`. | **Reverted** — German regression. |
| 11 | **Dense floor tuning** (`0.40` / `0.50`) | 0.40: English negatives `9/14→8/14`; 0.50 identical to 0.45. | Keep `0.45`. |
| 12 | **Raise reranker threshold above 0.05** | Leaked German negatives score up to 0.986 while lowest positive top score is 0.206; English leaked 0.728/0.996 vs lowest positive 0.763. | **Rejected** — thresholds cannot separate positives from near-misses; keep 0.05. |
| 13 | **Query-adaptive Qwen3 embedding prefixes** | First exercise wording lowered English hybrid MRR `0.9787→0.9752`; alternate wording equal to baseline everywhere (German 40 .9595, extra-80 .9595, English .9787, worksheet 1.0). | Kept alternative as configurable neutral support; **no lift measured yet**; reindex not needed. |
| 14 | **Broad reading-order / XY-cut over all pages** | Full hybrid no-rerank MRR `.9595→.9228`; restricted to `layout_fragmented` pages `.9459`. | **Reverted**; only strict column-interleave gate enabled. |
| 15 | **Naive broad layout filter / naive figure-proximity clear** | Cleared genuinely garbled pages 102/108/223; later naive filters cleared boxed method pages while still flagging clean chart/caption spreads; zero-height map labels failed. | Replaced with strict visual-reviewed gate (10 final flagged pages; 16 candidates). |
| 16 | **dHash recurring-icon suppression** | No repeated-icon clusters found at Hamming distance ≤4 across 522 figures. | **Deferred** until a real repeated-icon corpus exists. |
| 17 | **Pin bump `pymupdf==2.3` / `docling==2.159.2`** | `sidecar/requirements.txt` pins PyMuPDF 2.3 while bundle manifests pin 2.2 and Docling 2.159.1; bundled Python reports PyMuPDF 2.2, Docling 2.159.1, docling-core 2.110.0. | **Deferred** — requires regenerating platform lockfiles/wheels, AGPL-3.0 policy review, and `replace_broken_text_layer=True` A/B against zero Core-194 regression. |
| 18 | **Exp4b duplicate-header measurement (first pass)** | Initial assembler counted any repeated edge line anywhere in body → reported 3 full-page, 2 cropped dup-header pages. | **Measurement bug**, not persisted duplicate headers. Corrected to edge-vs-edge duplicates matching product definition → **0** everywhere. |
| 19 | **Full book-wide rescue as fast path** | Normal Physics run took 302.7 s for 6 candidates because 3 rejected pages triggered Qwen fallback timeouts (within RSS budget). | Documented as fallback cost; page-level Paddle median ~11 s; keep fallback but don't promise 11 s for every rejected page. |
| 20 | **Exp2 accepted side effect** | Dev-Cold hybrid scans query `Grenzwertsätze Konvergenz der Folgen Beweis` moved p9 solution rank 1→5. | Accepted because German/English/worksheet/notes core gates zero delta and multi-book/grammar improved; noted as tradeoff. |
| 21 | **Full default formula improvement** | Default extraction still loses formulas on clean STEM pages; formula rescue requires `lore rescue --formula-loss`; per-page rescue order regressed on 5/11 pages while aggregate improved. | Default unchanged pending sealed holdout and reading-order cleanup. |

---

## 4. Tests, verification, and gate ledger

### 4.1 Commands run

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked

# sidecar tests (bundled Python with numpy/Pillow/PyMuPDF)
/Applications/Lore.app/Contents/Resources/python/bin/python3 \
  -m unittest discover -s sidecar/lore_extract -p 'test_*.py'

# eval + memory tooling tests
python3 -m unittest scripts/test_eval_gate.py scripts/test_mem_bench.py

# retrieval gate with paired bootstrap
python3 scripts/eval_gate.py --vault <temp-vault> --lore ./target/debug/lore \
  --file eval/... --modes keyword,keyword-rerank,hybrid,hybrid-rerank \
  --compare <baseline-report.json>

# process-tree memory
python3 scripts/mem_bench.py --label <name> --budget-mb <9500|5500> \
  --out <report.json> -- ./target/debug/lore --vault <temp-vault> <command>
```

### 4.2 Rust and sidecar test status

**After the external-review commit `96dd385` (clean full workspace gate):**

- `cargo fmt --all --check` clean.
- `cargo clippy --workspace --all-targets --locked -- -D warnings` clean.
- `cargo test --workspace --locked`:
  - `lore-core`: **365 passed**
  - `lore-app`: **90 passed, 1 ignored**
  - `lore-extract`: **53 passed, 3 ignored**
  - `lore-cli`: **21 passed**
  - `lore-infer`: **12 passed**
- Sidecar: **173 passed, 1 skipped**.

**After Exp4b commit `0f7c895`:**

- `cargo fmt --all --check` clean;
- `cargo clippy -p lore-core -p lore-extract -p lore-infer -p lore-cli
  --all-targets --locked -- -D warnings` clean;
- `cargo test -p lore-core -p lore-extract -p lore-infer -p lore-cli --locked`:
  **365 / 53 / 12 / 21 passed** (app blocked at that moment by unrelated
  in-progress UI edits);
- sidecar **173 passed, 1 skipped**;
- `cargo build --workspace --locked` succeeded.

**At current repository HEAD `8c664b4` (after the separate v1.3.2 UI release
commit):**

- `cargo fmt --all --check` and full-workspace clippy pass.
- `lore-app` 90 passed (1 ignored), `lore-core` 365, `lore-extract` 53
  (+3 ignored), `lore-infer` 12.
- `lore-cli` has **20 passed, 1 failed** — `mcp::tests::mcp_version_matches_the_crate`
  reports `MCP_VERSION = "1.3.1"` vs crate `1.3.2`. This is a release-bump
  oversight in `8c664b4`, unrelated to this workstream; left untouched.
- Sidecar **173 passed, 1 skipped**.

**Historical checkpoints during the day:**

- Step 0 / Exp1: Rust 351 core, 90 app (+1 ignored), 53 extract (+3 ignored),
  20 CLI, 12 infer; sidecar 147 passed (2 skipped).
- Priority D streaming rescue: Rust 347 core, 90 app, 52 extract, 20 CLI, 12
  infer.
- Fragment guard/de-hyphenation: 351 core, 90 app, 53 extract, 20 CLI, 12
  infer.
- Orientation/CodeFormula: sidecar 145–147 passed (2 skipped); orientation
  tests 10/10 + 13 passed.
- Exp2: Rust 357 core, 90 app, 53 extract, 20 CLI, 12 infer.
- Exp4a: sidecar **168 passed, 1 skipped**; Rust 361 core, 90 app, 53 extract,
  21 CLI, 12 infer.
- External-review fixes: sidecar **173 passed, 1 skipped**; Rust **365 core, 90
  app (+1 ignored), 53 extract (+3 ignored), 21 CLI, 12 infer**; all clean.

### 4.3 Retrieval gate ledger

| Gate | Expected | Measured | Result |
|---|---|---|---|
| B1 memory right-sizing | zero delta on 194+18 | 0.0000 across modes; identical metrics | PASS |
| Priority 1 fixes | no core regression | 194+18 gate matched baseline | PASS |
| Fragment guard + de-hyphenation | no core regression | German/English/multi-book/worksheet/notes exact baseline; cold-smoke rerank MRR .9713→.9795 | PASS |
| Orientation re-ingest (scans) | no regression vs post-fragment baseline | recall 1.0, MRR 1.0 rerank / .975 no-rerank; negatives 5/7 / 2/7 exact | PASS |
| Exp2 answer-key separation | core zero delta; multi-book/grammar improve | German/English/worksheet/notes identical; multi-book MRR .8333→.9167; Dev-Cold grammar .9405→.9762 | PASS |
| External-review fixes | post-fix gate zero delta vs Exp2 baseline | German core, English core, worksheet, notes 0.0000 delta; multi-book MRR .9167 (Δ+.0833, CI [0,+.1667]) | PASS (EXIT 0 all) |
| Exp4b / opt-in rescue changes | no default retrieval change | default paths untouched; preceding commit-1 gates unchanged | PASS |

### 4.4 Extraction / OCR / formula audit ledger

- **Formula-loss FP audit before and after tightening:** German 260-page
  history **0/260**, clean grammar **0/14**, messy scanned STEM p9–12 **4/4**
  flagged; Physics p4 `formula_loss=true`.
- **Rescue triage on fresh cold vault (deskew off):** default 1 candidate
  (messy p2); `--formula-loss`: messy 8 (p2,5,7,8,9,10,11,12), Serlo 7,
  Physics 6, clean grammar **0/14**.
- **German 260-page dry-run:** 16 candidates; real garbled pages 15, 236–243
  retained.
- **Orientation page 6:** ordered CER `.6835→.5277`, order ratio
  `.3548→.6364`, bag CER `.0808`; preflight detected only p6 (`Rotate: 90`,
  conf 5.78) in ~6.8 s for all 12 pages.
- **Real rescue checks:** grammar p3 rescue 8.8 s; rotated messy p6 rescue
  14.6 s, CER `.6835→.5518`, WER `.8581→.6674`; Physics p4 rescue 12.7 s /
  1,945 chars, 10/10 key values; Qwen fallback accepted pages 15/40/202 where
  Paddle was incomplete; page 202 Paddle accepted in ~7 s.
- **Exp4b:** full-page numeric retention born-digital **0.976** (min 0.833),
  scanned **1.000**; cropped **0.771 / 0.747** (fails); full-page order mean
  `.5611→.5992`; dup running headers **0**; literals
  `<|end_of_sentence|>` **0**; rescue times ~11 s/page forced, 11.4–12.7 s
  single page, 302.7 s full Physics normal run with fallback.
- **RSS budget checks:** all add/embed/rescue ≤9.5 GB; search default and
  hybrid ≤5.5 GB (§2.6 table).

### 4.5 Real-material / fixture checks

- Cold-smoke fixtures built reproducibly; 40 pages ingested into fresh temp
  vaults; 82-query eval across four modes.
- Real German book eval: core 194 + extended 18; layout visual review of
  contact sheets for pages 102/149/177/197 and 236–243; rescue dry-run on
  `vault2`, `vault4`, `vault_notes`; real vault untouched.
- `Passive Voice 3` worksheet/key pair: 9 exercise units `p1.1`–`p1.9` matched
  to 9 solution units; cross-file links verified both directions.
- PPTX notes injected on slides 1, 4, 7 and recovered through full pipeline;
  DOCX OOXML text-box injection recovered without duplicates.
- Exp4b 47 cropped VLM queries: 0 empty, 0 special-token outputs, median
  0.91 s/crop.

---

## 5. Defaults, opt-ins, and model pins at end of day

| Area | Default | Opt-in / control | Rationale |
|---|---|---|---|
| Reranker | `qwen3-reranker-0.6b-q8` | `qwen3-reranker-4b-q4` (verified `Voodisss/…` Q4_K_M rev `1b452c80…`, SHA-256 `2a693b22…`) | 4B improves English MRR but is several times slower; German run too slow; 0.6B stays default |
| Embedding | `Qwen3-Embedding-4B` ctx **4096** | Query prefixes configurable (neutral) | Saves ~3.94 GiB FP16 KV; zero gate delta; prefixes gave no lift yet |
| OCR languages | `deu+eng` for `auto`/unset | explicit override | Bilingual default verified |
| Extraction | Docling auto (Docling 2.159.1 / PyMuPDF 2.2 bundled) | — | Pins unchanged; 2.3/2.159.2 bump deferred |
| Orientation preflight | **On** | `LORE_DISABLE_ORIENTATION_PREFLIGHT=1` to disable | 90° page CER improvement; default keeps other pages unchanged |
| Small-angle deskew | **Off** | `LORE_ENABLE_DESKEW=1` | Failed default quality gate (18% worse bag CER) |
| Rescue streaming/guards/retry/coverage/header dedupe | **On** | — | Verified loop abort, retry ladder, coverage gate, cleanup |
| Formula-loss rescue | **Off by default** | `lore rescue --formula-loss` (full-page; Paddle first pass + Qwen fallback; warm Docling daemon shut down first) | Strong quality gain but needs holdout before default promotion |
| Cropped-region patching | **Not extended** | Existing experiment harness outside repo only | Exp4b numeric loss; stop condition |
| CodeFormulaV2 enrichment | **Off** | `LORE_DOCLING_FORMULA_ENRICHMENT=1` | 118.9 s/page CPU; inline prose gap |
| Rerank window / threshold / RRF | 4000 chars / `MIN_RERANK_SCORE=0.05` / RRF K=60 | — | Validated; tuning attempts rejected |
| Multi-book diversity decay | On after rerank (1.0/.92/.85/.80) | — | Multi-book MRR ↑, single-book unchanged |
| Eval/gate scripts | `eval_gate.py`, `mem_bench.py` | `--compare`, budgets | Reproducible gates and RSS measurement |

---

## 6. Outlook — what to do next, in priority order

1. **Build the sealed holdout before promoting any default.**
   - Target **20–24 pages / 55–60 queries**, covering born-digital STEM
     formulas, scanned STEM, grammar/worksheets, and hard negatives; freeze
     pages, queries, and metrics before changing defaults.
   - Candidate source: 4–5 pages per archetype or an unseen OER book such as
     Schulbuch-O-Mat Biology; keep it out of the dev loop until the final gate.
   - This is the explicit blocker for promoting `--formula-loss` or anything
     else to default.

2. **Exp5 — tiny-chunk hygiene** (`crates/lore-core/src/chunk.rs`).
   - Cold-smoke evidence: 24/65 grammar chunks <30 tokens, 13/65 end without
     terminal punctuation, 16 units end mid-sentence; messy p6 produced an
     11-chunk page including the 46-char fragment that had caused the reranker
     false positive.
   - Requires reindex/re-embed and a full gate + cold-smoke run; deferred
     because the context was not clean after Exp4b.
   - Scope tightly: conservative merging of tiny/truncated fragments without
     touching answer-key labels, duplicate fill-blank guards, or existing
     chunk-boundary gains.

3. **Raise rescue triage recall toward ≥0.75 without adding false positives.**
   - Current: 1/8 default, 5/8 `--formula-loss` (deskew off); precision fixed
     (clean grammar 0/14; German 260p 0/260).
   - Explore better OCR-confidence and character/formula-loss features, or
     lower-cost candidate scoring that preserves the clean-page zero-FP result.

4. **Decide how the opt-in full-page formula rescue is surfaced.**
   - Keep full-page `--formula-loss` rescue as the quality path; add reading-
     order cleanup for the 5/11 per-page regressions seen in Exp4b.
   - Make the opt-in discoverable (health/report surface or UI hint) only after
     the holdout confirms gains; do not silently change default extraction.
   - Revisit CodeFormula only if a faster local formula recognizer or
     page-scoped preflight makes sub-second/page enrichment viable, or if inline
     formula coverage becomes the bottleneck.

5. **Evaluate a 0.6B → 4B reranker cascade** (top-30/10) on the core suite and
   cold grammar hard negatives under the 5.5 GB search budget and latency
   target. The verified 4B profile raises English MRR; it is not default until a
   cascade proves worthwhile without hurting German or memory.
   - Until then, hard-negative leaks (`future perfect passive`, `gerund/
     infinitive`, `reported speech`, `irregular verbs`; English past-perfect
     misses) remain a model/evidence problem, not a threshold problem.

6. **Remaining extraction and structure work.**
   - Table fidelity (clean grammar p1 merged-cell row, messy p1 table loss),
     figure-caption link recovery (messy p5), tilted ±3.5° scans, margin/
     sidebar-aware reading order beyond the strict detector.
   - Tesseract/OCR quote and value cleanup; PDF chart-to-table enrichment;
     DOCX visual heading fallback, PPTX slide-title fallback/crops;
     Docling-path checkpoint/resume; running headers/footers on a corpus that
     actually has them.
   - dHash recurring-icon suppression only after finding a real repeated-icon
     corpus; composite page triage score; printed-page offset voter.

7. **Expand eval strata.**
   - Thin areas: visual/figure-dependent queries, OCR-noise/STEM formula/table
     pages, RTL fixtures, more scanned worksheets/DOCX/PPTX decks.

8. **Dependency and release hygiene.**
   - `pymupdf==2.3` / `docling==2.159.2` pin bump deferred: regenerate platform
     lockfiles/wheels, check AGPL-3.0 policy for PyMuPDF 2.3, and run the
     `replace_broken_text_layer=True` A/B against zero Core-194 regression.
   - Fix the unrelated current-HEAD MCP version mismatch (`MCP_VERSION = 1.3.1`
     vs crate `1.3.2`) before shipping the v1.3.2 tree; it came from the
     separate UI release commit `8c664b4`.

9. **Memory hygiene.**
   - `models_max=2` is still count-based; implement RAM-weighted eviction so
     Paddle + Qwen co-residency stays safely below the 9.5 GB budget without
     relying only on daemon shutdown.

**Explicitly deferred or not shipped (do not repeat blindly):** DBSF fusion,
query-adaptive BM25/dense weights/sharper RRF, dense floor tuning, raising
reranker thresholds, structural reranker headers, `figure_terms` prose strip,
naive broad XY-cut/reading-order repair, query-adaptive embedding prefixes as a
quality claim, cropped-region patching in product, CodeFormulaV2 default,
small-angle deskew default, 4B reranker default, dHash without a corpus,
Docling-path checkpoint/resume, PDF chart-to-table, Granite-Docling V2 catalog
swap without verified repo/hash metadata, MRL 512d two-stage scan (only worth
it at 15k+ chunks), LLM-generated contextual headers without evidence.

---

## 7. Artifacts and where the details live

**Reports / specs (tracked):**

- `docs/WORK_REPORT_2026-12-29.md` — this comprehensive report.
- `docs/FINDINGS_AND_EXPERIMENTS.md` — chronological experiment log through
  Exp4b.
- `docs/COLD_SMOKE_2026-12-29.md` + `docs/cold-smoke-2026-12-29/` — Priority A
  baseline report, `cold_smoke_report.json`, `cold_smoke_failures.jsonl`,
  `cold_eval.json`.
- `docs/WORK_SUMMARY_2026-12-29.md` — earlier 28–29 Dec implementation summary
  through `5dfb066`.
- `docs/ROADMAP_VERIFICATION_2026-12-29.md` — roadmap audit and rejected
  trials.
- `docs/SESSION_HANDOFF_2026-12-29.md` — earlier handoff state.
- `docs/QUALITY_AUDIT_2026-12-28.md` — prior audit.

**Eval / scripts:**

- `eval/german-entdecken-40.jsonl`,
  `eval/german-history-extra-80.jsonl`, `eval/english-materials.jsonl`,
  `eval/worksheet-passive-voice-3.jsonl`, `eval/speaker-notes.jsonl`,
  `eval/multi-book-competition.jsonl`,
  `eval/cold-smoke-{grammar,stem,scans}.jsonl`, `eval/README.md`.
- `scripts/eval_gate.py`, `scripts/test_eval_gate.py`,
  `scripts/mem_bench.py`, `scripts/test_mem_bench.py`,
  `scripts/build_cold_smoke_fixtures.py`,
  `scripts/cold_smoke_extraction_metrics.py`.

**Code touched (main areas):**

- Core: `reading_order.rs`, `textfix.rs`, `relations.rs`, `query_fields.rs`,
  `ranking.rs`, `rerank.rs`, `rescue.rs`, `health.rs`, `chunk.rs`, `media.rs`,
  `db/{search,media}.rs`, `lookup.rs`, `rescan.rs`, `corrections.rs`.
- Extract/infer: `crates/lore-extract/src/{rescue,enrich,pipeline,runner}.rs`,
  `crates/lore-infer/src/server.rs`.
- CLI/app/MCP: `crates/lore-cli/src/{main,cli,helpers,mcp}.rs`,
  `crates/lore-app/src/{app,search_worker,model_actions}.rs`.
- Sidecar: `docling_worker.py`, `docling_backend.py`, `docling_daemon.py`,
  `main.py`, `orientation.py`, `formula_preflight.py`, `textclean.py`, plus
  tests (`test_orientation.py`, `test_docling.py`, `test_materials.py`, …).
- Models: `crates/lore-core/assets/models.json`, `docs/MODELS.md`.

**Not part of this workstream:** `docs/GENERALIZATION_AUDIT_2026-12-29.md` is
an untracked pre-existing audit document and was left untouched; commit
`8c664b4` is the separate v1.3.2 UI release commit.

---

## Appendix A — Exp4b reproduction outline

1. Prepare temp vault from cold-smoke fixtures (`vault_cold_nodeskew`,
   deskew off default).
2. For the 11 target pages, collect Docling default blocks and metrics
   (numeric-token retention, word-LCS order ratio, edge-duplicate headers).
3. Run full-page rescue on temp vault:
   `lore --vault <vault> rescue --formula-loss --force` for all target pages
   (Physics p4 also checked via normal non-forced run); record Paddle/Qwen
   timings and process-tree RSS with `mem_bench.py`.
4. Run the cropped-region harness outside the repo: 45 empty/short formula
   bboxes with `Formula Recognition:` + `format_formula_text` and 2 inline
   vector paragraph crops with `OCR:`; record per-crop times.
5. Recompute metrics and gate checks; verify no `<|end_of_sentence|>` literal
   and 0 edge duplicate headers in persisted rescue JSON.

## Appendix B — Evaluation/reproduction commands

```bash
# Build cold fixtures and ingest into a fresh temp vault
python3 scripts/build_cold_smoke_fixtures.py --out /tmp/lore-cold-fixtures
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

# Run all four retrieval modes
python3 scripts/eval_gate.py --vault /tmp/lore-cold-vault --lore ./target/debug/lore \
  --file eval/cold-smoke-grammar.jsonl \
  --file eval/cold-smoke-stem.jsonl \
  --file eval/cold-smoke-scans.jsonl \
  --modes keyword,keyword-rerank,hybrid,hybrid-rerank \
  --out /tmp/lore-cold-smoke/eval.json

# Extraction metrics
python3 scripts/cold_smoke_extraction_metrics.py \
  --vault /tmp/lore-cold-vault --fixtures /tmp/lore-cold-fixtures \
  --out /tmp/lore-cold-smoke/extraction_metrics.json
```
