# Models

Lore runs GGUF models through **llama.cpp**. There is no Ollama and no system
service. The desktop app owns a single router process; batch commands start a
short-lived router inside their own command.

## Catalog

The catalog is data: `crates/lore-core/assets/models.json`. It is versioned with
the app and can be replaced without rebuilding. The code understands four roles:

| Role | Used for |
|---|---|
| `embedding` | Vectors for hybrid search and tag matching |
| `reranker` | Reorders the top search candidates |
| `helper_vision` | Assistant tasks, summaries, captions, maps, OCR checks |
| `ocr` | Dedicated OCR transcription for `lore rescue` when installed; falls back to the helper vision model |

Each entry records the repository, file, pinned revision, required SHA-256, source,
licence, languages, dimension, memory estimate, release/review dates, measured
results and server flags. The default picks for a 24 GB GPU profile (21 GB budget) are:

| Role | Recommended | Supported fallback |
|---|---|---|
| Embedding | Qwen3-Embedding 4B Q4_K_M | BGE-M3 Q8 |
| Reranker | Qwen3-Reranker 0.6B Q8 | Qwen3-Reranker 4B Q4_K_M (opt-in High Precision; verified artifact) |
| Helper and vision | Qwen3-VL 8B Q4_K_M (recommended default) | Qwen3.8 27B UD-Q4_K_XL (optional quality candidate) or Gemma 4 26B A4B UD-Q4_K_XL |
| Document OCR | PaddleOCR-VL 1.8 BF16 (official first-party fast rescue OCR when installed) | Qwen3-VL 8B helper as complete rescue fallback; PaddleOCR-VL 1.6 Q8 and Granite-Docling 258M Q8 remain selectable |

Official PaddleOCR-VL 1.8 BF16 GGUF (Apache-2.0, revision
`160d75aebaf1c56c6bd3b8b195e14d2a2b9b52a2`, pinned SHA-256 for weights and
mmproj) is the default rescue OCR when installed with its projector. On the
2026-12-30 17-page real-page A/B against 1.6 Q8 it lifted German p15 from 6/8
to 8/8 probes (`Internettipp`, `www.isgv.de/saebi`, `gehandelt`, umlaut recall
0.75→0.89), German p40 from 7/9 to 9/9 probes (`Flüchtende Kinder`,
`New York Times`, `Verwachsungen`), and with the small-denominator formula gate
Physics p4 is accepted at 10/10 probes (Bag CER 0.596→0.551). In the fresh
17-page rerun it runs at median ~13.9 s/page (Serlo 7-page 13.14 s/page) versus
24–103 s/page for Qwen3-VL 8B, with ~2.54 GB peak RSS.
`PaddleOCR-VL 1.6 Q8` remains in the catalog as a `supported` legacy option for
existing vault configs. `lore rescue` runs Paddle first, uses a
content-coverage gate to reject incomplete transcriptions, and retries rejected
pages with the configured helper vision model when it differs. OCR rescue uses
deterministic sampling (`temperature=0`) and strips Markdown
emphasis/horizontal rules before chunking while preserving headings and pipe
tables.

Qwen3-Embedding 4B is the current baseline: a full-book check reached hybrid MRR 0.94,
which does not prove it is optimal for every 24 GB GPU or that it beats other models.
The published reranker numbers and helper/vision notes are shortlist context, not
reproducible validation. The catalog's opt-in 4B profile uses the verified
Voodisss `Qwen3-Reranker-4B-Q4_K_M` artifact (contains `cls.output.weight`;
startup canary scored matching 0.9902 vs unrelated 2.4e-6); the earlier
DevQuasar quantization collapsed to ~1e-21 and was removed. On the 2026-12-29
English materials suite, 4B keyword/hybrid+rerank improved MRR 0.9787 → 0.9894
with recall@5 1.00 and negatives unchanged at 12/14 (hard 8/10), but at
several times the latency of 0.6B, so 0.6B stays the default. On the 2026-12-29 40-question German
eval, the 0.6B reranker with the `0.05` abstention floor and 4000-character
document window leads when enabled: recall@5 1.00 / MRR 0.9865 / 3-3 negatives
(keyword+rerank 1.00 / 0.9730), versus recall@5 1.00 / MRR 0.9595 / 1-3
negatives for hybrid without rerank. An earlier full-book check before the
floor had scored the reranker lower (0.90 MRR); it is enabled by default when
installed in CLI, MCP and desktop search, and that older result should not be
used to revert it without testing on the expanded corpus. Reranker presets use
`batch-size`/`ubatch-size` 2048 and `cache-ram = 0`, and every initialized
reranker must pass a two-document startup canary (matching pair > 0.1 and
above the unrelated pair) so incompatible GGUFs that return collapsed scores
are refused. Qwen3-Embedding-4B uses `ctx = 4096` (chunks target ~2,600
characters, well inside the window); this keeps the embedding KV cache small
enough for an opt-in 4B reranker on 16 GB machines. Qwen3-VL 8B is the recommended local helper/vision
default and fits comfortably in a 24 GB budget. The 27B is an optional quality
candidate that would consume most of the GPU budget; compare it with the
8B/external vision before promoting it.

