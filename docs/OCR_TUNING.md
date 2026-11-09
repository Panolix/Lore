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
numbered items. Warm timings exclude the first model load.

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

## What remains

1. Run the same comparison on representative **private** pages: clean text,
   tables, dense glossaries, maps/diagrams, skewed photos and mixed
   German/English. Compare word/character accuracy and retrieval, not only speed.
2. Test the entire extraction route (layout + OCR + table structure), not just
   OCR crops; model load, batching and VRAM contention matter on the 4090.
3. The Docling environment was moved to
   `%LOCALAPPDATA%\Lore\docling-venv` and is auto-discovered by Lore. Keep it out
   of `%TEMP%`; `LORE_DOCLING_PYTHON` remains an override.
4. Only then decide whether `auto` should prefer Torch/CUDA, whether ONNX
   `latin` should become the bilingual default, or whether Tesseract remains the
   right alternative for dictionaries.

Do not reprocess the real 252-page book merely to rerun this experiment. Use an
isolated vault/copy and an explicit `--force` when a representative sample is
ready.
