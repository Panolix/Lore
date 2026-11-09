# Lore handoff — 9 November 2026 (cited source media)

## Read first

1. `docs/PRODUCT.md` — general lesson-knowledge workflow, quality policy and required/useful layers.
2. `docs/STATUS.md` — current capabilities and verification.
3. `docs/PLAN_STATUS.md` — the single active backlog.
4. `docs/MEDIA.md` — media IDs, association evidence, bounds and consumer smoke.
5. `docs/ARCHITECTURE.md`, `docs/MCP.md`, `docs/FORMATS.md` — data/consumer/source contracts.

Older handoffs and evidence are in `docs/history/`. Historical "next", "uncommitted"
and "not implemented" statements are not current instructions.

## Checkpoint and working policy

- Session began clean on `main` at `a26b9ae` (native Office/image imports).
- Delivery checkpoint: **Add cited source media access for lesson knowledge**; use git history for its hash.
- User requests smaller, coherent, tested commits/pushes with matching docs.
  Do not wait for the full roadmap; never force-push or include private/unrelated files.
- Do not commit publisher materials, vault data, rendered pages, weights or logs.
- Scope confirmation: Lore is **general lesson knowledge** (explanations, background
  reading, facts, vocabulary, examples, tables, maps and exercises), not exercise-only.
- Quality first on the **Ryzen 7 7800X3D / 32 GB RAM / RTX 4090**; use the appropriate
  current CPU/GPU processor. Do not trade measured quality for speed/model size.

## Product constraints

- GUI first; read-only local CLI/stdio MCP for agents. No remote MCP/cloud service.
- Docling first, preserving per-book PDF overrides. Office/images use Docling
  regardless of a PDF-specific vault default; explicit PyMuPDF on them is refused.
- Keep embedding/model selections and rerank opt-in until realistic tests justify
  enabling them. Preserve originals at full stored resolution.
- Required coverage: knowledge passages, exercises, tables, maps/graphics,
  PDF/Office/images and citations a consumer can verify. Lore retrieves evidence;
  the agent plans lessons and interprets required visuals.
- Embeddings are similarity retrieval, not explicit tags, summaries or map understanding.
- Keep the compact sidebar/page-reader design; avoid mandatory enrichment on import.
- Do not reprocess the real 252-page book simply to smoke-test a change.

## Completed in this continuation

- Added `crates/lore-core/src/media.rs`: independent source-media catalog and bounded
  delivery for figures, page previews and tables, including materials with no text units.
- Units retain contributing `block_ids` without changing content-addressed text IDs.
  Figure native `source_ref`, PDF batch `source_scope`, provenance and caption refs
  now survive Rust rewrites, writable-cache migration, rescan and bundles. Rust had
  previously discarded this evidence.
- New Docling blocks retain complete table Markdown/cells once before searchable row
  splitting; native refs/provenance are written to blocks. Older native imports can
  read cells from `docling.json`. PDF batch refs carry their page-range scope and
  provenance page numbers are translated back to source positions.
- `unit`, `exercise` and `page` payloads expose media descriptors. Relations distinguish
  `unit_content`, `caption_reference`, `same_position` and `page_context`; positional
  context is explicitly not proof that an asset is required for a task.
- CLI: `lore media <book>` lists/paginates; `--position` filters; `--id` returns
  original image bytes as base64 plus citation/dimensions/SHA-256, or full table text/cells.
  `unit`, `page`, `exercise`, `outline`, `search` and `serve` open existing caches read-only.
- MCP: `list_media` and `get_media`; `get_media`, `get_figure` return a JSON metadata
  text block followed by a native MCP `image` block. Native/search/exercise/page payloads
  gain media context. Missing/excluded/oversized images are visible tool errors.
- Bounds/safety: images 8 MiB raw, 32 megapixels/16,384 px axis, PNG/JPEG header
  validation; 1 MiB metadata/table responses; 64 MiB metadata inputs; path and canonical
  symlink confinement; listing/context pagination and explicit truncation flags.
