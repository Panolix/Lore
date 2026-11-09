# Lore handoff — 9 November 2026 (cited source media)

## Read first

1. `docs/PRODUCT.md` — general lesson-knowledge workflow, workstation/quality policy.
2. `docs/STATUS.md` — capabilities, verification and remaining limits.
3. `docs/PLAN_STATUS.md` — the single active backlog.
4. `docs/MEDIA.md` — media IDs, association evidence, bounds and consumer smoke.
5. `docs/ARCHITECTURE.md`, `docs/MCP.md`, `docs/FORMATS.md` — data/consumer/source contracts.

Older handoffs and evidence are in `docs/history/`. Historical "next", "uncommitted"
and "not implemented" statements are not current instructions.

## Current checkpoint

- Branch: `main`, clean and synchronized with `origin/main`.
- Delivery commit: **`f7cf0f3` Add cited source media access for lesson knowledge**.
- Previous checkpoint: `a26b9ae` Add native Office and image material imports.
- Remote CI for `f7cf0f3`: **passed** on Ubuntu and Windows; security audit passed.
  Run: `https://github.com/Panolix/Lore/actions/runs/42637739016`.
- User-confirmed scope: Lore is a **general lesson-knowledge library** — explanations,
  background reading, facts, vocabulary, examples, tables, maps and exercises.
  Exercises are one content type, not the whole product.
- Workstation: **Ryzen 7 7800X3D (8C/16T), 32 GB RAM, RTX 4090 24 GB**.
  Quality-first backend/model tuning; use the CPU or GPU where it is appropriate.
- Working policy: small coherent tested commits/pushes with matching docs.
  Never force-push or include private/publisher material, vault data, rendered pages,
  model weights or logs.

## What is now implemented

### Source knowledge and media

- `crates/lore-core/src/media.rs` discovers figures, page previews and tables
  independently of the text index, including graphic-only materials.
- Units retain contributing `block_ids` without changing content-addressed text IDs.
- Native figure `source_ref`, PDF conversion-batch `source_scope`, provenance and
  `caption_refs` now survive Rust rewrites, writable-cache migration, rescan and
  portable bundles. Rust previously discarded this evidence.
- New Docling blocks save full table Markdown/cells once before splitting searchable
  rows. Older native imports can read cells from `docling.json`. Legacy PDF tables
  without native refs can remain separate row groups.
- Consumer payloads for `unit`, `exercise` and `page` expose media descriptors with
  explicit evidence:
  - `unit_content` — original table blocks contribute matching passage text.
  - `caption_reference` — native picture-caption ref matches a contributing block.
  - `same_position` / `page_context` — positional context only, **not proof** that
    an asset is required for the task.
- CLI:
  - `lore media <book>` lists/paginates assets.
  - `lore media <book> --position N` filters by source position.
  - `lore media <book> --id <media_id>` returns original image bytes as base64 or
    complete table Markdown/cells, with typed citation, dimensions and SHA-256.
- MCP: `list_media` and `get_media`; `get_figure` now also returns actual content.
  Image results are a JSON metadata text block plus a native MCP `image` block.
- Reads use existing caches read-only; missing/excluded/oversized pixels return an
  explicit error. Paths and symlinks are confined to the material folder.
- Bounds: images 8 MiB raw / 32 MP / 16,384 px axis / PNG-JPEG validation; metadata
  and table responses 1 MiB; metadata inputs 64 MiB.
- Bundles add `source-blocks.jsonl` for media provenance. Corrected imported units
  remain authoritative and must not be rechunked from that source file.

### Existing capabilities (unchanged)

- Native PDF/DOCX/PPTX/single-image ingest through Docling, with PyMuPDF/Tesseract
  as the PDF-only alternative and preserved per-book extractor choice.
- Typed citations: PDF page/printed page, Word section, PowerPoint slide, image.
- Keyword/hybrid retrieval, background workers, optional reranking, curriculum and
  material filters, reviewable tags/summaries/captions, catalog synthesis, bundles.
- Read-only JSON CLI and stdio MCP; no remote MCP or cloud dependency.
- Startup/vault recovery, journaled proposal decisions, bounded preview cache and
  portable-bundle checksum/rollback protections from the earlier reliability slice.

## Verified in this checkpoint

- `cargo test --workspace --locked`: **216 pass, 2 ignored** on Windows
  (54 app, 11 CLI/MCP, 131 core, 19 extraction, 1 inference).
