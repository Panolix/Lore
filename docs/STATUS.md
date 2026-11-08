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
  installed. The PyMuPDF + Tesseract path remains available and is still better
  for dense dictionary pages; both write the same book contract. See
  `docs/EXTRACTION_BAKEOFF.md`.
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
- One llama.cpp router with per-model presets, two-model memory limit, context
  and KV settings, prefixes, MTP and reasoning control.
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
  twice the wall time of Tesseract on a 4090, and still worse for the dense
  dictionary. PaddleOCR-VL is still untested.
- German OCR needs the `deu` pack. The sidecar falls back to English with a
  warning if it is missing; run `scripts/fetch-tessdata.ps1` once.
- Spread splitting is not finished. The health report flags landscape pages
  that may be spreads. Printed-page citations and exercise labels are stored
  when the PDF labels or OCR margins provide them; a per-book offset fills gaps
  when several pages agree.
- Curriculum import and rule-based tag suggestions exist; embedding similarity
  and model re-ranking are not wired in yet.
- The local assistant writes metadata proposals and the app's Review screen
  approves or rejects them. Tag suggestions and curriculum import also work in
  the GUI; the CLI remains available for automation.
- Export/import bundles exist; installers and per-system sidecar bundles do not.
- The app still runs some inspection work on the UI thread; a slow first search
  can freeze the window while a model loads.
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
