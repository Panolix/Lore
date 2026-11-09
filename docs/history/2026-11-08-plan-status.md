# Historical roadmap — 8 November 2026

Archived on 9 November. The active priorities are in `docs/PLAN_STATUS.md`,
guided by the teacher/agent workflow in `docs/PRODUCT.md`.

This tracks the audit and plan from 8 November 2026. A checked item is in the
tree and covered by tests where the test can run without a model or a real book.

## Today — 8 November 2026

- [x] Full 252-page English textbook OCR corrected and rerun: 673,603 chars,
      460 units, 250 printed pages, 0 mojibake/TSV rows, 0 oversized units.
- [x] UTF-8 Tesseract parsing, local `deu` pack, block-order reading, gutter
      splitting for two-column exercises, photo-page no-fallback, German
      gender-form search and IPA normalization.
- [x] `structure.json` plus the Structure tab; chapter boundaries survive
      re-extraction and are included in bundles.
- [x] Collapsible sidebar/Tools group, page reader, scan/printed citations,
      book filter and bulk actions in Suggestions.
- [x] Qwen3-Embedding 4B selected; 460 vectors in 16.7 s, hybrid MRR 0.94.
      The 0.6B reranker is no lift and is opt-in; the 4B reranker is 401.
- [x] Docling CPU/GPU bake-off, then a second bake-off with Tesseract as
      Docling's OCR engine and with TableFormer disabled; see
      `docs/EXTRACTION_BAKEOFF.md`. Docling is now the default extractor when it
      is installed (`auto`), because the user chose table/layout quality over the
       dictionary trade-off.
- [x] Per-book extractor override in `book.json`, a compact **Edit details**
      selector, CLI save/reset, and preservation through re-extraction,
      rescans and bundles. Old books inherit the vault default.
- [x] Background interactive search/model warm-up/reranking, stale-result and
      stale-error protection, busy/repaint feedback and serialized model cleanup.
- [x] 16 app tests, including headless extractor selection and simulated slow
      model/reset/deletion tests; workspace total 105 Rust + 22 Python tests.
- [x] Background catalog load/build/merge/undo, serialized with synthesis;
      coalesced review rebuilds, cancellation, error preservation and AI flags.
- [x] Shared-widget accessibility enabled/selected-state fix; native Windows
      catalog Build/Merge/Undo and background keyword-search smoke in isolation.
- [x] Native actual-model warm-up/reuse/cleanup, query accessibility `SetValue`,
      streaming dense top-k and synthetic scaling probes; see `docs/PERFORMANCE.md`.
- [x] Current tests: 132 Rust pass (86 core, 8 extractor, 1 MCP, 37 app), 1 ignored
      profiling probe explicitly exercised, and 26 Python pass.
- [x] Catalog grouping equivalence + cached/banded/frequency-bounded matching:
      15.6 s → ~206 ms / 1,000 topics; indexed synthesis carry-over/rebuild ~215 ms.
- [x] GPU semantic tag discovery, curriculum picker, provenance/cited evidence,
      decision preservation/stale-data guards and native quality/review smoke.
- [x] Current verification: 152 Rust pass, 2 explicit heavy/model probes ignored
      by normal CI but run locally, 26 Python pass.

## Phase 0 — stop the bleeding

- [x] B1 figure ids are scoped with the book slug; two books can share a page.
- [x] B2 uppercase umlauts transliterate (`Übungen` → `uebungen`).
- [x] B3 all vault writers use unique temporary files and rename; no delete
      window.
- [x] B6 the source PDF is copied to a `.part` file, hashed, then renamed.
- [x] B8 unit ids are content-addressed; a text hash sits beside every vector;
      changed units drop their old vector.
- [x] B23 the preview uses the same `<!-- lore:page N -->` marker as the sidecar.
- [x] B29 a database error shows an error screen; no silent in-memory fallback.
- [x] CI has `permissions: contents: read` and a pinned Rust toolchain.
- [ ] Protect `main` and fix the repository description (GitHub settings, not
      code).

