# Lore status

Snapshot: v0.2, November 2026. Windows is the tested machine. The fixed profile
is an RTX 4090 with a 21 GB VRAM budget.

## Works

- Vault as plain files, with `vault.json` and per-book `book.json` as the master
  copy. `structure.json` records chapter boundaries and is editable in the
  book's Structure tab; `lore rescan` rebuilds the database.
- PDF extraction through PyMuPDF: blocks with geometry, page images, figure
  crops, repeated margin removal with a warning, font-size headings, PDF page
  labels and outline, OCR fallback at an adaptive 150–300 dpi.
- Optional Docling extraction (`--extractor docling`) adds real reading order,
  heading labels and table rows, and is the default (`auto`) when Docling is
  installed. Pages Docling cannot read (the dense dictionary pages) are retried
  with Tesseract per page, so no page is stored empty. The PyMuPDF + Tesseract
  path remains available; both write the same book contract. See
  `docs/EXTRACTION_BAKEOFF.md`.
- Saved per-book extractor overrides in `book.json` and **Edit details**.
  Re-extraction uses the book's choice before the vault default; rescans and
  export/import preserve it. **Use vault default** clears the override.
- OCR reads Tesseract TSV as UTF-8 and preserves Tesseract's block/paragraph
  order, so German umlauts, ß, curly quotes and two-column grammar tables stay
  readable. Tesseract's own paragraph groups become blocks instead of a global
  y-sort that interleaved columns. Lines that still span both columns are split
  at the gutter, and adjacent table paragraphs are emitted left column first.
  TSV is parsed without CSV quote rules, so a quotation mark in one word cannot
  swallow the following rows.
- A Tesseract run that succeeds with no words (a photo or blank page) produces
  no OCR text. It no longer falls back to PyMuPDF OCR, which turned full-page
  photos into lines of random characters; the page image is kept.
- Content-addressed units, corrections overlay with conflict reports, and a
  text hash beside every vector.
- Whole-word exercise/solution/vocabulary/assessment classification; numbered
  bodies are exercises even when the heading is generic.
- Keyword search, embeddings, hybrid retrieval and cross-encoder reranking.
  Qwen3-Embedding 4B is downloaded and selected: 460 vectors in 16.7 seconds,
  2560 dimensions, hybrid MRR 0.94 on the full-book set. The installed 0.6B
  reranker did not improve that set, so rerank is opt-in by default.
- GUI search/model loading and reranking run on a dedicated worker with a warm
  router, a read-only SQLite connection per request, busy feedback and repaint
  notifications. Query/filter/mode edits, vault/model changes and library reloads
  invalidate old hits and errors. Model reset/deletion is serialized after any
  active search, and keyword fallback remains available when models fail.
- One llama.cpp router with per-model presets, two-model memory limit, context
  and KV settings, prefixes, MTP and reasoning control.
- Native actual-model smoke verifies Qwen3-Embedding 4B plus the installed 0.6B
  reranker: warm-up, navigation during loading, repeated router/child reuse and
  process cleanup. Isolated synthetic material only; no new quality comparison.
- Dense hybrid scoring streams borrowed SQLite vectors into bounded top-k hits.
  The 10,000-vector debug fixture improved ~4× with far lower test-process peak
  memory; weights/candidate budget unchanged. ID ties and fallback limits are
  deterministic/bounded. See `docs/PERFORMANCE.md` for measurements and limits.
- Search query edits through native accessibility `SetValue` now work, including
  clearing/single-line normalization and stale-result invalidation.
- Catalog clustering caches titles and uses exact frequency bounds/banded edit
  distance, preserving legacy groups/citations. The 1,000-topic debug build is now
  ~206 ms (from 15.6 s), rebuild ~215 ms; progress/cancellation works during grouping.
