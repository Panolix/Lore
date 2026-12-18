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
import os
import re
import sys
import threading
import time
from contextlib import contextmanager
from pathlib import Path

try:
    from .textclean import join_soft_hyphenation
except ImportError:  # pragma: no cover - direct script execution
    from textclean import join_soft_hyphenation  # type: ignore[no-redef]

# Labels that carry no useful body text for search or reading.
SKIP_LABELS = {
    "picture",
    "page_header",
    "page_footer",
    "marker",
    "empty_value",
}

HEADING_LABELS = {"section_header", "title"}

# Tesseract language codes used by Lore map to PP-OCR recognizers. RapidOCR
# accepts one recognizer per run; the `latin` script model is the best fit for
# mixed German/English material on ONNX Runtime. Torch uses its PP-OCRv4/v6
# language model instead (the `latin` Torch checkpoint is an older generation).
TESSERACT_TO_PPOCR = {
    "deu": "de",
    "ger": "de",
    "eng": "en",
    "fra": "fr",
    "fre": "fr",
    "spa": "es",
    "ita": "it",
    "nld": "nl",
    "dut": "nl",
    "por": "pt",
    "pol": "pl",
    "swe": "sv",
    "dan": "da",
    "nor": "no",
    "fin": "fi",
    "ces": "cs",
    "cze": "cs",
    "slk": "sk",
    "slo": "sk",
    "slv": "sl",
    "hrv": "hr",
    "ron": "ro",
    "rum": "ro",
    "hun": "hu",
    "tur": "tr",
    "cat": "ca",
    "glg": "gl",
    "eus": "eu",
    "baq": "eu",
    "isl": "is",
    "ice": "is",
    "mlt": "mt",
    "cym": "cy",
    "wel": "cy",
    "gle": "ga",
    "roh": "rm",
    "lat": "la",
    "sqi": "sq",
    "alb": "sq",
    "rus": "cyrillic",
    "ukr": "cyrillic",
    "bul": "cyrillic",
    "srp": "cyrillic",
}
LATIN_PPOCR = {
    "af",
    "az",
    "bs",
    "ca",
    "cs",
    "cy",
    "da",
    "de",
    "en",
    "es",
    "et",
    "eu",
    "fi",
    "fil",
    "fr",
    "ga",
    "gl",
    "hr",
    "hu",
    "id",
    "is",
    "it",
    "ku",
    "la",
    "lb",
    "lt",
    "lv",
    "mi",
    "ms",
    "mt",
    "nl",
    "no",
    "oc",
    "pl",
    "pt",
    "qu",
    "rm",
    "ro",
    "sk",
    "sl",
    "sq",
    "sr-Latn",
    "sv",
    "sw",
    "tr",
    "uz",
    "vi",
}
SKIP_OCR_LANGUAGES = {"osd", "equ", "snum", "auto", ""}


def rapidocr_languages(value: str, backend: str) -> list[str]:
    """Translate a Tesseract-style language hint to RapidOCR's one-language API.

    RapidOCR ignores everything after the first language. For mixed Latin-script
    material, ONNX Runtime can use its `latin` script recognizer; Torch keeps the
    first language's PP-OCRv4/v6 recognizer. This affects recognition quality and
    must be validated on real material before changing defaults.
    """
    codes = []
    for part in str(value or "").replace("+", " ").split():
        code = part.strip()
        if code.lower() in SKIP_OCR_LANGUAGES:
            continue
        code = TESSERACT_TO_PPOCR.get(code.lower(), code)
        if code and code not in codes:
            codes.append(code)
    if not codes:
        return ["ch"]
    if len(codes) > 1:
        if backend == "onnxruntime" and all(code in LATIN_PPOCR for code in codes):
            return ["latin"]
        return [codes[0]]
    return codes


