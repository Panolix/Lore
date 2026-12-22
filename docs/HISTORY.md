# Lore Historical Notes

> **Historical archive — superseded.** Everything below describes earlier
> stages of Lore and is kept only for context. It is not current documentation
> and is not an active task list. For current behavior see [`README.md`](../README.md),
> [`PRODUCT.md`](PRODUCT.md), [`ARCHITECTURE.md`](ARCHITECTURE.md),
> [`MODELS.md`](MODELS.md), [`DEPENDENCIES.md`](DEPENDENCIES.md), and the
> versioned release notes in [`releases/`](releases/) (pre-reset
> `v1.3.0–v1.9.2` notes are archived in [`releases/archive/`](releases/archive/)).

This single archive replaces the former standalone historical files:
`HANDOFF.md`, `docs/STATUS.md`, `docs/PLAN_STATUS.md`,
`docs/AUDIT_VERIFICATION.md`, `docs/EXTRACTION_BAKEOFF.md`,
`docs/PERFORMANCE.md`, and the former `docs/history/` directory.

## Timeline

- **7 November 2026 — initial implementation:** Rust desktop app + Python
  PyMuPDF sidecar, file-master vault, SQLite FTS cache, PDF extraction and
  page/image/chunk pipeline.
- **8–10 November 2026 — v1.0 private build:** Docling PDF/Office/image
  extraction, media provenance and CLI/MCP media delivery, reviewed media
  descriptions, hybrid retrieval + 0.45 no-keyword gate, off-thread vault
  writes, proposal/import recovery, catalog locking and model-server hardening.
- **12 December 2026 — v1.1–v1.5:** Windows Inno Setup installer,
  multi-grade books, Health/Jobs/Review screens, hands-off ingest, vision page
  rescue, library/reader fixes, cleaner tags/catalog/figures, review-before-
  processing and job cancellation.
- **13 December 2026 — v1.6–v1.8.1:** saved enrichment (captions/media
  descriptions/summaries), German/English UI, health/reader navigation,
  Docling OCR selection and tuning, in-app llama.cpp runtime installer
  (CUDA 13, CUDA 12, CPU), Models scrolling/header fixes.
- **14 December 2026 — v1.8.2:** post-commit audit fixes (rescan rescue
  preservation, hyphenated chunk accounting, machine profile safety, default
  model alignment, human-edit provenance, grade validation, media FTS sync,
  rescue fence cleanup, German health strings, runtime cancellation/backup
  fixes).
- **14 December 2026 — v1.8.3:** installer/metadata/licensing standardization
  and documentation cleanup: per-user Inno Setup installer with publisher/ARP
  metadata, license page, icon, legacy all-users install migration and process
  shutdown; canonical setup.exe + SHA256SUMS.txt release assets; copyright
  holder/`©`, NOTICE/THIRD_PARTY_LICENSES/licenses bundling; Cargo/sidecar/exe
  metadata; README Installation/SmartScreen notes and consolidated
  docs/HISTORY.md archive; historical/roadmap docs condense to current open
  work only.

- **16 December 2026 — v1.8.4:** refreshed the bundled app/installer icon (`lore.png` 1024×1024 master and `lore.ico` multi-resolution Windows icon) with the new upright library-shelf-and-bookmark artwork; synchronized workspace, MCP, sidecar, installer and doc versions to 1.8.4.

## Historical handoffs

The removed handoffs (`HANDOFF.md`, `docs/history/2026-11-08-handoff.md`,
`2026-11-09-native-imports-handoff.md`, `2026-11-09-reliability-handoff.md`,
`2026-11-08-plan-status.md`, `2026-11-08-audit-verification.md`) recorded the
v1.0–v1.2 stages. Their completed work included:

- **Progress and ingest UX:** Docling heartbeat separated from progress,
  monotonic progress bars, `All pages`/`Page range` input, language
  auto-detection/quick-select, hands-off recursive file/folder import, and
  cancellation.
- **Multi-grade books:** `Book::grades`, CSV parsing/formatting/inference,
  SQLite migration/backfill, GUI/CLI/MCP filters and library categories.
