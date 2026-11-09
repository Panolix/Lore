# Lore status — 9 November 2026

v0.2 local desktop knowledge-base builder. Windows is the tested development
machine; the GPU profile is an RTX 4090. See `PRODUCT.md` for the teacher/agent
workflow and `PLAN_STATUS.md` for the single active backlog.

## Implemented

- Local file-master vault, content-addressed units, corrections, chapter structure,
  page/printed citations, rebuildable SQLite FTS/vector cache and CLI/MCP source access.
- PDF extraction: Docling when available, PyMuPDF/Tesseract alternative and per-book
  choice. Preserved page images, available figure crops, blocks/geometry and table text.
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

Lore still accepts only PDFs at its ingest boundary, even though Docling supports
more formats. Office/image wrappers and cross-format table/graphic/map handling
are required next. Agent-facing media must be tested; a returned local image path
alone does not guarantee that a particular consuming agent can inspect it.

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

- `cargo test --workspace --locked`: **193 pass, 2 ignored** (54 app, 8 CLI/MCP,
  113 core, 17 extraction, 1 inference). Ignored GPU/scaling probes were not run here.
- Python sidecar: **26 pass**.
- Locked workspace clippy/all targets with `-D warnings`: pass.
- Workspace formatting and `git diff --check`: pass (only line-ending normalization notices).
- `cargo build -p lore-app --locked`: pass; `target/debug/lore-app.exe` rebuilt.

No native window or real material was opened for this build verification.
Delivery checkpoint: **Complete lesson filters and harden vault workflows**;
its hash is available in git history. Earlier published `63daf95` passed Rust
1.92 Windows/Linux CI. Local verification above is not a claim that the new
checkpoint's remote CI has completed; check the latest GitHub Actions run.
Its dependency scan found zero known vulnerabilities and six unmaintained warnings;
audit publishing failed due to checks permission, corrected in the local workflow.

No new weight downloads, full-book OCR, GPU quality or native-window measurements
ran in this continuation. Local catalog API checks establish file identity and
availability, not best-model or accuracy claims.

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