Historical benchmark details (including the 9 November 2026 nine-image
Qwen3-VL 8B review and OCR comparisons) are summarized in
[`HISTORY.md`](HISTORY.md). In short: Qwen3-VL 8B produces usable reviewable
drafts, not unreviewed index content, and the 27B comparison remains
an optional quality candidate.

The default profile favors **output quality** on a 24 GB GPU where it helps, rather
than CPU-only inference or smaller models purely for speed. The semantic-tag
pipeline uses fresh model embeddings on the configured GPU and cited review
candidates. Evaluate stronger/higher-precision contenders on representative
held-out material before promotion; do not enable the known-worse reranker merely
because GPU capacity is available.

## Machine profile

The reference machine used for the measurements in this document is a **Ryzen 7 7800X3D
(8 cores/16 threads), 32 GB RAM, NVIDIA RTX 4090 with 24 GB VRAM**. Your own profile is
stored in `machine.toml`; the values below are an example. Simple indexing/metadata/byte transfer belongs on the
CPU; neural layout, OCR, embeddings and vision need backend-specific CPU/GPU
measurements with quality gates. The app covers general lesson knowledge as well
as exercises, so the comparison set must include explanations, tables and visuals.

`machine.toml` in the vault root records the facts the catalog needs:

```toml
# Windows example
os = "windows"
gpu = "NVIDIA GeForce RTX 4090"
gpu_vram_mb = 24564
vram_budget_mb = 21000    # leave room for the Windows desktop
ram_mb = 32768
cpu_threads = 16
llama_cpp_build = "CUDA 12"   # or "CUDA 13"
```

macOS defaults are generated on first use from `hw.memsize` and `hw.ncpu`:
`os = "macos"`, `llama_cpp_build = "Metal"`, `gpu_vram_mb` at 75% of unified
memory and `vram_budget_mb` at two thirds so macOS and the desktop keep room.
An untouched Windows-default profile from an older build is migrated on first
use on macOS.

Changing machines means editing this file. `lore doctor` prints it and checks
that `llama-server --version` runs and, on macOS, reports the Metal device from
`--list-devices`.

### Extraction runtime and OCR tuning