def ocr_runtime(args) -> str:
    """Best-effort report of the backend/device requested for OCR.

    This is verification metadata, not a second probe of model quality. For
    `auto`, Docling chooses the engine internally; explicit RapidOCR choices
    report the actual accelerator availability without running a model.
    """
    engine = getattr(args, "ocr_engine", "auto")
    if engine == "auto":
        return "docling-auto"
    if engine == "tesseract":
        return "tesseract"
    device = getattr(args, "device", "auto")
    try:
        if engine == "rapidocr-torch":
            import torch

            return (
                "torch-cuda"
                if device != "cpu" and torch.cuda.is_available()
                else "torch-cpu"
            )
        import onnxruntime

        has_cuda = "CUDAExecutionProvider" in onnxruntime.get_available_providers()
        return "onnxruntime-cuda" if device != "cpu" and has_cuda else "onnxruntime-cpu"
    except Exception:
        return engine


def docling_version() -> str:
    try:
        from importlib.metadata import version

        return version("docling")
    except Exception:  # pragma: no cover - exercised only without Docling
        return "unknown"


def label_of(item) -> str:
    label = getattr(item, "label", "")
    return str(getattr(label, "value", label))


def _dehyphenate(text: str) -> str:
    """Join soft line-break hyphenations while keeping hyphenated proper compounds intact."""
    return join_soft_hyphenation(text)


def _heading_level(
    item, label: str, text: str, coords: list[float], page_height: float
) -> int:
    if label == "title":
        return 1
    explicit = int(getattr(item, "level", 1) or 1)
    if explicit >= 2:
        return min(explicit, 3)
    stripped = text.strip()
    words = stripped.split()
    box_h = abs(coords[3] - coords[1]) if len(coords) == 4 else 0.0
    rel_h = (box_h / page_height) if page_height > 0 else 0.0
    is_glossary = stripped.endswith((":", "*:")) or stripped.startswith("▶")
    if not is_glossary and len(words) <= 8 and rel_h >= 0.019:
        return 1
    return 2


def text_of(item, document) -> str:
    label = label_of(item)
    if label == "table":
        try:
            return item.export_to_markdown(document).strip()
        except TypeError:
            # Older Docling releases take no document argument.
            return item.export_to_markdown().strip()
    return _dehyphenate(str(getattr(item, "text", "") or "").strip())


def source_fields(item) -> dict:
    """Keep native references and compact cells without duplicating computed grids."""
    fields = {
        "source_ref": str(getattr(item, "self_ref", "") or "") or None,
        "source_provenance": [
            entry.model_dump(mode="json")
            for entry in (getattr(item, "prov", None) or [])
            if hasattr(entry, "model_dump")
        ],
    }
    if label_of(item) == "table":
        data = getattr(item, "data", None)
        if data is not None and hasattr(data, "model_dump"):
            fields["table_data"] = data.model_dump(mode="json", exclude={"grid"})
    return fields


def _allow_legacy_rapidocr_torch_weights() -> None:
    """Let RapidOCR's PyTorch backend load its bundled legacy .pth weights.

    rapidocr hard-codes `torch.load(..., weights_only=True)` in its PyTorch
    network loader, while its shipped detection/recognition checkpoints are in
    the pre-1.6 non-zip format. Current PyTorch refuses those with the safe
    default. These are trusted local package weights, so retry with
    `weights_only=False` only after the safe load fails; newer zip checkpoints
    keep the strict path.
    """
    try:
        import torch
        import rapidocr.inference_engine.pytorch.networks.main as rapid_torch
    except Exception:
        return

    real_load = torch.load

    def compat_load(*args, **kwargs):
        try:
            return real_load(*args, **kwargs)
        except Exception:
            if kwargs.get("weights_only") is True:
                kwargs["weights_only"] = False
                return real_load(*args, **kwargs)
            raise

    class _TorchProxy:
        def __getattr__(self, name):
            return compat_load if name == "load" else getattr(torch, name)

    rapid_torch.torch = _TorchProxy()