- GPU semantic curriculum candidates use fresh context/passage vectors plus
  bilingual concept queries, with model provenance and cited passages in Review.
  Human decisions remain authoritative; no automatic approval or index replacement.
  Native menu/CLI and a five-reference GPU smoke pass; wider quality testing remains.
- Background catalog load/build/merge/undo and topic synthesis, serialized on
  one desktop worker. Review/reload requests coalesce behind the active writer.
  Busy feedback and cached catalog/override UI state replace per-frame file reads.
  Unchanged overviews retain AI provenance; changed references drop stale synthesis.
- Native Windows UI Automation smoke passed on a synthetic two-book vault:
  catalog Build → Merge → Undo (3 → 2 → 3 topics) and background keyword search.
  Shared buttons/navigation/tabs/book cards report enabled state independently
  from selection; headless regression tests cover these accessibility controls.
- Data-file model catalog with two models per role, pinned revisions (where
  known), optional SHA-256 verification and resumable downloads.
- Review queues for captions and summaries; AI text is labelled, editable and
  preserved across regeneration.
- Compact Library with one collapsible sidebar (Ctrl+B): Library, Search and
  Review stay visible, secondary tools sit in a collapsible Tools group, and a
  narrow icon rail gives the content the full width. Re-extract from the book
  menu.
- Book detail starts on a page reader at the first unit: previous/next page,
  scan and printed page numbers, the page image and the OCR text. The page
  image opens at full size in the system viewer.
- Search citations show scan and printed page on separate lines; the page image
  can be opened at full size in the system viewer.
- Re-extraction keeps the book's existing language and tags; `lore add --force`
  no longer relabels an English textbook with the vault's German default.
- Suggestions default to heading matches, hide text-only matches behind an
  "All matches" tab, filter by book, and can approve or reject the visible set
  in bulk.
- Read-only MCP with materials, search, units, pages, outlines, figures,
  summaries and topics.

## Thin or missing

- Only PDFs are ingested. Word, PowerPoint and image files still need a backend
  wrapper. Docling is now the default extractor when installed
  (`docs/EXTRACTION_BAKEOFF.md`): better table structure and reading order, about
  twice the wall time of Tesseract on a 4090. Dense dictionary pages, which
  Docling drops entirely, fall back to Tesseract per page. PaddleOCR-VL is still
  untested.
- German OCR needs the `deu` pack. The sidecar falls back to English with a
  warning if it is missing; run `scripts/fetch-tessdata.ps1` once.
- Spread splitting is not finished. The health report flags landscape pages
  that may be spreads. Printed-page citations and exercise labels are stored
  when the PDF labels or OCR margins provide them; a per-book offset fills gaps
  when several pages agree.
- Curriculum import, lexical and model-based similarity suggestions exist;
  validated model re-ranking and curriculum-node search filters remain open.
- The local assistant writes metadata proposals and the app's Review screen
  approves or rejects them. Tag suggestions and curriculum import also work in
  the GUI; the CLI remains available for automation.
- Export/import bundles exist; installers and per-system sidecar bundles do not.
- Some file inspection and per-frame model stats still run on the UI thread;
  search/model loading and catalog work are off-thread. Cancellation is between
  blocking operations: a replacement search or model
  reset/deletion waits for the current model request to finish or time out.
- Native keyword/catalog and actual embedding/reranker warm-up checks pass, plus
  synthetic 100-book UI/scaling probes. This is not a quality evaluation or proof
  of native inference speed on large real vaults. Helper/vision/synthesis is still
  unverified: no complete catalogued helper/projector set was installed.
  Headless extractor tests cover the selector, not the full metadata dialog.
- The 1,000-topic build bottleneck is reduced to ~206 ms without changing groups.
  Dense scans remain linear, and catalog rendering still lays out all cards.
- Quality is the priority: use the 4090 for model work where it improves results,
  not CPU-only/smaller defaults for speed. Current models are baselines, not proven
  global best choices. Ranked semantic candidates need review; raw cosine cutoffs
  are not confidence probabilities. Larger/precision-model and negative-case
  comparisons are still needed before changing defaults.
