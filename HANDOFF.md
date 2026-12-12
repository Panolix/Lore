# Handoff for Next Agent (`Lore` UX, Multi-Grade, Progress & Health Fixes)

## 1. Current Repository & Release State

- **Workspace:** `c:\Users\panag\Documents\GitHub\Lore` (`main` branch, clean working tree except this `HANDOFF.md`)
- **Latest pushed commits on `main`:**
  - `87887c7` â€” `Refine OCR and extraction roadmap in FUTURE_OCR_IMPROVEMENTS.md`
  - `ce28c18` â€” `Release Lore 1.2.0: audit fixes, UI polish, and Docling PDF/Office extraction` (tagged `v1.2.0`)
- **GitHub Release / CI:**
  - `v1.2.0` release notes published at `https://github.com/Panolix/Lore/releases/tag/v1.2.0`.
  - GitHub Actions tagged release workflow `48975904003` (`v1.2.0`) was `in_progress` at last check (builds `Lore-1.2.0-windows-x64-setup.exe`, `Lore-1.2.0-windows-x64.zip`, `SHA256SUMS.txt`). `main` CI run `48975903842` already completed with `success`.
- **Current verified baseline before these new UX fixes:**
  - `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `git diff --check`: passing.
  - `cargo test --workspace --locked`: `267` passed, `0` failed, `2` ignored.
  - Python sidecar `unittest`: `54` passed, `0` failed.

### Status: issues Aâ€“D implemented in the working tree (2026-12-12)

- **A â€” progress resets:** Docling heartbeat is now `lore-heartbeat`; the sidecar forwards `{"event":"heartbeat"}` to stdout, Rust parses `ExtractEvent::Heartbeat`, and the app never moves `job.page`/`job.progress` backwards. Extraction, figures/chunking and embedding are scaled into one bar; `Warn` no longer prints `page 0` when the page is unknown.
- **B â€” Pages/language input:** `All pages` vs `Page range` toggle (default all pages); `parse_page_range` accepts `all`, `all pages`, `alle`, `alle seiten`, `*`, `pages 1-24`, en/em dashes; upload and metadata language rows have `Auto`/`de`/`en` pills plus normalization.
- **C â€” multi-grade:** `Book::grades`, safe `books.grades` migration, CSV helpers, `Book::with_grades`/`effective_grades`/`matches_grade`, title inference, and propagation through bookfile/db/catalog/export/pipeline/CLI/MCP/app. Existing rows are backfilled from confident titles (`9/10` â†’ `[9, 10]`) on writable open, and a one-time pass rewrites `book.json` from the migrated row without changing `pipeline_version`.
- **D â€” Health:** `Pending`/`Working` books return an informational `extraction_in_progress` note and skip page/language/quality checks; zero-page/zero-chunk books report `extraction_incomplete` in the UI as `pending` rather than `N issue(s)`.
- **Figures/tags paper cuts:** failed previews retry instead of staying "Image missing", the 733-figure grid is virtualized (no texture thrash/flashing), stage hover text explains captions, and OCR-noise tags are sanitized on read and while generating new tags.
- **Clutter/model audit:** the Models screen hides optional/unvalidated models behind a toggle and offers one-click cleanup of orphan GGUF files; the unvalidated 4B reranker is no longer "recommended" (the measured 0.6B is); OCR model entries are marked reserved and hidden because extraction currently uses Docling/Tesseract engine settings; the duplicate Settings â†’ Models tab was removed. `lore models list` now counts orphan files in its disk total.
- **Hands-off ingest:** Add material now opens straight into **Add filesâ€¦ / Add folderâ€¦** with metadata under an optional collapsed section; folders are scanned recursively, drag-and-dropped folders work, subject and grade are inferred from names, and the app returns to the finished material when the queue drains. Batch imports are serialized so only one GPU job runs at a time. Search offers **Build search index** when a vault predates the embedding model/`llama-server`, and ingest messages explain why embedding was skipped. Review moved under Tools, Library lost its redundant Import button, and Export hides harness/format switches under Advanced.
- **Quality-aware indexing:** pages below 50% OCR confidence are excluded from chunking/search (ingest, rechunk and rescan), while Health still reports them for re-OCR. The reference book dropped the cover/page 8/page 134 garbage and now has 1,077 units/vectors. Solution classification is heading-aware, so prose titles such as “Frieden – die einzige Lösung für die Zukunft” are no longer emitted as answer units.
- **Tags/Catalog/figure clarity:** auto tags are subject/grade/type only; a one-time pass removes old chapter tags from DB and `book.json`. Catalog is labelled optional, chapter lists collapse, noisy/Untitled chapters are filtered, synthesis/merge live under `•••`, and the Library button says “Export for AI”. Figure previews scale to fit the window.
- **Vision rescue + layout:** `lore rescue` transcribes low-confidence/image-only pages with the helper vision model, quality-gates the text, stores it in `rescue.json`, and reintegrates it during chunking. The Library header is fixed-height, the scroll id resets per category/search/sort, and a single material uses full width; short rescued chapter titles are kept for books with rescues.
- **Verified:** `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked` (**295 passed, 2 ignored**), Python `unittest` (**54 passed**).
- **Release:** 1.3.0 shipped the hands-off ingest/multi-grade/reliability batch; 1.3.1 adds quality-aware indexing; 1.3.2 fixes solution-heading classification; 1.4.0 starts vision rescue and fixes the Library card clipping; 1.4.1 compacts the Library header and keeps short rescued chapter titles; 1.4.2 makes the materials list fill its column so one item does not scroll; 1.4.3 limits tags to stable metadata, cleans old chapter tags, collapses/filters Catalog chapters, and constrains figure previews; 1.4.4 gives the figure preview a pointer-cursor close button and outside-click dismissal; 1.4.5 keeps subject/grade/title fields expanded in Add material and infers the material type from file names; 1.5.0 adds a Review and process step and cancels running ingest jobs. Patch notes live in `docs/releases/`; the CI release job publishes the matching file for each `v*` tag.

---

## 2. User-Reported Bugs & UX Issues to Fix Next

The user reported four concrete UX/pipeline issues (plus an uploaded screenshot of the Health screen) and asked to audit & clean up the whole flow:

### Issue A â€” Progress bar periodically snaps back to `1/260 pages` (CONFIRMED ROOT CAUSE)
- **Symptom:** While processing a 260-page textbook, the Jobs progress bar keeps advancing in the background but periodically snaps back to `1/260 pages`.
- **Exact root cause:**
  1. `sidecar/lore_extract/docling_worker.py` line `459`: `heartbeat()` prints `"lore-progress 0 0"` to `stderr` every 15s while a Docling batch runs (`batch_pages = 8`).
  2. `sidecar/lore_extract/docling_backend.py` lines `189â€“196`: parses `"lore-progress 0 0"` and invokes `on_progress(0, 0)`.
  3. `sidecar/lore_extract/main.py` lines `1493â€“1495`: computes `page=max(1, done - first_page + 1)` -> `max(1, 0 - 1 + 1) = 1`, emitting `{"event":"progress","page":1,"total":260}`.
  4. `crates/lore-app/src/app.rs` lines `1163â€“1170`: overwrites `job.page = 1` and `job.progress = 1.0 / 260.0` unconditionally!
- **Fix to implement:**
  1. Change `heartbeat()` in `docling_worker.py` to print `"lore-heartbeat"` (still feeds `crates/lore-extract/src/runner.rs` stall watchdog without touching progress).
  2. In `docling_backend.py`, handle `"lore-heartbeat"` without calling `on_progress`, and only call `on_progress(done, total)` when `done > 0 and total > 0` (check existing `test_docling.py` line `237` uses `lore-progress 1 2`).
  3. In `main.py` `_extract_docling` (line `1493`), ignore `done <= 0` and enforce monotonically non-decreasing `last_reported_page`.
  4. In `crates/lore-app/src/app.rs`:
     - Guard `ExtractEvent::Progress` monotonically (`job.page = job.page.max(page)`), scale extraction + chunking + embedding progress cleanly across `[0.0..1.0]` instead of jumping back to `0.0` when embedding starts (`ModelJob` line `1234` and `StageStarted` line `1154` currently hardcode `"extracting"` for all stages).
     - Fix `ExtractEvent::Warn` (line `1173`) so `page: None` does not display `"page 0: ..."`.

### Issue B â€” Why users think they need to enter `"all pages"` & fragile `Pages` input (CONFIRMED)
- **Symptom:** The Add Material dialog (`crates/lore-app/src/app.rs` lines `1722â€“1726`, `parse_page_range` lines `4045â€“4073`) shows `.hint_text("all pages, or 1-24 for a partial test")` inside a blank `TextEdit`. If a user actually types `"all pages"` or `"all"` or uses an en-dash `"1â€“24"`, `parse_page_range` fails with `"Pages must look like 1-24"`.
- **Fix to implement:**
  1. Add an explicit **`All pages`** toggle/pill (`upload_all_pages: bool`, `true` by default) in `upload_dialog`; only show the range box (`1-24`) when switching to **`Page range`**.
  2. Also harden `parse_page_range` so `""`, `"all"`, `"all pages"`, `"alle"`, `"alle seiten"`, `"*"` return `Ok(None)`, and en-dashes/em-dashes (`â€“`, `â€”`) normalize to `-`.
  3. Improve the `Language` row in `Add material` and `Material metadata` with clear quick-select buttons (`Auto`, `de`, `en`) + input normalization (`German`/`Deutsch` -> `de`, `English` -> `en`, `Auto` -> `""`).

### Issue C â€” Multi-grade books (`9/10`, `5/6`, `7-8`, `9, 10`) & automatic inference from filenames/titles
- **Symptom:** Textbooks like `Entdecken und Verstehen 9/10` (`9` and `10`) are rejected in `Add material` (`parse::<u8>()` returns `"Grade must be a number, for example 6"`, `app.rs` lines `1768â€“1778`) and silently dropped in `Material metadata` (`views/book.rs` line `1086`). Even if stored as `9`, filtering Library / Search / Export for `Grade 10` misses the book, and leaving Grade blank does not infer `[9, 10]` from `"Entdecken und Verstehen 9 10"`.
- **Plan already mapped across crates:**
  1. **`crates/lore-core/src/model.rs`:**
     - Keep `pub grade: Option<u8>` for backward compatibility (primary/first grade) and add `#[serde(default, skip_serializing_if = "Vec::is_empty")] pub grades: Vec<u8>`.
     - Add `parse_grades(&str) -> Result<Vec<u8>, String>` (accepts `"9"`, `"9/10"`, `"9-10"`, `"9â€“10"`, `"9, 10"`, `"9 & 10"`, `"9 und 10"`, `"5-7"`, `"Grade 9/10"`, `"Klasse 9/10"`; bounded to `1..=13`), `format_grades(&[u8])`, `format_grades_label(&[u8])` (`"Grade 9"` / `"Grades 9/10"`), `infer_grades_from_title(&str) -> Vec<u8>` (matches `Klasse/Grade/Jgst` prefixes, `a/b` or `a-b` pairs, or trailing space-separated pairs like `"Entdecken und Verstehen 9 10"` where `1..=13` and `b - a <= 2` so years like `1945` or editions never trigger).
     - Add `Book::with_grades`, `Book::effective_grades()`, `Book::matches_grade(u8)`, and update `Book::meta_line()`.
  2. **`crates/lore-core/src/{bookfile.rs, db.rs, catalog.rs, export.rs, lib.rs}`:**
     - Add `grades: Vec<u8>` to `BookFile`, `CatalogBook`, `BundleIndexEntry`.
     - In `db.rs`, add safe schema migration `ALTER TABLE books ADD COLUMN grades TEXT NOT NULL DEFAULT ''` guarded by `book_grades: bool` on `Store` (preserving read-only MCP compatibility in `open_read_only`). Store CSV (`"9,10"`), add `Store::set_book_grades`, and update `matching_book_ids` so filtering by `Grade 9` **or** `Grade 10` returns `[9, 10]` books.
     - Update `select_books` in `export.rs` and `list_books`/`search`/`list_categories`/`curriculum` matching in `lore-cli` (`main.rs` + `mcp.rs`) to use `effective_grades()` / `matches_grade()`.
  3. **`crates/lore-extract/src/pipeline.rs`:**
     - Add `pub grades: Vec<u8>` to `IngestRequest`. If `grades` and `grade` are both empty on a new book, infer from `title` via `infer_grades_from_title(&title)`. Emit `"grade 9"`, `"grade 10"` in `auto_tags`.
  4. **`crates/lore-app/src/`:**
     - Update `app.rs` (`upload_dialog`, `areas`, `queue_ingest_with`), `views/book.rs` (`edit` modal & `inspection_worker.rs` init), `views/library.rs` (book appears under **both** `Grade 9` and `Grade 10` in sidebar tree), `views/search.rs` (grade dropdown collects `effective_grades()` and filters via `matches_grade()`), `views/catalog.rs`, `views/settings.rs`, and `widgets::book_meta_line`.

