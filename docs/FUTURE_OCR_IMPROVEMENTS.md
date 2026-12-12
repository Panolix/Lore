# Future OCR and extraction improvements

This note tracks follow-up improvements identified during real-world verification
across scanned/OCR'd PDFs (`textbook-scanner` / RapidOCR), born-digital PDFs,
PowerPoint decks (`.pptx`), and Word documents (`.docx`).

## Already shipped in `v1.2.0`

- Auto-detection of scanned/hidden-OCR PDFs (`_is_scanned_ocr_pdf`) enabling
  `force_full_page_ocr` cleanly instead of trusting noisy or hidden PDF text layers
- Cropped PDF figure extraction (`_collect_pdf_pictures` +
  `_render_docling_pdf_pictures`) with figure captions attached
- Margin fallback printed-page recovery (`detect_printed_page` over PyMuPDF blocks)
- Preserved Docling `title` and `section_header` structure while filtering TOC pages,
  quoted excerpts, URLs, halftone cover noise (`_is_ocr_noise_block`), and
  numbered exercise sentences mistaken for headings
- Cross-line and cross-block hyphen healing (`Pots-\ndamer` → `Potsdamer`,
  `Baden-\nWürttemberg` → `Baden-Württemberg`)
- German (`du`/`ihr`) and English imperative exercise splitting, `Review Questions`
  classification, and separating `Overview` / `Übersicht` sections from `table` chunks
- Graceful skipping of vector/DrawingML shapes without raster pixels in
  `save_material_media` for `.pptx` and `.docx` imports

## Planned follow-up items

### 1. Wire `ocr_model` (`paddleocr-vl-1.6-q8` / VLM fallback) into extraction

- **Current state:** [`config.ocr_model`](../crates/lore-core/src/config.rs)
  (`paddleocr-vl-1.6-q8`) is registered in [`models.rs`](../crates/lore-core/src/models.rs)
  and recommended by `lore init`, but PDF/image extraction currently only runs
  Docling (`rapidocr`, `rapidocr-torch`, or `tesseract`) or PyMuPDF + Tesseract.
- **Next step:**
  1. Add an optional VLM OCR pass in `lore-extract` / `lore-infer` (using the
     configured `ocr_model` or `helper` vision model via `llama-server`).
  2. Trigger it selectively on dense/collage pages or blocks flagged as
     low-confidence / interleaved rather than slowing down clean prose pages.
  3. Benchmark latency vs. accuracy on double-column textbook spreads before changing defaults.

### 2. Region-level re-OCR / word-box line sorting for interleaved inset boxes

- **Observed issue:** On dense textbook spreads with narrow margin glossary boxes
  or inset callouts alongside body columns, RapidOCR's region recognizer can merge
  adjacent lines horizontally (e.g. interleaving phrases from two wrapped lines
  into one block).
- **Next step:**
  1. When a Docling text block overlaps horizontally with a nearby margin/glossary
     box or shows implausible horizontal line jumps, split using word-level boxes
     or crop the bounding box and re-OCR that region independently at higher DPI.
  2. Emit margin glossary definitions (`*:` callouts) as separate blocks tied to the
     closest matching term rather than splicing mid-sentence.

### 3. Context-aware OCR post-correction without breaking code/STEM tokens

- **Observed issue:** RapidOCR occasionally drops spaces before capitalized nouns
  (`DerVietnamkrieg`, `Gründung derNATO`) or drops opening `„` quotes on scanned
  prose (`Hamsterfahrten"`).
- **Next step:**
  1. Keep naive `aA → a A` regex splitting **disabled** so CamelCase identifiers
     in technical/STEM materials (`JavaScript`, `PowerPoint`, `PyTorch`, `onClick`)
     are never corrupted.
  2. Optionally add a dictionary- or helper-model-assisted pass scoped strictly to
     running prose paragraphs (skipping code spans, formulas, URLs, and table cells),
     plus balanced German/English quotation restoration only when pixel/context
     evidence supports it.

### 4. Real-world complex Office (`.pptx` / `.docx`) evaluation corpus

- **Observed scope:** End-to-end verification in `v1.2.0` covered clean
  multi-slide `.pptx` and multi-section `.docx` fixtures; heavy real-world decks
  with grouped SmartArt diagrams, embedded vector charts, speaker notes, and
  multicolumn handouts still need systematic validation.
- **Next step:**
  1. Build a small synthetic + real anonymized `.pptx`/`.docx` evaluation set under
     `eval` rules (keeping private material outside Git).
  2. Verify speaker notes handling, slide-title fallback when slides lack formal
     title placeholders, and chart/SmartArt rendering under LibreOffice/Docling.
