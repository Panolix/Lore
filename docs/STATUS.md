# Lore status — 9 November 2026

v0.2 local desktop knowledge-base builder. Windows is the tested development
machine; the GPU profile is an RTX 4090. See `PRODUCT.md` for the teacher/agent
workflow and `PLAN_STATUS.md` for the single active backlog.

## Implemented

- Local file-master vault, content-addressed units, corrections, chapter structure,
  page/printed citations, rebuildable SQLite FTS/vector cache and CLI/MCP source access.
- PDF extraction: Docling when available, PyMuPDF/Tesseract alternative and per-book
  choice. Preserved page images, available figure crops, blocks/geometry and table text.
- Native Docling DOCX/PPTX/single-image ingestion, original source extensions and
  raster pictures/native table structure. GUI picker/drop, typed source citations,
  source-aware reader labels and legacy read-only cache compatibility.
- Keyword/hybrid search and optional reranking off-thread with a persistent router.
- GUI subject/grade/material-type filters and approved curriculum/node material
  filters in GUI/CLI/MCP; CLI/MCP taxonomy lookup.
  Subtrees include descendants; unreviewed candidates are not material membership.
- Reviewable tags/semantic candidates, metadata proposals, captions and summaries;
  compact page reader, background catalog and merge/undo.
- Background material, Review and Health inspection with corrupt-file warnings;
  saved structure determines reader opening, including non-English chapters.
- Preserved failed/missing startup locations and recovery controls; local logs/panic hook.
- Bulk approval confirmation with embedding-only exclusions; journaled proposal
  approval prevents a failed final decision write from allowing blind reapplication.
- Bounded off-thread image previews, 64 MiB texture LRU and file/reload invalidation.
- Pinned catalog weights/projectors, corrected sources/filenames, isolated projectors.
- Portable bundles with complete checksums, nested files, curriculum definitions,
  solution links, staged replacement and handled-failure master-folder rollback.
- Evaluation supports negative cases, scan/printed page modes, ranges and validated gates.

## Not yet complete

Office/image import is now implemented. Next is connecting source units to their
required tables/graphics and returning actual agent-readable media. A local image
path alone does not guarantee a particular consuming agent can inspect it.
Whole-slide previews/vector rendering, legacy Office and multi-frame images are
not yet supported. Word uses document-order sections, not physical pagination.

Embeddings retrieve similar text, not tags/summaries or visual interpretations.
Automatic enrichment remains optional; visual understanding is required when the
lesson task depends on a map/diagram, with its provider/interface still to be chosen.

Native smoke for the new worker/confirmation/recovery paths, full lesson-quality
validation, and corrected model runtime/vision quality checks remain open.
Review writes and Settings rescan still contain synchronous work. Imports are
not power-loss atomic; derived cache/vector rebuild may be needed after rollback.
Interrupted `applying` proposals need explicit inspection/recovery.

## Verification

Verified locally on Rust **1.94.1**:

- `cargo test --workspace --locked`: **205 pass, 2 ignored** (54 app, 9 CLI/MCP,
  122 core, 19 extraction, 1 inference). Ignored GPU/scaling probes were not run here.
- Python sidecar: **32 pass**.
- Locked workspace clippy/all targets with `-D warnings`: pass.
- Workspace formatting and `git diff --check`: pass (only line-ending normalization notices).
- `cargo build -p lore-cli -p lore-app --locked`: pass; both debug binaries rebuilt.

Delivery checkpoint: **Add native Office and image material imports**; use git
history for its hash and GitHub Actions for remote CI. The previous checkpoint
was `6b30f68`; its local reliability verification is preserved in the archived handoff.
That checkpoint's Windows/Linux and audit CI completed successfully. Remote CI
for this new delivery checkpoint is separate; inspect its GitHub Actions run.

Native Docling 2.149.0 synthetic checks passed: DOCX 434 chars/3 sections/2 units,
PPTX 161 chars/2 slides/1 unit, PNG 184 OCR chars/1 image/1 unit. Each retained a
raster figure; the PNG retained a preview. CLI re-extract/rescan and a bundle
roundtrip preserved formats and source citations. Isolated Windows reader checks
passed for Sections/Slides/Image tabs. See `FORMATS.md` for reproduction/scope.

Image layout was configured for CUDA; RapidOCR recognition reported no CUDA
execution provider and remains CPU-side. No real-vault OCR/vector rebuild,
model selection or remembered settings changed. Synthetic checks do not certify
classroom quality, diagram interpretation or all format variants.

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