def build_converter(args):
    """Create a Docling converter with Lore's device, OCR and table choices."""
    os.environ.setdefault("DOCLINGCORE_MAX_IMAGE_DECODED_SIZE", str(256 * 1024 * 1024))
    try:
        from docling_core.utils.settings import settings as docling_core_settings

        docling_core_settings.max_image_decoded_size = max(
            int(getattr(docling_core_settings, "max_image_decoded_size", 0)),
            256 * 1024 * 1024,
        )
    except Exception:
        pass
    from docling.datamodel.accelerator_options import AcceleratorOptions
    from docling.datamodel.base_models import InputFormat
    from docling.datamodel.pipeline_options import (
        PdfPipelineOptions,
        TableFormerMode,
        TableStructureOptions,
    )
    from docling.document_converter import (
        DocumentConverter,
        ImageFormatOption,
        PdfFormatOption,
    )

    pipeline = PdfPipelineOptions()
    pipeline.accelerator_options = AcceleratorOptions(device=args.device)
    pipeline.table_structure_options = TableStructureOptions(
        mode=TableFormerMode(args.table_mode)
    )
    pipeline.do_ocr = args.ocr
    pipeline.generate_page_images = bool(getattr(args, "render_pages", False))
    pipeline.generate_picture_images = bool(getattr(args, "include_figures", False))

    if args.ocr and args.ocr_engine == "tesseract":
        from docling.datamodel.pipeline_options import TesseractCliOcrOptions

        pipeline.ocr_options = TesseractCliOcrOptions(
            lang=[part for part in args.ocr_language.split("+") if part],
            tesseract_cmd=args.tesseract,
            path=args.tessdata,
            force_full_page_ocr=bool(getattr(args, "force_ocr", False)),
        )
    elif args.ocr and args.ocr_engine in {"rapidocr", "rapidocr-torch"}:
        from docling.datamodel.pipeline_options import RapidOcrOptions

        backend = "torch" if args.ocr_engine == "rapidocr-torch" else "onnxruntime"
        if backend == "torch":
            _allow_legacy_rapidocr_torch_weights()
        pipeline.ocr_options = RapidOcrOptions(
            backend=backend,
            lang=rapidocr_languages(args.ocr_language, backend),
            force_full_page_ocr=bool(getattr(args, "force_ocr", False)),
            print_verbose=False,
        )

    return DocumentConverter(
        allowed_formats=[
            InputFormat.PDF,
            InputFormat.DOCX,
            InputFormat.PPTX,
            InputFormat.IMAGE,
        ],
        format_options={
            InputFormat.PDF: PdfFormatOption(pipeline_options=pipeline),
            InputFormat.IMAGE: ImageFormatOption(pipeline_options=pipeline),
        },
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
        except Exception:
            coords = [0.0, 0.0, 0.0, 0.0]

        heading = label in HEADING_LABELS
        level = (
            _heading_level(item, label, text, coords, float(page["height"]))
            if heading
            else 0
        )
        page["blocks"].append(
            {
                "text": text,
                "bbox": [round(float(value), 1) for value in coords],
                "label": label,
                "heading": heading,
                "level": max(1, min(level, 3)) if heading else 0,
                "table": label == "table",
                **source_fields(item),
            }
        )

    return [pages[key] for key in sorted(pages)]


def _shift_relative_pages(result, converted: list[dict], start: int) -> int:
    """Shift Docling 1-based batch page numbers back to source PDF page numbers."""
    if start <= 1:
        return 0
    raw_pages = getattr(result.document, "pages", None)
    if raw_pages:
        min_raw_page = min(int(page) for page in raw_pages)
    elif converted:
        min_raw_page = min(page["page"] for page in converted)
    else:
        # A picture-only batch has no converted text pages, but its pictures
        # still carry batch-relative page numbers and need the shift.
        return start - 1
    if min_raw_page >= start:
        return 0
    delta = start - 1
    for page in converted:
        page["page"] += delta
        for block in page["blocks"]:
            for provenance in block.get("source_provenance", []):
                if "page_no" in provenance:
                    provenance["page_no"] += delta
    return delta


def _collect_pdf_pictures(document, delta: int = 0) -> list[dict]:
    """Collect figure bounding boxes and captions detected on PDF pages."""
    raw_pictures = getattr(document, "pictures", None) or []
    raw_pages = getattr(document, "pages", None) or {}
    collected: list[dict] = []
    for picture in raw_pictures:
        prov = getattr(picture, "prov", None) or []
        if not prov:
            continue
        first = prov[0]
        raw_page_no = int(getattr(first, "page_no", 1) or 1)
        page_info = raw_pages.get(raw_page_no)
        page_height = float(page_info.size.height) if page_info is not None else 0.0
        bbox = getattr(first, "bbox", None)
        if bbox is None or page_height <= 0.0:
            continue
        try:
            top_left = bbox.to_top_left_origin(page_height)
            coords = [
                round(float(top_left.l), 1),
                round(float(top_left.t), 1),
                round(float(top_left.r), 1),
                round(float(top_left.b), 1),
            ]
        except Exception:
            continue
        page_no = raw_page_no + delta
        caption = (
            picture.caption_text(document) if hasattr(picture, "caption_text") else ""
        )
        fields = source_fields(picture)
        if delta:
            for provenance in fields.get("source_provenance", []):
                if "page_no" in provenance:
                    provenance["page_no"] += delta
        collected.append(
            {
                "page": page_no,
                "bbox": coords,
                "caption": (caption or "").strip() or None,
                **fields,
                "caption_refs": [
                    str(ref.cref) for ref in (getattr(picture, "captions", None) or [])
                ],
            }
        )
    return collected


def convert(args) -> dict:
    if args.pdf.suffix.lower() != ".pdf":
        return convert_material(args)
    pages: list[dict] = []
    pictures: list[dict] = []
    first = 1 if args.first_page is None else args.first_page
    last = args.last_page
    batch = max(1, args.batch_pages)

    # Start the keep-alive before converter construction: a cold Docling/Torch
    # load can also exceed the parent watchdog interval.
    with heartbeat():
        converter = build_converter(args)
        if last is None:
            options = {"page_range": (first, sys.maxsize)} if first > 1 else {}
            result = converter.convert(args.pdf, **options)
            converted = normalize(result.document)
            delta = _shift_relative_pages(result, converted, first)
            scope = f"docling-pages-{first}-end"
            for page in converted:
                for block in page["blocks"]:
                    block["source_scope"] = scope
            pages.extend(converted)
            pictures.extend(_collect_pdf_pictures(result.document, delta))
            done = len(converted)
            print(f"lore-progress {done} {done}", file=sys.stderr, flush=True)
        else:
            for start in range(first, last + 1, batch):
                stop = min(last, start + batch - 1)
                result = converter.convert(args.pdf, page_range=(start, stop))
                converted = normalize(result.document)

                # Docling can report page numbers relative to the page range. Shift
                # them back to the source PDF so citations match the scan.
                delta = _shift_relative_pages(result, converted, start)
                for page in converted:
                    for block in page["blocks"]:
                        block["source_scope"] = f"docling-pages-{start}-{stop}"
                pages.extend(converted)
                pictures.extend(_collect_pdf_pictures(result.document, delta))

                # stdout is the sidecar protocol; stderr carries progress and logs and
                # keeps the Rust runner's stall watchdog fed.
                print(f"lore-progress {stop} {last}", file=sys.stderr, flush=True)

    return {
        "tool": f"docling {docling_version()}",
        "pages": sorted(pages, key=lambda page: page["page"]),
        "pictures": pictures,
        "force_ocr": bool(getattr(args, "force_ocr", False)),
        "ocr_engine": getattr(args, "ocr_engine", "auto"),
        "ocr_device": getattr(args, "device", "auto"),
        "ocr_runtime": ocr_runtime(args),
    }


@contextmanager
def heartbeat():
    """Keep progress alive, with a hard bound so a hung worker cannot run forever."""
    stop = threading.Event()
    deadline = time.monotonic() + 1800

    def report():
        while not stop.wait(15):
            if time.monotonic() >= deadline:
                print(
                    "Docling conversion exceeded the 30-minute worker limit",
                    file=sys.stderr,
                    flush=True,
                )
                os._exit(124)  # This is the owned conversion subprocess, never the GUI.
            print("lore-heartbeat", file=sys.stderr, flush=True)

    thread = threading.Thread(target=report, daemon=True)
    thread.start()
    try:
        yield
    finally:
        stop.set()
        thread.join()


def normalize_material(document, source_format: str) -> list[dict]:
    """Retain unpaginated Word text; virtual section positions are NOT pages."""
    pages = {}
    if source_format != "docx":
        for number, page in document.pages.items():
            pages[int(number)] = {
                "page": int(number),
                "width": float(page.size.width),
                "height": float(page.size.height),
                "blocks": [],
                "source_refs": [],
            }
    current = 1
    for item, _level in document.iterate_items():
        label = label_of(item)
        if label in {"page_header", "page_footer", "marker", "empty_value"}:
            continue
        prov = getattr(item, "prov", None) or []
        text = text_of(item, document)
        heading = label in HEADING_LABELS
        if source_format == "docx":
            if heading and pages.get(current, {}).get("blocks"):
                current += 1
            number = current
        else:
            number = int(prov[0].page_no) if prov else 1
        page = pages.setdefault(
            number,
            {
                "page": number,
                "width": 0.0,
                "height": 0.0,
                "blocks": [],
                "source_refs": [],
            },
        )
        ref = str(getattr(item, "self_ref", "") or "")
        if ref:
            page["source_refs"].append(ref)
        if label == "picture" or not text:
            continue
        coords = [0.0, 0.0, 0.0, 0.0]
        if prov and getattr(prov[0], "bbox", None) is not None:
            try:
                box = prov[0].bbox.to_top_left_origin(page["height"])
                coords = [float(box.l), float(box.t), float(box.r), float(box.b)]
            except Exception:
                coords = [0.0, 0.0, 0.0, 0.0]
        page["blocks"].append(
            {
                "text": text,
                "bbox": coords,
                "label": label,
                "heading": heading,
                "level": max(1, min(int(getattr(item, "level", 1) or 1), 3))
                if heading
                else 0,
                "table": label == "table",
                **source_fields(item),
            }
        )
    if not pages:
        pages[1] = {
            "page": 1,
            "width": 0.0,
            "height": 0.0,
            "blocks": [],
            "source_refs": [],
        }
    return [pages[number] for number in sorted(pages)]


def _find_soffice() -> str | None:
    import shutil

    explicit = os.environ.get("LORE_SOFFICE")
    if explicit:
        path = Path(explicit).expanduser()
        return str(path) if path.is_file() else None
    found = shutil.which("soffice")
    if found:
        return found
    if sys.platform == "win32":
        for candidate in [
            Path(os.environ.get("ProgramFiles", r"C:\Program Files"))
            / "LibreOffice"
            / "program"
            / "soffice.exe",
            Path(os.environ.get("ProgramFiles(x86)", r"C:\Program Files (x86)"))
            / "LibreOffice"
            / "program"
            / "soffice.exe",
        ]:
            if candidate.is_file():
                return str(candidate)
    elif sys.platform == "darwin":
        for candidate in [
            Path("/Applications/LibreOffice.app/Contents/MacOS/soffice"),
            Path.home()
            / "Applications"
            / "LibreOffice.app"
            / "Contents"
            / "MacOS"
            / "soffice",
        ]:
            if candidate.is_file():
                return str(candidate)
    return None


def _render_pptx_with_libreoffice(source: Path, pages_dir: Path, max_pages: int) -> int:
    """Optionally render PPTX slides via headless LibreOffice when available.

    Only PPTX slides have a 1:1 correspondence with Lore's slide positions;
    DOCX uses logical sections rather than physical pages.
    """
    import subprocess
    import tempfile

    soffice = _find_soffice()
    if not soffice:
        return 0
    with tempfile.TemporaryDirectory(prefix="lore-soffice-") as tmp:
        tmp_path = Path(tmp)
        command = [
            soffice,
            "--headless",
            "--norestore",
            "--nolockcheck",
            "--convert-to",
            "pdf",
            "--outdir",
            str(tmp_path),
            str(source),
        ]
        process = None
        try:
            if os.name == "nt":
                creationflags = (
                    subprocess.CREATE_NO_WINDOW
                    if hasattr(subprocess, "CREATE_NO_WINDOW")
                    else 0
                )
                process = subprocess.Popen(
                    command,
                    stdout=subprocess.PIPE,
                    stderr=subprocess.PIPE,
                    text=True,
                    creationflags=creationflags,
                )
            else:
                process = subprocess.Popen(
                    command,
                    stdout=subprocess.PIPE,
                    stderr=subprocess.PIPE,
                    text=True,
                    start_new_session=True,
                )
            _, _stderr = process.communicate(timeout=120)
        except subprocess.TimeoutExpired:
            if process is not None:
                try:
                    if os.name == "nt":
                        process.kill()
                    else:
                        os.killpg(process.pid, 9)
                    process.communicate(timeout=5)
                except Exception:
                    pass
            print(
                "libreoffice slide render timed out; continuing without slide previews",
                file=sys.stderr,
            )
            return 0
        except OSError as err:
            print(
                f"libreoffice slide render skipped: {err}",
                file=sys.stderr,
            )
            return 0
        pdf_path = tmp_path / f"{source.stem}.pdf"
        returncode = process.returncode if process is not None else -1
        if returncode != 0 or not pdf_path.is_file():
            print(
                f"libreoffice slide render skipped (exit {returncode})",
                file=sys.stderr,
            )
            return 0
        try:
            import pypdfium2 as pdfium  # type: ignore[import-not-found]

            doc = pdfium.PdfDocument(str(pdf_path))
            count = min(len(doc), max_pages)
            for idx in range(count):
                bitmap = doc[idx].render(scale=2.0)
                bitmap.to_pil().save(
                    pages_dir / f"page-{idx + 1:04d}.png", format="PNG"
                )
            return count
        except Exception:
            try:
                import fitz  # type: ignore[import-not-found]

                with fitz.open(str(pdf_path)) as doc:
                    count = min(doc.page_count, max_pages)
                    for idx in range(count):
                        pix = doc[idx].get_pixmap(dpi=144)
                        pix.save(str(pages_dir / f"page-{idx + 1:04d}.png"))
                    return count
            except Exception as err:
                print(f"libreoffice PDF rasterize skipped: {err}", file=sys.stderr)
                return 0


def save_material_media(document, pages: list[dict], args) -> tuple[list[dict], int]:
    out = args.material_out
    if out is None:
        return [], 0
    out.mkdir(parents=True, exist_ok=True)
    figures = []
    if args.include_figures:
        (out / "figures").mkdir(parents=True, exist_ok=True)
        for picture in document.pictures:
            if len(figures) >= args.max_figures:
                raise ValueError("material exceeds the configured figure limit")
            image = picture.get_image(document)
            if image is None:
                print(
                    f"skipped picture {picture.self_ref}: no raster image data",
                    file=sys.stderr,
                )
                continue
            ref = str(picture.self_ref)
            number = next(
                (page["page"] for page in pages if ref in page["source_refs"]), 1
            )
            sequence = sum(figure["page"] == number for figure in figures) + 1
            figure_id = f"p{number:04d}-f{sequence:02d}"
            relative = f"figures/{figure_id}.png"
            image.save(out / relative, format="PNG")
            captions = (
                picture.caption_text(document)
                if hasattr(picture, "caption_text")
                else ""
            )
            figures.append(
                {
                    "figure_id": figure_id,
                    "page": number,
                    "path": relative,
                    "width": image.width,
                    "height": image.height,
                    "caption": captions or None,
                    "ai_generated": False,
                    "reviewed": False,
                    **source_fields(picture),
                    "caption_refs": [
                        str(caption.cref)
                        for caption in (getattr(picture, "captions", None) or [])
                    ],
                }
            )
    rendered = 0
    if args.render_pages:
        (out / "pages").mkdir(parents=True, exist_ok=True)
        for number, page in document.pages.items():
            image_ref = getattr(page, "image", None)
            image = getattr(image_ref, "pil_image", None)
            if image is not None:
                image.save(out / "pages" / f"page-{int(number):04d}.png", format="PNG")
                rendered += 1
        if (
            args.pdf.suffix.lower()
            in {".png", ".jpg", ".jpeg", ".tif", ".tiff", ".bmp"}
            and not rendered
        ):
            from PIL import Image

            with Image.open(args.pdf) as image:
                if getattr(image, "n_frames", 1) != 1:
                    raise ValueError(
                        "multi-frame images are not supported; split them into separate files"
                    )
                image.convert("RGB").save(out / "pages" / "page-0001.png", format="PNG")
            rendered = 1
        elif args.pdf.suffix.lower() == ".pptx" and not rendered:
            rendered = _render_pptx_with_libreoffice(
                args.pdf, out / "pages", args.max_pages
            )
    return figures, rendered


def convert_material(args) -> dict:
    suffix = args.pdf.suffix.lower()
    source_format = {".docx": "docx", ".pptx": "pptx"}.get(suffix, "image")
    if source_format == "image":
        from PIL import Image

        with Image.open(args.pdf) as image:
            if getattr(image, "n_frames", 1) != 1:
                raise ValueError(
                    "multi-frame images are not supported; split them into separate files"
                )
    if source_format == "docx" and (
        args.first_page is not None or args.last_page is not None
    ):
        raise ValueError(
            "Word has no stable physical pages; import the whole document and cite sections"
        )
    options = {"max_num_pages": args.max_pages}
    if args.first_page is not None or args.last_page is not None:
        options["page_range"] = (args.first_page or 1, args.last_page or sys.maxsize)
    # Cover converter/model initialization with the heartbeat as well.
    with heartbeat():
        converter = build_converter(args)
        result = converter.convert(args.pdf, **options)
    if str(getattr(result.status, "value", result.status)) != "success":
        raise ValueError(
            f"Docling did not complete the material conversion: {result.status}"
        )
    actual = getattr(result.input, "format", None)
    if getattr(actual, "value", actual) != source_format:
        raise ValueError(
            "The file content does not match its declared source format; use the correct file extension"
        )
    pages = normalize_material(result.document, source_format)
    if len(pages) > args.max_pages:
        raise ValueError("material exceeds the configured position limit")
    figures, rendered = save_material_media(result.document, pages, args)
    if args.material_out is not None:
        # Preserve Docling's complete structure/table cells/media provenance,
        # not only the simplified text blocks consumed by the current index.
        from docling_core.types.doc import ImageRefMode

        result.document.save_as_json(
            args.material_out / "docling.json", image_mode=ImageRefMode.PLACEHOLDER
        )
    print(f"lore-progress {len(pages)} {len(pages)}", file=sys.stderr, flush=True)
    return {
        "tool": f"docling {docling_version()}",
        "source_format": source_format,
        "location_kind": {"docx": "section", "pptx": "slide", "image": "image"}[
            source_format
        ],
        "ocr_engine": getattr(args, "ocr_engine", "auto"),
        "ocr_device": getattr(args, "device", "auto"),
        "ocr_runtime": ocr_runtime(args),
        "pages": pages,
        "figures": figures,
        "rendered": rendered,
    }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(prog="lore_extract.docling_worker")
    parser.add_argument("--source", "--pdf", dest="pdf", required=True, type=Path)
    parser.add_argument("--first-page", type=int, default=None)
    parser.add_argument("--last-page", type=int, default=None)
    parser.add_argument("--device", default="auto", choices=["auto", "cpu", "cuda"])
    parser.add_argument(
        "--table-mode", default="accurate", choices=["accurate", "fast"]
    )
    parser.add_argument("--ocr", action=argparse.BooleanOptionalAction, default=True)
    parser.add_argument("--force-ocr", action="store_true", default=False)
    parser.add_argument(
        "--ocr-engine",
        default="auto",
        choices=["auto", "rapidocr", "rapidocr-torch", "tesseract"],
        help="OCR engine inside Docling; auto keeps Docling's own default",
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
    parser.add_argument("--material-out", type=Path, default=None)
    parser.add_argument("--render-pages", action="store_true")
    parser.add_argument("--include-figures", action="store_true")
    parser.add_argument("--max-pages", type=int, default=5000)
    parser.add_argument("--max-figures", type=int, default=5000)
    args = parser.parse_args(argv)

    if not args.pdf.is_file():
        print(f"Material not found: {args.pdf}", file=sys.stderr)
        return 2

    payload = convert(args)
    args.out.write_text(json.dumps(payload, ensure_ascii=False), encoding="utf-8")
    print(
        f"docling: {len(payload['pages'])} pages, "
        f"{sum(len(page['blocks']) for page in payload['pages'])} blocks",
        file=sys.stderr,
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
