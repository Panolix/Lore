# Source formats and citations

## Supported now

| Source | Extraction | Citation positions | Visual preservation |
|---|---|---|---|
| PDF | Docling or PyMuPDF/Tesseract, saved per-book choice | Scan + detected printed pages | Page previews and detected figure crops |
| DOCX | Native Docling Word backend | Document-order sections and headings, **not printed pages** | Embedded raster pictures + native Docling structure |
| PPTX | Native Docling PowerPoint backend | Actual slide numbers | Embedded raster pictures + native structure; whole-slide rendering remains open |
| PNG/JPEG/TIFF/BMP | Native Docling image backend | Image position | Original file, preview and detected crops |

Images must be single-frame. Legacy `.doc`/`.ppt`, animated/multi-frame inputs,
vector/whole-slide rendering and other formats are not claimed supported.

Office/image imports require an installed Docling environment. A vault default
of PyMuPDF only applies to PDFs; explicit PyMuPDF on other sources errors.
The PDF path is unchanged and the original real textbook was not re-extracted.

## Stored contract

- Original bytes are stored as `source.<extension>`; `book.json.source_file` is
  authoritative and survives metadata changes, rescans and export/import.
- `book.md`/`blocks.jsonl` keep the common reader/index contract. Legacy numeric
  `page`/`pages` fields represent positions; **use the location kind** for non-PDFs.
- `meta.json` records `source_format`, `location_kind`, section titles and item refs.
  It also records the requested `ocr_engine`, `ocr_device` and best-effort
  `ocr_runtime` for the optional Docling OCR choice (`auto`, `rapidocr`,
  `rapidocr-torch`, `tesseract`); see `OCR_TUNING.md`.
- For PDF pages, Docling is retried with Tesseract when it returns almost no text
  **or** misses a large share of a usable native text layer. The coverage rule is
  skipped for table pages so structured cells are not replaced by OCR text; a
  low-coverage page warning records both character counts.
- `docling.json` retains native table cells, structure, provenance and embedded pixels.
- New blocks also keep full table Markdown/cells before row splitting, native item
  refs and provenance. Units retain contributing block IDs; figure/caption refs
  survive Rust rewrites, cache rebuilds and portable bundles.
- Available raster pictures are stored in `figures/`, with preview images in `pages/`
  when available. Retaining a picture is not proof an agent understands its content.
- New consumer JSON contains, for example:

```json
{"source_file":"source.docx","source_location":{"format":"docx","kind":"section","positions":"2","printed_pages":null}}
```

Do not turn section 2 into “printed page 2.” PDF printed/scan references remain
available. Word headings and the original document help a reader find the section.
Word page-range flags are refused; PDF pages and PPTX slides may be ranged.

Bundles now use schema **2** so older versions reject an unfamiliar citation
contract. Current imports still accept legacy schema-1 PDF bundles. Image
exclusion strips embedded images from Docling JSON too, while retaining tables,
text and references. Do not use older Lore writers to edit Office/image vaults.

## Native synthetic check

Run the sample generator with the installed Docling interpreter:

```powershell
$root = Join-Path "$env:LOCALAPPDATA/Temp/opencode" ('lore-material-' + [guid]::NewGuid().ToString('N'))
& $env:LORE_DOCLING_PYTHON scripts/make_material_samples.py $root
# Use an explicit temporary vault; avoid `lore init` with real remembered config.
target/debug/lore.exe --vault "$root/vault" add "$root/passive-worksheet.docx" --subject English --grade 7 --type worksheet --no-embed
target/debug/lore.exe --vault "$root/vault" add "$root/passive-slides.pptx" --subject English --grade 7 --type presentation --no-embed
target/debug/lore.exe --vault "$root/vault" add "$root/passive-image.png" --subject English --grade 7 --type image --no-embed
target/debug/lore.exe --vault "$root/vault" search passive --no-rerank --json
target/debug/lore.exe --vault "$root/vault" export "$root/bundle" --include-images --include-source
target/debug/lore.exe --vault "$root/imported" import "$root/bundle"
```

On the Docling 2.149.0 environment used for this check the synthetic samples produced
434 DOCX chars/3 sections, 161 PPTX chars/2 slides and 184 PNG OCR chars/1 image.
All three preserved a raster figure; the PNG also produced a preview. Searches
found exercises 1/2/3 with section/slide/image citations; a bundle roundtrip and
forced Word re-extraction retained them. Isolated native Windows readers passed.

These are compatibility/smoke checks, not lesson-quality or OCR accuracy scores.
Image layout used the requested CUDA profile; RapidOCR recognition still warned
that CUDAExecutionProvider was absent. Broader formats, German/photo quality,
visual interpretation and full exercise/context validation remain separate work.

Current normal verification: **216 Rust tests pass, 2 ignored; 35 Python tests pass**
on Windows, formatting/clippy and both debug builds pass. Fresh native imports also
passed independent CLI/MCP media delivery: 4 image responses and 1 table across
DOCX/PPTX/PNG, with byte-for-byte source equality and typed citations (`MEDIA.md`).
Graphic-only/heading-only content may still lack a text-search unit, but its assets
are available through `list_media` independently of the text index.