- **Health:** early in-progress/incomplete handling to avoid false
  “language missing” warnings before extraction finishes.
- **Review and reliability:** background vault-write worker, stale-event
  rejection, journaled proposal/import recovery, cross-process catalog lock,
  bounded off-thread image decoding/LRU and read-only Health inspection.
- **Media and ontology:** native media provenance across rescans/bundles,
  graphic-only discovery, MCP image blocks, reviewed media descriptions,
  curriculum validation, tags/catalog/merge/synthesis workflow.

All of those items are either shipped in current code or superseded; current
behavior is documented in the active docs listed at the top.

## Historical audits

- **8 November 2026 audit continuation:** pinned/hashed weights and projectors,
  separate projector filenames, safe staged bundle import/rollback, startup
  diagnostics, OS-random model-server keys, `--port 0` authenticated health,
  bounded image cache, source-media contracts, selected-model vector validation
  and blocking `cargo audit` CI. At that time the remaining known distribution
  issue was PyMuPDF/AGPL, which is still an open public-distribution decision.
- **10 November 2026 verification snapshot (`63daf95` era):** H1/H3 vault and
  weight pinning fixed; M3–M10 bulk approval, corrupt-file warnings, Health
  read-only behavior, material selection, image cache, bundle import, error
  diagnostics and proposal decision journaling fixed; L1/L2/L5/L16/L17 key
  randomness, `.part` resume, download state, context labels and model-vector
  checks fixed. Reported checkpoints were 193→205→216→249 Rust tests passing
  (2 ignored) and 26→32→35→41 Python tests as features landed; these counts are
  superseded by current CI/test results in the latest release notes.
- **14 December 2026 audit:** the v1.8.2 post-commit audit fixed rescan rescue
  loss, hyphenated chunk double-counting, corrupt `machine.toml` overwrite,
  model default drift, human-edit AI flags, index/asset and export edge cases,
  runtime cancellation/backup edge cases and German health copy; see
  [`releases/archive/v1.8.2.md`](releases/archive/v1.8.2.md).

## Historical v1.0 status snapshot (10 November 2026)

The v1.0 build already had: file-master vault, content-addressed citations and
corrections, Docling/PyMuPDF extraction for PDFs plus native DOCX/PPTX/image
import, page/printed citations, typed media provenance, MCP image/table/unit
tools, deterministic media briefs, opt-in Docling OCR choices, keyword/hybrid
retrieval with optional reranking, GUI/CLI/MCP filters and curriculum lookup,
virtual subject/grade categories, reviewed tags/summaries/media descriptions,
catalog merge/undo, Health/Review inspection, recovery journals, model catalog
with pinned hashes, and a private Windows portable packaging script.

Historical verification from that snapshot: 249 Rust tests passing (2 ignored),
41 Python tests passing, Rust 1.99.1, Tesseract 5.5.3, Docling 2.158.0 in
`%LOCALAPPDATA%\Lore\docling-venv`, native WGPU/Glow startup, Settings rescan,
Search thumbnails and Review recovery smoke checks. Those counts and package
notes are retained here only as provenance.

## Historical v1.0 roadmap snapshot (10 November 2026)

As of 10 November 2026 the open items were:

- Validate complete knowledge passages and numbered exercises, multi-page
  continuations, necessary instruction/table/image context and solutions on a
  private multi-material lesson set.
- Decide/validate the visual interpretation contract (vision-capable consumer,
  reviewed Lore descriptions, or both).
- Validate OCR engine/language choices on private clean text, tables,
  glossaries, maps and photos before changing the `auto` default.
- Measure whether tags/summaries improve material selection; broader held-out
  semantic/negative testing; validate summary faithfulness and caption accuracy;
  test the unvalidated 4B reranker before enabling it.
- Resolve PyMuPDF/MuPDF AGPL vs commercial/replacement for any public release;
  verify the full dependency chain.
- Optional future work: whole-slide/vector rendering, dense-dictionary routing,
  richer map/region crops, adaptive image storage/parallel OCR, stronger model
  comparisons and UI scaling.
