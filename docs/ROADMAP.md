# Future improvement areas (roadmap)

Status: notes captured after v1.1.8 (2026-12-27) for future consideration.
Items are ordered by expected value for the real textbook/history workflow,
not by implementation effort. Each item should be validated on temporary
vaults and the existing evaluation sets before becoming a default.

## Current baseline

- Full 5-book evaluation (184 questions: 178 positive + 6 negative):
  keyword MRR 0.9766, keyword+rerank MRR 0.9972, hybrid MRR 0.9775,
  hybrid+rerank MRR 0.9972; recall@5 1.0 (hybrid without rerank 0.9944);
  negatives 6/6 in every mode.
- Bilingual evaluation (17 books, 86 questions): keyword 0.9799,
  keyword+rerank 0.9880, hybrid 0.9859, hybrid+rerank 0.9819; recall@5 1.0;
  negatives 3/3.
- Entdecken und Verstehen 9/10 (19 positive + 1 negative): keyword 0.9386,
  keyword+rerank 0.9386, hybrid 0.9649, hybrid+rerank 0.9079; recall@5 1.0;
  negatives 1/1.
- The only remaining full-set rerank miss is a TOC-derived label pointing at a
  vocabulary appendix (`Unit 2 Black in America` p178) where the main-text
  opener p44 is now ranked first.
- See [`FUTURE_OCR_IMPROVEMENTS.md`](FUTURE_OCR_IMPROVEMENTS.md) for the
  detailed extraction/OCR backlog.

## Priority 1: Ingest a canonical section/outline map

**Why:** duplicate-title handling is currently inferred at query time from
chunk headings. The PDF outline and scanned table of contents already identify
the canonical main-text location.

**Next steps:**
- Parse the PDF outline and scanned TOC into a page -> section/unit map,
  including printed-page offsets and title aliases.
- Tag main-text sections vs contents, vocabulary, solutions and appendix
  explicitly during ingestion.
- Store canonical section openers and use them for ranking, citations, section
  lookup, and spread expansion.
- Use the map for CLI/MCP/UI "read/navigate section X" workflows.

**Success signal:** chapter/unit title queries consistently resolve to the
main-text opener; duplicate appendix/solutions titles no longer depend on
query-time heuristics.

## Priority 2: Spread- and multi-chunk-aware retrieval

**Why:** remaining misses are mostly adjacent-page/spread ambiguity
(Trümmerfrauen, Gorbatschow, Vietnamkrieg, Mauerbau in Entdecken) and hybrid
candidate gaps where the dense top-10 misses the section opener.

**Next steps:**
- Group hits by logical section/spread and return the canonical opener plus
  neighboring pages with page-range citations.
- Rerank with neighbor/parent context or widen the reranker document window
  for section/title hits.
- Widen the dense candidate pool in hybrid search before fusion (e.g. top 30-50)
  so strong keyword/title hits are not dropped by dense rank 11.
- Evaluate with spread-aware labels and a larger held-out multilingual set.

**Success signal:** improved MRR/recall on spread questions and hybrid
without-rerank, with no regressions on the existing full, bilingual, and
Entdecken sets.

## Priority 3: Selective cropped-region VLM OCR recovery

**Why:** full-page OCR is strong on the evaluated books, but residual errors
remain in fused lines, margin callouts, dense tables, formulas, and low-quality
regions. A full-page decision model is not needed.

**Next steps:**
- Keep Docling/RapidOCR as the default full-page pass.
- Flag suspicious blocks/regions: low OCR confidence, overlapping callouts,
  horizontal line-jump anomalies, fused tokens, table/formula anomalies.
- Crop only flagged regions at ~300 DPI and send them to
  `paddleocr-vl-1.6-q8` (already in the model catalog, Apache-2.0) or compare
  with `qwen3vl-8b-instruct-q4`.
- Run a head-to-head bakeoff on German + English dual-column textbook spreads
  before enabling any default.

**Success signal:** lower CER/WER on hard regions with negligible runtime
increase on normal pages; no change on clean pages.

## Priority 4: Reading order and complex document structure

**Why:** margin notes, sidebars and vocabulary boxes can interleave into body
text; Office formats still have shallower structure than PDF.

