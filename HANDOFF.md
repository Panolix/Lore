# Lore handoff — 8 November 2026

Repository: `C:\Users\panag\Documents\GitHub\Lore`
Branch: `main`, clean, synced with `origin/main`.
Latest commit: `fef144e Document today's OCR, UI, retrieval and Docling results`.

Read these first:

- `docs/STATUS.md` — what works and the real-book results
- `docs/PLAN_STATUS.md` — roadmap and explicit remaining work
- `docs/AUDIT_VERIFICATION.md` — audit findings and test counts
- `docs/EXTRACTION_BAKEOFF.md` — Docling vs Tesseract results
- `docs/CURRICULUM.md`, `docs/MODELS.md`, `docs/MCP.md` when relevant

## Product constraints

- **GUI is the primary interface.** CLI is for agents/automation. MCP is optional and deliberately thin.
- Do **not** build remote MCP or MCP resources. A read-only stdio server is enough.
- Keep the UI compact, minimal and Zotero/Obsidian-like: one collapsible sidebar, fewer menus, more content space.
- The user's own UI commit `ace412b` is the base. Build on it; do not revert to the older three-pane layout.
- The vault is local private publisher material. Do not commit vault data, page images, PDFs or GGUF models.
- The full book is already OCR'd. Do not re-run 252 pages unless a change requires it; use `--force` carefully.

## Current machine/vault state

- Vault: `C:\Users\panag\Documents\GitHub\Lore\vault`
- Full book: `english-g-access-5-full`
  - 252 pages, **673,603 chars, 460 units**
  - 250/252 printed pages, offset −2, no landscape pages
  - health: 4 pages with no text (cover, blank, photo pages 10/11), 4 low-confidence, 8 tiny, 0 oversized
  - `structure.json`: Front matter, Unit 1 Australia, Unit 2 Relationships, Unit 3 Big dreams, Unit 4 Connecting in English, Partner pages, Skills File, Grammar File, Vocabulary, Dictionary
  - page images exist at 140 dpi; they were intentionally kept during the last re-OCR (`LORE_SKIP_PAGE_IMAGES=1`)
- Eval: `vault/eval/questions-full.jsonl`, 16 questions across all units
  - keyword: recall@5 1.00, recall@10 1.00, MRR 0.95
  - hybrid: recall@5 1.00, recall@10 1.00, MRR 0.94
  - hybrid + 0.6B rerank: recall@5 0.94, MRR 0.90
- Embeddings: Qwen3-Embedding 4B installed and selected; 460 vectors, 2560 dimensions, 16.7 s
- Reranker: Qwen3-Reranker 0.6B installed; rerank is **off by default** because it did not beat hybrid order. The 4B reranker GGUF download returns HTTP 401.
- Tags: 25 book-level suggestions; 12 heading matches by default. No curriculum tags are approved in the vault yet.
- OCR: Tesseract 5.4.0, `deu+eng+osd` in `%LOCALAPPDATA%\Lore\tessdata`, adaptive 150 dpi for this scan.

## What was done today

1. **OCR correctness**
   - Tesseract TSV decoded as UTF-8 (no `â€”`/`Ã¤`).
   - Local German pack via `scripts/fetch-tessdata.ps1`; `lore doctor` reports languages.
   - Tesseract block/paragraph order preserved.
   - Lines split at wide gutters; adjacent table paragraphs emitted left column then right. Page 18 now reads items 1–5 and 6–10 separately.
   - TSV parsed with `QUOTE_NONE`; no raw TSV rows.
   - Photo/blank pages stay empty instead of PyMuPDF OCR gibberish.
   - German gender forms expanded for search (`Verkäufer/in` → `Verkäuferin`); IPA dotless-i → small capital I.
2. **Structure persistence**
   - `structure.json` applied by ingest, `rechunk` and `rescan`.
   - Structure tab edits start pages/titles, saves, rechunks immediately.
   - Structure included in export/import bundles.
3. **UI**
   - 200 px expanded sidebar, 48 px icon rail, `Ctrl+B`.
   - Library/Search/Review visible; Catalog/Health/Models/Jobs in a collapsed Tools group.
   - Page reader in book detail: prev/next, scan page, printed page, page image, copy page.
   - Suggestions: heading/text filter, book filter, approve/reject visible sets.