- Repository housekeeping as of that snapshot: GitHub branch protection,
  description/topics and action-SHA pinning (some later addressed by release
  maintenance).

Items completed after that snapshot — Windows installer and local release flow,
v1.2–v1.8 features, multi-grade support, in-app runtime management, review/media
FTS fixes and the v1.8.2 audit fixes — are no longer active backlog and are
recorded in the versioned release notes instead.

## Historical extraction bake-off (8–9 November 2026)

An early comparison on three pages of a scanned real textbook (Cornelsen
*English G Access 5*): PyMuPDF+Tesseract was fast and best for dense dictionary
text; Docling rebuilt the grammar table as structured columns but flattened the
dictionary page and initially returned empty text on many dense pages. The
sidecar added a per-page Tesseract fallback for pages with under 40 characters
(`docling+tesseract` metadata) and compacted/split Markdown tables. On a
252-page book Docling+fallback recovered 663,180 characters (773 chunks) versus
673,603 characters (460 chunks) for Tesseract, with the glossary within ~1% of
Tesseract text.

On the then-current 16-question section-label set, keyword retrieval was
1.00 recall@5 / 0.95 MRR for Tesseract vs 0.88 / 0.81 for Docling+fallback
(+ hybrid 0.88 / 0.72); the remaining misses were heading-label spelling
differences. The user reaffirmed Docling-first (`auto` when Docling is installed,
PyMuPDF/Tesseract fallback, per-book override); later evaluation moved toward
page/passage-based expectations. See active [`OCR_TUNING.md`](OCR_TUNING.md)
and release notes for current behavior.

## Historical performance measurements (8–9 November 2026)

These are smoke observations from a debug build and llama.cpp build 12189
(`80d2c0c2c`, CUDA 12), **not** current benchmarks or CI thresholds.

- Native model warm-up (Qwen3-Embedding 4B + 0.6B reranker): first semantic
  search ~2343 ms, warm search ~117 ms, first rerank-enabled search ~987 ms,
  warm embedding+reranking ~89 ms; router and child processes survived repeated
  queries and stopped on app exit.
- Streaming hybrid retrieval on a synthetic 100-book / 10,000-passage /
  2560-dimensional fixture: median hybrid query ~3640.7 ms → ~905.2 ms (~4×),
  test-process peak working set 147.82 MiB → 13.79 MiB; keyword median ~33 ms.
- Catalog matcher on 1000 distinct topics: ~15,638 ms → ~205.6 ms, with
  equivalent grouping output; native catalog/library/search timings ranged
  ~29–1857 ms depending on stage.
- Semantic curriculum discovery on five synthetic paraphrase topics found
  correct strongest evidence with fresh GPU passage vectors; no automatic
  approval or index replacement. The reusable ignored probe lives in
  `crates/lore-app/src/profiling.rs`.

The full old measurement tables were removed during documentation cleanup; the
current model/runtime catalog is documented in [`MODELS.md`](MODELS.md).

## Historical vision and OCR benchmarks (9–11 November 2026)

- **Qwen3-VL 8B on nine real demo images:** usable review drafts for maps,
  drawings, framed artwork and text excerpts, but remaining errors (e.g. posing
  a seated portrait, partial worksheet word bank) kept descriptions review-only.
  The 27B helper remained an optional non-downloaded quality candidate.
- **OCR synthetic pages:** RapidOCR Torch CUDA ~0.72 s/page (~602 MiB peak VRAM)
  vs ONNX CPU ~1.73 s/page (~2.4× warm speed-up on the local measurement); text
  was identical on one page with minor substitutions on two noisy pages.
- **Forced-image check (5 pages):** Torch recovered the highest text yield on
  the map and table worksheet; all backends produced zero text on the image-only
  painting. `rapidocr-torch` remained opt-in/local choice while `auto` stayed
  the universal default pending private-material validation.
- **Hybrid no-keyword gate:** calibrated at **0.45** dense similarity on a
  20-question demo set and the real English 9 book (6/6 absent/nonsense
  negatives rejected with positives intact); keyword remains the default and
  hybrid/MCP-hybrid is opt-in.
