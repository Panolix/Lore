# Lore handoff — 8 November 2026 (catalog optimization + GPU semantic tags)

Repository: `C:\Users\panag\Documents\GitHub\Lore`
Branch: `main`. The previous handoff is in git history.

Delivery checkpoint: **Add extractor overrides, responsive search, and GPU semantic tagging**.
This code/docs checkpoint is saved on `main`; use `git log -1` for its hash.
Older uncommitted/unpushed notes below describe the sessions before this checkpoint.
Vault data, weights and temporary test artifacts are not included.

Read these first:

- `docs/EXTRACTION_BAKEOFF.md` — Tesseract vs Docling, with today's numbers and
  the decision to make Docling the default when it is installed
- `docs/STATUS.md` — what works and the real-book results
- `docs/PLAN_STATUS.md` — roadmap and explicit remaining work
- `docs/AUDIT_VERIFICATION.md` — audit findings and test counts
- `docs/PERFORMANCE.md` — native model checks and synthetic scaling measurements
- `docs/ARCHITECTURE.md`, `docs/MODELS.md`, `docs/MCP.md` when relevant

## Product constraints

- **GUI is the primary interface.** CLI is for agents/automation. MCP is optional
  and deliberately thin.
- **Quality first, not CPU-only or speed-first.** The user explicitly wants the
  RTX 4090 used for model/OCR work where it improves results, and accepts slower
  high-quality models. Optimize bookkeeping without weakening output; do not
  downgrade models or enable a worse reranker just to chase latency/utilization.
  Current models are baselines, not automatically proven best choices.
- Do **not** build remote MCP or MCP resources. A read-only stdio server is enough.
- Keep the UI compact, minimal and Zotero/Obsidian-like: one collapsible sidebar,
  fewer menus, more content space.
- The user's own UI commit `ace412b` is the base. Build on it; do not revert to
  the older three-pane layout.
- The vault is local private publisher material. Do not commit vault data, page
  images, PDFs or GGUF models.
- The full book is already OCR'd. Do not re-run 252 pages unless a change requires
  it; use `--force` carefully.

## Extraction retrieval — open decision

Measured after the per-book override work, same 16-question gold set, same
Qwen3-Embedding 4B, rerank off (full table in `docs/EXTRACTION_BAKEOFF.md`):

| Extraction | Keyword r@5 / MRR | Hybrid r@5 / MRR |
|---|---|---|
| PyMuPDF + Tesseract (real vault) | 1.00 / 0.95 | 1.00 / 0.94 |
| Docling, raw headings | 0.75 / 0.61 | 0.75 / 0.62 |
| Docling, Lore classifier only | 0.50 / 0.51 | 0.50 / 0.45 |
| Docling + Tesseract fallback + table sections | 0.88 / 0.81 | 0.88 / 0.72 |

Docling keeps nearly all text (663,259 chars / 403 chunks / 3 empty pages vs
673,603 / 460 / 4) but rewrites the section labels 8 of 16 questions match on
(`3.2 The passive: use` → `3.2The passive: use`, `GF 6 Conditional sentences` →
`GF6 6 Conditional sentences …`). Table-section recovery and label normalisation
raised recall@5 from 0.50 to 0.88; the last two misses are label-only.

**Open decision:** keep `auto` = Docling, or flip `default_extractor()` to
`"pymupdf"` in `crates/lore-core/src/config.rs` and use Docling per book (the new
override). Evidence favours Tesseract. The real vault is still Tesseract-extracted,
so nothing user-visible changed yet.

## Latest continuation — fast catalog and GPU semantic tag discovery

- Catalog clustering uses cached normalized titles/characters/token sets, exact
  character-frequency lower bounds and a five-cell bounded edit-distance band.
  Resolved aliases retain the **first canonical match**, without introducing
  transitive merges. Existing grouping, IDs, references and manual merges are
  preserved by full-algorithm/differential regressions. Synthesis carry-over now
  indexes normalized names while retaining the first matching reference set.
