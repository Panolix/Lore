# Lore handoff — 8 November 2026 (extractor default)

Repository: `C:\Users\panag\Documents\GitHub\Lore`
Branch: `main`. The previous handoff is in git history.

Read these first:

- `docs/EXTRACTION_BAKEOFF.md` — Tesseract vs Docling, with today's numbers and
  the decision to make Docling the default when it is installed
- `docs/STATUS.md` — what works and the real-book results
- `docs/PLAN_STATUS.md` — roadmap and explicit remaining work
- `docs/AUDIT_VERIFICATION.md` — audit findings and test counts
- `docs/ARCHITECTURE.md`, `docs/MODELS.md`, `docs/MCP.md` when relevant

## Product constraints

- **GUI is the primary interface.** CLI is for agents/automation. MCP is optional
  and deliberately thin.
- Do **not** build remote MCP or MCP resources. A read-only stdio server is enough.
- Keep the UI compact, minimal and Zotero/Obsidian-like: one collapsible sidebar,
  fewer menus, more content space.
- The user's own UI commit `ace412b` is the base. Build on it; do not revert to
  the older three-pane layout.
- The vault is local private publisher material. Do not commit vault data, page
  images, PDFs or GGUF models.
- The full book is already OCR'd. Do not re-run 252 pages unless a change requires
  it; use `--force` carefully.

## What changed in this session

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
- Sidecar unit tests: 20 pass (11 OCR + 9 Docling/table tests).
- End-to-end against a temp vault on source pages 156–160:
  `--extractor docling` produced 5 pages, 12 chunks, table blocks typed `table`;
  `--extractor pymupdf` produced 10 chunks. Docling text was +10% (15,455 vs
  14,076 chars) and the grammar table keeps its three columns.
- A full 252-page Docling pass was started into `%TEMP%\lore-docling-vault`
  (page images and figures skipped) and was still running when this handoff was
  written; its log is `%TEMP%\lore-docling-full.log`. Check the log for the final
  pages/chars/chunks before quoting numbers, and delete that temp vault freely.
  The real vault was **not** re-extracted.
- A 9-page batch-boundary check ran the sidecar directly on pages 156–164 into
  `%TEMP%\sidecar-batch-test` and passed: every page marker 156–164 appears
  exactly once (9 pages, 27,124 chars, 93.6 s including model load), so the
  8-page Docling batching does not duplicate or renumber pages.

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

1. **Dense dictionary quality.** Docling flattens dictionary pages into table
   rows. A per-page classifier that routes dense word lists to the Tesseract
   path would keep the table win without the lookup regression.
2. **GPU OCR.** RapidOCR still runs on CPU because onnxruntime has no
   `CUDAExecutionProvider`. Try `onnxruntime-gpu` or PaddleOCR-VL on pages 18,
   158, 208; that is the main remaining speed gap.
3. **Per-book override.** The backend is chosen per ingest/vault, not stored per
   book. A mixed vault (Docling textbooks, Tesseract dictionaries) needs a
   `book.json` field and a UI toggle.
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
9. **UI thread.** Move first-model warm-up and catalog builds off the event loop.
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