### Issue D â€” Health view shows `0 pages Â· 0 units Â· ... low: the book has no language code` while extracting (CONFIRMED)
- **Symptom (user screenshot):** While `Entdecken und Verstehen 9/10` has `0 pages Â· 0 units` (extracting / unextracted, before `detect_language` finishes at `pipeline.rs:420`), Health (`crates/lore-core/src/health.rs` & `crates/lore-app/src/views/health.rs`) flags `1 issue(s): [low] the book has no language code Â· fix: Set the language in the material metadata.`
- **Fix to implement:**
  - In `crates/lore-core/src/health.rs` `check_book`:
    - When `book.status == BookStatus::Pending || book.status == BookStatus::Working`, return early with an informational `extraction_in_progress` note (`"Extraction is in progress â€” page, language, and quality checks update once finished."`) and **skip** false `language_missing` / `printed_pages_incomplete` checks.
    - When `book.page_count == 0 && chunks.is_empty()` (e.g., failed/unextracted), report `extraction_incomplete` (`"No pages or units extracted yet."`) instead of blaming missing language code.

### Additional Smaller Paper Cuts Found During Code Audit (Recommended to clean up in the same pass)
1. **`views/book.rs` line `1086`:** Silently dropped invalid grade text (`parse::<u8>().ok()`). With `parse_grades`, validate explicitly and show a toast if invalid instead of silently erasing user input.
2. **Drag-and-drop & unconfigured ingest (`app.rs` lines `1296â€“1307`, `2913â€“2934`):** `queue_ingest` passes empty grade/language â€” wiring title grade inference + auto-language detection handles drag-and-drop seamlessly too.
3. **`app.rs` `Add material` modal:** Allow clicking an existing area pill even when multi-grade (`History Â· Grades 9/10`), and check whether `views/catalog.rs` groups multi-grade books cleanly (`format_grades_label`).
4. **Release note reminder:** Notice after fixing these, bump patch/minor version cleanly across `Cargo.toml`, `Cargo.lock`, `installer/Lore.iss`, and `crates/lore-cli/src/mcp.rs` (`MCP_VERSION` + `#[tool_handler(version = ...)]` asserted by `mcp_version_matches_the_crate`) before any new release/tag.

