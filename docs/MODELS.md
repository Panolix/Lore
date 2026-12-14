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
| `ocr` | Scanned and photographed pages during ingest |

Each entry records the repository, file, pinned revision, required SHA-256, source,
licence, languages, dimension, memory estimate, release/review dates, measured
results and server flags. The shipped picks for the fixed machine profile
(RTX 4090, 24 GB, 21 GB budget) are:

| Role | Recommended | Supported fallback |
|---|---|---|
| Embedding | Qwen3-Embedding 4B Q4_K_M | BGE-M3 Q8 |
| Reranker | Qwen3-Reranker 0.6B Q8 | Qwen3-Reranker 4B Q4_K_M (unvalidated quality candidate) |
| Helper and vision | Qwen3-VL 8B Q4_K_M (installed local) | Qwen3.8 27B UD-Q4_K_XL (optional quality candidate) or Gemma 4 26B A4B UD-Q4_K_XL |
| Document OCR | PaddleOCR-VL 1.6 Q8 | Granite-Docling 258M Q8 |

Qwen3-Embedding 4B is the current baseline: the local full-book check is good (hybrid MRR 0.94), but
does not prove it is the best 4090 model or that it beats 8B locally. The published
reranker numbers and helper/vision notes are shortlist context, not reproducible
local validation. The original 4B reranker URL was unavailable (401); it now uses
a pinned DevQuasar quantization, not an official Qwen GGUF. Installed 0.6B
reranking reduced local MRR, so it remains opt-in. Qwen3-VL 8B is the recommended
local helper/vision default: it is installed and practical on the 4090. The 27B is
an optional quality candidate, not downloaded, and would consume most of the GPU
budget; compare it with the 8B/external vision before promoting it.

### Local vision benchmark (9 November 2026)

Nine real demo-vault images were described with Qwen3-VL 8B (3.6–5.8 s each) and
checked independently against the originals: a labelled 1648 map, a composite
Middle Ages slide, a Byzantine ruler drawing, a Hagia Sophia drawing, a framed
Louis XIV portrait, a text-only Jean Bodin excerpt, a satirical print, a Versailles
view and an English body-parts worksheet.

The first prompt included page-level `nearby_text`; for the text-only Bodin excerpt
it wrongly described a Ludwig XIV portrait (1/9 critical). The prompt now omits
unrelated page text and explicitly handles text-only regions, key labels and framed
artwork. The rerun fixed the Bodin case and kept the map, cartoon and Versailles
descriptions useful. Remaining errors: the 8B still calls the standing Louis XIV
portrait seated (it now places the crown on the frame), the worksheet lists only
part of its word bank, and the Versailles description calls the place name visible
although it comes from the book context rather than printed text. Verdict: usable
for **reviewable drafts**, not for unreviewed indexing. The 27B/external vision
comparison remains open.

The user's priority is **best quality**, using the RTX 4090 where it helps—not
CPU-only inference or selecting smaller models just for speed. The semantic-tag
pipeline uses fresh model embeddings on the configured GPU and cited review
candidates. Its five-reference smoke verifies discovery, not global model
superiority. Evaluate stronger/higher-precision contenders on representative
held-out material before promotion; do not enable the known-worse reranker merely
because GPU capacity is available. No model replacement/download ran in this slice.

## Machine profile

Confirmed locally on 9 November: **Ryzen 7 7800X3D, 8 cores/16 threads, 32 GB RAM,
RTX 4090 with 24 GB VRAM**. Simple indexing/metadata/byte transfer belongs on the
CPU; neural layout, OCR, embeddings and vision need backend-specific CPU/GPU
measurements with quality gates. The app covers general lesson knowledge as well
as exercises, so the comparison set must include explanations, tables and visuals.

`machine.toml` in the vault root records the facts the catalog needs:

```toml
os = "windows"
gpu = "NVIDIA GeForce RTX 4090"
gpu_vram_mb = 24564
vram_budget_mb = 21000    # leave room for the Windows desktop
ram_mb = 32768
cpu_threads = 16
llama_cpp_build = "CUDA 12"   # or "CUDA 13"
```

Changing machines means editing this file. `lore doctor` prints it and checks
that `llama-server --version` runs.

### Current extraction runtime and OCR tuning

The original benchmark environment was `%TEMP%\docling-venv\Scripts\python.exe`:
Docling **2.149.0**, docling-core **2.106.0**, PyTorch **2.14.1+cu130**,
RapidOCR **3.10.0**, ONNX Runtime **1.31.1**. CUDA is available to PyTorch and
identifies the RTX 4090. ONNX Runtime exposes only `AzureExecutionProvider` and
`CPUExecutionProvider`; **CUDAExecutionProvider is absent**. This provider name
does not mean Lore uses an Azure/cloud service. RapidOCR recognition was CPU-side
by default.

Lore now has an opt-in Docling OCR choice: `docling_ocr = "auto"` (default,
unchanged), `"rapidocr"`, `"rapidocr-torch"` or `"tesseract"`. `lore add` accepts
`--ocr-engine` and `--ocr-language`; **Settings → Extraction** exposes the same
choice. See [`OCR_TUNING.md`](OCR_TUNING.md) for commands, measurements and
limitations.

