# Lore handoff — 10 November 2026 (private v1.0 release)

## Read first

1. `docs/PRODUCT.md` — general lesson-knowledge workflow, organization model and quality policy.
2. `docs/STATUS.md` — capabilities, verification and remaining limits.
3. `docs/PLAN_STATUS.md` — the single active backlog.
4. `docs/OCR_TUNING.md` — Docling OCR choices, values, measurements and limits.
5. `docs/MEDIA.md` — media IDs, association evidence, bounds and consumer smoke.
6. `docs/ARCHITECTURE.md`, `docs/MCP.md`, `docs/FORMATS.md` — data/consumer/source contracts.

Older handoffs and evidence are in `docs/history/`. Historical “next”, “uncommitted”
and “not implemented” statements are not current instructions.

## Current checkpoint

- Branch: `main`, clean and synchronized with `origin/main`.
- Delivery commits: **`ff13a64` Lore 1.0.0 private build**, **`a0e792c`
  packaging/licensing docs**, **`a1336b7` MCP hybrid and 0.45 gate**, **`baac04b`
  media Review queue**, **`8333a35` book-detail worker**, **`ca570ff`
  reliability/OCR/hybrid validation**, **`94d5a63` embedding preservation/recovery
  inputs**, **`75e8844` off-thread vault writes/recovery**, **`6299ab1` 8B
  default/audit** and **`9186c7b` model-server hardening**. Earlier media work:
  **`1a4d589` reviewed media descriptions**, **`c054249` hybrid no-match gate**,
  **`e3d7ae0` Docling coverage fallback** and **`c52422d` deterministic media
  briefs**; the broader setup/category checkpoint was `344b085`.
- Previous checkpoint: `f7cf0f3` Add cited source media access for lesson knowledge.
- User-confirmed scope: a local knowledge-base builder for **English and History
  separately, by grade**. Materials include PDFs, DOCX, PPTX, single images,
  worksheets, maps and tables. The teacher wants to upload into a subject/grade
  place, process into citable high-quality source evidence, then give **only that
  category** to an external AI agent or export bundle. The agent selects relevant
  pages/passages for a prompt and cites them; Lore does not plan lessons itself.
- Workstation: **Ryzen 7 7800X3D (8C/16T), 32 GB RAM, RTX 4090 24 GB**.
  Quality-first backend/model tuning; use the CPU or GPU where appropriate.
- Working policy: small coherent tested commits/pushes with matching docs.
  Never force-push or include private/publisher material, vault data, rendered pages,
  model weights or logs.

## Working environment (local machine, not in git)

- Permanent Docling environment:
  `%LOCALAPPDATA%\Lore\docling-venv\Scripts\python.exe`
  (copied from the temporary bake-off venv and verified with CUDA).
- `LORE_DOCLING_PYTHON` is saved as a user environment variable to that path.
  `sidecar/lore_extract/docling_backend.py` also auto-discovers the same stable
  path, so new shells and the desktop app find Docling without manual setup.
- The user’s local `vault/lore.toml` is set to `docling_ocr = "rapidocr-torch"`.
  That file is private/ignored and is **not** part of the commit.
- Docling 2.149.0, docling-core 2.106.0, PyTorch 2.14.1+cu130, RapidOCR 3.10.0,
  ONNX Runtime 1.31.1 (CPU-only providers), Tesseract 5.5.3 (user-local Windows
  build; 5.5.4 has no packaged Windows installer), llama.cpp b12189.
  Docling/PyTorch/RapidOCR/ONNX/PyMuPDF are current; Rust is now 1.99.1 and CI
  pins the same. Keep the workspace MSRV at 1.92 unless intentionally raised.
- PyTorch 2.14.1+cu130 is the newest wheel on the CUDA 13.0 index. PyPI offers
  2.15.0, but no matching cu130 Windows wheel was available; do not force it.
  `pip list --outdated` also reports transitive packages (e.g. huggingface_hub,
  docling-parse) and unrelated packages in the shared venv; do not bulk-upgrade
  them without a clean Docling environment and a compatibility test.
- The selected Qwen3-Embedding 4B and Qwen3-VL 8B helper/vision model are
  installed. The selected 4B reranker, optional 27B helper/vision model and
  PaddleOCR-VL model are **not downloaded**.

## What is now implemented

### Subject/grade organization and scoped access

- Library has **virtual categories** derived from book metadata:
  `English → Grade 7`, `History → Grade 7`, etc. No physical path is used as the
  contract, so rescans/bundles remain portable.
