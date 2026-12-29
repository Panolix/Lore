# Extraction, OCR and retrieval benchmarks

Date: 2026-12-18 · Workspace: Lore local build (Rust workspace + bundled Python sidecar)
Machine: Apple Silicon (M1 Pro, 16 GB), macOS arm64.

These benchmarks exercise the real `lore add`, `lore embed`, `lore eval` and
`lore caption` commands end to end. All vaults and synthetic scans were
created in temporary folders; source PDFs were opened read-only. The corpus is
limited to public school material, curricula, textbooks and didactic
literature from `ownCloud/Schule` — no personal documents were sent through the
pipeline, and no document text is copied into the reports below (aggregate
metrics only).

## Tools

- [`scripts/extraction_benchmark.py`](../scripts/extraction_benchmark.py) —
  A/B extraction matrix over PDF page ranges and extractor/OCR variants.
  Writes `report.json` and `report.md`.
- [`scripts/ocr_scan_benchmark.py`](../scripts/ocr_scan_benchmark.py) —
  renders clean pages into a synthetic image-only scan and scores OCR variants
  against the source text layer (WER, CER, umlaut retention).
- Built-in `lore eval` with hybrid embeddings and the reranker for retrieval
  A/B testing.

Both benchmark scripts return a nonzero exit code for incomplete runs. The
extraction benchmark checks the manifests, retained crops and indexed chunk
count. The OCR benchmark accepts `--language en` (default `de`) and repeatable
`--variant` options, e.g. `--variant pymupdf --variant docling-auto`. Compare
the same variants and source pages across revisions. `page_wer` sums word
errors separately for each page, excluding the generated document title,
and divides by the total reference word count. Historical `wer` and `cer`
still score the entire generated Markdown after normalization.

Raw results:
[extraction report](benchmarks/extraction-report-2026-12-18.md) ·
[half-page validation report](benchmarks/extraction-halfpages-report-2026-12-18.md) ·
[OCR scan report](benchmarks/ocr-scan-report-2026-12-18.md).

## 1. Extraction A/B: Docling vs PyMuPDF

Environment: bundled Python 3.12.16, PyMuPDF 2.2, Docling 2.159.1,
PyTorch 2.16.0, Tesseract 5.5.3, llama.cpp Metal runtime for the retrieval
section.

| Case (public material) | Variant | s | Chars/page | Headings | Tables (rows) | Figures | Chunks | Printed pages | Health issues after run |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| School textbook *English G Access G9 6*, pp. 13–17 | docling | 15.1 | 2169 | 7 | 0 | 9 | 9 | 5/5 | mid-sentence×6 |
| | pymupdf | 5.3 | 2300 | 19 | 0 | 9 | 15 | 5/5 | mid-sentence×11 |
| bpb *izpb 341 Parlamentarische Demokratie*, pp. 5–8 | docling | 8.7 | 5434 | 8 | 0 | 2 | 13 | 4/4 | mid-sentence×5 |
| | pymupdf | 1.2 | 5608 | 7 | 0 | 2 | 13 | 4/4 | mid-sentence×5 |
| Curriculum *Englisch Gymnasium*, pp. 16–18 | docling | 6.5 | 1952 | 11 | 0 | 0 | 11 | 3/3 | mid-sentence×9 |
| | pymupdf | 0.4 | 2048 | 0 | 0 | 0 | 3 | 3/3 | mid-sentence×2 |
| History reader *Byzanz*, pp. 13–16 | docling | 9.7 | 2422 | 0 | 0 | 3 | 4 | 0/4 | printed-pages low |
| | pymupdf | 1.6 | 1856 | 0 | 0 | 3 | 4 | 0/4 | printed-pages low, mid-sentence×2 |
| Academic chapter *Pintrich 2000*, pp. 2–4 | docling | 12.6 | 2386 | 1 | 1 (4) | 0 | 5 | 0/3 | spreads×1, printed-pages low, mid-sentence×2 |
| | pymupdf | 0.9 | 2047 | 2 | 0 | 0 | 4 | 0/3 | spreads×1, printed-pages low, mid-sentence×2 |
| Landscape scanned book *Felten & Stern*, pp. 9–11 | docling | 43.7 | 5032 | 6 | 0 | 0 | 10 | 3/3 | mid-sentence×2 |
| | pymupdf | 19.9 | 5117 | 0 | 0 | 0 | 7 | 3/3 | mid-sentence×4 |
| Grammar reference *English Grammar in Use*, pp. 11–13 | docling | 6.5 | 1817 | 0 | 0 | 0 | 3 | 0/3 | printed-pages low, mid-sentence×1 |
| | pymupdf | 0.5 | 1797 | 0 | 0 | 0 | 3 | 0/3 | printed-pages low, mid-sentence×1 |
| Scanned genealogy diagram *Die Theogonie*, pp. 1–2 | docling-auto | 21.4 | 1304 | 0 | 0 | 2 | 2 | 0/2 | printed-pages low |
| | docling-tesseract | 19.4 | 1304 | 0 | 0 | 2 | 2 | 0/2 | printed-pages low |
| | docling-rapidocr | 21.0 | 1304 | 0 | 0 | 2 | 2 | 0/2 | printed-pages low |
| | pymupdf | 9.9 | 1322 | 0 | 0 | 0 | 2 | 0/2 | printed-pages low |
| bpb *izpb 343 Ländliche Räume*, pp. 9–11 | docling | 8.6 | 4072 | 3 | 0 | 6 | 7 | 3/3 | mid-sentence×3 |
| | pymupdf | 1.6 | 4299 | 3 | 0 | 6 | 7 | 3/3 | mid-sentence×2 |

