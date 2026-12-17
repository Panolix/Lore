r"""Run Docling on selected pages so its layout can be compared with Tesseract.

This is a research helper, not part of the Lore sidecar. Use a separate
environment because Docling pulls in PyTorch and layout/OCR models:

    python -m venv .venv-docling
    .venv-docling\Scripts\python -m pip install docling
    .venv-docling\Scripts\python -m pip install --force-reinstall \
        torch==2.14.1+cu130 torchvision==0.29.1+cu130 \
        --index-url https://download.pytorch.org/whl/cu130
    .venv-docling\Scripts\python scripts\docling_bakeoff.py \
        --pdf book.pdf --pages 18,158,208 --out bakeoff --device cuda

Docling can also keep its layout and table models while using the Tesseract
binary that Lore already ships with, which keeps Lore's text quality:

    --ocr tesseract --tesseract "C:\Program Files\Tesseract-OCR\tesseract.exe" `
        --tessdata "$env:LOCALAPPDATA\Lore\tessdata" --name docling-tesseract

The output is Markdown with Docling's tables and figures plus a JSON summary
(tables, rows, lines). Compare it with the same pages in the vault's book.md;
keep Tesseract as the default when Docling is slower or loses a dense
dictionary's line structure.
"""

from __future__ import annotations

import argparse
import json
import shutil
from pathlib import Path

import pymupdf
from docling.datamodel.accelerator_options import AcceleratorOptions
from docling.datamodel.base_models import InputFormat
from docling.datamodel.pipeline_options import (
    PdfPipelineOptions,
    TableFormerMode,
    TableStructureOptions,
)
from docling.document_converter import DocumentConverter, PdfFormatOption


def parse_pages(value: str) -> list[int]:
    pages = [int(part.strip()) for part in value.split(",") if part.strip()]
    if not pages or any(page < 1 for page in pages):
        raise argparse.ArgumentTypeError("pages must be 1-based numbers")
    return pages


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--pdf", required=True, type=Path)
    parser.add_argument("--pages", required=True, type=parse_pages)
    parser.add_argument("--out", required=True, type=Path)
    parser.add_argument(
        "--device",
        default="auto",
        choices=["auto", "cpu", "cuda"],
        help="Docling inference device; cuda uses the first NVIDIA GPU",
    )
    parser.add_argument(
        "--ocr",
        default="auto",
        choices=["auto", "rapidocr", "tesseract"],
        help="OCR engine inside Docling; 'auto' keeps Docling's default",
    )
    parser.add_argument(
        "--tesseract",
        default=None,
        help="Tesseract executable when --ocr tesseract is used",
    )
    parser.add_argument(
        "--tessdata",
        default=None,
        help="tessdata folder for --ocr tesseract (deu+eng+osd)",
    )
    parser.add_argument(
        "--lang",
        default=None,
        help="OCR languages; default 'eng,deu' for Tesseract and 'latin' for RapidOCR",
    )
    parser.add_argument(
        "--table-mode",
        default="accurate",
        choices=["accurate", "fast"],
        help="TableFormer mode; accurate is slower but keeps cell structure",
    )
    parser.add_argument(
        "--no-tables",
        action="store_true",
        help="skip TableFormer; keeps line text instead of rebuilding table cells",
    )
    parser.add_argument(
        "--name",
        default="docling",
        help="output stem, for example docling-tesseract",
    )
    args = parser.parse_args()

    if not args.pdf.is_file():
        raise SystemExit(f"PDF not found: {args.pdf}")
    args.out.mkdir(parents=True, exist_ok=True)
    subset = args.out / "selected-pages.pdf"

    source = pymupdf.open(args.pdf)
    selected = pymupdf.open()
    for page in args.pages:
        if page > source.page_count:
            raise SystemExit(f"page {page} is beyond {source.page_count}")
        selected.insert_pdf(source, from_page=page - 1, to_page=page - 1)
    selected.save(subset)

    pipeline = PdfPipelineOptions()
    pipeline.accelerator_options = AcceleratorOptions(device=args.device)
    pipeline.table_structure_options = TableStructureOptions(
        mode=TableFormerMode(args.table_mode)
    )
    if args.no_tables:
        pipeline.do_table_structure = False
    if args.ocr == "tesseract":
        from docling.datamodel.pipeline_options import TesseractCliOcrOptions

        tesseract = args.tesseract or shutil.which("tesseract")
        if not tesseract:
            raise SystemExit("Tesseract not found; pass --tesseract")
        lang = [part.strip() for part in (args.lang or "eng,deu").split(",")]
        pipeline.ocr_options = TesseractCliOcrOptions(
            lang=[part for part in lang if part],
            tesseract_cmd=tesseract,
            path=args.tessdata,
        )
    elif args.ocr == "rapidocr":
        from docling.datamodel.pipeline_options import RapidOcrOptions

        lang = [part.strip() for part in (args.lang or "latin").split(",")]
        pipeline.ocr_options = RapidOcrOptions(lang=[part for part in lang if part])

    converter = DocumentConverter(
        format_options={InputFormat.PDF: PdfFormatOption(pipeline_options=pipeline)}
    )
    result = converter.convert(subset)
    markdown = result.document.export_to_markdown()
    output = args.out / f"{args.name}.md"
    output.write_text(markdown, encoding="utf-8")

    doc = result.document
    table_rows = [len(table.data.grid) for table in doc.tables]
    non_empty_lines = [line for line in markdown.splitlines() if line.strip()]
    summary = {
        "pages": args.pages,
        "device": args.device,
        "ocr": args.ocr,
        "table_mode": args.table_mode,
        "characters": len(markdown),
        "lines": len(non_empty_lines),
        "tables": len(doc.tables),
        "table_rows": table_rows,
        "pictures": len(doc.pictures),
    }
    (args.out / f"{args.name}.json").write_text(
        json.dumps(summary, indent=2), encoding="utf-8"
    )
    print(
        f"pages {args.pages} on {args.device} with {args.ocr} -> {output} "
        f"({len(markdown)} characters, {len(non_empty_lines)} lines, "
        f"tables {table_rows})"
    )


if __name__ == "__main__":
    main()
