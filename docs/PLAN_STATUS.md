# Current roadmap — 10 November 2026

This is the **single active backlog**. `PRODUCT.md` defines the use case;
`STATUS.md` records capabilities/tests; `AUDIT_VERIFICATION.md` records evidence.
Old phase checklists are archived in `history/` rather than mixed with current work.

## 1. Required workflow: material → source knowledge → lesson agent

- [x] Local file-master vault, rebuildable cache, citable units, page/source access.
- [x] PDF ingestion, Docling option/default and per-book extractor choice.
- [x] Keyword/hybrid retrieval, warm background search and optional reranking.
- [x] JSON CLI and read-only stdio MCP source tools.
- [x] Curriculum/node material filters and taxonomy lookup in GUI/CLI/MCP.
- [x] GUI subject/grade/type filters for a mixed teaching library, intersected
      with curriculum membership before keyword/dense ranking and limits.
- [x] Library virtual subject/grade categories (metadata-based, no physical path),
      Add pre-filled from the selected category and category-scoped bundle export.
- [x] Native DOCX, PPTX and single-image ingestion through Docling, including
      source preservation, typed citations, GUI picker/drop and native sample checks.
- [x] Preserve source block/native figure refs through caches and bundles; expose
      table Markdown/cells and raster images with typed citations through CLI/MCP.
- [x] Link all passage kinds to media with explicit block/caption/position evidence;
      list media independently of text chunks, including graphic-only materials.
- [x] Deliver native MCP image blocks and CLI base64 bytes with checksums, bounds
      and independent synthetic stdio/CLI byte-integrity checks.
- [ ] Whole-slide/vector rendering and richer map/region crops across supported formats.
- [ ] Validate complete knowledge passages and numbered exercises, multi-page
      continuations, necessary instructions/table/image context, and solutions.
- [ ] Private multi-material lesson set: explanations/background knowledge,
      vocabulary, English grade 7 passive-voice exercises, paraphrases,
      wrong-grade/subject negatives, a diagram/map and an absent topic.
- [ ] End-to-end lesson-quality consumer check: search → retrieve original knowledge/media →
      select for the lesson → correct printed/scan/material citation.
- [ ] Decide the visual interpretation contract: consuming vision-capable agent,
      Lore-provided reviewed descriptions, or both. Text embeddings alone do not cover maps.
- [x] Add opt-in Docling OCR selection (`auto|rapidocr|rapidocr-torch|tesseract`),
      runtime metadata and a synthetic CPU/GPU comparison; default remains `auto`.
      See `docs/OCR_TUNING.md`; Torch CUDA was ~2.4× faster warm on synthetic pages.
- [x] Install a permanent Docling environment and auto-discover it without requiring
      a shell variable; the local vault opts into Torch CUDA OCR.
- [ ] Validate OCR engine/language choices on private clean text, tables, glossaries,
      maps and photos, including the full layout/table route and retrieval quality.
      Verify accuracy, throughput and peak memory before changing any default.

The current full-book section-label score is a baseline, not proof of this full workflow.

User-confirmed scope: general lesson knowledge, with exercises as one content type.
Quality-first tuning targets the Ryzen 7 7800X3D / RTX 4090, using the appropriate
CPU/GPU processor and current supported tools. Actual OCR/layout/vision providers,
accuracy, throughput and memory need separate measurements. See `PRODUCT.md`.

## 2. Required reliability (audit continuation)

- [x] Preserve missing/failed remembered vaults; fallible startup with recovery UI.
- [x] Background read-only material/Review/Health loads; visible corrupt-file errors.
- [x] No health.json writes while drawing; saved-structure reader opening.
- [x] Confirm bulk approvals and exclude embedding-only candidates.
- [x] Journal/lock proposal approval; propagate failures and prevent blind double application.
- [x] Bounded off-thread image decoding, byte-bounded LRU, file/reload invalidation.
- [x] Pin every catalog weight/projector; correct inaccessible/missing file sources.
- [x] Separate local projector filenames; preserve ambiguous legacy files.
- [x] Staged import, complete safe checksums, recursive copies, taxonomy/solution preservation,
      and handled-failure folder rollback.
- [x] Persistent diagnostics/panic records, OS-random keys, scale-save de-noising,
      selected-model vector validation and CI audit check permissions.
