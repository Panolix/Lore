"""Docling conversion worker.

Docling is an optional, heavy dependency: it brings PyTorch plus layout, table
and OCR models. This module keeps it out of the default extraction path and can
run under a different interpreter, so a CUDA build of PyTorch can live in its
own environment:

    set LORE_DOCLING_PYTHON=C:\\venvs\\docling\\Scripts\\python.exe

The worker converts a page range and writes a small JSON page/block map. The
caller (`main.py`) keeps the book contract (`book.md`, `blocks.jsonl`,
`meta.json`, page images) and does not need Docling installed at all.

    python -m lore_extract.docling_worker --pdf book.pdf --first-page 1 \
        --last-page 24 --out blocks.json
"""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

# Labels that carry no useful body text for search or reading.
SKIP_LABELS = {
    "picture",
    "page_header",
    "page_footer",
    "marker",
    "empty_value",
}

HEADING_LABELS = {"section_header", "title"}


def docling_version() -> str:
    try:
        import docling
    except ImportError:  # pragma: no cover - exercised only without Docling
        return "unknown"
    return str(getattr(docling, "__version__", "unknown"))


def label_of(item) -> str:
    label = getattr(item, "label", "")
    return str(getattr(label, "value", label))


def text_of(item, document) -> str:
    label = label_of(item)
    if label == "table":
        try:
            return item.export_to_markdown(document).strip()
        except TypeError:
            # Older Docling releases take no document argument.
            return item.export_to_markdown().strip()
    return str(getattr(item, "text", "") or "").strip()


def build_converter(args):
    """Create a Docling converter with Lore's device, OCR and table choices."""
    from docling.datamodel.accelerator_options import AcceleratorOptions
    from docling.datamodel.base_models import InputFormat
    from docling.datamodel.pipeline_options import (
        PdfPipelineOptions,
        TableFormerMode,
        TableStructureOptions,
    )
    from docling.document_converter import DocumentConverter, PdfFormatOption

    pipeline = PdfPipelineOptions()
    pipeline.accelerator_options = AcceleratorOptions(device=args.device)
    pipeline.table_structure_options = TableStructureOptions(
        mode=TableFormerMode(args.table_mode)
    )
    pipeline.do_ocr = args.ocr

    if args.ocr and args.ocr_engine == "tesseract":
        from docling.datamodel.pipeline_options import TesseractCliOcrOptions

        pipeline.ocr_options = TesseractCliOcrOptions(
            lang=[part for part in args.ocr_language.split("+") if part],
            tesseract_cmd=args.tesseract,
            path=args.tessdata,
        )

    return DocumentConverter(
        format_options={InputFormat.PDF: PdfFormatOption(pipeline_options=pipeline)}
    )


def normalize(document) -> list[dict]:
    """Flatten a Docling document into per-page blocks in reading order.

    Docling bounding boxes use a bottom-left origin; Lore's blocks use the
    top-left origin PyMuPDF reports, so the y axis is flipped per page.
    """
    pages: dict[int, dict] = {}

    for item, _level in document.iterate_items():
        label = label_of(item)
        if label in SKIP_LABELS:
            continue

        prov = getattr(item, "prov", None) or []
        if not prov:
            continue
        first = prov[0]
        page_no = int(first.page_no)
        page = pages.get(page_no)
        if page is None:
            size = document.pages[page_no].size
            page = {
                "page": page_no,
                "width": round(float(size.width), 1),
                "height": round(float(size.height), 1),
                "blocks": [],
            }
            pages[page_no] = page

        text = text_of(item, document)
        if not text:
            continue

        bbox = first.bbox
        try:
            top_left = bbox.to_top_left_origin(float(page["height"]))
            coords = [top_left.l, top_left.t, top_left.r, top_left.b]
        except Exception:  # noqa: BLE001 - keep the page usable without geometry
            coords = [0.0, 0.0, 0.0, 0.0]

        heading = label in HEADING_LABELS
        level = int(getattr(item, "level", 1) or 1) if heading else 0
        page["blocks"].append(
            {
                "text": text,
                "bbox": [round(float(value), 1) for value in coords],
                "label": label,
                "heading": heading,
                "level": max(1, min(level, 3)) if heading else 0,
                "table": label == "table",
            }
        )

    return [pages[key] for key in sorted(pages)]


def convert(args) -> dict:
    converter = build_converter(args)
    pages: list[dict] = []
    first, last = args.first_page, args.last_page
    batch = max(1, args.batch_pages)

    for start in range(first, last + 1, batch):
        stop = min(last, start + batch - 1)
        result = converter.convert(args.pdf, page_range=(start, stop))
        converted = normalize(result.document)

        # Docling can report page numbers relative to the page range. Shift
        # them back to the source PDF so citations match the scan.
        if converted and min(page["page"] for page in converted) == 1 and start > 1:
            for page in converted:
                page["page"] += start - 1
        pages.extend(converted)

        # stdout is the sidecar protocol; stderr carries progress and logs and
        # keeps the Rust runner's stall watchdog fed.
        print(f"lore-progress {stop} {last}", file=sys.stderr, flush=True)

    return {
        "tool": f"docling {docling_version()}",
        "pages": sorted(pages, key=lambda page: page["page"]),
    }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(prog="lore_extract.docling_worker")
    parser.add_argument("--pdf", required=True, type=Path)
    parser.add_argument("--first-page", type=int, default=1)
    parser.add_argument("--last-page", type=int, default=None)
    parser.add_argument(
        "--device", default="auto", choices=["auto", "cpu", "cuda"]
    )
    parser.add_argument(
        "--table-mode", default="accurate", choices=["accurate", "fast"]
    )
    parser.add_argument(
        "--ocr", action=argparse.BooleanOptionalAction, default=True
    )
    parser.add_argument(
        "--ocr-engine", default="auto", choices=["auto", "tesseract"]
    )
    parser.add_argument("--ocr-language", default="deu+eng")
    parser.add_argument("--tesseract", default="tesseract")
    parser.add_argument("--tessdata", default=None)
    parser.add_argument(
        "--batch-pages",
        type=int,
        default=8,
        help="pages per conversion; smaller batches keep the progress feed alive",
    )
    parser.add_argument("--out", required=True, type=Path)
    args = parser.parse_args(argv)

    if not args.pdf.is_file():
        print(f"PDF not found: {args.pdf}", file=sys.stderr)
        return 2

    payload = convert(args)
    args.out.write_text(
        json.dumps(payload, ensure_ascii=False), encoding="utf-8"
    )
    print(
        f"docling: {len(payload['pages'])} pages, "
        f"{sum(len(page['blocks']) for page in payload['pages'])} blocks",
        file=sys.stderr,
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