- On the identical 100-book/10,000-unit/1000-distinct-topic debug fixture:
  **15,638 → 205.6 ms** initial catalog construction (~76×); rebuild **215.2 ms**.
  Grouping can now report progress/cancel mid-comparison instead of finishing a
  long obsolete build. Evidence: `lore-profile-catalog-final-0e9eb361/profile.json`.
- Continued development with **Find semantic tags (model)** in the material menu.
  A curriculum picker and optional similarity floor start a background model job;
  Review → All matches shows model ID, raw cosine and cited candidate passages.
  This uses the selected embedding model's backend (CUDA on this 4090), with fresh
  full passage/context and curriculum-concept embeddings. It does not replace
  the search index, change curriculum definitions, approve tags or merge topics.
- CLI: `lore tags suggest --book <slug> --curriculum <id> --semantic`;
  `--minimum-similarity` is optional. Legacy heading-only commands remain valid.
- **Quality test changed the default:** a 0.55 cosine cutoff discarded all five
  correct synthetic paraphrase matches. Default is now ranked candidates with
  floor 0, not an invented confidence probability. At most 3 leaf concepts per
  passage/3 strongest evidence excerpts per node; parents provide query context.
  Optional floors require validation on the user's material, not blind tuning.
- GPU check on five English biology paraphrases/bilingual curriculum: **5/5
  strongest candidate passages correct**, versus 0 lexical candidates. A CUDA
  compute process was observed. Native menu → picker → model job → Review also
  passed; teacher rejection survived regeneration; no automatic approval/index
  write. This tiny check is **not** proof the model is best or production precision.
- Review history is read at commit and preserved even when a regenerated model
  no longer proposes a decided node. Cross-curriculum/unsupported-schema writes
  are refused. Short per-process and advisory file locks coordinate cooperating
  GUI/CLI tag writers; locks live in `.lore/tag-locks`, never during inference.
  Material/curriculum drift, missing folders, corrupt history, bad/zero vectors
  abort without overwriting candidates; stale text/page evidence blocks approval.
- Semantic tagging is serialized against other background model/ingest jobs to
  avoid unnecessary VRAM contention. Interactive search remains available. The
  new tests/mock client do not use GPU; explicit ignored GPU tests do.
- Normal verification: **152 Rust pass**, **2 heavy/installed-model probes ignored**,
  **26 Python pass**. Both probes were explicitly exercised locally. App and
  isolated CLI builds pass; normal CLI/job was not stopped or overwritten.
  This work is included in the delivery checkpoint above; unrelated existing changes preserved.

No real vault changes, real-book OCR, or model downloads were performed by this
slice. Native checks used synthetic fixtures/separate settings and temporary
hard links to existing 4B weights. The real weight files were read, not replaced.

Local evidence under `%LOCALAPPDATA%\Temp\opencode`:
`lore-profile-catalog-final-0e9eb361`, `lore-semantic-quality-0e9eb361/quality-report.json`;
helpers `lore-semantic-quality-fixture-0e9eb361.py`,
`lore-semantic-quality-check-0e9eb361.py`, `lore-semantic-native-smoke-0e9eb361.ps1`.

**Next quality work:** broaden held-out paraphrase/negative and classroom tests;
compare stronger/higher-precision GPU models before changing selections or
enabling tag reranking. Keep semantic discovery review-only until that evidence
exists. Then curriculum-node search filters/taxonomy lookups. Helper/vision/OCR
quality validation is still open; performance is not the selection criterion.

## Previous continuation — native models and streaming retrieval

- Native UI Automation now verifies actual **Qwen3-Embedding 4B Q4** and the
  installed **0.6B reranker** on three synthetic passages/real 2560-dimensional
  vectors. New-router search ~2343 ms, warm ~117 ms; first rerank ~987 ms, warm
  ~89 ms. Navigation repainted in ~63 ms while model loading was still active.
  Same router/embedding child reused; two children loaded; own processes exited.
  These are observer timings, not quality comparisons or cold-disk benchmarks.