Additional targeted checks from the same pass:

- **Real tables:** `29_lp_os_englisch_2019.pdf` pp. 16–17 — Docling found **2
  tables and 7 headings** (curriculum "Lernbereiche/Zeitrichtwerte"); PyMuPDF
  found **0 tables and 0 headings** on those pages. On pp. 1–4 of the same PDF,
  Docling initially misread a boxed prose layout as 5 tables with duplicated
  paragraphs; the prose-table guard invoked native-PDF fallback for that page
  and reduced runtime from ~12 s to ~9 s.
- **Full 68-page izpb 334 re-extraction** through the final pipeline took
  80.5 s and produced 175 chunks, 76 figures (down from 121 after decorative
  cropping), 16 table blocks, 11 chapter groups from the PDF outline, zero tiny
  chunks, and only the low-severity mid-sentence warning left (53 units).

### Findings and fixes applied

1. **Bookmark outline parsing (`crates/lore-core/src/rescan.rs`)**
   - Finding: partial-range imports of a textbook had `chapter = None` because
     one bookmark entry carried page `-1`; deserializing the whole outline as
     unsigned pages failed silently. PyMuPDF only appeared to work because its
     own bold heading produced a chapter.
   - Fix: tolerate signed/placeholder bookmark pages and skip them per entry.
     After the fix the school textbook unit gets its real bookmark chapter title
     for both extractors (`chapters: 0 → 1`).
   - Follow-up: the sidecar now aligns **`book.md` heading levels** with the
     PDF outline as well (chapters become `##`, bookmark subsections `###`,
     layout-only chart titles are demoted, short exact outline-title paragraphs
     are promoted). The reader renders `#`/`##`/`###` with distinct sizes, so
     tables of contents and bookmarks look right in the UI too; chunks whose
     section merely repeats the chapter title are cleaned.
2. **Printed page numbers in running headers/footers (`sidecar/lore_extract/main.py`)**
   - Finding: bpb issues, curricula and some textbooks print the page number
     inside the running header/footer (`"5 Informationen zur politischen
     Bildung Nr. 341/2019"`, `"4 2019 GY – EN"`, `"GY – EN 2019 17"`). Earlier
     detection only accepted standalone margin numbers, so printed pages were
     missing and citations fell back to scan positions (`printed_pages_incomplete`
     warnings).
   - Fix: detect leading/trailing 1–3 digit page numbers in margin
     blocks, require enough surrounding header context (reject short lines like
     `"Kapitel 3"` / `"Seite 10"` and range connectors like `"Klasse 7 bis 10"`),
     and sanity-check candidates against the physical page index.
   - Validation: bpb 341 `4/4`, curriculum `3/3`, textbook `5/5`, bpb 343 `3/3`,
     Felten spread `3/3`; worksheet header `"Klasse 7 bis 10"` now stays
     `printed_page = None`.
