# Extraction bake-off

A small, real-book comparison of the current PyMuPDF + Tesseract path and
Docling. It is not a benchmark: three pages from the scanned Cornelsen
*English G Access 5* book were chosen because they exercise different layouts.

| Page | Content | Tesseract after the gutter fix | Docling |
|---|---|---|---|
| 18 | Two-column numbered exercise | Items 1–5 and 6–10 are separate, readable paragraphs; section heading retained | Bullets 1–10 in correct order, cleaner heading; still has its own OCR substitutions |
| 158 | Passive grammar table | English and German columns separated; readable line by line | Rebuilds a three-column table with rows; better for structured tables, noisier as plain prose |
| 208 | Three-column dictionary | One entry per line; best for dense word lists | Collapses the whole page into a huge table row; worse for dictionary lookup |

Docling was run on CPU in a temporary environment with `docling 2.149.0`. It
downloaded layout/table models and RapidOCR on first use; conversion was
noticeably slower than Tesseract (the first run took about two minutes for the
three pages, including model load, versus a few seconds per page for Tesseract).
The output is in `docs`-adjacent test notes, not in the vault.

## Recommendation

- Keep **PyMuPDF + Tesseract** as the default: fast, local, good line-level text,
  and the page image is preserved.
- Use **Docling as an optional layout backend** for pages/tables where structure
  matters more than speed, or when a GPU-backed Docling/PaddleOCR-VL setup is
  available.
- Do not replace the default with Docling based on this sample: it is slower on
  CPU and loses the dictionary's line structure.
- The next comparison should include PaddleOCR-VL on the same three pages, and
  a GPU-enabled Docling run.

## Reproduce

```powershell
python -m venv .venv-docling
.venv-docling\Scripts\python -m pip install docling
.venv-docling\Scripts\python scripts\docling_bakeoff.py `
  --pdf "C:\path\to\book.pdf" --pages 18,158,208 --out bakeoff
```

Compare `bakeoff/docling.md` with the same pages in the vault's `book.md`.