- Tests used isolated app settings/vaults/logs and temporary hard links to existing
  weights. Original GGUF size/mtime were verified unchanged. Real vault content,
  vectors, remembered settings and model selections were not changed. No downloads
  or real-book OCR/embedding rebuild ran. Keep Qwen 4B and reranking opt-in.
- Native `SetValue` edits were ignored by egui 0.33's query field. The search editor
  now handles/advertises this action, keeps a single line, and follows normal stale
  result invalidation. Three regressions cover replacement/clearing, disabled/wrong
  requests and latest-value behavior. This does not cover every metadata editor.
- Dense hybrid retrieval now scores borrowed SQLite BLOBs with a bounded top-k
  heap instead of collecting the entire vault's vectors/text. RRF/candidate budget
  unchanged; deterministic ID ties and bounded keyword fallback added. Five core
  tests check a materialized reference, filters/citations, ties and malformed data.
- On the same 100-book/10,000-vector/2560-dim debug fixture: median hybrid **3640.7
  → 905.2 ms**, test-process peak **147.82 → 13.79 MiB**. Native larger-vault
  catalog/navigation/keyword checks also pass; see `docs/PERFORMANCE.md` for scope.
- Distinct-topic stress reveals the **next bottleneck**: 1000 topics take **15.6 s**
  to build versus ~155 ms for 10 shared topics. Clustering stays off-thread, but
  pairwise normalization/full edit distance needs optimization with equivalence
  tests. Native navigation on that fixture worked (~268 ms Catalog → Library);
  no frame-rate guarantee or production-scale proof is claimed.
- `crates/lore-app/src/profiling.rs` is an explicitly ignored synthetic-only probe;
  run it only with a new/empty `LORE_PROFILE_DIR` (commands in performance docs).
  Normal workspace tests: **132 pass**, **1 profiling test ignored**. The probe
  was explicitly run for before/after/shared/unique evidence. Current Python suite:
  **26 pass**. Formatting, locked workspace clippy and app build pass.
- `target\debug\lore-app.exe` is rebuilt. The existing normal CLI executable/job
  was not stopped or overwritten. This continuation remains **uncommitted/unpushed**;
  unrelated extractor/test/document edits were preserved, not claimed as this work.

Local evidence/helpers: `%LOCALAPPDATA%\Temp\opencode\lore-model-native-0e9eb361`,
`lore-profile-before-0e9eb361`, `lore-profile-after-0e9eb361`, and
`lore-profile-unique-0e9eb361`. Only synthetic material/test settings are there;
the model test's `models` directory contains hard links, not new downloads.

The clustering target and GPU tag-discovery slice proposed here are completed
above. Native helper/vision/synthesis, broader quality/model comparisons, search
filters and UI virtualization remain open; dense scans are still linear.

## Previous continuation — background catalog and native UI smoke

- `crates/lore-app/src/catalog_worker.rs` now serializes catalog loads, builds,
  manual merge/undo and topic synthesis on one worker. UI rendering no longer
  reads catalog/override files per frame. SQLite is opened read-only for builds;
  catalog output files remain the intended derived writes.
- Summary review/restoration, completed summary jobs and library reloads request
  background rebuilds. Bulk review coalesces requests into **one** follow-up behind
  the active writer, including synthesis. Controls show busy feedback, disable
  competing catalog actions and wake/repaint on progress/completion.
- Synthesis rebuilds its input from current vault data, not a stale UI clone.
  Only unchanged references retain an overview and its AI flag. Changed title,
  chapter, pages or summary drops it; merge/undo drops affected overviews. Books
  with only section summaries now correctly fall back to chunk-derived chapters.
- Stale vault operations/results are rejected; vault switching clears catalog
  state and cancels ordinary load/build work. Switching waits for explicit
  merge/undo/synthesis mutations. Corrupt summaries/catalog/overrides are errors,
  not permission to overwrite them silently; stale merge names are rejected.
- Native automation exposed a shared-widget bug: `WidgetInfo::labeled` was given
  `false`/selection where its parameter means **enabled**. Primary/secondary/etc.
  buttons, navigation, tabs and book cards now report actual enabled state and
  independent selection state. The visual design/layout was not replaced.
