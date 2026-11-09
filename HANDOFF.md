# Lore handoff — 9 November 2026 (native Office/image imports)

## Read first

1. `docs/PRODUCT.md` — teacher/agent workflow and required/useful layers.
2. `docs/STATUS.md` — current capabilities and verification.
3. `docs/PLAN_STATUS.md` — the single active backlog.
4. `docs/FORMATS.md` — supported sources, citations, limits and safe test reproduction.
5. `docs/ARCHITECTURE.md`, `docs/MCP.md` — data/consumer contracts.

Older handoffs and evidence are in `docs/history/`. Historical "next", "uncommitted"
and "not implemented" statements are not current instructions.

## Checkpoint and working policy

- Session began clean on `main` at `6b30f68` (lesson filters/reliability/docs).
- Delivery checkpoint: **Add native Office and image material imports**; use git history for its hash.
- User requests smaller, coherent, tested commits/pushes with matching docs.
  Do not wait for the full roadmap; never force-push or include private/unrelated files.
- Do not commit publisher materials, vault data, rendered pages, weights or logs.

## Product constraints

- GUI first; read-only local CLI/stdio MCP for agents. No remote MCP/cloud service.
- Docling first, preserving per-book PDF overrides. Office/images use Docling
  regardless of a PDF-specific vault default; explicit PyMuPDF on them is refused.
- Quality first on the 4090. Keep embedding/model selections and rerank opt-in.
- Required coverage: original exercises, tables, maps/graphics, PDF/Office/images,
  and citations a consumer can verify. Lore retrieves evidence; the agent plans lessons.
- Embeddings are similarity retrieval, not explicit tags, summaries or map understanding.
- Keep the compact sidebar/page-reader design; avoid mandatory enrichment on import.
- Do not reprocess the real 252-page book simply to smoke-test a change.

## Completed in this continuation

- Native DOCX, PPTX and single-image ingest through Docling, including GUI file
  picker/drop support and CLI `add`. Supported images: PNG/JPEG/TIFF/BMP.
  Original bytes/extensions survive re-extract, metadata edits, rescan and bundles.
- `Book.source_file` caches `book.json`'s authoritative source filename. SQLite
  migrates writable caches; older read-only PDF caches use a literal PDF default.
  Source path validation refuses traversal/absolute names.
- DOCX text without page provenance is retained in document-order sections;
  PPTX uses actual slide numbers; images use image positions. No invented Word
  printed pages. Reader tabs/labels and search/unit/page/exercise citations are typed.
- `source_location` is added to consumer JSON. CLI/MCP unit/page/exercise access
  share core payload builders instead of maintaining duplicate citation code.
- Native Docling JSON, table cells, item refs and provenance are preserved;
  embedded raster pictures are exported as figure crops. Images retain a preview.
- Office conversion heartbeat keeps the sidecar watchdog alive. Mismatched source
  formats and partial conversion errors are explicit; Word page ranges are refused.
- Health no longer treats slides as PDF spreads or missing printed-page labels.
- Source copies are verified before replacing originals, with unique partial names.
- Bundle schema 2 represents typed source positions; schema 1 imports remain
  supported. Older Lore rejects schema 2 rather than silently treating Word as PDF.
  Image exclusion also removes embedded pixels from native Docling JSON while
  preserving text/table/ref structure; included sources keep original formats.
- Added synthetic sample generator and model-free format/citation/migration tests.

## Verified scope

- Existing Docling 2.149.0 / docling-core 2.106.0 was used for native synthetic
  DOCX/PPTX/PNG tests. CUDA was requested for image layout; RapidOCR
  reported no CUDA execution provider and its recognition remains CPU-side.
- DOCX: 434 chars, 3 sections, 2 indexed units, 1 raster figure.
- PPTX: 161 chars, 2 slides, 1 indexed unit, 1 raster figure.
- PNG: 184 OCR chars, 1 image, 1 indexed unit, 1 raster figure + page preview.
- CLI ingest/search, forced Word re-extract, rescan and a three-material bundle
  roundtrip retain source types, original bytes and citation positions.
- Isolated native Windows readers showed enabled Sections/Slides/Image tabs.
  These are smoke checks, not a full GUI click-through or classroom/model-quality benchmark.
- Final local checks: **205 Rust pass, 2 ignored; 32 Python pass**. Locked clippy
  with warnings denied, format checks and both CLI/app builds pass on Rust 1.94.1.

Evidence lives under `%LOCALAPPDATA%/Temp/opencode/lore-material-smoke-91f16412b54d4236a6ce5106beb0b903`.
Only synthetic files/settings were used. No real vault OCR, vector rebuild,
model selection or remembered application configuration was changed.

## Remaining limits / next slice

1. Connect exercise units to their necessary graphics/tables and expose actual
   agent-readable media, not only local paths. Use preserved Docling refs/provenance.
   Heading-only/graphic-only content can still be absent from the text index;
   source/media access must not depend solely on OCR body text.
2. Validate complete numbered/multi-position exercises, instructions and solutions
   on a private mixed grade-7 set; the synthetic import smoke is not that validation.
3. Whole-slide screenshots/vector rendering and richer map/region cropping are
   not implemented. Office raster pictures are preserved, not every rendered shape.
4. Word sections are extraction/document order, not stable physical pagination.
   Slides do not have full-slide preview images unless the backend supplies them.
5. Multi-frame TIFF and legacy `.doc`/`.ppt` are deliberately not supported yet.
6. Stdio MCP search is still keyword-based; coherent semantic/visual access is next.
7. The earlier reliability limits still apply: some Review writes/Settings rescan
   are synchronous; imports are not power-loss atomic; interrupted proposals need recovery.
8. Caption/summary/semantic precision, GPU OCR alternatives and licensing/packaging
   remain open. Do not claim image/diagram interpretation has been validated.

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

Use isolated temporary vault/config/model directories. Never call `lore init`
against a smoke fixture with real machine config: it remembers that vault.
`docs/FORMATS.md` describes native sample testing without private material.