---

## 3. Exact Line-Number Map for Key Files

- `sidecar/lore_extract/docling_worker.py` â€” `405â€“465` (`convert`, `heartbeat` `"lore-progress 0 0"`)
- `sidecar/lore_extract/docling_backend.py` â€” `185â€“202` (`stderr` progress parsing)
- `sidecar/lore_extract/main.py` â€” `1488â€“1497` (`on_progress` clamping `max(1, done - first_page + 1)`)
- `crates/lore-app/src/app.rs` â€” `1153â€“1271` (`UiEvent` progress handling), `1296â€“1558` (`queue_ingest`, `reingest_book`, `queue_ingest_with`), `1566â€“1825` (`upload_dialog`), `4045â€“4073` (`parse_page_range`)
- `crates/lore-app/src/views/jobs.rs` â€” `54â€“125` (progress card & page counter)
- `crates/lore-app/src/views/book.rs` â€” `970â€“1120` (`Material metadata` modal)
- `crates/lore-app/src/views/library.rs` â€” `84â€“155`, `308â€“360` (`library_grade` & tree grouping)
- `crates/lore-app/src/views/search.rs` â€” `315â€“362` (`material_filters` grade dropdown)
- `crates/lore-app/src/views/health.rs` â€” `8â€“150`
- `crates/lore-core/src/health.rs` â€” `85â€“460` (`check_book`)
- `crates/lore-core/src/model.rs` â€” `201â€“310` (`Book` & `meta_line`)
- `crates/lore-core/src/bookfile.rs` â€” `60â€“159` (`BookFile`)
- `crates/lore-core/src/db.rs` â€” `26â€“45`, `155â€“158`, `532â€“710`, `778â€“860`, `940â€“980`, `2684â€“2716`
- `crates/lore-core/src/catalog.rs` â€” `60â€“75`, `815â€“855`
- `crates/lore-core/src/export.rs` â€” `32â€“55`, `254â€“265`, `351â€“368`, `598â€“644`
- `crates/lore-extract/src/pipeline.rs` â€” `13â€“69`, `235â€“369`, `418â€“426`, `642â€“695`, `930â€“1010`
- `crates/lore-cli/src/main.rs` â€” CLI `--grade` / search / export / curriculum (`2430`)
- `crates/lore-cli/src/mcp.rs` â€” `42â€“65`, `230â€“410`, `944â€“952` (`MCP_VERSION`)