- Bundles add `source-blocks.jsonl` for media provenance. Imported corrected units stay
  authoritative and are not rechunked from this file. Image exclusion keeps descriptors
  but reports pixels unavailable; it never pretends a path is image access.
- Added model-free Rust/Python coverage, an independent stdio/CLI consumer smoke and
  docs for general knowledge, media contracts and the measured hardware/runtime gap.

## Verified scope

- `cargo test --workspace --locked`: **216 pass, 2 ignored** on Windows
  (54 app, 11 CLI/MCP, 131 core, 19 extraction, 1 inference).
- Python sidecar: **35 pass**.
- Locked workspace clippy/all targets with `-D warnings`, formatting and
  `cargo build -p lore-cli -p lore-app --locked` pass on Rust 1.94.1.
- Independent consumer smoke on a model-free general-knowledge fixture:
  **2 materials, 3 image responses, 1 table, 1 unit with context**; source/CLI/MCP
  bytes and typed citations match and master files remain unchanged.
- Fresh synthetic native Docling samples (DOCX/PPTX/PNG, existing offline cache):
  **3 materials, 4 image responses, 1 table, 2 units with context**; same byte/citation
  and read-only guarantees. Native imports retained prior counts: DOCX 434 chars/
  3 sections/2 units/1 figure; PPTX 161 chars/2 slides/1 unit/1 figure; PNG 184 OCR
  chars/1 image/1 unit/1 figure + preview.
- Hardware/runtime: Ryzen 7 7800X3D (8C/16T), 32 GB RAM, RTX 4090 24 GB. Docling
  2.149.0, docling-core 2.106.0, PyTorch 2.14.1+cu130 (CUDA available), RapidOCR
  3.10.0, ONNX Runtime 1.31.1 **without CUDAExecutionProvider**.
- Model-free evidence:
  `%LOCALAPPDATA%/Temp/opencode/lore-media-86815b68b71c407f915ad109e60df14f`.
  Native evidence:
  `%LOCALAPPDATA%/Temp/opencode/lore-media-native-4c2d703eaf554698b0593115fbce6400`.
  Only synthetic files/settings were used. No real vault OCR, vector rebuild, model
  selection or remembered application configuration changed.

## Remaining limits / next slice

1. Validate general knowledge selection and complete numbered/multi-position exercises,
   instructions, tables/images and solutions on a private mixed grade-7 set. The
   synthetic consumer smoke proves delivery, not visual understanding or lesson quality.
2. Decide and validate the visual interpretation contract: vision-capable consumer,
   reviewed Lore descriptions, or both. Same-position graphics are contextual only.
3. Hardware tuning target: the existing Docling environment uses CUDA PyTorch but
   CPU-only ONNX providers. Compare a compatible GPU OCR route (and other supported
   engines/versions) on fixed German/English text, tables, maps and photos, recording
   provider placement, accuracy, throughput and peak memory before changing defaults.
   The Docling venv is currently in `%TEMP%` and requires an explicit interpreter;
   make it persistent/discoverable as part of that setup.
4. Whole-slide screenshots/vector rendering and richer map/region cropping are not
   implemented. Office raster pictures are preserved, not every rendered shape.
5. Word sections are extraction/document order, not stable physical pagination.
   Slides do not have full-slide preview images unless the backend supplies them.
6. Multi-frame TIFF and legacy `.doc`/`.ppt` are deliberately not supported yet.
7. Stdio MCP search is still keyword-based; coherent semantic retrieval/visual access
   is next. Keep reranking opt-in until measured quality improves.
8. Earlier reliability limits remain: some Review writes/Settings rescan are synchronous;
   imports are not power-loss atomic; interrupted proposals need explicit recovery.
9. Caption/summary/semantic precision, GPU OCR alternatives and licensing/packaging
   remain open. Do not claim map/diagram interpretation has been validated.

## Real data baseline (unchanged)

`vault/books/english-g-access-5-full` remains the Tesseract version: 252 pages,
673,603 chars, 460 units, preserved structure and selected Qwen3-Embedding 4B.
The earlier 16-question scores were not re-measured in this continuation.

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