- Selecting a category filters the material list; **Add material** pre-fills the
  selected subject/grade, making it feel like uploading into that folder.
- Export dialog accepts a category (subject + grade), so a bundle contains only
  that category. A single-book selection still overrides it. The CLI supports
  `lore export <dir> --subject English --grade 7 --include-images --include-source`.
- CLI `lore search` now accepts `--subject`, `--grade` and `--material-type` in
  addition to `--book`/curriculum filters. MCP already accepts subject/grade/type.
  This lets an external agent stay inside one subject/grade.
- Category export was verified on a synthetic native vault: two English-7 books,
  three units and two figures in the bundle; CLI search returned the expected
  English-7 hits with typed citations.

### Docling OCR choice

- `docling_ocr` values: `auto` (default, Docling’s choice), `rapidocr`,
  `rapidocr-torch` (CUDA when available), `tesseract`.
- Settings → Extraction exposes the choice; CLI supports `--ocr-engine` and
  `--ocr-language`. `meta.json` records requested engine/device and a best-effort
  `ocr_runtime` marker (`torch-cuda`, `onnxruntime-cpu`, etc.).
- Warm synthetic dense English/German pages: Torch CUDA ~0.72 s/page vs ONNX CPU
  ~1.73 s/page (~2.4×), peak VRAM ~602 MiB. Text was identical on one page and had
  minor substitutions on two; this is not real-material quality proof.
- Native DOCX/PPTX/PNG imports with Torch/ONNX retained prior counts and recorded
  `torch-cuda` / `onnxruntime-cpu` correctly.
- Error paths are explicit: missing Torch/model, invalid engine, missing pixels and
  oversized media fail visibly instead of silently falling back or pretending a path
  is image access.

### Source knowledge and media (from previous checkpoint)

- PDF/DOCX/PPTX/single-image ingest through Docling; PyMuPDF/Tesseract PDF
  alternative; typed citations by page/section/slide/image.
- Units retain contributing block IDs. Figure native refs, PDF conversion scopes,
  provenance and caption refs survive review, rescan and bundles.
- Tables preserve full Markdown/cells before row splitting; `media.rs` exposes
  figures, page previews and tables independently of text chunks.
- CLI/MCP can retrieve actual original image bytes and complete table content.
  Media associations are explicit: `unit_content`, `caption_reference`,
  `same_position`, `page_context`. Positional context is **not** proof of required
  task context; a vision-capable agent or reviewed description is needed for maps.
- Every media descriptor and search result now carries a deterministic brief:
  caption/origin, table shape/preview and bounded nearby text. `ai_description`
  stays null until an optional reviewed description exists; original bytes/full
  cells still come from `get_media`.
- Optional vision descriptions can be generated with `lore media-describe`,
  reviewed with `lore media-review --approve/--reject`, and stored separately in
  `media_descriptions.json` with model and source hash. Page images/maps require
  `--position`/`--id`; table cells are never replaced. An external vision agent or
  human can submit reviewed text with `media-review --text ... --ai` without a
  local helper model. The official Qwen3-VL 8B is the installed/recommended local
  helper and vision model; a nine-image demo benchmark found usable drafts but
  still misreads the Louis XIV portrait's pose/crown. GUI media-description review
  remains open.

### Reliability, recovery and startup

- One FIFO vault-write worker handles Review approvals/edits, book-detail
  figure/summary actions, bulk review, Settings rescan and keyword-index rebuild
  off the egui thread; stale events are rejected and rescan preserves unchanged
  embeddings.
- Interrupted proposals have a Review recovery card with Retry/Dismiss and
  `lore proposals recover`; interrupted bundle imports have a journal and
  `lore import-recover` plus `lore doctor` diagnostics. Catalog writers use a
  cross-process lock.
- Model startup writes a temporary key file instead of exposing the key on the
  command line, asks llama-server for an ephemeral port, requires authenticated
  health, preserves failure logs and falls back to Glow if WGPU fails.
- Native smoke covered WGPU startup, Glow, Settings/Index rescan, Search with media
  thumbnails and a real Review Retry (proposal approved, `book.json` updated).

### Supported uploads and honest gaps

- Supported: PDF, DOCX, PPTX, PNG, JPEG, TIFF, BMP.
- Not supported: legacy `.doc`/`.ppt`, multi-frame/animated images, whole-slide or
  vector-shape rendering, audio/video/HTML/EPUB.