**Next steps:**
- Add margin/sidebar-aware reading order (XY-Cut++ style): mask spanning titles,
  figures, tables and narrow sidebar boxes before splitting body columns, then
  reinsert them in logical order.
- Safe scoped OCR prose cleanup: closed-class German/English function-word
  prefix splitting (`DerVietnamkrieg` -> `Der Vietnamkrieg`), careful quote
  restoration only on OCR prose; never on born-digital text, tables, formulas,
  code, URLs, or STEM allowlists.
- Done: function-word prefix gluing is repaired in chunk/page text
  (`DerKoreakrieg`, `DieFDJ`, `OderNeiße`); broader OCR-specific quote/value
  cleanup remains open.
- PPTX/DOCX: preserve speaker notes, fallback slide-title selection when no
  title placeholder exists, and optionally crop charts/SmartArt for captioning.
- Done: PPTX speaker notes from `notesSlide` parts are appended to each slide
  with `speaker-notes:slide-N` provenance and indexed with that slide; slide
  style/title fallback and chart/SmartArt cropping remain open.

**Success signal:** fewer reading-order health warnings and cleaner body prose
on layout-heavy textbook and worksheet samples.

## Priority 5: Ingestion performance and resumability for 300+ page scans

**Why:** first-pass full scans still take roughly 20-29 minutes; an interrupted
import currently repeats too much work.

**Next steps:**
- Add page/batch checkpointing and resume for interrupted extraction.
- Cache OCR/page results keyed by source hash + extraction settings.
- Pipeline safe parallelism: OCR while cleanup/chunking handles previous
  batches; avoid re-OCR of figure crops already covered by page OCR.
- Show clearer per-page progress/ETA; consider searching completed sections
  before the whole book finishes.

**Success signal:** lower wall-clock time for 300+ page scans, resumable
interruptions, and unchanged extraction output.

## Priority 6: Extraction health and rescue automation

**Why:** `lore rescue` works, but automatic selection of low-confidence
candidates is not yet exercised end-to-end; silent bad pages are the main
remaining extraction risk.

**Next steps:**
- Post-ingest page/unit health checks: language mismatch, character-density
  anomalies, glued tokens, missing printed pages, broken tables, duplicate
  headers/footers.
- Surface flagged pages in Health with one-click/batch rescue.
- Compare old vs new text deterministically and keep the better result by
  default; keep AI transcriptions reviewable and provenance intact.
- Done: column-interleaved pages are detected from block geometry as
  `reading_order` rescue candidates, geometrically repaired at chunk time only
  on flagged pages, and `lore rescue --dry-run` lists all candidates/reasons.
  The gated reorder kept all four German eval modes unchanged and fixed text on
  all five flagged pages.

**Success signal:** bad pages are detected and recovered without manual page
hunting, with no regressions on clean extractions.

## Priority 7: Broader regression corpus

**Why:** the current eval sets are strong for the five textbooks and the
bilingual/Entdecken books, but not yet broad enough to guide defaults without
overfitting.

**Next steps:**
- Add scanned German worksheets, more history textbooks, math/STEM pages with
  formulas and tables, PPTX with speaker notes, DOCX with revisions/styles,
  image-only pages, and properly shaped RTL fixtures.
- Keep a small fast CI gold set plus a slower full benchmark.
- Correct obviously mis-pointed TOC labels (e.g. main-text opener vs appendix
  page) transparently and report both original-label and canonical-label
  metrics.

**Success signal:** every proposed default change can be judged on a
representative held-out corpus before release.

## Explicitly deferred for now

- **Small decision models routing extraction per page or per book.** Useful
  only if a real failure corpus shows the deterministic heuristics fail
  repeatedly; even then, prefer a verifier/retry trigger with abstain and
  fallback over a generative router. Do not replace Docling `auto` by default.
- **Further title-prior weight tuning.** The current ranking is near ceiling
  on the existing eval sets; prioritise canonical structure and spread-aware
  retrieval first.
- **Changing default OCR/extractor models** without a benchmark showing a
  quality win on German and English material.
- **Changing default embedding/reranker models** without held-out evaluation;
  keep Qwen3-Embedding 4B as the baseline and the installed 0.6B reranker as
  the default when enabled, but do not tune further fusion/weights on the
  saturated 40-question set before the expanded corpus exists.
