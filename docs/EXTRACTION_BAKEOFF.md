# Extraction bake-off

A small, real-book comparison of the PyMuPDF + Tesseract path and Docling. It is
not a benchmark: pages from the scanned Cornelsen *English G Access 5* book were
chosen because they exercise different layouts — a two-column numbered exercise
(18), a grammar table (158) and a dense dictionary (208).

## Page quality

| Page | Content | PyMuPDF + Tesseract | Docling |
|---|---|---|---|
| 18 | Two-column numbered exercise | Items 1–5 and 6–10 are separate, readable paragraphs; section heading retained | Bullets 1–10 in correct order, cleaner heading; still has its own OCR substitutions |
| 158 | Passive grammar table | Columns split line by line; the German explanation column becomes loose paragraphs | Rebuilds a real three-column table with rows, including the explanation column |
| 208 | Three-column dictionary | One entry per line; best for dense word lists | Collapses the whole page into one huge table row; worse for dictionary lookup |

## Speed (RTX 4090, 12 pages, model load included)

| Setup | Time | Steady state | 252 pages (extrapolated) |
|---|---|---|---|
| PyMuPDF + Tesseract | ~37 s | ~3 s/page | **~13 min** |
| Docling + RapidOCR | 79.5 s | ~5 s/page | ~22–28 min |
| Docling + Tesseract OCR | 147 s | ~12 s/page | ~50 min |

Docling's layout and table models run on the GPU. Its OCR stage does not: RapidOCR
uses onnxruntime, and this environment has no `CUDAExecutionProvider`, so the
recognition model runs on the CPU. That is why the layout pass is cheap but a
Docling page still costs more than a Tesseract page.

## What does not help

- **Putting Tesseract inside Docling.** `TesseractCliOcrOptions` works (set
  `TESSDATA_PREFIX`, because Docling probes `tesseract --list-langs` without
  `--tessdata-dir`) and gives the same text as RapidOCR in most places, but page
  208 is still one two-row table. The collapse comes from the layout/table model,
  not from the OCR engine.
- **Disabling TableFormer** (`--no-tables`). The dictionary stays a one-row table,
  and the grammar table degrades to a single row of words separated by double
  spaces. Worse on both pages.
- **Docling's raw Markdown.** Columns are padded with spaces to the widest cell;
  a header can be thousands of characters of spaces. The sidecar compacts tables
  (`compact_table`) and splits them into header-repeating row groups before
  chunking.

## Decision — 8 November 2026

The user asked for Docling as the default extractor, accepting the dictionary
trade-off, so the sidecar now defaults to `auto`:

- `auto` uses **Docling when it is installed** and falls back to PyMuPDF +
  Tesseract when it is not.
- `--extractor pymupdf` (or `extractor = "pymupdf"` in `vault.toml`) keeps the
  old path, which is still the best choice for dense dictionaries and slow
  machines.
- `--extractor docling` fails loudly instead of silently downgrading when
  Docling is missing.

The book contract is unchanged: both extractors write `book.md`,
`blocks.jsonl`, `meta.json`, page images and figures, so the chunker, search,
citations and health report do not care which one ran.

## Known trade-off

The dictionary page is the one clear regression. Docling labels it as a table and
TableFormer flattens its entries into cells, so "look up one word" is less precise
than Tesseract's one-entry-per-line output. A future hybrid — Docling layout on
normal pages, Tesseract on dense word lists — needs a page classifier; the
`table` block type and per-page `extractor` field make that possible later.

## Install

```powershell
powershell -ExecutionPolicy Bypass -File scripts\install-docling.ps1 -Persist
lore doctor   # should now report "docling <version> (auto default)"
```

`-Persist` stores `LORE_DOCLING_PYTHON` for the user. Without a dedicated
environment, `pip install docling` into the sidecar interpreter works too; the
sidecar prefers `LORE_DOCLING_PYTHON` when it is set.

## Reproduce

```powershell
# Layout research helper, outside the sidecar:
python scripts\docling_bakeoff.py `
  --pdf "C:\path\to\book.pdf" --pages 18,158,208 --out bakeoff --device cuda

# Tesseract as Docling's OCR engine:
python scripts\docling_bakeoff.py --pdf book.pdf --pages 18,158,208 --out bakeoff `
  --device cuda --ocr tesseract --tessdata "$env:LOCALAPPDATA\Lore\tessdata" `
  --tesseract "C:\Program Files\Tesseract-OCR\tesseract.exe"

# Same pages through Lore itself:
lore add book.pdf --first-page 156 --last-page 160 --extractor docling --no-embed
```

Compare `bakeoff/docling*.md` (the script also writes a JSON summary with table
rows) with the same pages in the vault's `book.md`.