- Python sidecar: **35 pass**.
- `cargo fmt --all --check`, locked all-target clippy with `-D warnings`, and
  `cargo build -p lore-cli -p lore-app --locked` pass on Rust 1.94.1.
- Independent CLI/stdio-MCP media smoke:
  - model-free general-knowledge fixture: **2 materials, 3 images, 1 table**.
  - fresh native Docling DOCX/PPTX/PNG samples: **3 materials, 4 images, 1 table**.
  - bytes, checksums and typed citations matched source/CLI/MCP; master files
    remained unchanged.
- Native format/citation counts remained: DOCX 434 chars/3 sections/2 units/1 figure;
  PPTX 161 chars/2 slides/1 unit/1 figure; PNG 184 OCR chars/1 image/1 unit/1 figure
  + preview.
- Model-free evidence:
  `%LOCALAPPDATA%/Temp/opencode/lore-media-86815b68b71c407f915ad109e60df14f`.
- Native evidence:
  `%LOCALAPPDATA%/Temp/opencode/lore-media-native-4c2d703eaf554698b0593115fbce6400`.
- Only synthetic files/settings were used. No real-vault OCR, vector rebuild, model
  selection or remembered application configuration changed.

## Current runtime/hardware facts

Locally probed Docling environment (`%TEMP%\docling-venv\Scripts\python.exe`):

- Docling **2.149.0**, docling-core **2.106.0**
- PyTorch **2.14.1+cu130**, CUDA available, RTX 4090 detected
- RapidOCR **3.10.0**
- ONNX Runtime **1.31.1**; providers are `AzureExecutionProvider` and
  `CPUExecutionProvider` only — **no CUDAExecutionProvider**. The provider name does
  not mean Lore uses Azure; RapidOCR recognition is currently CPU-side.
- `LORE_DOCLING_PYTHON` is not persistently set. The existing venv is temp-only;
  native tests selected it explicitly for child processes.

Do not change OCR/model defaults solely based on this observation. Measure quality,
provider placement, latency, throughput and peak memory on fixed inputs first.

## Next session — start here

1. Read the files above, run `git status` and confirm `f7cf0f3`/clean `main`.
2. Run the safe verification commands below before changing extraction/retrieval.
3. Pick the next slice from `PLAN_STATUS.md`; do not wait for the full roadmap.

### Priority 1 — private lesson-knowledge validation

Build a private mixed grade-7 set covering **explanations/background knowledge,
vocabulary, complete numbered exercises, multi-page continuations, tables, maps/
diagrams, solutions, paraphrases, wrong-grade/subject negatives and an absent topic**.
For each request verify: correct material/passage, verbatim source, required context,
and correct printed/scan/section/slide/image citation. This is lesson-quality
validation, not another import smoke test. Do not claim diagram interpretation is
validated until a capable consumer actually inspects the media.

### Priority 2 — visual interpretation contract

Decide between a vision-capable consuming agent, reviewed Lore descriptions, or both.
The current media layer exposes original images and explicit positional/caption/
block evidence; it does not prove an image is required or interpret it. Text
embeddings are not a substitute for map/diagram understanding.

### Priority 3 — quality-first GPU/CPU tuning

Target the measured gap: CUDA PyTorch is available, but RapidOCR's ONNX Runtime has
no CUDA provider. Compare a compatible GPU ONNX route and other currently supported
engines/versions on fixed English/German text, tables, maps and photos. Record exact
versions/provider/device, accuracy, latency, throughput and peak VRAM. Make the
Docling environment persistent/discoverable as part of the setup. Preserve
RapidOCR language/model-generation behavior; a backend switch can change those.

### Priority 4 — remaining extraction/media work

- Whole-slide screenshots/vector rendering and richer map/region crops.
- Exercise/solution and multi-position context validation on realistic materials.
- Decide whether semantic retrieval should be available consistently to the chosen
  consumer route (stdio MCP remains keyword-based; CLI/GUI can use embeddings).
- Keep reranking opt-in until it demonstrably improves the lesson set.
- Earlier reliability limits remain: some Review writes/Settings rescan are
  synchronous; imports are not power-loss atomic; interrupted proposals need recovery.
- Multi-frame TIFF and legacy `.doc`/`.ppt` remain unsupported.

## Real data baseline (unchanged)

`vault/books/english-g-access-5-full` remains the Tesseract version: 252 pages,
673,603 chars, 460 units, preserved structure and selected Qwen3-Embedding 4B.
The earlier 16-question scores were not re-measured. Do not reprocess the real book
merely to smoke-test a change.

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