- [x] Native-window smoke for startup, WGPU/Glow, Settings/Index rescan, Search with
      media thumbnails and Review recovery retry. Broader confirmation/dialog controls
      remain covered by kittest rather than a native click-through.
- [x] Move Review writes/bulk actions, Settings rescan and keyword-index rebuild to a
      FIFO background vault worker; rescan preserves unchanged embeddings.
- [x] Interrupted proposal recovery card/CLI and interrupted-import journal/CLI, plus
      a cross-process catalog lock. Imports are recoverable, not power-loss atomic.
- [x] Triage upstream unmaintained dependencies; document decisions and make the CI
      vulnerability audit blocking. See `docs/DEPENDENCIES.md`.
- [x] Model key via temporary file, `--port 0` with authenticated health, preserved
      failure logs and a Glow renderer fallback.

## 3. Useful agent support, not mandatory import stages

- [x] Metadata and curriculum tags, explicit approve/reject and semantic candidates.
- [x] Chapter/section summaries, labelled/editable with source hashes and review.
- [x] Cross-book catalog and merge/undo; background operations.
- [ ] Measure whether tags/summaries improve material selection on the lesson set.
- [ ] Broader held-out semantic candidate/negative testing. Raw cosine is not confidence.
- [ ] Validate summary faithfulness and, if needed, caption accuracy on real graphics.
- [ ] Check the corrected 4B reranker's runtime/template and quality before enabling it.
- [x] Optional reviewed media descriptions for figure crops/page images/maps;
      drafts are model-labelled and reviewed separately, never replacing source
      captions or table cells. External/human reviewed text is supported.
- [x] Desktop Review queue for media-description drafts with source-image preview,
      approve/edit/open-source and background writes; CLI remains available.
- [x] Benchmark Qwen3-VL 8B on nine real demo images; the prompt no longer uses
      unrelated page text, text-only crops are handled, and the remaining portrait
      pose/word-bank errors keep descriptions review-only.
- [x] Add a conservative no-match gate for hybrid retrieval: when keyword finds
      nothing and the best dense similarity is below 0.45, return no candidates.
      Real demo negatives are 8/8; the real English 9 set is 6/6. Keyword remains
      the default.
- [x] Calibrate the hybrid gate on a 20-question demo set (12 positive, 8 absent)
      and the real English 9 book: floors 0.30–0.45 passed demo negatives; the real
      book needed 0.45 for 6/6. Keep 0.45.
- [x] Validate the hybrid gate on the real English 9 full book (8 positive, 6
      absent/nonsense): keyword 1.00 recall/MRR 0.94, negatives 6/6; hybrid
      positives 1.00, MRR 0.83, negatives 6/6 only at 0.45. Gate raised to 0.45.
- [ ] Validate the hybrid gate on a larger private held-out set beyond English 9.
- [ ] Validate the full private multi-material lesson set (multi-page exercises,
      tables/maps, wrong-grade negatives and absent topics) end to end.
- [x] Make semantic retrieval available consistently to the chosen consumer route:
      CLI/desktop hybrid, and MCP search accepts opt-in `hybrid` with a lazily
      started embedding model and the 0.45 no-keyword gate. Keyword is still default.

## 4. Add only in response to observed failures

- [ ] Dense-dictionary routing, spreads and map/region cropping where source layout needs it.
- [ ] GPU OCR/PaddleOCR-VL/ONNX comparison on representative difficult scans.
- [ ] Adaptive image storage and parallel OCR when import/storage becomes a real bottleneck.
- [ ] UI virtualization and indexing changes when realistic libraries show a scaling problem.
- [ ] Stronger model comparisons when retrieval/vision tests reveal a quality gap.

Do not grow a second lesson-planning assistant, remote MCP service, automatic tag
reranking or elaborate cross-book synthesis as prerequisites for source retrieval.
Existing optional functions can remain; they need not be removed merely to simplify the core.

## 5. Distribution, only when ready to share

- [x] Reproducible Windows portable packaging script; generated and smoke-tested a
      private release-candidate zip with third-party notices and no models/private data.
- [ ] Resolve PyMuPDF/MuPDF AGPL vs commercial/replacement strategy; verify the full dependency chain.
- [ ] Installers, tested sidecar/model-runtime bundles and macOS/Linux native checks.
- [ ] GitHub branch protection, description, tags/releases and action-SHA pinning.

No source license change, model-quality promotion, real-vault OCR rerun, remote
settings change or deployment is implied by these unchecked items.
