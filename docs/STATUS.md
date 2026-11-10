# Lore status — 10 November 2026

v1.0 private local desktop knowledge-base builder. Windows is the tested development
machine; the workstation is a Ryzen 7 7800X3D / 32 GB RAM / RTX 4090. See `PRODUCT.md` for the teacher/agent
workflow and `PLAN_STATUS.md` for the single active backlog.

## Implemented

- Local file-master vault, content-addressed units, corrections, chapter structure,
  page/printed citations, rebuildable SQLite FTS/vector cache and CLI/MCP source access.
- PDF extraction: Docling when available, PyMuPDF/Tesseract alternative and per-book
  choice. Preserved page images, available figure crops, blocks/geometry and table text.
  Non-table PDF pages with poor Docling coverage versus the native text layer retry
  with Tesseract; structured table pages are left to Docling.
- Native Docling DOCX/PPTX/single-image ingestion, original source extensions and
  raster pictures/native table structure. GUI picker/drop, typed source citations,
  source-aware reader labels and legacy read-only cache compatibility.
- Provenance-linked media context for every passage kind; source block IDs and
  native figure/caption refs survive cache rebuilds, review and portable bundles.
- Independent graphic-only media discovery; full table Markdown/cells and actual
  original-resolution image bytes through CLI JSON and native MCP image blocks.
  Explicit association types, pagination, bounded responses and missing-media errors.
- Deterministic media briefs in search/unit/page results: caption, table shape/preview
  and nearby text, with no unreviewed AI interpretation.
- Opt-in Docling OCR engine choice (`auto`, `rapidocr`, `rapidocr-torch`,
  `tesseract`) in config/CLI/GUI, with language-aware RapidOCR selection and
  recorded requested engine/device/runtime in `meta.json`. Default stays `auto`.
- Optional reviewed media descriptions for figure crops, page images and maps:
  drafts are model-labelled in `media_descriptions.json`, approved separately,
  and never replace source captions/cells. Tables use extracted cells instead.
  External/human reviewed text can be supplied without downloading a local helper.
  Media drafts also appear in the desktop Review queue with source-image preview,
  Approve/Edit/Open-source actions and the same background writer.
- Official Qwen3-VL 8B is the recommended local helper/vision model, pinned to
  the official GGUF revision/hashes and installed locally. A nine-image demo
  benchmark (maps, drawings, a framed portrait, a text-only excerpt, a cartoon,
  Versailles and a worksheet) found usable descriptions, but the portrait
  pose/crown is still misread; descriptions remain review-only drafts. The 27B is
  an optional, non-downloaded quality candidate; its comparison is open.
- Keyword/hybrid search and optional reranking off-thread with a persistent router.
  MCP search is keyword by default and accepts opt-in `hybrid`; the model starts
  lazily and the 0.45 no-keyword gate applies.
- GUI subject/grade/material-type filters and approved curriculum/node material
  filters in GUI/CLI/MCP; CLI/MCP taxonomy lookup.
  Subtrees include descendants; unreviewed candidates are not material membership.
- Library virtual subject/grade categories for folder-like browsing and upload
  prefill; category-scoped export and agent filters avoid sending all grades.
- Reviewable tags/semantic candidates, metadata proposals, captions and summaries;
  compact page reader, background catalog and merge/undo.
- Background material, Review and Health inspection with corrupt-file warnings;
  saved structure determines reader opening, including non-English chapters.
- Preserved failed/missing startup locations and recovery controls; local logs/panic hook.
- Bulk approval confirmation with embedding-only exclusions; journaled proposal
  approval prevents a failed final decision write from allowing blind reapplication.
- One FIFO background vault-write worker for Review approvals/edits, book-detail
  figure/summary actions, Settings rescan and keyword-index rebuild; stale events
  are rejected and the UI stays responsive. Rescan preserves unchanged embeddings
  and reports partial work.
- Interrupted proposal recovery card with Retry/Dismiss in the desktop Review screen
  and `lore proposals recover`; interrupted import journal with `lore import-recover`
  and startup diagnostics. Catalog/override writers use a cross-process lock.
- Model startup uses a temporary key file instead of a command-line key, `--port 0`
  with authenticated health discovery, preserved failure logs and a Glow renderer
  fallback if WGPU initialization fails.
