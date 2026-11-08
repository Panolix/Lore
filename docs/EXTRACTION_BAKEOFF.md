# Extraction bake-off

A small, real-book comparison of the current PyMuPDF + Tesseract path and
Docling. It is not a benchmark: three pages from the scanned Cornelsen
*English G Access 5* book were chosen because they exercise different layouts.

| Page | Content | Tesseract after the gutter fix | Docling |
|---|---|---|---|
| 18 | Two-column numbered exercise | Items 1–5 and 6–10 are separate, readable paragraphs; section heading retained | Bullets 1–10 in correct order, cleaner heading; still has its own OCR substitutions |
| 158 | Passive grammar table | English and German columns separated; readable line by line | Rebuilds a three-column table with rows; better for structured tables, noisier as plain prose |
| 208 | Three-column dictionary | One entry per line; best for dense word lists | Collapses the whole page into a huge table row; worse for dictionary lookup |

Docling was first run on CPU in a temporary environment with `docling 2.149.0`
and `torch 2.15.0+cpu`. It downloaded layout/table models and RapidOCR on first
use; the first run took about two minutes for the three pages, versus a few
seconds per page for Tesseract.

It was then rerun with `torch 2.14.1+cu130` on the RTX 4090. The three pages
took **32 seconds** including model load, and the output was effectively the
same (slightly better apostrophe recovery). Docling's layout/table models use
the GPU; RapidOCR still falls back to CPU because the ONNX runtime has no
CUDAExecutionProvider in this environment. A full 252-page Docling GPU pass
would still be slower than Tesseract's 13 minutes, but is much closer than CPU.

The output is in `docs`-adjacent test notes, not in the vault.

## Recommendation

- Keep **PyMuPDF + Tesseract** as the default: fast, local, good line-level text,
  and the page image is preserved.
- Use **Docling with CUDA torch as an optional layout backend** for pages or
  books where table structure matters more than speed. It is now fast enough to
  consider for selected pages.
- Do not replace the default yet: Docling still loses the dictionary's line
  structure, and 32 seconds for three pages is slower than Tesseract.
- The next comparison should include PaddleOCR-VL on the same three pages and a
  GPU ONNX provider for RapidOCR, so the OCR stage moves off the CPU too.

## Reproduce

```powershell
python -m venv .venv-docling
.venv-docling\Scripts\python -m pip install docling
# For CUDA layout/table inference:
.venv-docling\Scripts\python -m pip install --force-reinstall `
  torch==2.14.1+cu130 torchvision==0.29.1+cu130 `
  --index-url https://download.pytorch.org/whl/cu130

.venv-docling\Scripts\python scripts\docling_bakeoff.py `
  --pdf "C:\path\to\book.pdf" --pages 18,158,208 --out bakeoff --device cuda
```

Compare `bakeoff/docling.md` with the same pages in the vault's `book.md`.
`--device cpu` and `--device auto` are also available.