## Phase 1 — self-contained vault and lean models

- [x] B18 `vault.json`, per-book `book.json`, and `lore rescan`.
- [x] B34 README excludes `.lore/` from live sync.
- [x] B19/B20 whole-word classification and bold-label lookahead.
- [x] B37 `machine.toml` replaces hardware detection.
- [x] B4/B35/B36/B22 data-file catalog with revisions, hashes, settings and
      per-model prefixes/pooling.
- [x] B40 `fetch-llama.ps1` reads release assets, supports CUDA 12/13 and
      optional hash verification.
- [x] B41/B42 one router, per-model presets and contexts; batch jobs use it.
- [x] B21 embedding batch/ubatch size is in the catalog.
- [x] B38 4B reranker default; B39 BGE-M3 kept as the small fallback.
- [x] B5 embedding parsing rejects non-numbers, empty vectors and empty replies.
- [x] B7 correction conflicts are reported.
- [x] B9 a sidecar that stalls for 180 s is killed.
- [x] B10 post-extraction errors route through `fail()`.
- [x] B12 metadata edits refresh FTS immediately; FTS creation errors are logged.
- [x] B13 margin removal is conservative and logged.
- [x] B14 release builds do not execute a sidecar from the current directory.
- [x] B15 random API key, unique log names, log cleanup, longer readiness limit.
- [x] B16 page/figure/DPI limits and data-not-instructions wording.
- [x] B17 MCP opens SQLite read-only, caps sizes, validates figure paths and
      reads the crate version.
- [x] B24 OCR runs at 300 dpi, separate from page images.
- [x] B25 captions and summaries save incrementally; reviewed rows survive
      `--force`; summaries carry a source hash.
- [x] B26 summary ids derive from content instead of position.
- [x] B27 short titles no longer fuzzy-merge (`Satz` ≠ `Salz`); synthesis carries
      an AI flag.
- [x] B28 `expect_pages` requires a book.
- [x] B33 Settings copy no longer claims page images are unused.

## Phase 2 — real material

- [x] Docling bake-off on three real pages (two-column exercise, grammar table,
      dictionary); see `docs/EXTRACTION_BAKEOFF.md`.
- [x] Docling with CUDA torch on the RTX 4090; 12 pages took 79.5 s with
      RapidOCR and 147 s with Tesseract as the OCR engine, versus ~37 s for the
      Tesseract path.
- [x] Docling is integrated: `--extractor auto|pymupdf|docling`, per-vault
      `extractor`/`docling_device` settings, `lore doctor` reporting, table
      compaction and header-repeating row chunks, and a dedicated environment via
      `LORE_DOCLING_PYTHON`. `auto` prefers Docling when it is installed.
- [ ] PaddleOCR-VL and a CUDA ONNX provider for RapidOCR on the same pages.
- [ ] Spread splitting; the health report flags possible spreads.
- [x] Exercise labels, solution links and unit-level printed pages (when the
      text or margin OCR provides them).
- [x] OCR confidence per page and the per-book `health.json` report.
- [x] OCR TSV is decoded as UTF-8, parsed with `QUOTE_NONE`, keeps Tesseract
      block order, splits lines at a wide gutter so two-column exercises stay
      readable, discovers a local `deu` pack and caps upscaling at twice the
      scan's native resolution.
- [x] A successful Tesseract pass with no words stays empty; photo pages no
      longer get PyMuPDF OCR gibberish.
- [x] German dictionary gender forms (`Verkäufer/in`) are expanded for search;
      IPA dotless-i is normalized to small capital I.
- [x] Figure, two-book and German false-positive regression tests (synthetic).
- [x] A 24-page real English textbook run: Tesseract OCR, printed-page offset,
      41 units, health report, keyword recall@5 1.00 on 10 gold questions.
- [x] The complete 252-page run: 460 units, 250 printed pages, health report,
      and keyword recall@5 1.00 / MRR 0.95 on 16 gold questions across all units.