- Bounded off-thread image previews, 64 MiB texture LRU and file/reload invalidation.
- Pinned catalog weights/projectors, corrected sources/filenames, isolated projectors.
- Portable bundles with complete checksums, nested files, curriculum definitions,
  solution links, staged replacement and handled-failure master-folder rollback.
- Reproducible Windows portable packaging script and a locally smoke-tested
  release-candidate zip; PyMuPDF licensing still blocks public redistribution.
- Evaluation supports negative cases, scan/printed page modes, ranges and validated gates.

## Not yet complete

Office/image import and actual source-media delivery are implemented. Native
references and positional context connect knowledge units to tables/graphics;
positional associations are not proof of required task context. The real English 9
set was validated for retrieval and absent-topic behavior; broader lesson-task
selection, multi-page exercise/table context and visual interpretation still need
validation. Whole-slide previews/vector rendering, legacy Office and multi-frame
images are not yet supported. Word uses document-order sections, not physical pagination.

Embeddings retrieve similar text, not tags/summaries or visual interpretations.
Automatic enrichment remains optional; visual understanding is required when the
lesson task depends on a map/diagram, with its provider/interface still to be chosen.

The OCR backend choice is implemented and was measured on synthetic pages plus
five forced-image demo pages (portrait/text, table, map, worksheet, painting).
`rapidocr-torch` gave the best text yield/map labels; the image-only painting
produced no invented text. Private scans, glossaries, table structure and full-
route retrieval validation remain required before changing the `auto` default.
See `OCR_TUNING.md`.

Native smoke covered startup with WGPU, the Glow fallback, Settings/Index rescan,
Search with media thumbnails, the Review recovery retry (it applied the proposal
and updated `book.json`) and media-description drafts with image previews. Broader
native confirmation/dialog coverage still relies on kittest tests. The background
worker keeps Review/rescan/index writes off the egui thread; imports are journaled
and recoverable but still not power-loss atomic. Public binary/installer
distribution remains blocked by the PyMuPDF/AGPL decision; the packaging script
produces a private release candidate only.

## Verification

Verified locally on Rust **1.99.1**:

- `cargo test --workspace --locked`: **249 pass, 2 ignored** on Windows (64 app, 14 CLI/MCP,
  144 core, 22 extraction, 5 inference). Ignored GPU/scaling probes were not run here.
- Python sidecar: **41 pass**.
- Tesseract **5.5.3** is installed in `%LOCALAPPDATA%\Tesseract-OCR` and selected
  through `LORE_TESSERACT`; 5.5.4 has no packaged Windows installer.
- Optional media-description CLI tested end-to-end on the demo map: external text
  could be stored as reviewed, appeared as `ai_description`, and rejected back to
  draft; reviewed descriptions are not overwritten by `media-describe --force`.
- Locked workspace clippy/all targets with `-D warnings`: pass.
- Workspace formatting and `git diff --check`: pass (only line-ending normalization notices).
- `cargo build -p lore-cli -p lore-app --locked`: pass; both debug binaries rebuilt.

Delivery checkpoint: **`ff13a64` Lore 1.0.0 private build**, **`a0e792c`
packaging/licensing**, **`a1336b7` MCP hybrid and 0.45 gate**, **`baac04b` media
Review queue**, **`8333a35` book-detail worker**, **`ca570ff`
reliability/OCR/hybrid validation**, **`94d5a63` embedding preservation**,
**`75e8844` off-thread vault writes/recovery**, **`6299ab1` Qwen3-VL 8B
default/blocking audit** and **`9186c7b` model-server hardening**, plus earlier
media checkpoints **`1a4d589`**, **`c054249`**, **`e3d7ae0`** and **`c52422d`**.
Local verification is below; remote CI follows the handoff docs commit.

Native Docling 2.149.0 synthetic checks passed: DOCX 434 chars/3 sections/2 units,
PPTX 161 chars/2 slides/1 unit, PNG 184 OCR chars/1 image/1 unit. Each retained a
raster figure; the PNG retained a preview. CLI re-extract/rescan and a bundle
roundtrip preserved formats and source citations. Isolated Windows reader checks
passed for Sections/Slides/Image tabs. See `FORMATS.md` for reproduction/scope.