- Added 18 app tests plus one core regression (app total **34**, core **81**).
  Coverage includes serialized synthesis/rebuilds, cancellation/no stale writes,
  error preservation, merge/undo, fallback chapters, busy/disabled controls and
  accessibility. Current workspace total: **124 Rust + 23 Python tests**, passing.
  Formatting, locked workspace clippy with `-D warnings`, and the app build pass.
- **Native Windows test passed** using UI Automation and the rebuilt app:
  Catalog Build → Merge → Undo persisted **3 → 2 → 3 topics**; background keyword
  search rendered one result and its passage. Own-window screenshots were reviewed.
  Both windows closed normally. This is not an actual-model inference test.
- The native test used only a synthetic two-book vault, separate `APPDATA`/
  `LOCALAPPDATA`, and `LORE_MODELS_DIR` pointing at an empty folder. The fixture
  and synthetic screenshots are in
  `%LOCALAPPDATA%\Temp\opencode\lore-catalog-native-0e9eb361`.
  Helpers alongside it: `lore-catalog-native-fixture-0e9eb361.py` and
  `lore-catalog-native-smoke-0e9eb361.ps1`. The existing isolated CLI was used only
  for fixture rescan. No real vault writes, OCR run, embedding rebuild, model
  download or changes to real app settings were made by this slice.
- Changes remain **uncommitted/unpushed**. Unrelated worktree changes to the
  sidecar's heading classification/tests and extraction notes appeared during
  this work and were left intact. The latest Python suite (23 tests) passes;
  real-OCR behavior of those edits was not revalidated here.

Limits: the worker serializes **this desktop instance**, not simultaneous CLI/
other-app writers. Output files are individually atomic, not one multi-file
transaction. Cancellation is checked between operations and before the write
batch; a batch already begun may finish in its captured **old** vault, never the
new one. In-flight model calls are not forcibly interrupted or joined by the UI.

The native embedding/reranker and synthetic scaling checks proposed here are
completed above. Helper/vision/synthesis remains a documented installation gap.

## Previous continuation — background search and GUI control tests

The user asked to keep testing/developing and to keep this handoff, README and
status files current. Changes remain **uncommitted and unpushed**.

- Interactive keyword/hybrid search, first-model loading and optional reranking
  now run in `crates/lore-app/src/search_worker.rs`, not the egui event loop.
  One worker owns a persistent router and opens SQLite read-only for each request.
- Search snapshots the query, book/type filters and modes. Editing controls,
  changing vault/models or reloading library data clears old results; request IDs
  reject stale results **and** stale error toasts. Superseded queued searches are
  skipped. Busy text/spinner and the status bar distinguish searching from no hits;
  completion explicitly requests a repaint.
- Model reset/cleanup and confirmed model deletion are serialized on the worker.
  Deletion waits for an active request and stops the router before removing its
  mapped files. New downloads/selections of that model, enrichment jobs and vault
  switches are guarded while deletion is pending; deletion is blocked during
  running jobs. Only synthetic placeholder files were deleted in tests.
- Added pinned, headless `egui_kittest` coverage for every extractor dropdown
  choice and restoring inheritance. It exercises the real selector, **not** the
  full metadata dialog, native window, file picker or GPU renderer.
- 16 app tests cover controls, read-only search/citations/filters, missing
  index/model/DB, semantic/rerank failure fallback, repeated worker use, simulated
  slow-model submission, superseded queries, reset/deletion ordering and shutdown.
  These tests do not instantiate `LoreApp::new` or read remembered app config.
- Workspace tests pass: **105 Rust tests** (80 core, 8 extractor, 1 MCP, 16 app).
  The current Python suite passes **22 tests** (11 OCR, 11 Docling/table).
