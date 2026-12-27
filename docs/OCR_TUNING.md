# OCR backend tuning

This note records the first quality-first CPU/GPU OCR comparison on the
development workstation. It is a synthetic measurement, not a classroom-quality
benchmark and not a reason to change the default blindly.

## Choices

`lore.toml`:

```toml
extractor = "auto"
docling_device = "auto"          # auto, cpu or cuda
docling_ocr = "auto"             # auto, rapidocr, rapidocr-torch or tesseract
```

CLI override for one import:

```powershell
lore add material.docx --extractor docling --device cuda `
  --ocr-engine rapidocr-torch --no-embed
```

| Value | Behavior |
|---|---|
| `auto` | Docling's own OCR choice, unchanged from previous Lore versions |
| `rapidocr` | Explicit RapidOCR on ONNX Runtime; mixed German/English Latin text uses the `latin` script recognizer |
| `rapidocr-torch` | Explicit RapidOCR on PyTorch; uses CUDA when the resolved Docling device is CUDA |
| `tesseract` | Tesseract CLI as Docling's OCR engine |

`auto` is still the shipped default. `rapidocr-torch` is opt-in because the
synthetic comparison is not sufficient evidence for every textbook, scan or
language. The GUI exposes the same setting under **Settings → Extraction**;
`lore doctor` prints the saved choice.

The working directory's `docling_ocr` field is repaired to `auto` if hand-edited
to an unknown value. CLI values are validated before extraction starts.

## Measured result

Environment: Docling 2.149.0, Docling Core 2.106.0, PyTorch 2.14.1+cu130,
CUDA available, RTX 4090 24 GB, RapidOCR 3.10.0, ONNX Runtime 1.31.1 without
`CUDAExecutionProvider`. Tesseract 5.5.3 is the current packaged Windows build
(5.5.4 is source-only). The synthetic fixture was three dense 1600 × 2200
pages with alternating English/German text, including umlauts, tables and
numbered items. Warm timings exclude the first model load. These numbers are
kept as the measured baseline; the current environment has since moved to
Docling 2.158.0 / docling-core 2.110.0 / ONNX Runtime 1.32.0.

| Backend | Warm time per page | Relative | Peak VRAM |
|---|---:|---:|---:|
| RapidOCR ONNX Runtime (CPU) | ~1.73 s median | baseline | — |
| RapidOCR Torch (CUDA) | ~0.72 s median | **~2.4× faster** | **~602 MiB** |

The extracted text was identical on page 2. Page 1 differed by one character and
page 3 had minor OCR substitutions; both backends produce errors on the
deliberately noisy synthetic raster. On page 2, an explicit ONNX `latin` script
recognizer reached 0.970 synthetic word recall versus 0.943 for the default
recognizer, but this is a single synthetic page and **not** evidence that `latin`
is better on real material. Torch's `latin` checkpoint is an older generation and
scored worse; the implementation therefore uses the first language model for
Torch and the `latin` script model only for mixed Latin text on ONNX.

The first Torch run downloads the PP-OCRv6 Torch checkpoints (roughly 30 MB in
this environment). Subsequent runs reuse them. ONNX `latin` may also need a
one-time checkpoint download. Do not run this comparison on a metered/offline
machine without pre-fetching.

## Native end-to-end check

Fresh synthetic DOCX/PPTX/PNG samples were imported through Lore with:

- DOCX, `rapidocr-torch`, `--device cuda`, `--language en`
- PPTX, `rapidocr` (ONNX), `--device cuda`, `--language en`
- PNG, `rapidocr-torch`, `--device cuda`, `--language en`

The imports retained the previous counts (DOCX 434 chars/3 sections/2 units;
PPTX 161 chars/2 slides/1 unit; PNG 184 OCR chars/1 unit) and wrote:

```json
{"ocr_engine":"rapidocr-torch","ocr_device":"cuda","ocr_runtime":"torch-cuda"}
{"ocr_engine":"rapidocr","ocr_device":"cuda","ocr_runtime":"onnxruntime-cpu"}
```

`meta.json` now records the requested engine/device and a best-effort runtime
marker. A runtime marker is not a full model-quality claim; inspect it when
tuning, especially after environment changes.

## Forced-image comparison (9 November 2026)

Text-layer PDFs mostly bypass OCR, so the same rendered page images were imported
as PNGs into isolated vaults with `--ocr-engine` set explicitly. Inputs: a
portrait/text page, a table worksheet, the Europe 1648 map, an English body-parts
worksheet and an image-only Versailles painting. Each import used `--no-embed`.

| Image | RapidOCR ONNX | RapidOCR Torch | Tesseract |
|---|---:|---:|---:|
| Portrait/text page | 5,136 chars | **5,143** | 5,142 |
| Table worksheet | 1,788 | **1,910** | 1,895 |
| Europe 1648 map | 446 | **454** | 214 |
| Body-parts worksheet | 199 | 202 | **211** |
| Versailles painting | 0 | 0 | 0 |

Torch produced the highest text yield on the map and table page and was the only
backend to recover the “Sweden” label there; all three recovered “Holy Roman
Empire” and “Europe”. None invented text on the image-only painting. Wall time
for the five image imports was roughly 10–11 s each with Torch, 10–14 s with ONNX
and 10–14 s with Tesseract. A sampled peak for the map page was ~2.1 GiB Python
working set with Torch and ~2.2 GiB with ONNX, so the CUDA path did not cost more
memory in this small check.

This supports keeping `rapidocr-torch` as the local vault choice and is not enough
to change the universal `auto` default. The body-parts word bank is still only
partly recovered by every backend, and table structure/word accuracy were not
scored here. A larger private set remains required.

## What remains

1. Run the same comparison on representative **private** pages: clean text,
   tables, dense glossaries, maps/diagrams, skewed photos and mixed
   German/English. Compare word/character accuracy and retrieval, not only speed.
2. Test the entire extraction route (layout + OCR + table structure), not just
   OCR crops; model load, batching and VRAM contention matter on a 24 GB GPU.
3. The Docling environment was moved to
   `%LOCALAPPDATA%\Lore\docling-venv` and is auto-discovered by Lore. Keep it out
   of `%TEMP%`; `LORE_DOCLING_PYTHON` remains an override.
4. Only then decide whether `auto` should prefer Torch/CUDA, whether ONNX
   `latin` should become the bilingual default, or whether Tesseract remains the
   right alternative for dictionaries.

Do not reprocess the real 252-page book merely to rerun this experiment. Use an
isolated vault/copy and an explicit `--force` when a representative sample is
ready.

## Warm Docling worker

Docling model loading costs roughly 8-12 seconds per process, which dominates
small worksheet imports. Lore therefore keeps one detached warm worker
(`lore_extract.docling_daemon`) per Docling interpreter and reuses its loaded
converter when conversion settings match (same device, OCR engine/language,
table mode and Docling environment overrides). The worker is keyed by a module
signature, so editing `docling_worker.py` or `docling_daemon.py` invalidates a
stale worker automatically.

Measured on the real worksheet `relativeclauses1.pdf` (English, 1 page):

| Path | Wall time |
|---|---:|
| One-shot worker (`LORE_DOCLING_DAEMON=0`) | 16.4 s |
| Daemon cold start | 15.2 s |
| Daemon warm (same converter) | **3.2 s** |

The daemon and one-shot outputs were byte-identical (same SHA-256 over the
canonical JSON payload). Through the real CLI, two separate `lore add`
invocations reused the same daemon PID: 17.9 s cold, 4.7 s warm.

Controls:

- `LORE_DOCLING_DAEMON=0` disables the worker and always uses the one-shot
  subprocess path.
- `LORE_DOCLING_DAEMON_IDLE_SECONDS` (default `600`) exits an idle worker.
- `LORE_DOCLING_DAEMON_RELEASE_SECONDS` (default `120`) drops the cached
  converter and releases GPU memory while keeping the process for a later warm
  request; a later import pays the model load again.
- Any startup, connection or protocol failure falls back to the one-shot
  worker. A RapidOCR CUDA failure kills the daemon and the caller retries
  one-shot with `LORE_DOCLING_OCR_CPU=1`.
- On GPUs with little free VRAM, a cached converter can compete with a local
  llama.cpp embedding/enrichment model started right after import. Disable the
  daemon (`LORE_DOCLING_DAEMON=0`) or shorten the release timeout on such
  machines; the idle converter is dropped after 120 s by default.
- On Windows the sidecar job object sets `JOB_OBJECT_LIMIT_BREAKAWAY_OK` so the
  daemon can survive the per-import job; normal helper subprocesses remain tied
  to the job and are terminated with it. On Unix the daemon uses
  `start_new_session`.

Full-book Docling reference runs (one-shot workers): the 84-page bpb
`Nationalsozialismus` reader took 44.9 s (text layer, 384k chars) and the
30-page Greek mythology scan took 89.6 s (full scanned-page OCR, 60.7k chars).
Fully scanned English textbooks took longer: `Access 2` (324 pages, 139 MB)
1227 s (20.5 min, 814,703 chars / 9,670 blocks), `Context` (353 pages)
1307 s (21.8 min, 921,351 chars / 8,884 blocks) and `Green Line 6` (272 pages)
1716 s (28.6 min, 890,237 chars / 6,896 blocks). Every page goes through
RapidOCR (plus per-page Tesseract fallback where needed); split such imports by
page range when iterating. `LORE_DOCLING_DAEMON=0` was used for these
full-book reference runs to isolate measurement.