- [x] Partial ingest ranges (`lore add --first-page/--last-page`) for large scans.
- [x] Chapter boundaries live in `structure.json`, are editable from the
      Structure tab, and survive `rechunk` and `rescan`.
- [ ] 5–10 real pages per book type as private fixtures.
- [x] 10–20 real questions for the 24-page sample and the full book:
      16 questions across all units and the grammar file.
- [ ] Checkpoint: one grade 7 history book through opencode.

## Phase 3 — curriculum, tags, assistant, model checks

- [x] Import curricula as editable YAML with German/English aliases.
- [x] Rule-based tag suggestions with approve/reject (CLI), collapsed to one
      book-level row per curriculum node; the app hides text-only matches by
      default and can approve or reject the visible set.
- [x] Local assistant with typed metadata jobs and `proposals.jsonl`.
- [x] Shared in-app Suggestions queue for tag suggestions and assistant
      proposals.
- [x] GPU embedding similarity for review-only tag candidates with current evidence.
- [ ] Quality-validated model re-rank for tag suggestions (no automatic enable).
- [x] Qwen3-Embedding 4B checked on the full book: 460 vectors, 2560 dims,
      hybrid MRR 0.94.
- [x] Reranker check: the 4B download is unavailable (401); the 0.6B fallback
      scored recall@5 0.94 / MRR 0.90 against 1.00 / 0.94 for hybrid, so rerank
      is opt-in.
- [ ] Helper/vision JSON-compliance and PaddleOCR-VL accuracy checks.
- [ ] Curriculum-node filters and `list_topics` from the taxonomy (the current
      endpoint reads the cross-book catalog).
- [ ] Map tagging from title, legend and caption.

## Phase 4 — access and export

- [x] MCP upgraded with materials, pages, outlines and topics.
- [x] MCP resources deliberately not built; one local `stdio` server with tools
      is enough for this machine.
- [ ] `lore serve` warms embeddings lazily for hybrid MCP search.
- [x] JSON CLI lookups: `search`, `list`, `unit`, `page`, `outline`,
      `exercise`, `topics`, `health`, `eval`, `catalog`.
- [ ] `--json` on the remaining management commands.
- [x] `lore export` / `lore import` with a manifest, hashes, tags and citations.
- [x] Harness snippets for opencode and Claude Desktop (`--for`).

## Phase 5 — trim

- [x] Installers and packaging scripts removed.
- [x] Duplicate `structure.jsonl`/`pages.jsonl` outputs removed; `blocks.jsonl`
      and `meta.json` are canonical.
- [x] Dead `_unused` stub and "Run a job" button removed.
- [x] `pymupdf` pinned to 2.1.
- [x] `cargo audit` job in CI (non-blocking while advisories are triaged).
- [ ] Decide the PyMuPDF AGPL question before distributing binaries.

## Phase 6 — UI consolidation

- [x] Shared primary/secondary/ghost/danger/icon button helpers.
- [x] Radius tokens and a `tint` helper.
- [x] "Run a job" removed and passage-length copy corrected.
- [x] Unified pill/badge sizing and one selected-state style.
- [x] One compact type scale (26/20/15.5/14/13/12.5/11.5) with no `+ 0.5`
      literals; 11.5 is reserved for uppercase labels, status and page markers.
- [x] Neutral passage-kind chips.
- [x] Health screen with per-book issues and metrics.
- [x] Suggestions queue in the Review screen for tags and assistant proposals,
      with heading/all and book filters plus approve/reject visible sets.
- [x] Book page reader starts at the first unit with previous/next, scan and
      printed page labels, page image and OCR text; search citations show scan
      and printed page; page images open at full size.
- [x] Structure tab edits chapter start pages and titles, saves
      `structure.json`, and rebuilds chunks immediately.
- [x] Curriculum import and "Suggest tags"/"Suggest metadata" in the book screen.
- [x] Export dialog with folder, book filter, AI/image/vector/source options and
      harness snippets.