- Formatting and `git diff --check` pass (only Git's CRLF normalization notices).
  Workspace clippy with `-D warnings` passes; `cargo build -p lore-app --locked`
  rebuilt `target\debug\lore-app.exe`. The locked CLI executable noted below was
  not replaced or stopped.
- No real vault writes, OCR reruns, embedding changes or model downloads were
  performed in this continuation. Native GUI + actual llama.cpp warm-up is still
  unverified for the new worker path.

Important limitation: cancellation is cooperative between blocking operations.
An embedding/rerank/startup request already in progress finishes or times out
before the worker takes the newest search/reset/deletion. The window remains
interactive, but a replacement search may wait. Drop never joins that request.

The catalog slice proposed at this point is now completed above. Native keyword/
catalog UI checks are done; actual-model warm-up remains the next verification gap.

## Earlier continuation — per-book extractor overrides

The local `main` matched GitHub at `2dd9c6a`; the working tree was clean before
this continuation. The previous session's Docling no-text fallback is committed
as `ba9dd74` on top of that. This continuation's changes are not committed or
pushed by this agent.

- `book.json` now has an optional `extractor`: `auto`, `pymupdf` or `docling`.
  Missing/null inherits the vault default in **`lore.toml`** (older notes called
  this file `vault.toml`, incorrectly). It is a saved preference, not a report of
  the last extraction; old books are not automatically pinned to their last backend.
- **⋯ → Edit details → Extractor** offers **Use vault default**, **Auto**,
  **PyMuPDF + Tesseract** and **Docling**. Save does not start OCR. The existing
  re-extract action applies it through the ingest worker.
- `lore add --extractor <choice>` persists the choice even for a finished book
  without `--force`; no extraction runs in that case. Omitted keeps the saved
  choice. `--extractor vault` clears it. Precedence is explicit → book → vault.
- SQLite caches the typed choice with a nullable-column migration. Read-only
  MCP still reads pre-migration caches without modifying them. Rescan and
  export/import preserve the preference; ingest reads `book.json` before the cache.
- The real vault, its OCR text, vectors and `structure.json` were not changed.
  No full-book re-extraction, model download or installation was run.

Verification:

- `cargo fmt --all --check`, workspace clippy with `-D warnings`, and
  `cargo test --workspace --locked` pass (80 core, 8 extractor, 1 MCP).
- All 22 Python sidecar tests pass. `git diff --check` is clean.
- The CLI was built successfully with an isolated target directory:
  `%LOCALAPPDATA%\Temp\opencode\lore-extractor-build-0e9eb361`.
  The normal build could not replace `target\debug\lore.exe` because Windows
  reported access denied; the running process was **not** stopped.
- A temporary-vault check using **only** `testdata/Biologie_6_Pflanzen.pdf`
  passed: new ingest, a conflicting Docling vault default, forced re-extract
  via the saved PyMuPDF choice, structure preservation, metadata-only choice
  updates/reset, rescan, export/import and invalid CLI value rejection.
  The helper is `%LOCALAPPDATA%\Temp\opencode\lore-extractor-smoke-0e9eb361.py`;
  its temporary vaults were cleaned up.
- `cargo build -p lore-app --locked` passes; `target\debug\lore-app.exe` was
  rebuilt. GUI click-through has not been performed.

The per-book backend override is done; per-book device, table-mode and OCR-engine
settings remain future work. The latest continuation above takes priority.

## Previous session — extractor default

The user asked to make Docling the main extractor, accepting the dictionary
trade-off, and asked whether the GPU really makes it slow. Answer: layout and
table models run on the GPU, but Docling's OCR stage (RapidOCR/onnxruntime, no
CUDA provider here) runs on the CPU. Measured on the 4090, 12 pages including
model load: Tesseract path ~37 s, Docling + RapidOCR 79.5 s, Docling + Tesseract
OCR 147 s. Steady state is ~3 s vs ~5 s per page, so a 252-page book is ~13 min
vs ~22–28 min, not 10x slower.

Evidence that the dictionary collapse is **not** an OCR-engine problem:

- Tesseract as Docling's OCR engine (`TesseractCliOcrOptions`) gives the same
  layout; page 208 is still one two-row table.