- Dense dictionary/table collapse and some PDF table-row splits remain possible.
- Tables and figures are preserved and retrievable, but **visual interpretation is
  not generated automatically**. Installed helper/vision models are not the selected
  catalog quality; captions/summaries remain optional.
- Embeddings are optional semantic retrieval. Keyword search works without a model.
  MCP search is keyword by default and accepts opt-in `hybrid`; CLI/desktop can also
  use hybrid embeddings. Reranking is opt-in and currently known-worse 0.6B; the 4B
  reranker needs validation before use.

## Verified in this checkpoint

- `cargo test --workspace --locked`: **249 pass, 2 ignored** on Windows
  (64 app, 14 CLI/MCP, 144 core, 22 extraction, 5 inference).
- Python sidecar: **41 pass**.
- `cargo fmt --all --check`, locked all-target clippy with `-D warnings`, and
  `cargo build -p lore-cli -p lore-app --locked` pass on Rust 1.99.1.
- Tesseract 5.5.3 is installed in a user-local folder; `LORE_TESSERACT` overrides
  the older Program Files copy. 5.5.4 has no packaged Windows installer.
- Docling environment is permanent and auto-discovered; local vault OCR is
  `rapidocr-torch`.
- Category export smoke: 2 English-7 books / 3 units / 2 figures.
- CLI search smoke now returns deterministic media briefs (caption/table preview/
  nearby text) without changing citations; `get_media` remains the full source access.
- Real ownCloud school demo imported in a temporary vault: 9 materials (English
  6/8, History 6/7, PDF/DOCX/PPTX/PNG/JPEG), **35 image responses, 10 tables,
  8 units with context**, 25 embedded chunks in 3.4s, and category exports of
  2 English-8 books / 5 History-7 books. Source bytes remained unchanged.
- The English-8 worksheet exposed Docling's missed text box (212 vs 340 native
  chars). The new non-table coverage fallback recovered 300 chars including the
  vocabulary labels; table pages are excluded from this replacement.
- Real demo eval (12 questions, 10 positive/2 absent): keyword recall@5 1.00,
  MRR 1.00, negatives 2/2; hybrid recall@5 1.00, MRR 0.95, negatives 2/2 after the
  no-keyword dense gate. A 20-question demo set then calibrated floors 0.30–0.45;
  the real English 9 full book (8 positive/6 absent) required **0.45** for 6/6
  negatives. Keyword remains the default; hybrid stays opt-in.
- Media-description drafts now appear in the desktop Review queue with image
  previews; MCP search accepts opt-in `hybrid` and exposes dense scores. The
  Windows packaging script produced and smoke-tested a private release-candidate zip.
- OCR runtime smoke: DOCX Torch CUDA, PPTX ONNX CPU, PNG Torch CUDA; prior text
  counts retained.
- Media smoke (previous checkpoint): model-free fixture and native DOCX/PPTX/PNG;
  CLI/MCP bytes, checksums and typed citations matched source files.

## Next session — start here

1. Check `git status`; run the safe verification commands below before changing code.
2. Use `docs/PLAN_STATUS.md`, not old handoffs, for the active backlog.
3. Broaden the private acceptance test beyond the real English 9 retrieval set:
   multi-page exercises, table/map-dependent tasks, wrong-grade/subject negatives
   and complete lesson requests. Do not reprocess the real 252-page book merely to
   smoke-test a change.
4. Review Qwen3-VL 8B media drafts on real maps/diagrams and compare with external
   vision before promotion; descriptions remain review-only.
5. Resolve the public-release blockers: PyMuPDF/AGPL decision, installer/version/tag
   mechanics and platform validation. The current zip is explicitly a private
   release candidate. See `docs/LICENSING.md` and `docs/DEPENDENCIES.md`.
6. Remaining quality work: private OCR validation, whole-slide/vector rendering and
   richer map/region crops. Do not add more enrichment before the real lesson set
   is measured.

## Verify safely

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build -p lore-cli -p lore-app --locked
$env:PYTHONPATH = 'sidecar'
python -B -m unittest discover -s sidecar/lore_extract -p 'test_*.py'
```

```powershell
$out = Join-Path "$env:LOCALAPPDATA/Temp/opencode" ('lore-media-' + [guid]::NewGuid().ToString('N'))
python -B scripts/smoke_media.py --exe target/debug/lore.exe --out $out
```

Use isolated temporary vault/config/model directories. Never call `lore init`
against a smoke fixture with real machine config: it remembers that vault.
`docs/FORMATS.md` and `docs/MEDIA.md` describe synthetic native/consumer testing
without private material.