On dense synthetic English/German pages, RapidOCR Torch on CUDA was ~2.4× faster
warm than the current ONNX CPU route (~0.72 s vs ~1.73 s per page) with ~602 MiB
peak VRAM. Text was identical on one page and had minor OCR substitutions on two
others. An explicit ONNX `latin` recognizer scored better than the default on one
synthetic page, but that is not real-material proof. **No default was changed.**
Validate private material and the full extraction route before preferring a
backend.

The permanent Docling environment is now
`%LOCALAPPDATA%\Lore\docling-venv\Scripts\python.exe`, upgraded to Docling
**2.158.0**, docling-core **2.110.0** and ONNX Runtime **1.32.0**; PyTorch remains
**2.14.1+cu130** with CUDA available. `LORE_DOCLING_PYTHON` is
saved for the user, and `docling_backend.py` auto-discovers the same stable path.
The previous temporary `%TEMP%` environment is no longer the runtime source.

Reference checked for this continuation: current Docling `RapidOcrOptions` and
pipeline documentation via Context7. The installed versions above, not current
upstream defaults, determine the APIs available on this machine.

## Router mode

`llama-server` started without `-m` becomes a router. It discovers GGUF files in
a folder, loads a model on first request, and evicts the least recently used one
when `--models-max` is reached.

```bash
llama-server --models-dir D:\lore\models \
  --models-preset D:\lore\models\lore-presets.ini \
  --models-max 2 --host 127.0.0.1 --port 8080 --jinja
```

Lore writes `lore-presets.ini` from the installed catalog entries. Each section
is named by catalog id and contains the absolute model path, the optional
projector, `n-gpu-layers`, `ctx-size`, `cache-type-k/v`, batch sizes, pooling,
embedding/rerank mode, `spec-type`, `spec-draft-n-max` and `reasoning`.
Requests select a model with the OpenAI-style `model` field.

The installed build **12189 / `80d2c0c2c`** was checked through the native app on
three synthetic passages: 4B embedding plus 0.6B reranking, new-process warm-up,
router/embedding-child reuse and shutdown cleanup. Presets were written only in
an isolated models folder using temporary hard links to existing weights. No
quality comparison/download or helper/vision test ran. Observer timings and
limitations are in `docs/PERFORMANCE.md`; model selections are unchanged.

Two models may be loaded at once. The batch pipeline runs stages in order so the
router rarely needs more than two:

| Mode | Loaded | Approximate VRAM |
|---|---|---|
| Search | Embedding 4B + reranker 4B | ~6 GB |
| Tagging/enrichment | Embedding, then helper | 3 GB, then ~20 GB |
| OCR ingest | PaddleOCR-VL + embedding | ~5 GB |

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
the language packs you use (`deu` and `eng` for German and English); the sidecar
falls back to English when German data is missing. The Windows packaged build is
5.5.3 (5.5.4 currently has no packaged Windows installer); `LORE_TESSERACT` can
point at a user-local/current binary.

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

Projectors have local names `<model-id>--<remote-filename>` while URLs retain the
repository filename. Ambiguous old `mmproj-F16.gguf` files are not auto-assigned,
deleted or treated as the projector for multiple unrelated models. Obtain the
verified model-specific projector before using a legacy vision installation.

## llama.cpp runtime

The desktop app installs llama.cpp itself: **Models → llama.cpp runtime →
Download**. `crates/lore-core/assets/runtimes.json` pins one tested release
(tag, asset names, SHA-256 per asset) for CUDA 13, CUDA 12 and CPU. The entry
matching `machine.toml` (`llama_cpp_build`) is offered first; CPU remains a
deliberate fallback.

Downloads are resumable (`.part` files under
`%LOCALAPPDATA%\Lore\runtimes\llama\.cache`), verified against the catalog
SHA-256 and extracted into `%LOCALAPPDATA%\Lore\runtimes\llama\<id>`. A new
runtime is only switched in after `llama-server.exe` exists and the install
marker is written. The `active` file in that folder records the selected
runtime; installing another runtime makes it active, and **Use** switches back
without deleting anything.

```powershell
lore runtime list
lore runtime install                       # this machine's backend
lore runtime install --id llama-b13171-cpu # explicit fallback
lore runtime use llama-b13171-cuda12
lore runtime remove llama-b13171-cpu
```

`scripts/fetch-llama.ps1` remains for portable/CLI-only setups and CI: it
writes to `tools/llama`, which `lore-infer` still searches after the per-user
runtime folder. `LORE_LLAMA_SERVER` overrides both. `LORE_RUNTIMES_DIR` moves
the per-user folder (tests and portable installs).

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

Qwen3-Embedding, Qwen3-Reranker, Qwen3.8 27B and PaddleOCR-VL are listed as
Apache-2.0 on their model pages; Gemma uses the Gemma Terms; BGE is MIT. Confirm
each on the model card before sharing generated content or a bundle.