The self-contained Windows and Apple Silicon macOS installers include Docling **2.159.1**
with its Python stack (onnxruntime, PyTorch and dependencies; macOS uses PyTorch
**2.15.0**/PyMuPDF **2.2** in `Lore.app/Contents/Resources/python`, Windows uses
the bundled `python\` folder) and Docling uses the platform accelerator it
selects (CUDA/MPS when available, otherwise CPU). The old Windows measurement
environment at `%LOCALAPPDATA%\Lore\docling-venv\Scripts\python.exe`
(Docling 2.158.0, docling-core 2.110.0, PyTorch 2.14.1+cu130) and the macOS
docs describe historical measurements; source runs can still create a separate
environment with `scripts/install-docling.ps1` / `scripts/install-docling.sh`.
`LORE_DOCLING_PYTHON` can override the interpreter, and `docling_backend.py`
auto-discovers the stable default path.

Lore has an opt-in Docling OCR choice: `docling_ocr = "auto"` (default,
unchanged), `"rapidocr"`, `"rapidocr-torch"` or `"tesseract"`. `lore add` accepts
`--ocr-engine` and `--ocr-language`; **Settings → Extraction** exposes the same
choice. See [`OCR_TUNING.md`](OCR_TUNING.md) for commands, measurements and
limitations.

On the November synthetic English/German comparison, RapidOCR Torch on CUDA was
~2.4× faster warm than the ONNX CPU route (~0.72 s vs ~1.73 s per page) with
~602 MiB peak VRAM. This is not real-material proof and **no default was changed**;
validate private material and the full extraction route before preferring a
backend.

## Router mode

`llama-server` started without `-m` becomes a router. It discovers GGUF files in
a folder, loads a model on first request, and evicts the least recently used one
when `--models-max` is reached.

```bash
llama-server --models-dir D:\lore\models \
  --models-preset D:\lore\models\lore-presets.ini \
  --models-max 2 --host 127.0.0.1 --port 0 --jinja
```

Lore writes `lore-presets.ini` from the installed catalog entries. Each section
is named by catalog id and contains the absolute model path, the optional
projector, `n-gpu-layers`, `ctx-size`, `cache-type-k/v`, batch sizes, pooling,
embedding/rerank mode, `spec-type`, `spec-draft-n-max` and `reasoning`.
Requests select a model with the OpenAI-style `model` field.

Earlier router smoke tests used llama.cpp build 12189 (`80d2c0c2c`); their
timings are summarized in [`HISTORY.md`](HISTORY.md). The current in-app runtime
installer pins **b13171** from `crates/lore-core/assets/runtimes.json`
(`llama-b13171-cuda13`, `llama-b13171-cuda12`, `llama-b13171-cpu`). No
model-quality claim is inferred from those smoke tests.

Two models may be loaded at once. The batch pipeline runs stages in order so the
router rarely needs more than two:

| Mode | Loaded | Approximate VRAM |
|---|---|---|
| Search | Embedding 4B (+ optional 0.6B reranker; 4B candidate unvalidated) | ~4 GB |
| Tagging/enrichment | Embedding, then helper (8B default) | ~3 GB, then ~7 GB |
| OCR upgrade / rescue | Docling/Tesseract sidecar for ingest; PaddleOCR-VL 1.8 BF16 (~1.73 GiB weights + projector) for `lore rescue` when installed, else helper vision | ~2.5 GB |

If the helper and embedding model exceed the budget, unload the embedding model
first; embedding similarity runs before the model re-rank.

## Speed settings

- `-ngl 99` puts every layer on the GPU.
- `-np 1` for the large helper.
- `ctx 16384–32768` for the helper; batch jobs use short contexts.
- KV cache stays `f16` unless memory forces `q8_0`. A long quantized cache can
  decode at roughly half speed past 16K tokens.
- Leave `-b`/`-ub` at defaults for generation. For embeddings, set `-ub` at least
  as large as the longest unit; the catalog uses 2048.
- MTP: `--spec-type draft-mtp --spec-draft-n-max 4` for Qwen3.8 27B and
  `6` for Gemma 4 26B A4B. Benchmark each model and store the best depth.
- `--reasoning off` for schema and summary tasks; thinking costs thousands of
  tokens.
- `--jinja` for the chat template and tool calling.

## OCR confidence

Tesseract is the baseline OCR path. Lore asks it for a second TSV pass on OCR
pages and stores the median word confidence in `meta.json` and `health.json`.
Pass `--no-ocr-confidence` to the sidecar for a faster import. Tesseract needs
the language packs you use (`deu` and `eng` for German and English); Lore bundles
Apache-2.0 `tessdata_fast` 4.1.0 German/English/orientation data and the TSV config
in `sidecar/tessdata/`, so no language download is required. The macOS bundle includes Tesseract 5 and relocatable dylibs under
`Lore.app/Contents/Resources/tesseract/bin`; the Windows package bundles
Tesseract 5.5.3 and its DLLs under `tesseract\` beside `lore-app.exe`. Source
runs use `brew install tesseract` on macOS or the UB Mannheim installer on
Windows. Extra/custom language data can still be added with
`scripts/fetch-tessdata.sh` / `scripts/fetch-tessdata.ps1` into Lore's per-user
tessdata folder. `LORE_TESSERACT` can point at a user-local/current binary.

## Downloading and verification

```bash
lore models list
lore models pull --recommended
lore models pull qwen3-embedding-4b-q4
lore models use qwen3-embedding-4b-q4
lore models verify qwen3-embedding-4b-q4
lore models remove qwen3-embedding-4b-q4
lore models dir
```

Downloads are resumable and write to a `.part` file. Every shipped weight and
projector now has a commit SHA and SHA-256 from repository metadata checked on
9 November. Missing pins/hashes are refused before downloads; existing files
are verified rather than assumed trusted. `models verify` can compare a local file.

The inaccessible reranker source and mismatched Paddle/Granite filenames were
corrected; Granite Q8 now uses the ggml-org conversion and includes its projector.
This verifies identity/availability, not template compatibility or model quality.
No new weights were downloaded and real model selections were not changed.

Current OCR default: `paddleocr-vl-1.8-bf16` pins the official
`PaddlePaddle/PaddleOCR-VL-1.8-GGUF` BF16 weights and mmproj at revision
`160d75aebaf1c56c6bd3b8b195e14d2a2b9b52a2` with SHA-256 checks for both files
(892 + 841 MiB; ~2.6 GB estimated resident memory). The third-party
`paddleocr-vl-1.6-q8` entry stays selectable as `supported` for existing
configs. Regression references: German p15 `Internettipp`/`www.isgv.de/saebi`
and p40 `Flüchtende Kinder`/`New York Times`/`Verwachsungen` probe recovery;
Physics p4 `36.6` small-denominator gate acceptance.

Projectors have local names `<model-id>--<remote-filename>` while URLs retain the
repository filename. Ambiguous old `mmproj-F16.gguf` files are not auto-assigned,
deleted or treated as the projector for multiple unrelated models. Obtain the
verified model-specific projector before using a legacy vision installation.

## llama.cpp runtime

The desktop app manages llama.cpp itself: **Models → llama.cpp runtime**. The
Windows installer bundles the pinned CPU runtime under `tools\llama`; optional
CUDA 13/CUDA 12 builds matching `machine.toml` (`llama_cpp_build`) can be
downloaded in the app. The Apple Silicon (arm64) macOS bundle includes the
Metal runtime; Intel Macs are no longer supported. `crates/lore-core/assets/runtimes.json`
pins one tested release (tag, platform, asset names, SHA-256 per asset). On
macOS the Metal build uses GPU acceleration through Metal and Apple's Accelerate
framework.

Downloads are resumable (`.part` files under the platform's
`Lore/runtimes/llama/.cache` folder), verified against the catalog SHA-256 and
extracted into `%LOCALAPPDATA%\Lore\runtimes\llama\<id>` on Windows or
`~/Library/Application Support/Lore/runtimes/llama/<id>` on macOS. Windows zips
must contain `llama-server.exe`; macOS tarballs preserve executable modes and
dylib symlinks, promote the archive's top-level folder, and require
`llama-server` plus its dylibs beside it. A new runtime is only switched in
after the server binary exists and the install marker is written. The `active`
file in that folder records the selected runtime; installing another runtime
makes it active, and **Use** switches back without deleting anything.

```bash
lore runtime list
lore runtime install                       # this machine's backend
lore runtime install --id llama-b13171-macos-arm64
lore runtime use llama-b13171-macos-arm64
lore runtime remove llama-b13171-macos-arm64
```

The self-contained macOS bundle also ships the Metal runtime in
`Lore.app/Contents/MacOS/tools/llama`, which `lore-infer` finds alongside the
per-user runtime folder and shows as installed in Models. On Windows/source
runs, the runtime is downloaded from **Models** (CUDA 13, CUDA 12 or CPU) or
`scripts/fetch-llama.ps1` can write it to `tools/llama`, which `lore-infer`
still searches after the per-user runtime folder. `LORE_LLAMA_SERVER` overrides both. `LORE_RUNTIMES_DIR` moves the
per-user folder (tests and portable installs).

Update policy: add a new pinned entry to `runtimes.json`; do not remove an entry
while users may still have it installed, and never track `latest`. Old and new
runtimes can coexist, and the Models screen shows both until the old one is
deleted. A runtime update never requires rebuilding Lore.

## Model check

Before promoting a model to `recommended`, run a role-specific check and store
the result in the catalog:

| Role | Test |
|---|---|
| Embedding | Dimension, speed, recall and MRR on German and English gold questions |
| Reranker | Score sanity on known pairs, then gold-set MRR with and without it |
| Helper/vision | JSON-schema compliance in German and English, retries counted; captions for a sample figure and a map |
| Document OCR | Character and word accuracy on your own scanned pages, including a spread and a skewed photo |

Quality promotion should also record throughput and peak VRAM. The catalog's
current `recommended` status is a shortlist/default, not proof that every check
above passed locally. Keep runtime smoke results separate from quality evidence.

## Licences

Qwen3-Embedding, Qwen3-Reranker, Qwen3.8 27B, Qwen3-VL and PaddleOCR-VL are
listed as Apache-2.0 on their model pages; Gemma 4 is Apache-2.0; BGE and BGE-M3
are MIT. Confirm each on the model card before sharing generated content or a
bundle.
