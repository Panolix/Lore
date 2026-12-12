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
  `save_material_media` for `.pptx` and `.docx` imports (while keeping existing
  headless LibreOffice slide rendering in `_render_pptx_with_libreoffice`)

---

## Prioritized roadmap for next cycle

### Priority 1 — Stage 2 cropped-region VLM OCR fallback (`lore-infer` + `lore-extract`)

- **Current state:** [`config.ocr_model`](../crates/lore-core/src/config.rs)
  (`paddleocr-vl-1.6-q8`, currently pinned in [`models.json`](../crates/lore-core/assets/models.json)
  to `minimalifestyle/paddleocr-vl-1.6-q8-gguf` + `mmproj`) is registered in the
  catalog and recommended by `lore init`, while `llama-server` lifecycle, API key
  handling, and GPU offload live in Rust (`lore-infer`). PDF/image extraction still
  only runs Docling (`rapidocr`, `rapidocr-torch`, `tesseract`) or PyMuPDF + Tesseract.
- **Recommended design (2-stage cropped regions, not full-page prompts):**
  1. Keep Docling CUDA (`rapidocr-torch`) as fast Stage 1 layout + baseline OCR
     (`~2.5s/page`).
  2. Add a post-extraction Rust pass in `lore-extract` calling `lore-infer`'s
     `llama-server` **only on flagged blocks/regions** cropped at ~300 DPI from
     the source page image (e.g., low OCR confidence, overlapping margin/callout
     bounding boxes, horizontal line-jump anomalies, or suspicious fused tokens).
  3. Match element prompts explicitly to the model/template being tested (e.g.,
     PaddleOCR-VL GGUF element prompts such as `OCR:`, `Table Recognition:`,
     `Formula Recognition:` at `--temp 0`, verifying `llama.cpp` Unicode smart-quote
     handling).
  4. **Head-to-head bakeoff before choosing defaults:** Benchmark
     `paddleocr-vl-1.6-q8` (0.9B, 100+ languages), the already-installed
     `qwen3vl-8b-instruct-q4`, and optionally `MiniCPM-OCR 1.0` (1.3B, official GGUF
     + 4x `mmproj` + optional DSpark draft) specifically on **German + English
     dual-column textbook spreads** — verify MiniCPM-OCR's German umlaut/ß
     accuracy carefully since its primary headline focus is Chinese/English.

### Priority 2 — `XY-Cut++` reading order + complex `.pptx` / `.docx` structure

- **Reading order across margin callouts (`XY-Cut++`, `arXiv:2504.10258`):**
  1. Pre-mask spanning titles, figures, tables, and narrow sidebar/glossary boxes
     (`*:`) before recursively splitting body columns, then reinsert them at their
     logical Y-position or as distinct sidebar blocks instead of interleaving into
     bullet lists.
  2. Note that reading-order sorting fixes **inter-block interleaving**, whereas
     **intra-block horizontal line fusion** (two wrapped lines merged inside one
     Docling block) requires Priority 1's 300 DPI region crop + VLM re-OCR.
- **PowerPoint speaker notes & slide titles:**
  1. Parse `<p:notesSlide>` XML (`ppt/notesSlides/notesSlide*.xml`) directly from
     `.pptx` zip archives, stripping slide-number and `"Click to add notes"`
     placeholder boilerplate so presenter notes are preserved cleanly. Decide
     explicitly whether speaker notes become a slide subsection (`kind = "explanation"`
     / labeled provenance) or a new `kind` wired through CLI/GUI/MCP filters.
  2. Add a fallback title selector for slides lacking a formal title placeholder:
     pick the largest top-third non-logo text box when short enough to be a title.
  3. Keep headless LibreOffice PDF slide rendering (`_render_pptx_with_libreoffice`)
     for visual SmartArt/chart slides, and optionally discover/crop chart regions
     into `figures/` for VLM captioning alongside a real-world `.pptx`/`.docx`
     evaluation corpus (kept outside Git for publisher data).

### Priority 3 — Scoped prose OCR post-correction (no destructive regexes)

- **Keep disabled:** Naive `aA → a A` CamelCase splitting (breaks CS/STEM terms
  like `JavaScript`, `PowerPoint`, `PyTorch`, `onClick`) and greedy odd-count
  quote restoration (fails when two closing quotes occur in the same string, e.g.
  `Trümmerfrauen" und Hamsterfahrten"`, and risks guessing wrong word boundaries).
- **Safe optional prose cleanup before Stage 2 VLM fallback:**
  1. Apply a closed-class German/English function-word prefix splitter
     (`der`/`die`/`das`/`dem`/`den`/`des`/`im`/`am`/`zum`/`zur`/`vom`/`the`/`and`/`of`/`in`
     + capitalized noun or ALL-CAPS acronym such as `DerVietnamkrieg`, `derNATO`,
     leaving noun+noun merges like `BegriffEiserner` to Stage 2 VLM re-OCR).
  2. Scope strictly to `ocr_used` body prose — never run it on born-digital PDFs,
     `.pptx`/`.docx`, tables, URLs, formulas (`$...$`), code spans, or STEM allowlist
     tokens (including mixed brands like `InDesign`).