3. **Landscape-format books (`crates/lore-core/src/health.rs`)**
   - Finding: *Felten & Stern* is printed landscape, one two-page spread per
     scan position. Health reported every page as `possible_spreads`, and the
     spread's right-hand page numbers (21, 23, 25) triggered
     `printed_page_gaps`.
   - Fix: treat a book with at least half landscape pages as landscape format
     (no spread warning) and use an expected printed-page step of 2 for gap
     detection on landscape books. This also covers a single-page landscape
     extraction range (caught by the half-page validation below). A single
     landscape page in an otherwise portrait book is still flagged (Pintrich
     case).
4. **`rapidocr-torch` OCR engine crash (`sidecar/lore_extract/docling_worker.py`)**
   - Finding: selecting `--ocr-engine rapidocr-torch` failed with PyTorch's
     `weights_only=True` error because RapidOCR's bundled legacy `.pth`
     checkpoints are not in the zip format.
   - Fix: when the strict torch load fails for these trusted local RapidOCR
     weights, retry with `weights_only=False`; newer zip checkpoints keep the
     strict path. The option now completes successfully (`16.2 s` on the
     synthetic scan, same text as ONNX RapidOCR).

### Extractor guidance

- **Docling** is better when structure matters: it found headings where PyMuPDF
  found none (curriculum 11 vs 0), found real tables (2 vs 0 on the Lehrplan
  page range; 1 table vs 0 in the academic chapter) and produced cleaner
  heading sets on the textbook (7 clean headings vs 19 including exercise
  sub-parts `a)/b)/c)`). Its table/prose guard prevents layout boxes from being
  turned into duplicated tables.
- **PyMuPDF** is 3–10× faster (and ~2× faster on dense scanned books), extracts
  slightly more raw characters on text PDFs, and preserves simple form-like
  left-column fields better (observed earlier: `Name:` / `Alter:` lines stayed
  separate while Docling flattened them). For simple digital prose or large
  bulk imports where structure is unimportant, it is a good explicit choice.
- **Default `auto` (Docling when installed)** remains appropriate for a
  teaching-material knowledge base because headings, tables and chapters
  matter for citations and search.
- Scanned genealogy diagram: all Docling OCR engines ultimately produced the
  same text because Docling's output on the schematic page was insufficient or
  garbled and the Tesseract fallback replaced it; PyMuPDF OCR was about 2×
  faster with comparable extracted characters on that page.

## 2. OCR on a controlled synthetic scan

Method: a clean public worksheet page (German, 549 reference words, 38 words
with umlauts) was rasterized at 200 DPI grayscale into an image-only PDF, then
ingested through `lore add` with each variant. Full table:
[OCR scan report](benchmarks/ocr-scan-report-2026-12-18.md).

| Variant | Seconds | WER | CER | Umlaut words | Runtime |
| --- | ---: | ---: | ---: | ---: | --- |
| docling auto | 9.3 | 0.066 | 0.084 | 38/38 | docling-auto |
| docling tesseract | 8.1 | 0.124 | 0.110 | 38/38 | tesseract |
| docling rapidocr | 9.4 | 0.066 | 0.084 | 38/38 | onnxruntime-cpu |
| docling rapidocr-torch | 16.2 | 0.066 | 0.084 | 38/38 | torch-cpu |
| pymupdf + tesseract | 2.4 | 0.071 | 0.055 | 38/38 | tesseract |

Observations:

- All engines keep German umlauts intact at 200 DPI (38/38 words).
- Docling auto and RapidOCR-ONNX give the best word error rate (6.6%) at ~9 s.
- PyMuPDF + Tesseract is fastest (2.4 s) and has the lowest character error
  rate (5.5%), with only slightly higher WER (7.1%).
- Explicit Docling Tesseract was slower *and* had double the WER of auto;
  keep `auto`/`rapidocr` as the default and treat explicit `tesseract` as a
  compatibility fallback.
- RapidOCR-Torch is much slower on CPU and offers no accuracy gain on this
  sample; ONNX RapidOCR is preferred.

## 3. Retrieval A/B and local models

