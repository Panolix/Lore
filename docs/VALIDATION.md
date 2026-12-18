# End-to-end validation (2026-12-18, follow-up pass)

Scope: interactive UI checks, non-PDF formats, heavy/optional workflows, MCP
session behaviour, and scale/edge cases. Only public school material or
synthetically generated files were used; all vaults lived in temporary folders
and were removed afterwards. No personal documents were processed and the
user's real config/vault were left untouched.

## Interactive UI checks

- **Settings → MCP** was launched from the real debug app
  (`target/debug/lore-app`, not just unit tests): the tab renders the toggle,
  the active badge, the local command and copyable opencode/Claude snippets,
  plus the safety note. No overlapping widgets.
- **Search hit context**: after adding the two actions, the actual app window
  was launched with a live query (`Brücke`): hits are highlighted in the list
  and the passage, the fixed header shows **“In der Bibliothek öffnen”** and
  **“PDF öffnen”** side by side with **“Text kopieren”**, and only the long
  passage scrolls, so buttons stay visible after auto-scrolling to the first
  match.
- **Kittest interaction test** (`hit_context_buttons_trigger_library_jump_and_source_open`):
  programmatically clicks both new buttons and asserts the in-app library
  action `(book_id, page)` and the vault source path are triggered correctly;
  `hit_source_file_resolves_only_the_vault_copy` covers missing files and path
  traversal rejection; `open_file` reports missing files without spawning a
  viewer.
- OS-level mouse automation through the locked screen was not possible during
  this pass; visible screens were verified via real app-window screenshots and
  logic via kittest.

## Non-PDF formats (live ingest through `lore add`)

Generated synthetic English worksheet material with bundled Python
(`docx`, `pptx`, Pillow) and ingested each format:

| Format | Result | Citation location | Notes |
| --- | --- | --- | --- |
| DOCX | 2 chunks (`exercise`, `solution`), 1 figure, table preserved | `section` positions 2 and 3 | solution links/citation labels use sections, not PDF pages |
| PPTX | 1 exercise chunk + 1 figure on slide 2 | `slide` position 1 | slide 2 is mostly an image and correctly flagged as sparse text |
| PNG | 1 exercise chunk, 1 figure, 184 extracted chars | `image` position 1 | Docling image OCR worked |
| JPEG | same as PNG | `image` | 1 chunk |
| TIFF | same as PNG | `image` | 1 chunk |
| BMP | same as PNG | `image` | 1 chunk |

Search across the mixed vault returned DOCX, PPTX and image hits with typed
`source_location` values (`section`, `slide`, `image`); the JSON payloads kept
the correct format-specific positions.

## Heavy / optional workflows

- **Caption**: `lore caption` on the worksheet figure and on izpb p. 45 chart
  crops with Qwen3-VL 8B completed in ~19–21 s. The chart prompt was improved
  to request verbatim chart titles, axis labels and visible numbers; after the
  change captions named India (72.2) / China (63.9) and countries such as
  Nepal/Liberia, though the chart metric was still sometimes vague. Captions
  remain reviewable drafts (`ai_generated=true`, `reviewed=false`).
- **Summaries**: `lore summarize` produced 2 chapter + 2 section summaries for
  the worksheet in 20.3 s with Qwen3-VL 8B; `summaries.json` contained 4
  rows.
- **Catalog**: `lore catalog` wrote `catalog.json`, `topics.json` and
  `CATALOG.md`; `--synthesize` completed in 8.3 s using the helper model and
  included all books in the vault.
- **Backup**: `lore backup` copied 76 files (7 MB) with `manifest.sha256`;
  `shasum -a 256 -c manifest.sha256` verified checksums.
- **Export/import**: `lore export --include-images --include-source --for opencode`
  exported 6 books, 7 units, 6 figures, 4 summary rows plus an
  `opencode.example.json`. Import into an empty vault restored all 6 books
  with their original `source.*` files (`.png/.jpg/.tiff/.bmp/.pptx/.docx`)
  and figures; search on the imported vault worked; `lore rescan` rebuilt 6
  books / 7 chunks / 6 figures with 0 removed.
- **Vision rescue**: `lore rescue --page 1` on a temporary synthetic blurred
  scan page completed in 58.2 s with Qwen3-VL 8B, wrote `rescue.json`,
  replaced the page text with a clean transcription and rechunked the book
  to 1 unit. Note: this tested the explicit-page rescue path; the test scan's
  OCR confidence was 96.4%, so automatic low-confidence candidate selection
  was not triggered in this run.
- **Curriculum tagging**: importing a small YAML curriculum, running
  `lore tags suggest` (heading-only mode) produced the expected `Passiv` /
  `Passive voice` candidate with score 1.00 from the worksheet's exercise
  heading, and `lore tags approve` added `Passiv` to `book.json` tags and
  `curriculum_tags.json`.