- Disabling TableFormer (`do_table_structure = False`) makes both pages worse.
- Therefore the layout/table model is responsible. Fix later with a page
  classifier or a hybrid Tesseract pass for dense word lists.

### Implementation

- **Sidecar backend:** `sidecar/lore_extract/docling_worker.py` converts with
  Docling and writes a page/block JSON; `docling_backend.py` runs it in a
  subprocess, forwards `lore-progress` lines as protocol events and supports
  `LORE_DOCLING_PYTHON` for an external interpreter. `main.py` gained
  `--extractor auto|pymupdf|docling`, `--device`, `--table-mode`,
  `--ocr-engine`, `--docling-batch`, and a shared `_finalize` writer so both
  backends produce the same `book.md` / `blocks.jsonl` / `meta.json`.
- **Table handling:** Docling's Markdown pads columns; `compact_table` removes the
  padding and `split_table_text` turns long tables into header-repeating row
  groups (~1800 chars), so a grammar table does not become one oversized chunk.
- **No-text fallback:** any page Docling leaves under 40 characters is re-OCR'd
  with Tesseract for that page only (`needs_tesseract_fallback`), with per-page
  and summary warnings. This is what keeps the 208–237 dictionary pages from
  disappearing.
- **Rust:** `ExtractOptions` and `IngestRequest` carry `extractor`,
  `docling_device`, `docling_table_mode` and `docling_ocr`; `lore add` has
  `--extractor` and `--device`; `VaultConfig` has `extractor` (default `auto`)
  and `docling_device` (default `auto`); the GUI ingest uses the vault config.
  `lore doctor` reports docling availability.
- **Install:** `scripts/install-docling.ps1` creates an isolated venv and prints
  or persists `LORE_DOCLING_PYTHON`. `sidecar/pyproject.toml` has a `docling`
  extra.
- **Bake-off helper:** `scripts/docling_bakeoff.py` gained `--ocr
  auto|rapidocr|tesseract`, `--tessdata`, `--tesseract`, `--table-mode`,
  `--no-tables`, `--name` and a JSON summary.

### Verification done

- `cargo check --workspace --all-targets --locked` passes.
- Sidecar unit tests: 22 pass (11 OCR + 11 Docling/table/fallback).
- End-to-end against a temp vault on source pages 156–160:
  `--extractor docling` produced 5 pages, 12 chunks, table blocks typed `table`;
  `--extractor pymupdf` produced 10 chunks. Docling text was +10% (15,455 vs
  14,076 chars) and the grammar table keeps its three columns.
- A full 252-page Docling pass exposed a real regression: Docling returns no
  text at all for many dense dictionary pages (208–237), losing ~130k characters
  versus Tesseract. The sidecar now retries any page under the 40-character
  health threshold with Tesseract for that page only
  (`needs_tesseract_fallback`), emits `docling_no_text` / `docling_fallback`
  warnings and records `ocr_backend = "docling+tesseract"`. Verified on pages
  208–212 (27,157 chars, no empty page).
- A second full-book run with the fallback completed:
  **663,180 chars / 772 chunks / 3 empty pages** (`ocr_backend =
  "docling+tesseract"`), against 673,603 / 460 / 4 for Tesseract. The glossary
  (pages 203–252) is 213,297 chars vs Tesseract's 215,495 — within 1%, so the
  fallback recovers it. Log: `%TEMP%\lore-docling-full-2.log`. The higher chunk
  count comes from table row groups; retrieval quality on that extraction is
  untested.
- A 9-page batch-boundary check ran the sidecar directly on pages 156–164 into
  `%TEMP%\sidecar-batch-test` and passed: every page marker 156–164 appears
  exactly once (9 pages, 27,124 chars, 93.6 s including model load), so the
  8-page Docling batching does not duplicate or renumber pages.
- The real vault was **not** re-extracted; it is still the Tesseract version.

## Current machine/vault state

- Vault: `C:\Users\panag\Documents\GitHub\Lore\vault`
- Full book: `english-g-access-5-full`
  - 252 pages, 673,603 chars, 460 units, extracted with the **Tesseract** path
  - `structure.json` is present and must be preserved