4. **Retrieval**
   - 4B embedding downloaded, selected, embedded, measured.
   - Rerank made opt-in; measured results stored in `models.json` notes.
5. **Docling bake-off**
   - `docs/EXTRACTION_BAKEOFF.md`; `scripts/docling_bakeoff.py`.
   - CPU: ~2 min for 3 pages. CUDA (torch 2.14.1+cu130): **32 s** for 3 pages, same quality.
   - Better table structure; worse on the dense dictionary; slower than Tesseract. Tesseract remains default.

## Key files

- `sidecar/lore_extract/main.py` — OCR/TSV/gutter/photo handling
- `sidecar/lore_extract/test_ocr.py` — 11 OCR tests
- `crates/lore-extract/src/pipeline.rs` — ingest/rechunk and structure application
- `crates/lore-core/src/structure.rs` — structure file and chapter override
- `crates/lore-core/src/rescan.rs` — rescan applies structure
- `crates/lore-core/src/curriculum.rs` — book-level tag aggregation
- `crates/lore-app/src/app.rs` — sidebar, page reader state, rerank default
- `crates/lore-app/src/views/book.rs` — page reader and Structure tab
- `crates/lore-app/src/views/review.rs` — Suggestions filters/bulk actions
- `crates/lore-app/src/views/search.rs` — citations and page image
- `crates/lore-core/assets/models.json` — catalog and measured notes
- `scripts/fetch-tessdata.ps1`, `scripts/docling_bakeoff.py`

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

Expected: **75 core, 6 extractor, 1 MCP, 11 sidecar OCR tests.** CI build jobs should pass; the `cargo audit` job is non-blocking. Check current CI with `gh run list`.

## What still needs to be done

1. **PaddleOCR-VL / CUDA ONNX.** Compare PaddleOCR-VL and a CUDA ONNX provider for RapidOCR on pages 18, 158, 208. Docling’s layout models use CUDA, but RapidOCR still runs on CPU.
2. **Per-book layout mode.** If Docling is integrated, make it a per-book “high-quality layout” extractor. Do not make it the global default yet: it is slower than Tesseract and collapses the dictionary page into one table row.
3. **Tag enrichment.** Add embedding similarity and model re-rank for tag suggestions, curriculum-node filters and `list_topics` from the taxonomy.
4. **Parallel OCR.** `--ocr-workers` to cut the 13-minute 252-page run.
5. **Page-image storage.** 140 dpi is ~20 MB per page on this scan; 100 dpi or adaptive DPI would save several GB.
6. **Real classroom validation.** 20 actual lesson questions through the GUI/opencode, check citations; add 5–10 private pages per book type.
7. **UI thread.** Move first-model warm-up and catalog builds off the event loop.
8. **More formats/layout.** Word/PowerPoint/image ingestion, spread splitting, map/vector-region cropping.
9. **Model hygiene.** Pin the embedding revision/SHA-256; resolve the 4B reranker 401 or keep rerank off; run helper/vision JSON and PaddleOCR-VL checks.
10. **Release.** Installers, per-system sidecar bundles, PyMuPDF AGPL decision, `main` protection and repository description.

## Important gotchas

- Do **not** set `rerank` default back to true without a verified reranker. The 0.6B model lowers the full-book score.
- `structure.json` is why re-extraction keeps Unit 1–4 chapters. Preserve it and include it in bundles.
- The docling venv is temporary: `%TEMP%\docling-venv`, with `docling 2.149.0` and CUDA torch `2.14.1+cu130`. Recreate it from `docs/EXTRACTION_BAKEOFF.md` after a reboot.
- The full book’s source PDF has a very long filename; use `Get-ChildItem 'C:\Users\panag\Documents\GitHub' -Filter 'English G Access*.pdf'` or `vault/books/english-g-access-5-full/source.pdf`.
- The vault database (`.lore/state.sqlite`) is a rebuildable cache. Vault data is not in git.
- If you re-extract, use `LORE_SKIP_PAGE_IMAGES=1` and `LORE_SKIP_FIGURES=1` to keep the existing 140 dpi page images; then re-run `lore tags suggest` and the eval.
- The user’s current request is still open around Docling-as-default. The evidence says **not globally**: use it as an optional/per-book layout backend unless the user explicitly insists after seeing the dictionary trade-off.