- **Full 292-page school textbook** (`English G Access G9 Band 6`, 45 MB):
  see final result section below.

## MCP long-running session behaviour

- Start `lore serve` while `mcp_enabled = true`, complete `initialize`.
- Flip `lore.toml` to `mcp_enabled = false` **while the process is running**:
  the already-running session still answered `tools/list` (17 tools) and a
  `list_books` call.
- A **new** session while disabled exited with code 1 and the clear message
  `MCP access is disabled for this vault…`.
- Re-enabling `mcp_enabled = true` allowed a new session to initialize again.

## Scale and edge cases

- **Scale profile** (ignored profiling test, debug build): 100 synthetic books,
  10,000 chunks, 2560-dim vectors (179 MB temp vault). Keyword search
  ~2.0–2.2 s and hybrid-without-model ~2.5 s per query in debug (model
  latency excluded); catalog worker ~171 ms; catalog rebuild ~179 ms; test
  completed in 21 s. (Release builds are faster; these are debug numbers.)
- **CJK / math Unicode**: synthetic PDF with Chinese text and mathematical
  symbols extracted correctly (Chinese text preserved; `∫`, `∑`, `→`, `≤`,
  `½`, `mc²` present with a Unicode font). RTL Arabic/Hebrew synthetic page
  was **not** a fair shaping test: the test PDF generator wrote glyphs in
  visual order without bidi shaping, so both extractors mirrored what the PDF
  contained. CJK works; RTL extraction quality still needs a properly shaped
  RTL fixture.
- **Corrupted files**: truncated PDF, invalid DOCX and empty PNG all failed
  cleanly with exit code 1 and explicit error messages; no panic. Each failed
  ingest left a `failed` book record/folder in the temporary vault (expected
  retryable state, but users will see failed entries until removed/retried).
- **Huge input**: the 45 MB / 292-page textbook exercises large-file copy,
  extraction, figure handling and persistence (result below).

## Full textbook result

Full Docling extraction of *English G Access G9 Band 6* (292 pages, 45 MB
source PDF), `--no-embed`:

- **398.6 s** wall time; finished `status = ready`.
- **292/292 pages**, 812,594 characters, **706 chunks**, **194 figures**,
  **137 table blocks**, 0 tiny / 0 oversized chunks.
- Printed page numbers found on **288/292 pages**; 6 pages needed OCR and 1
  page was below the low-confidence threshold (real photo/scan layout pages
  surfaced as `needs_ocr` / `ocr_low_confidence` warnings).
- Chunk kinds: 533 explanation, 129 exercise, 28 table, 7 assessment,
  5 vocabulary, 4 summary; 5 exercise labels with solution links not
  detected in this run.
- Vault output size ~210 MB.
- Search checks returned expected pages for “Tiresias Kae Tempest” (p. 19,
  287–288, 14–15), “Theme for English B Langston Hughes” (p. 287–288, 15),
  “TIP Imagery similes metaphors” (p. 17, 90), and “profile pictures first
  impressions” (p. 13, 89, 282).
- **Bug found and fixed during this run:** this PDF only bookmarks the first
  unit (all 9 bookmarks stop at p. 14). Chapter assignment initially projected
  “Unit 1: Who are you?” across the whole remaining book (689/706 chunks in
  one chapter). Fix: bookmarks now apply only through their last covered
  page (`outline_max_page`), leaving later extractor headings authoritative,
  and a carry-forward pass fills only passages that have no chapter heading
  of their own. After the fix the book has **25 chapter groups** with Unit 1
  correctly covering its 54 chunks through p. 33 and later units/grammar
  sections separated. Added regression tests.
- Health issues remaining on this real book: `needs_ocr` ×6 (high, photo/blank
  pages), `ocr_low_confidence` ×1, `exercise_gaps` ×10,
  `duplicate_exercise_labels` ×1, `units_end_mid_sentence` ×316 (low). These
  are surfaced for review rather than hidden.

## Remaining limitations

- Windows/Linux live runs were not possible on this machine; cross-platform
  code paths are compiled only on macOS during CI/local checks.
- Only a small-book caption/summarize/rescue sample was run; full-book caption
  passes on large titles take proportionally long (~10 s per figure on this
  machine).
- Model download/delete UI flows were not exercised destructively (to avoid
  touching installed user models); `models list`, `runtime list` and `doctor`
  were inspected read-only.
- Full-book captioning/summaries were exercised on small books; on the
  292-page textbook this would take roughly ~10 s per figure with Qwen3-VL 8B.
- RTL extraction needs a properly shaped test PDF; the synthetic one written
  here had visual-order glyphs, so it only verified faithful passthrough.