The independent CLI/stdio-MCP media check passed on a model-free general-knowledge
fixture (2 materials, 3 image responses, 1 table) and fresh native Docling samples
(3 materials, 4 image responses, 1 table). Returned bytes/checksums/citations match
the originals; reads preserve master files. See `MEDIA.md` and the current handoff.

Hardware/runtime probe: Ryzen 7 7800X3D, 32 GB RAM, RTX 4090; Docling 2.149.0,
docling-core 2.106.0, PyTorch 2.14.1+cu130 with CUDA available, RapidOCR 3.10.0,
ONNX Runtime 1.31.1 **without CUDAExecutionProvider**, Tesseract 5.5.3. Docling now
lives in a permanent local environment at `%LOCALAPPDATA%\Lore\docling-venv`; the
sidecar auto-discovers it and `LORE_DOCLING_PYTHON` is also saved for the user.
The local vault opts into `rapidocr-torch`, which used CUDA end-to-end on synthetic
DOCX/PPTX/PNG samples and recorded `ocr_runtime: torch-cuda`. Warm synthetic dense
pages were ~0.72 s/page vs ~1.73 s/page for ONNX, with ~602 MiB peak VRAM. The
shipped default remains `auto`; private quality validation remains. See `OCR_TUNING.md`.

Native checks used existing models/cache in offline mode. A real demo set copied
from the local ownCloud school folder (9 materials: English 6/8 worksheets,
History 6/7 worksheets, source PDF, map, image and PowerPoint) exercised the
pipeline. The independent MCP consumer returned **35 images, 10 tables and 8
units with context**, with source bytes unchanged. Hybrid embedding produced
**25 vectors in 3.4s** with Qwen3-Embedding 4B. Category exports contained 2
English-8 books and 5 History-7 books respectively. One worksheet exposed a
Docling text-box omission (212 chars versus 340 in the PDF text layer); the new
non-table coverage fallback used Tesseract and recovered 300 chars including the
vocabulary labels. This is pipeline/real-material smoke evidence, not a full
classroom-quality or model-superiority benchmark. Only a temporary demo vault was
used; no real-vault OCR/vector rebuild, model selection or remembered settings changed.

Real demo retrieval evaluation: 12 questions (10 positive, 2 absent-topic
negatives). **Keyword:** recall@5/10 1.00/1.00, MRR 1.00, negatives 2/2.
**Hybrid (4B):** recall@5/10 1.00/1.00, MRR 0.95, negatives 2/2 after the
no-keyword dense-similarity gate.

A second 20-question demo set (12 positive, 8 absent) was used to calibrate the
gate. **Keyword:** recall@5/10 1.00/1.00, MRR 1.00, negatives 8/8. **Hybrid:**
recall@5/10 1.00/1.00, MRR 0.96; floors **0.30–0.45** all kept negatives 8/8,
while **0.25** admitted one false positive.

The real English 9 book (24-page sample plus the existing 252-page index; no
re-extraction) changed the choice. **Keyword:** recall@5/10 1.00/1.00, MRR 0.94,
negatives 6/6. **Hybrid:** recall 1.00, MRR 0.83; absent/nonsense negatives were
1/6 at 0.25, 3/6 at 0.35 and 4/6 at 0.40, but **6/6 at 0.45** with positives still
1.00. The release gate is therefore **0.45**; it applies only when keyword finds
nothing. Keyword remains the default; hybrid stays optional and model-specific.

## Earlier measurements (unchanged, not re-run here)

- Full English textbook: 252 pages, 673,603 characters, 460 units, 250 printed
  labels; Tesseract remains the actual vault extraction.
- 16-question baseline: keyword r@5/MRR 1.00/0.95; Qwen3-Embedding 4B hybrid
  1.00/0.94; 0.6B rerank 0.94/0.90. Reranking remains opt-in.
- Docling layout/table extraction is useful, but extractor-specific heading
  differences reduced that earlier label-based score. Docling remains the default
  by user preference; page/passage-based lesson validation is the next fair check.
- Native router reuse and synthetic catalog/scaling probes passed previously.

Detailed evidence is kept in `EXTRACTION_BAKEOFF.md`, `PERFORMANCE.md` and
`history/2026-11-08-handoff.md`; current priorities are not duplicated there.
