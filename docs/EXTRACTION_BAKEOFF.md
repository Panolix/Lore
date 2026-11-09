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
- **Docling's heading labels.** It marks nearly every short line as
  `section_header` (`The simple present`, a table label, an example sentence),
  all at level 1. Trusting them split pages into tiny chapters, wiped real
  sections and dropped keyword recall@5 from 1.00 to 0.75. The sidecar now keeps
  Docling's text and table structure but runs Lore's keyword classifier for
  headings, exactly like the Tesseract path. Two false positives surfaced by
  Docling's block layout were also fixed: a body page citing `Unit 1: p. 14` twice
  was mistaken for a contents page, and a `Unit 1: p. 14, exercise 2`
  cross-reference became a chapter heading.

## Full-book result

The first full 252-page Docling run exposed a serious problem: Docling's layout
model does not merely flatten the dictionary, it **returns nothing at all** for
many of its dense pages. That pass produced 544,810 characters, 708 chunks and
**27 pages with under 40 characters** (pages 208–237: most of the Dictionary),
against 673,603 characters, 460 chunks and 4 empty pages for the Tesseract path.
Roughly 130,000 characters of glossary text were missing.

Fix: the sidecar now retries any page that Docling leaves under the 40-character
health threshold with Tesseract for that page only
(`needs_tesseract_fallback`). The page is marked `classified = false`, so the
normal OCR classifier applies, and a `docling_no_text` warning is emitted per
page plus a `docling_fallback` summary. `meta.json` records
`ocr_backend = "docling+tesseract"` when this happened.

Second full run with the fallback:

| | Docling + fallback | Tesseract path |
|---|---|---|
| Characters | 663,180 | 673,603 |
| Chunks | 772 | 460 |
| Pages with <40 chars | 3 (cover, imprint, blank) | 4 |
| Glossary (pages 203–252) | 213,297 chars | 215,495 chars |

The glossary is recovered to within 1% of the Tesseract text, and no content
page is empty. This was an intermediate extraction snapshot. The later retrieval
comparison is below; a realistic page/passage-based lesson set remains necessary.

## Retrieval check

Layout quality is not the goal by itself; what matters is whether real questions
find the right unit. The same 16-question gold set, the same Qwen3-Embedding 4B
and the same keyword/hybrid search (rerank off) were run on both extractions:

| Extraction | Keyword recall@5 | Keyword MRR | Hybrid recall@5 | Hybrid MRR |
|---|---|---|---|---|
| PyMuPDF + Tesseract (real vault) | 1.00 | 0.95 | 1.00 | 0.94 |
| Docling, raw Docling headings | 0.75 | 0.61 | 0.75 | 0.62 |
| Docling, Lore classifier only | 0.50 | 0.51 | 0.50 | 0.45 |
| Docling + fallback + table sections | 0.88 | 0.81 | 0.88 | 0.72 |

Why Docling loses: 8 of the 16 questions are matched on **section labels**, and
Docling rewrites them — `3.2 The passive: use` becomes `3.2The passive: use`,
`GF 6 Conditional sentences` becomes `GF6 6 Conditional sentences …`, and some
headings are merged into table cells or exceed the 70-character heading limit.
Recovering table sections and normalising the numbering recovered most of the
gap (0.50 → 0.88), but the two remaining misses are still label mismatches,
not missing text.

## Historical recommendation after the retrieval check

Current policy (9 November): retain the user's Docling preference. The older
section-label questions are not a complete measure of exercise/lesson quality.
Evaluation now supports explicit scan/printed pages and ranges; re-measure with
backend-independent expectations before changing defaults.

- Keep **PyMuPDF + Tesseract as the default** for this kind of book: it is the
  only extraction that scores 1.00 / 0.95 on the real questions, and it is about
  twice as fast.
- Offer **Docling per book** for table-heavy material where structured rows
  matter more than section labels, using the per-book extractor override.
- Before making Docling the default again, either (a) make the gold set
  backend-agnostic (match by page range instead of section text) and re-measure,
  or (b) normalise Docling labels much harder (strip the number, compare titles
  case-insensitively, allow longer headings).
- This reverses the 8 November decision to default to Docling. That decision was
  made before the full-book retrieval numbers existed; the code still defaults to
  `auto` (Docling when installed), so flipping it back is
  `default_extractor()` returning `"pymupdf"` in `crates/lore-core/src/config.rs`.

## Decision — 8 November 2026

The user asked for Docling as the default extractor, accepting the dictionary
trade-off, so the sidecar now defaults to `auto`:

- `auto` uses **Docling when it is installed** and falls back to PyMuPDF +
  Tesseract when it is not.
- `--extractor pymupdf` (or `extractor = "pymupdf"` in `lore.toml`) keeps the
  old path, which is still the best choice for dense dictionaries and slow
  machines.
- `--extractor docling` fails loudly instead of silently downgrading when
  Docling is missing.
- Books can now save their own choice in **Edit details → Extractor** (or via
  `--extractor`). Omitting the CLI flag keeps that choice; **Use vault default**
  / `--extractor vault` clears it. Saving does not re-run extraction unless
  `--force` is supplied or the GUI re-extract action is used.

The book contract is unchanged: both extractors write `book.md`,
`blocks.jsonl`, `meta.json`, page images and figures, so the chunker, search,
citations and health report do not care which one ran.

**Current status (9 November):** the user reaffirmed the Docling-first material
builder direction. Retain `auto` and per-book overrides. The earlier Tesseract
score advantage on section-label questions remains recorded, but changing the
default requires representative page/passage-based lesson evidence, not merely
matching an extractor's heading spelling.

## Known trade-off

On the dictionary page Docling labels the three columns as a table and
TableFormer flattens the entries into cells — and on many of those pages it
returns no text at all (see the full-book result above). No-text pages are covered
by the per-page Tesseract fallback. Pages that return some text but flatten a
dense dictionary may still need routing/layout work; the fallback does not solve
every partial-text collapse.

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
