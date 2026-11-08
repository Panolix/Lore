# Lore status

Snapshot: v0.2, November 2026. Windows is the tested machine. The fixed profile
is an RTX 4090 with a 21 GB VRAM budget.

## Works

- Vault as plain files, with `vault.json` and per-book `book.json` as the master
  copy. `lore rescan` rebuilds the database.
- PDF extraction through PyMuPDF: blocks with geometry, page images, figure
  crops, repeated margin removal with a warning, font-size headings, PDF page
  labels and outline, OCR fallback at 300 dpi.
- Content-addressed units, corrections overlay with conflict reports, and a
  text hash beside every vector.
- Whole-word exercise/solution/vocabulary/assessment classification; numbered
  bodies are exercises even when the heading is generic.
- Keyword search, embeddings, hybrid retrieval and cross-encoder reranking.
- One llama.cpp router with per-model presets, two-model memory limit, context
  and KV settings, prefixes, MTP and reasoning control.
- Data-file model catalog with two models per role, pinned revisions (where
  known), optional SHA-256 verification and resumable downloads.
- Review queues for captions and summaries; AI text is labelled, editable and
  preserved across regeneration.
- Compact Library with one collapsible sidebar (Materials/Areas/Tags) and a
  detail pane, five-size type scale, shared buttons and a consistent selected
  state.
- Read-only MCP with materials, search, units, pages, outlines, figures,
  summaries and topics.

## Thin or missing

- Only PDFs are ingested. Word, PowerPoint, images and tables need Docling or a
  similar backend.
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
- `lore caption` and `lore summarize` keep working through the router, but the
  background ingest thread still starts a single-model server for automatic
  embedding.
- The local evaluation set is still synthetic; real-book gold questions are the
  next quality gate.

## Real-book check (8 November 2026)

A 24-page sample of a scanned English textbook (Cornelsen, grade 9) was ingested
with Tesseract OCR at 300 dpi:

- 24 pages, 41,770 characters, 41 units, no full-page false figures
- printed-page offset detected as −2 and applied to 22 pages
- health report: 1 page with too little text, 1 low-confidence OCR page, 1 tiny unit
- 10 real gold questions: keyword recall@5 1.00, recall@10 1.00, MRR 1.00
- OCR text is usable for search but still noisy on image-heavy pages; this is the
  baseline before Docling/PaddleOCR-VL.

The complete 252-page book was then ingested in one run:

- 252 pages, 830,855 characters, 483 units
- 250 of 252 pages have a printed page number; no landscape/spread pages
- health: 1 page with too little text, 7 low-confidence OCR pages, 11 tiny units
  and 6 oversized units
- 10 questions on the full book: keyword recall@5 0.90, recall@10 0.90, MRR 0.72
- 229 rule-based curriculum tag candidates (many vocabulary sections; the queue
  needs filtering or book-level tag suggestions before it feels small)
- no figure crops: this scan is one full-page image per page, which is kept as
  the page image and deliberately not duplicated as a figure.

## Verify it yourself

1. Put one real grade 7 book in a vault.
2. `lore add` it, then `lore rescan`.
3. Check `book.json`, `chunks.jsonl` and `figures.json`.
4. Run `lore models pull --recommended`, `lore embed`, `lore eval --hybrid`.
5. Connect opencode or Claude Desktop and ask 20 real questions.

If most answers cite the right page and section, the architecture is holding.
If not, the failures point at extraction, classification or retrieval, in that
order.