Vault: four public materials (worksheet, bpb issue pp. 5–8, textbook unit
pp. 13–17, curriculum pp. 16–17) = 31 chunks. Questions: 18 positive
answerable questions with expected pages + 4 negative questions
(`expect_none`). Each mode was run through `lore eval --json`.

| Mode | Recall@5 | Recall@10 | MRR | Negative correct | Wall time |
| --- | ---: | ---: | ---: | ---: | ---: |
| Keyword only (`--no-rerank`) | 0.944 | 0.944 | 0.907 | 3/4 | 0.17 s |
| Keyword + rerank | 0.944 | 0.944 | 0.944 | 3/4 | 12.8 s |
| Hybrid embedding (`--hybrid --no-rerank`) | 1.000 | 1.000 | 0.972 | 3/4 | 3.2 s |
| Hybrid + rerank (`--hybrid`) | 1.000 | 1.000 | 1.000 | 3/4 | 31.2 s |

- Embedding 31 chunks with installed **Qwen3-Embedding-4B-Q4_K_M** took 41.5 s
  (2560 dims) on this machine.
- Hybrid retrieval (Qwen3-Embedding 4B + keyword fusion) closed the keyword
  miss for a paraphrased question without needing reranking; it is the best
  quality/latency trade-off (current app default when vectors exist).
- The installed **qwen3-reranker-0.6b-q8_0** improved ordering (keyword MRR
  0.907→0.944; hybrid MRR 0.972→1.000) on this 31-chunk corpus. It costs ~10×
  wall time including a cold server start. After the later `0.05` abstention
  floor and 4000-character document window on the 2026-12-29 40-question German
  eval, hybrid+rerank leads (recall@5 1.000, MRR 0.9865, negatives 3/3;
  keyword+rerank 1.000 / 0.9730) over hybrid without rerank (recall@5 1.000,
  MRR 0.9595, negatives 1/3), so search reranks by default when the configured
  reranker is installed. On the 51-query English materials suite both rerank
  modes reach recall@5 1.000 / MRR 0.9787 / negatives 4/4.