- Catalog serialization is per desktop instance, not a cross-process CLI lock.
  Generated files are individually atomic, not one multi-file transaction.
- `models.json` uses `revision: "main"` and no SHA-256 for the default entries
  until a trusted download is verified with `lore models verify` and pinned.
- The Qwen3-Reranker 4B GGUF download currently returns HTTP 401. The 0.6B
  fallback is installed but scored lower than hybrid order on the full book
  (MRR 0.90 vs 0.94), so the app starts with rerank off.
- `lore caption` and `lore summarize` keep working through the router, but the
  background ingest thread still starts a single-model server for automatic
  embedding.
- The fixture evaluation set is still synthetic. The real-book set now has 16
  questions across all four units and the grammar file.

## Real-book check (8 November 2026)

A 24-page sample of a scanned English textbook (Cornelsen, grade 9) was ingested
with Tesseract OCR at 300 dpi:

- 24 pages, 41,770 characters, 41 units, no full-page false figures
- printed-page offset detected as −2 and applied to 22 pages
- health report: 1 page with too little text, 1 low-confidence OCR page, 1 tiny unit
- 10 real gold questions: keyword recall@5 1.00, recall@10 1.00, MRR 1.00
- OCR text is usable for search but still noisy on image-heavy pages; this is the
  baseline before Docling/PaddleOCR-VL.

The complete 252-page book was then ingested in one run, then re-OCR'd after
the German pack and layout fixes:

- 252 pages, 673,603 characters, 460 units
- 250 of 252 pages have a printed page number; no landscape/spread pages
- OCR `deu+eng` at an adaptive 150 dpi (the scan's native image is 72 dpi at the
  PDF page size), 13 minutes on one Tesseract core
- health: 4 pages with too little text (cover, blank, and two full-page photo
  pages 10/11), 4 low-confidence pages, 8 tiny units and 0 oversized units
- no mojibake, no replacement characters and no raw TSV rows; German umlauts,
  ß, curly quotes and the pound sign survive. Dictionary forms such as
  `Verkäufer/in` are indexed as `Verkäuferin`, so the obvious search works.
- 16 questions across all four units and the grammar file: keyword recall@5
  1.00, recall@10 1.00, MRR 0.95; hybrid recall@5 1.00, recall@10 1.00, MRR 0.94;
  hybrid + 0.6B rerank recall@5 0.94, recall@10 1.00, MRR 0.90
- 25 book-level curriculum tag candidates; the app shows the 12 heading matches
  by default and hides text-only matches behind "All matches"
- Qwen3-Embedding 4B embedded 460 units in 16.7 seconds (2560 dimensions);
  hybrid retrieval reaches MRR 0.94. The 4B reranker download is unavailable
  (401), and the 0.6B fallback is worse than hybrid order, so rerank is opt-in.
- no figure crops: this scan is one full-page image per page, which is kept as
  the page image and deliberately not duplicated as a figure.
- unit boundaries for this book are recorded in `structure.json` (Unit 1
  Australia, Unit 2 Relationships, Unit 3 Big dreams, Unit 4 Connecting in
  English, Skills File, Grammar File, Vocabulary, Dictionary), so citations do
  not inherit the "Unit 4" entry from the contents page and a forced re-extract
  keeps them. Automatic unit-opener detection is still future work.

## Verify it yourself

1. Put one real grade 7 book in a vault.
2. `lore add` it, then `lore rescan`.
3. Check `book.json`, `chunks.jsonl` and `figures.json`.
4. Run `lore models pull --recommended`, `lore embed`, `lore eval --hybrid`.
5. Connect opencode or Claude Desktop and ask 20 real questions.

If most answers cite the right page and section, the architecture is holding.
If not, the failures point at extraction, classification or retrieval, in that
order.