- [x] One collapsible sidebar (Ctrl+B) with an icon rail; Library, Search and
      Review are always visible and Catalog/Health/Models/Jobs sit in a
      collapsible Tools group.
- [x] Smaller controls, reduced padding and a smaller default window.
- [x] Distinct rail icons and a compact status bar.
- [x] Move interactive search/model loading/reranking off the UI thread.
- [x] Headless extractor dropdown interaction tests (all choices and inheritance).
- [x] Move catalog loads/builds and merge/unmerge/review rebuilds off the UI thread.
- [x] Serialize desktop catalog writes/synthesis; coalesce bulk-review rebuilds.
- [x] Native-window catalog build/merge/undo and keyword search (synthetic vault).
- [x] Accessible enabled/selected state for shared buttons/navigation/tabs/cards.
- [x] Native-window warm-up/reuse/cleanup with existing embedding/reranker models.
- [x] Accessible native query replacement/clearing and stale-result invalidation.
- [x] Streaming bounded dense retrieval; differential/edge-case regressions.
- [x] Synthetic 100-book/10,000-vector shared/unique-topic and native UI probes.
- [x] Optimize distinct-topic clustering without changing grouping (~206 ms / 1000).
- [x] Progress/cancellation during clustering and indexed synthesis carry-over.
- [ ] Native helper/vision/synthesis checks with a compatible installed model set.
- [x] Screenshot review (library and selected-material states).

## Phase 7 — more formats

- [ ] Word, PowerPoint, images and tables through the chosen backend.
- [ ] Region cropping for maps and vector diagrams.

## Phase 8 — optional

- [ ] OpenAI-compatible assistant provider with preview, audit log and caps.
- [ ] macOS/Linux sidecar bundles and per-system llama.cpp builds.

## What still needs to be done

1. **OCR layout.** Docling is the default when installed. Next: compare
   PaddleOCR-VL and a CUDA ONNX provider for RapidOCR on pages 18, 158 and 208,
   so Docling's OCR stage also runs on the GPU. Then revisit the dictionary
   collapse with a page classifier or a hybrid Tesseract pass.
2. **Per-book layout mode — done.** `book.json` saves an optional extractor,
   **Edit details** changes it, and `lore.toml` sets the inherited default.
   `--extractor vault` clears a book's override. Device/table/OCR-engine overrides
   remain per ingest rather than per book.
3. **Tag quality.** Semantic GPU discovery is implemented with review/evidence.
   Next expand held-out paraphrase/negative tests and compare stronger models
   before reranking/default changes, then curriculum-node filters/taxonomy lookups.
4. **Parallel OCR.** `--ocr-workers` for page-level Tesseract would cut the
   252-page run below 13 minutes.
5. **Page-image storage.** 140 dpi produces ~20 MB pages for this scan; 100 dpi
   or adaptive DPI would save several GB.
6. **Real classroom validation.** Ask 20 actual lesson questions through the
   GUI/opencode and check citations; add 5–10 private pages per book type.
7. **UI responsiveness.** Native embedding/reranker and synthetic scaling checks
   are done; streaming retrieval cuts the 10,000-vector debug query ~4× and
   clustering is now ~206 ms without changed groups. Next check further UI scaling. Helper/vision/
   synthesis remains unverified without an installed catalogued set. Blocking
   calls remain cooperatively canceled; cross-process catalog locking is absent.
   Some inspection/model stats are synchronous; see `docs/PERFORMANCE.md`.
8. **More formats and layout.** Word/PowerPoint/image ingestion, spread
   splitting, map/vector-region cropping.
9. **Model hygiene.** Pin embedding revisions/SHA-256, find a working source
   for the 4B reranker or keep rerank off, and run the helper/vision check.
10. **Release work.** Installers, per-system sidecar bundles, the PyMuPDF AGPL
    decision, `main` protection and the repository description.