- One negative question ("Welche Note bekommt man für gute mündliche
  Mitarbeit?") retrieves passages in every mode because its content words
  appear individually and dense similarity finds the education domain; the
  other three negatives return no hits. This is a known limitation of
  single-threshold retrieval, not a regression.
- **Caption model check:** installed **Qwen3-VL 8B** captioned two izpb page-45
  chart crops in 21.1 s (~10.5 s/figure). The first (bar chart of remittances)
  was accurate and included numbers; the second was vague ("shares of
  something, presumably population/resource") and missed the chart's actual
  remittance-to-GDP measure. Treat AI captions as reviewable drafts, not
  ground truth.

## 3b. Half-page validation (repeat with floor(N/2) pages per case)

After the fixes above, every extraction case was repeated with **half as many
pages** (first contiguous half of the tested range, minimum one page) to check
that partial-range behaviour stays consistent: partial-import bookmarks,
running-header page numbers, chapter assignment, figures and health warnings
must not depend on processing the full range. Full raw table:
[half-page validation report](benchmarks/extraction-halfpages-report-2026-12-18.md).

| Case (half range) | Docling s / chars-per-page / headings / figures / chunks | PyMuPDF s / chars-per-page / headings / figures / chunks |
| --- | --- | --- |
| textbook pp. 13–14 | 14.1 / 1907 / 1 / 4 / 2 | 4.8 / 2041 / 7 / 4 / 7 |
| bpb Parlament pp. 5–6 | 7.6 / 5548 / 4 / 1 / 6 | 1.0 / 5709 / 4 / 1 / 6 |
| Curriculum Englisch p. 16 | 6.1 / 3443 / 0 / 0 / 2 | 0.35 / 3528 / 0 / 0 / 2 |
| Byzanz pp. 13–14 | 8.8 / 3553 / 0 / 1 / 3 | 1.3 / 2398 / 0 / 1 / 2 |
| Pintrich p. 2 | 8.7 / 2732 / 1 / 0 / 2 | 0.7 / 2852 / 0 / 0 / 2 |
| Felten p. 9 (1 landscape page) | 19.2 / 4479 / 3 / 0 / 5 | 7.7 / 4551 / 0 / 0 / 2 |
| Grammar in Use p. 11 | 6.2 / 1983 / 0 / 0 / 1 | 0.4 / 1961 / 0 / 0 / 1 |
| Scanned genealogy p. 1 | auto 16.2 / tesseract 14.5 / rapidocr 15.9 s | 7.1 s |
| bpb Ländliche Räume p. 9 | 7.5 / 3746 / 1 / 2 / 3 | 1.3 / 3956 / 1 / 2 / 3 |

Consistency checks passed:

- Partial textbook range (`pp. 13–14`) still resolves its real bookmark chapter
  (`chapters=1`) and printed pages `2/2`; bpb Parlament `2/2`, curriculum
  `1/1`, bpb Ländliche `1/1`, Felten `1/1`.
- bpb Parlament, curriculum and Ländliche half runs have no printed-page or
  spread warnings; only expected low-severity mid-sentence notices where
  chunks intentionally split at page boundaries.
- **Regression caught by this pass:** a one-page landscape range of the Felten
  book was still flagged `possible_spreads` because the landscape-format guard
  required at least two pages. Fixed the guard (`landscape.len() * 2 >=
  labels.len()`) and added a unit-test case; the rerun shows only mid-sentence
  warnings.
- OCR variants on scanned genealogy p. 1 again converge to the same Tesseract
  fallback text (~15–16 s docling, ~7 s PyMuPDF), matching the full two-page run.
- Visual crop checks from the main pass (izpb p. 9 photo pair, p. 45 bar chart,
  worksheet portrait) remain clean; half-range figure counts are consistent
  with the pages included (textbook 4, bpb Parlament 1, Byzanz 1, Felten 0 due
  to page image only, Ländliche 2).

## Rescue OCR benchmark (2026-12-29, M1 Pro, temporary copies)

Real German textbook pages 15, 40 and 202 were transcribed with both models.
All outputs were compared visually against rendered page images and by token
coverage against baseline OCR; pages were processed with deterministic
`temperature=0`.

| Page | Baseline issue | PaddleOCR-VL 1.6 | Qwen3-VL 8B | Outcome with new gate |
|---|---|---|---|---|
| 15 | layout_fragmented, poster OCR garbage | 12 s, 3,360 chars; omitted `Internettipp` margin block, kept line-wrap hyphens; coverage 0.862 tokens / 0.787 kinds | 103 s, 3,603 chars raw (3,561 cleaned); captured sidebar and headings; coverage 0.917 / 0.873 | Paddle rejected → CLI retries Qwen → rescued in 91 s total |
| 40 | reading_order | 11–15 s, 2,312 chars; omitted photo caption, kept hyphenation; coverage 0.828 / 0.748 | 77 s, 2,677 chars; captured caption/headings, joined hyphenated lines; coverage 0.991 / 0.986 | Paddle rejected by coverage; Qwen accepted |
| 202 | nearly blank divider; baseline OCR only `Tyrann?` (7 chars) | 7 s, 41 chars `7. Fallbeispiel - Held oder Tyrann? 1827.` | 30 s, 37 chars `# 7. Fallbeispiel – Held oder Tyrann?` | Paddle accepted (sparse-baseline rule) |

Keywords: PaddleOCR-VL 1.6 is 3.5–6× faster and useful as a first pass, but
omits margin/caption blocks on complex layouts; the coverage gate + Qwen helper
fallback prevents quality loss. Qwen3-VL produces complete, structured
Markdown. Earlier 0.1-sampling runs were non-deterministic (Paddle randomly
included/dropped the page-40 caption and changed dates), which motivated
deterministic OCR.

## 4. Known limitations / not covered in this pass

- No full 292-page textbook run; benchmarks used representative 2–5 page ranges
  plus the full 68-page izpb 334 run.
- TableFormer `accurate` vs `fast` is not exposed as a CLI/app benchmark switch,
  so only the default accurate mode was measured.
- OCR engines were compared quantitatively on a clean synthetic scan; the real
  diagram scan exercised fallback behaviour, where every Docling variant ended
  up using Tesseract.
- Docling still flattens short form-field columns into run-on text on simple
  portrait layouts; PyMuPDF can be preferable there.
- Mid-sentence unit warnings remain low-severity and depend on chunk size
  boundaries; they are reported rather than hidden.