- Eval: `vault/eval/questions-full.jsonl`, 16 questions
  - keyword recall@5 1.00 / MRR 0.95; hybrid recall@5 1.00 / MRR 0.94
- Embeddings: Qwen3-Embedding 4B, 460 vectors, 2560 dims
- OCR: Tesseract 5.4.0, `deu+eng+osd` in `%LOCALAPPDATA%\Lore\tessdata`
- Docling venv from the bake-off: `%TEMP%\docling-venv` (docling 2.149.0,
  torch 2.14.1+cu130, CUDA available). Recreate it with
  `scripts/install-docling.ps1` if the temp folder is wiped.

## Verify

```powershell
cd C:\Users\panag\Documents\GitHub\Lore
git status
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked

$env:PYTHONPATH = (Resolve-Path sidecar).Path
python -m unittest discover -s sidecar\lore_extract -p "test_*.py"

target\debug\lore.exe --vault vault doctor
target\debug\lore.exe --vault vault health --book english-g-access-5-full
target\debug\lore.exe --vault vault eval --file vault\eval\questions-full.jsonl --no-rerank
target\debug\lore.exe --vault vault eval --file vault\eval\questions-full.jsonl --hybrid --no-rerank
```

`lore doctor` should say `docling not installed` unless
`LORE_DOCLING_PYTHON` is set or Docling is installed in the sidecar interpreter.

## What still needs to be done

1. **Dense dictionary quality.** Fixed for no-text pages by the Tesseract
   fallback. Remaining: Docling still spends time on pages that will fall back,
   and on pages where it returns a *little* text the collapse can still win.
   Consider a cheap pre-check (large dark-pixel ratio / three narrow columns)
   to route those pages straight to Tesseract.
2. **GPU OCR.** RapidOCR still runs on CPU because onnxruntime has no
   `CUDAExecutionProvider`. Try `onnxruntime-gpu` or PaddleOCR-VL on pages 18,
   158, 208; that is the main remaining speed gap.
3. **Per-book override — done in continuation above.** Saved `book.json` choice,
   GUI selector and CLI save/reset; no real-book re-extraction performed.
4. **Re-extract the real book?** The vault copy is still Tesseract. If the user
   wants Docling there: `lore add <pdf> --force --extractor docling` with
   `LORE_SKIP_PAGE_IMAGES=1` and `LORE_SKIP_FIGURES=1`, then re-run tags and
   eval. Expect a different chunk count and re-embedding.
5. **Tag enrichment.** Embedding similarity and model re-rank for tag
   suggestions, curriculum-node filters and `list_topics` from the taxonomy.
6. **Parallel OCR.** `--ocr-workers` for page-level Tesseract.
7. **Page-image storage.** 140 dpi is ~20 MB per page on this scan.
8. **Real classroom validation.** 20 actual lesson questions through the
   GUI/opencode, check citations.
9. **UI thread.** Interactive search/model warm-up and catalog load/build/merge/
   synthesis are off-thread. Some file inspection and per-frame model stats remain;
   large-vault and actual-model native responsiveness still need checking.
10. **Release.** Installers, per-system sidecar bundles, PyMuPDF AGPL decision,
    `main` protection and repository description.

## Important gotchas

- Do **not** set `rerank` default back to true without a verified reranker.
- `structure.json` is why re-extraction keeps Unit 1–4 chapters. Preserve it and
  include it in bundles.
- Docling's Tesseract OCR needs `TESSDATA_PREFIX`; Docling probes
  `tesseract --list-langs` without `--tessdata-dir`, so a local `deu` pack is
  invisible otherwise. `docling_backend` sets it.
- The Rust runner stops a sidecar after 180 s without stdout. Docling conversion
  is batched (default 8 pages) and emits a progress event per batch; keep
  batches small if you add slower models.
- `auto` must stay the default: a machine without Docling would otherwise fail
  every ingest.
- The vault database (`.lore/state.sqlite`) is a rebuildable cache. Vault data is
  not in git.
