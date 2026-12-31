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
import math
import os
import posixpath
import re
import struct
import subprocess
import sys
import threading
import time
import zipfile
from contextlib import contextmanager
from pathlib import Path
from xml.etree import ElementTree as ET

try:
    from .textclean import format_formula_text, join_soft_hyphenation
except ImportError:  # pragma: no cover - direct script execution
    from textclean import (  # type: ignore[no-redef]
        format_formula_text,
        join_soft_hyphenation,
    )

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


def auto_ocr_languages(value: str) -> list[str]:
    """Choose the best RapidOCR ONNX language model for `ocr_engine="auto"`.

    Mixed Latin-script and non-English Latin languages (e.g. German) use the
    `latin` script recognizer because it preserves German low quotes (`„`),
    umlauts, `ß`, and embedded English terms better and faster than `de` in
    our A/B tests, while avoiding RapidOCR's default Chinese (`ch`) model.
    Pure English keeps `en`.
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
        return []
    if all(code == "en" for code in codes):
        return ["en"]
    if all(code in LATIN_PPOCR for code in codes):
        return ["latin"]
    return [codes[0]]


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
        if _ocr_force_cpu() or not getattr(args, "force_ocr", False):
            return "onnxruntime-cpu"
        import onnxruntime

        has_cuda = False
        if hasattr(onnxruntime, "get_ep_devices"):
            try:
                has_cuda = any(
                    "CUDA" in str(getattr(dev, "ep_name", ""))
                    for dev in onnxruntime.get_ep_devices()
                )
            except Exception:
                has_cuda = False
        # Newer ONNX Runtime builds can enumerate only the default CPU device
        # through get_ep_devices() even when the CUDA provider is installed;
        # fall back to the provider list before reporting CPU.
        if not has_cuda:
            try:
                get_device = getattr(onnxruntime, "get_device", None)
                has_gpu = not callable(get_device) or str(get_device()).upper() == "GPU"
                has_cuda = has_gpu and (
                    "CUDAExecutionProvider" in onnxruntime.get_available_providers()
                )
            except Exception:
                has_cuda = False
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


_INDEX_PAGE_RE = re.compile(r"^\d{1,4}(?:\s*f{1,2}\.?)?$")


def _document_index_text(item, document) -> str:
    """Extract readable text from Docling `document_index` (TOC / Register) items.

    Docling 2.158 emits TOC and multi-column alphabetical index regions as
    `TableItem` with `label="document_index"` and empty `.text`. Using
    `data.table_cells` directly recovers every entry without Docling's huge
    Markdown column padding: 2-column page-number TOCs emit row-major lines
    (`Title 12`), while multi-column indexes emit column-major to preserve
    alphabetical reading order.
    """
    data = getattr(item, "data", None)
    cells = getattr(data, "table_cells", None) if data is not None else None
    num_cols = int(getattr(data, "num_cols", 0) or 0) if data is not None else 0
    if cells:
        by_pos: dict[tuple[int, int], str] = {}
        rows_seen: set[int] = set()
        cols_seen: set[int] = set()
        for cell in cells:
            row = int(getattr(cell, "start_row_offset_idx", 0) or 0)
            col = int(getattr(cell, "start_col_offset_idx", 0) or 0)
            val = _dehyphenate(" ".join(str(getattr(cell, "text", "") or "").split()))
            if not val:
                continue
            by_pos.setdefault((row, col), val)
            rows_seen.add(row)
            cols_seen.add(col)
        if not by_pos:
            return ""
        effective_cols = num_cols or (max(cols_seen) + 1)
        if effective_cols == 2:
            right_vals = [val for (_, col), val in by_pos.items() if col == 1]
            page_hits = sum(1 for val in right_vals if _INDEX_PAGE_RE.match(val))
            if right_vals and page_hits * 2 >= len(right_vals):
                lines = []
                for row in sorted(rows_seen):
                    left = by_pos.get((row, 0), "")
                    right = by_pos.get((row, 1), "")
                    line = f"{left} {right}".strip()
                    if line:
                        lines.append(line)
                return "\n".join(lines)
        columns = []
        for col in sorted(cols_seen):
            col_lines = [
                by_pos[(row, col)] for row in sorted(rows_seen) if (row, col) in by_pos
            ]
            if col_lines:
                columns.append("\n".join(col_lines))
        return "\n\n".join(columns)
    if hasattr(item, "export_to_markdown"):
        try:
            raw = item.export_to_markdown(document)
        except TypeError:
            raw = item.export_to_markdown()
        lines = []
        for raw_line in str(raw or "").splitlines():
            stripped = raw_line.strip()
            if not stripped or re.fullmatch(r"[\|\-:\s]+", stripped):
                continue
            if stripped.startswith("|") and stripped.endswith("|"):
                parts = [" ".join(part.split()) for part in stripped[1:-1].split("|")]
                parts = [part for part in parts if part]
                if parts:
                    lines.append(_dehyphenate(" ".join(parts)))
            else:
                lines.append(_dehyphenate(" ".join(stripped.split())))
        return "\n".join(lines)
    return _dehyphenate(str(getattr(item, "text", "") or "").strip())


def text_of(item, document) -> str:
    label = label_of(item)
    if label == "table":
        try:
            return item.export_to_markdown(document).strip()
        except TypeError:
            # Older Docling releases take no document argument.
            return item.export_to_markdown().strip()
    if label == "document_index":
        return _document_index_text(item, document)
    text = str(getattr(item, "text", "") or "").strip()
    if label == "list_item":
        marker = str(getattr(item, "marker", "") or "").strip()
        if marker and not text.startswith(marker):
            text = f"{marker} {text}".strip()
    if label == "formula":
        return format_formula_text(_dehyphenate(text))
    return _dehyphenate(text)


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


def _macos_performance_cores() -> int | None:
    try:
        proc = subprocess.run(
            ["sysctl", "-n", "hw.perflevel0.physicalcpu"],
            capture_output=True,
            text=True,
            timeout=2,
            check=False,
        )
        return int((proc.stdout or "").strip())
    except (OSError, ValueError, subprocess.SubprocessError):
        return None


def _windows_physical_cores() -> int | None:
    """Count physical CPU cores using GetLogicalProcessorInformationEx.

    Each RelationProcessorCore record describes one physical core (its SMT
    siblings are listed in GroupMask), so the record count is the physical core
    count. Returns None when the Windows API or buffer layout is unavailable.
    """
    try:
        import ctypes
        from ctypes import wintypes

        kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
        query = kernel32.GetLogicalProcessorInformationEx
        query.argtypes = [
            wintypes.DWORD,
            ctypes.c_void_p,
            ctypes.POINTER(wintypes.DWORD),
        ]
        query.restype = wintypes.BOOL
        relation_processor_core = 0
        required = wintypes.DWORD(0)
        query(relation_processor_core, None, ctypes.byref(required))
        if required.value <= 0:
            return None
        size = required.value
        buffer = ctypes.create_string_buffer(size)
        if not query(relation_processor_core, buffer, ctypes.byref(required)):
            return None
        data = buffer.raw[:size]
        offset = 0
        cores = 0
        while offset + 8 <= len(data):
            relationship, entry_size = struct.unpack_from("<II", data, offset)
            if entry_size < 8:
                return None
            if relationship == relation_processor_core:
                cores += 1
            offset += entry_size
        if offset != len(data):
            return None
        return cores if cores > 0 else None
    except Exception:  # noqa: BLE001 - leave Docling's default when unavailable
        return None


def default_accelerator_threads() -> int | None:
    """CPU threads for Docling inference, or None for Docling's default.

    Docling's AcceleratorOptions defaults to 4 threads for Torch, TableFormer
    and RapidOCR/ONNX CPU inference. On Apple Silicon the performance cluster
    (`hw.perflevel0.physicalcpu`, e.g. 8 on an M1 Pro) does the work; using the
    efficiency cores as well oversubscribes the CPU and is slower. On Windows,
    Docling's recommended value is the physical core count (e.g. 8 threads on a
    16-thread SMT desktop CPU); using every logical processor adds SMT
    contention without extra throughput. Respect an explicit
    DOCLING_NUM_THREADS / OMP_NUM_THREADS and leave other platforms to
    Docling's own default.
    """
    if os.environ.get("DOCLING_NUM_THREADS") or os.environ.get("OMP_NUM_THREADS"):
        return None
    if sys.platform == "darwin":
        value = _macos_performance_cores()
    elif sys.platform == "win32":
        value = _windows_physical_cores()
    else:
        return None
    return value if value is not None and 1 <= value <= 64 else None


def _rapidocr_cuda_params() -> dict[str, object]:
    """Pin cuDNN autotuning so RapidOCR's CUDA EP can share the GPU safely.

    RapidOCR defaults to cuDNN's EXHAUSTIVE convolution search. With Docling's
    threaded pipeline, the layout model is issuing GPU work from another thread
    while cuDNN captures graphs during that search, which can fail with CUDA
    error 700/4000 (see onnxruntime#26610 and docling#4886). DEFAULT avoids
    the capturing path; Docling's PR #4168 pins the same value.
    """
    return {
        "EngineConfig.onnxruntime.cuda_ep_cfg.arena_extend_strategy": "kSameAsRequested",
        "EngineConfig.onnxruntime.cuda_ep_cfg.cudnn_conv_algo_search": "DEFAULT",
    }


def _rapidocr_cpu_params() -> dict[str, object]:
    """RapidOCR/ONNXRuntime overrides that keep OCR inference on CPU.

    Some image shapes trigger CUDA illegal-memory-access errors in the
    ONNXRuntime CUDA provider while the same crop is fine on CPU. Layout/table
    Torch models can stay on the GPU; only RapidOCR's ONNXRuntime sessions move
    to CPU. Overridable with LORE_DOCLING_OCR_CPU=1 (and used for automatic
    retry after a RapidOCR CUDA failure).
    """
    return {
        **_rapidocr_cuda_params(),
        "EngineConfig.onnxruntime.use_cuda": False,
        "Det.use_cuda": False,
        "Cls.use_cuda": False,
        "Rec.use_cuda": False,
    }


def _ocr_force_cpu() -> bool:
    return os.environ.get("LORE_DOCLING_OCR_CPU", "").strip().lower() in {
        "1",
        "true",
        "yes",
        "on",
    }


def build_converter(args):
    """Create a Docling converter with Lore's device, OCR and table choices.

    Stage batching can be tuned with LORE_DOCLING_BATCH_SIZE (layout, OCR and
    table batch size; default 8 on accelerators, 4 on CPU) and
    LORE_DOCLING_MAX_PAGES_IN_FLIGHT (default 2 * batch size, at least 8).
    """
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
    accelerator_options: dict[str, object] = {"device": args.device}
    threads = default_accelerator_threads()
    if threads is not None:
        accelerator_options["num_threads"] = threads
    pipeline.accelerator_options = AcceleratorOptions(**accelerator_options)
    pipeline.table_structure_options = TableStructureOptions(
        mode=TableFormerMode(args.table_mode)
    )
    pipeline.do_ocr = args.ocr
    pipeline.generate_page_images = bool(getattr(args, "render_pages", False))
    # Keep per-page text cells until conversion returns so the worker can
    # summarize OCR confidences (mean / p10 / low-confidence char ratio).
    # Batched conversion discards each batch result after summarizing it.
    if hasattr(pipeline, "generate_parsed_pages"):
        pipeline.generate_parsed_pages = True
    pipeline.generate_picture_images = bool(getattr(args, "include_figures", False))
    # Docling's default stage batch size is 4 with 8 pages in flight. On an
    # accelerator, batches of 8 with 16 pages in flight produce identical
    # output while overlapping layout, OCR and table work (~20% faster in our
    # 20-page real-textbook A/B). Keep the conservative default on CPU/unknown
    # devices and let constrained machines override via the environment.
    try:
        from docling.utils.accelerator_utils import decide_device

        resolved_device = str(decide_device(pipeline.accelerator_options.device))
    except Exception:  # pragma: no cover - older Docling without the helper
        resolved_device = str(getattr(args, "device", "auto"))
    accelerated = any(
        token in resolved_device.lower() for token in ("cuda", "mps", "xpu")
    )
    try:
        batch_size = int(
            os.environ.get("LORE_DOCLING_BATCH_SIZE", "8" if accelerated else "4")
        )
    except ValueError:
        batch_size = 8 if accelerated else 4
    batch_size = max(1, batch_size)
    pipeline.layout_batch_size = batch_size
    pipeline.ocr_batch_size = batch_size
    pipeline.table_batch_size = batch_size
    raw_in_flight = os.environ.get("LORE_DOCLING_MAX_PAGES_IN_FLIGHT")
    if raw_in_flight:
        try:
            pipeline.max_pages_in_flight = max(1, int(raw_in_flight))
        except ValueError:
            pass
    else:
        pipeline.max_pages_in_flight = max(8, 2 * batch_size)
    # Optional STEM enrichment is opt-in: both stages load a VLM and may need
    # to download model artifacts, so they must never become implicit defaults.
    if os.environ.get("LORE_DOCLING_FORMULA_ENRICHMENT", "").strip().lower() in {
        "1",
        "true",
        "yes",
        "on",
    }:
        pipeline.do_formula_enrichment = True
        try:
            from docling.datamodel.pipeline_options import CodeFormulaVlmOptions

            # Roadmap guard: tighter crop margin and repetition stopping avoid
            # adjacent equation numbers/loop generations on formula pages.
            pipeline.code_formula_options = CodeFormulaVlmOptions.from_preset(
                "codeformulav2",
                expansion_factor=0.08,
                stop_on_repetition=True,
            )
        except Exception:
            pass
    if os.environ.get("LORE_DOCLING_CODE_ENRICHMENT", "").strip().lower() in {
        "1",
        "true",
        "yes",
        "on",
    }:
        pipeline.do_code_enrichment = True

    force_ocr = bool(getattr(args, "force_ocr", False))
    # RapidOCR ONNXRuntime's CUDA provider can hit illegal-memory-access errors
    # on individual small/odd image regions (especially PDF-aware OCR of
    # born-digital worksheets). Keep layout/table models on the accelerator but
    # run those non-full-page OCR regions on CPU; full-page/scanned OCR stays
    # on CUDA and docling_backend retries with LORE_DOCLING_OCR_CPU=1 on error.
    rapid_cpu = _ocr_force_cpu() or not force_ocr
    if args.ocr and args.ocr_engine == "tesseract":
        from docling.datamodel.pipeline_options import TesseractCliOcrOptions

        # Docling's Tesseract CLI probes installed languages with
        # `tesseract --list-langs`, which reads TESSDATA_PREFIX instead of `path`.
        if getattr(args, "tessdata", None):
            os.environ["TESSDATA_PREFIX"] = str(Path(args.tessdata).resolve())
        opts_kwargs = {
            "lang": [part for part in args.ocr_language.split("+") if part],
            "tesseract_cmd": args.tesseract,
            "path": args.tessdata,
        }
        try:
            from docling.datamodel.pipeline_options import OcrMode

            opts_kwargs["mode"] = (
                OcrMode.FULL_PAGE
                if getattr(args, "force_ocr", False)
                else OcrMode.DEFAULT
            )
        except ImportError:
            opts_kwargs["force_full_page_ocr"] = bool(getattr(args, "force_ocr", False))
        pipeline.ocr_options = TesseractCliOcrOptions(**opts_kwargs)
    elif args.ocr and args.ocr_engine in {"rapidocr", "rapidocr-torch"}:
        from docling.datamodel.pipeline_options import RapidOcrOptions

        backend = "torch" if args.ocr_engine == "rapidocr-torch" else "onnxruntime"
        if backend == "torch":
            _allow_legacy_rapidocr_torch_weights()
        opts_kwargs = {
            "backend": backend,
            "lang": rapidocr_languages(args.ocr_language, backend),
            "print_verbose": False,
        }
        if backend == "onnxruntime":
            opts_kwargs["rapidocr_params"] = (
                _rapidocr_cpu_params() if rapid_cpu else _rapidocr_cuda_params()
            )
        try:
            from docling.datamodel.pipeline_options import OcrMode

            opts_kwargs["mode"] = OcrMode.FULL_PAGE if force_ocr else OcrMode.DEFAULT
            opts_kwargs["replace_broken_text_layer"] = force_ocr
        except ImportError:
            opts_kwargs["force_full_page_ocr"] = force_ocr
        pipeline.ocr_options = RapidOcrOptions(**opts_kwargs)
    elif args.ocr and args.ocr_engine == "auto":
        auto_langs = auto_ocr_languages(getattr(args, "ocr_language", ""))
        if auto_langs:
            try:
                from docling.datamodel.pipeline_options import OcrMode, RapidOcrOptions

                pipeline.ocr_options = RapidOcrOptions(
                    backend="onnxruntime",
                    lang=auto_langs,
                    mode=OcrMode.FULL_PAGE if force_ocr else OcrMode.DEFAULT,
                    replace_broken_text_layer=force_ocr,
                    print_verbose=False,
                    rapidocr_params=(
                        _rapidocr_cpu_params() if rapid_cpu else _rapidocr_cuda_params()
                    ),
                )
            except Exception:
                from docling.datamodel.pipeline_options import OcrAutoOptions

                auto_kwargs: dict = {"lang": auto_langs}
                try:
                    from docling.datamodel.pipeline_options import OcrMode

                    auto_kwargs["mode"] = (
                        OcrMode.FULL_PAGE if force_ocr else OcrMode.DEFAULT
                    )
                    auto_kwargs["replace_broken_text_layer"] = force_ocr
                except ImportError:
                    auto_kwargs["force_full_page_ocr"] = force_ocr
                pipeline.ocr_options = OcrAutoOptions(**auto_kwargs)
        elif force_ocr:
            try:
                from docling.datamodel.pipeline_options import OcrAutoOptions, OcrMode

                pipeline.ocr_options = OcrAutoOptions(
                    mode=OcrMode.FULL_PAGE, replace_broken_text_layer=True
                )
            except Exception:
                pass

    converter = DocumentConverter(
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
    # Record whether full-page OCR is actually active on the converter so
    # callers never confuse an unconfigured default with full-page OCR.
    ocr_opts = getattr(pipeline, "ocr_options", None)
    mode_val = getattr(ocr_opts, "mode", None)
    mode_name = getattr(mode_val, "value", str(mode_val or "")).lower()
    converter._lore_effective_force_ocr = bool(
        args.ocr
        and (
            mode_name == "full_page"
            or bool(getattr(ocr_opts, "force_full_page_ocr", False))
        )
    )
    converter._lore_effective_ocr_lang = list(getattr(ocr_opts, "lang", []) or [])
    return converter


def _iter_document_items(document):
    """Iterate Docling items including OCR text nested under picture items.

    Docling attaches OCR text found inside comics, maps, callouts and other
    picture regions as child TextItems of the picture. The default traversal
    yields the picture as a leaf, so skipping the picture label would lose all
    that text. Older Docling/test doubles without the keyword fall back to the
    plain iterator.
    """
    try:
        return document.iterate_items(traverse_pictures=True)
    except TypeError:
        return document.iterate_items()


def normalize(document) -> list[dict]:
    """Flatten a Docling document into per-page blocks in reading order.

    Docling bounding boxes use a bottom-left origin; Lore's blocks use the
    top-left origin PyMuPDF reports, so the y axis is flipped per page.
    """
    pages: dict[int, dict] = {}
    formula_stats: dict[int, list[int]] = {}

    for item, _level in _iter_document_items(document):
        label = label_of(item)
        if label in SKIP_LABELS:
            continue

        prov = getattr(item, "prov", None) or []
        if not prov:
            continue
        if label == "formula":
            try:
                formula_page = int(prov[0].page_no)
            except (TypeError, ValueError):
                formula_page = 0
            if formula_page > 0:
                raw_formula = str(getattr(item, "text", "") or "").strip()
                stats = formula_stats.setdefault(formula_page, [0, 0, 0])
                stats[0] += 1
                if not raw_formula:
                    stats[1] += 1
                elif len(raw_formula) <= 8:
                    stats[2] += 1
        text = text_of(item, document)
        if not text:
            continue

        # Docling occasionally attaches spans from page N+1 to a text item
        # started on page N (multiple `prov` entries with distinct `page_no`).
        # Split non-table items by `charspan` so text never bleeds onto the
        # wrong page.
        distinct_pages = {
            int(entry.page_no)
            for entry in prov
            if getattr(entry, "page_no", None) is not None
        }
        if (
            label != "table"
            and label != "document_index"
            and len(distinct_pages) > 1
            and all(
                isinstance(getattr(entry, "charspan", None), (list, tuple))
                and len(entry.charspan) == 2
                for entry in prov
            )
        ):
            raw_text = str(getattr(item, "text", "") or "")
            emitted_any = False
            for entry in prov:
                pno = int(entry.page_no)
                start_idx, end_idx = int(entry.charspan[0]), int(entry.charspan[1])
                part_text = _dehyphenate(raw_text[start_idx:end_idx].strip())
                if not part_text:
                    continue
                target_page = pages.get(pno)
                if target_page is None:
                    size = document.pages[pno].size
                    target_page = {
                        "page": pno,
                        "width": round(float(size.width), 1),
                        "height": round(float(size.height), 1),
                        "blocks": [],
                    }
                    pages[pno] = target_page
                try:
                    top_left = entry.bbox.to_top_left_origin(
                        float(target_page["height"])
                    )
                    p_coords = [top_left.l, top_left.t, top_left.r, top_left.b]
                except Exception:
                    p_coords = [0.0, 0.0, 0.0, 0.0]
                target_page["blocks"].append(
                    {
                        "text": part_text,
                        "bbox": [round(float(value), 1) for value in p_coords],
                        "label": label,
                        "heading": label in HEADING_LABELS,
                        "level": (
                            _heading_level(
                                item,
                                label,
                                part_text,
                                p_coords,
                                float(target_page["height"]),
                            )
                            if label in HEADING_LABELS
                            else 0
                        ),
                        "table": False,
                        "source_ref": str(getattr(item, "self_ref", "") or "") or None,
                        "source_provenance": [
                            entry.model_dump(mode="json")
                            if hasattr(entry, "model_dump")
                            else {}
                        ],
                    }
                )
                emitted_any = True
            if emitted_any:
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
        if label == "document_index" and "\n\n" in text:
            fields = source_fields(item)
            for chunk in (part.strip() for part in text.split("\n\n")):
                if not chunk:
                    continue
                page["blocks"].append(
                    {
                        "text": chunk,
                        "bbox": [round(float(value), 1) for value in coords],
                        "label": label,
                        "heading": False,
                        "level": 0,
                        "table": False,
                        **fields,
                    }
                )
            continue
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

    for page_no in sorted(formula_stats):
        if page_no in pages:
            continue
        size = getattr(getattr(document, "pages", {}).get(page_no), "size", None)
        if size is None:
            continue
        pages[page_no] = {
            "page": page_no,
            "width": round(float(size.width), 1),
            "height": round(float(size.height), 1),
            "blocks": [],
        }
    for page in pages.values():
        total, empty, short = formula_stats.get(int(page["page"]), (0, 0, 0))
        page["docling_formula_items"] = total
        page["docling_empty_formula_items"] = empty
        page["docling_short_formula_items"] = short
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


def _ocr_confidence_stats(result) -> dict[int, dict[str, float]]:
    """Per-page OCR confidence summary from Docling's OCR text cells.

    Returns `(mean, p10, low_conf_char_ratio)` keyed by Docling's local page
    number. Values are character-weighted so spacing and short punctuation
    cells cannot dominate the score. Born-digital pages have no OCR cells and
    are omitted.
    """
    stats: dict[int, dict[str, float]] = {}
    for page in getattr(result, "pages", None) or []:
        try:
            page_no = int(getattr(page, "page_no", 0) or 0)
        except (TypeError, ValueError):
            continue
        parsed = getattr(page, "parsed_page", None)
        cells = getattr(parsed, "textline_cells", None) or []
        samples: list[tuple[float, int]] = []
        for cell in cells:
            if not getattr(cell, "from_ocr", False):
                continue
            text = str(getattr(cell, "text", "") or "").strip()
            if not text:
                continue
            try:
                confidence = float(getattr(cell, "confidence", 1.0))
            except (TypeError, ValueError):
                continue
            if not math.isfinite(confidence):
                continue
            samples.append((max(0.0, min(1.0, confidence)), len(text)))
        total_chars = sum(chars for _conf, chars in samples)
        if page_no <= 0 or total_chars <= 0:
            continue
        mean = sum(conf * chars for conf, chars in samples) / total_chars
        ordered = sorted(samples)
        target = total_chars * 0.10
        cumulative = 0
        p10 = ordered[0][0]
        for conf, chars in ordered:
            cumulative += chars
            if cumulative >= target:
                p10 = conf
                break
        low_ratio = sum(
            chars for conf, chars in samples if conf < 0.70
        ) / total_chars
        stats[page_no] = {
            "ocr_confidence_mean": round(mean, 4),
            "ocr_confidence_p10": round(p10, 4),
            "ocr_low_conf_char_ratio": round(low_ratio, 4),
        }
    return stats


def _attach_ocr_confidence(pages: list[dict], result) -> None:
    stats = _ocr_confidence_stats(result)
    if not stats:
        return
    for page in pages:
        try:
            page_no = int(page.get("page", 0) or 0)
        except (TypeError, ValueError):
            continue
        entry = stats.get(page_no)
        if entry:
            page.update(entry)


def _pdf_page_count(path: Path) -> int | None:
    try:
        import pypdfium2 as pdfium  # type: ignore[import-not-found]

        doc = pdfium.PdfDocument(str(path))
        try:
            return len(doc)
        finally:
            close = getattr(doc, "close", None)
            if callable(close):
                close()
    except Exception:
        pass
    try:
        import pymupdf

        with pymupdf.open(str(path)) as doc:
            return doc.page_count
    except Exception:
        return None


def convert(args, converter=None) -> dict:
    if args.pdf.suffix.lower() != ".pdf":
        return convert_material(args, converter=converter)
    pages: list[dict] = []
    pictures: list[dict] = []
    first = 1 if args.first_page is None else args.first_page
    last = args.last_page
    if last is None:
        last = _pdf_page_count(args.pdf)
    batch = max(1, args.batch_pages)

    # Start the keep-alive before converter construction: a cold Docling/Torch
    # load can also exceed the parent watchdog interval.
    with heartbeat() as reset_heartbeat:
        if converter is None:
            converter = build_converter(args)
        if last is None:
            options = {"page_range": (first, sys.maxsize)} if first > 1 else {}
            result = converter.convert(args.pdf, **options)
            converted = normalize(result.document)
            _attach_ocr_confidence(converted, result)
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
                # Each batch gets a full heartbeat window, so a 300+ page book
                # is not killed at the 30-minute total mark while a stalled
                # single conversion still times out.
                reset_heartbeat()
                stop = min(last, start + batch - 1)
                result = converter.convert(args.pdf, page_range=(start, stop))
                converted = normalize(result.document)
                _attach_ocr_confidence(converted, result)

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

    raw_force = getattr(converter, "_lore_effective_force_ocr", None)
    effective_force_ocr = (
        raw_force
        if isinstance(raw_force, bool)
        else bool(getattr(args, "force_ocr", False))
    )
    raw_langs = getattr(converter, "_lore_effective_ocr_lang", None)
    effective_langs = list(raw_langs) if isinstance(raw_langs, (list, tuple)) else []
    return {
        "tool": f"docling {docling_version()}",
        "pages": sorted(pages, key=lambda page: page["page"]),
        "pictures": pictures,
        "force_ocr": effective_force_ocr,
        "ocr_engine": getattr(args, "ocr_engine", "auto"),
        "ocr_device": getattr(args, "device", "auto"),
        "ocr_runtime": ocr_runtime(args),
        "effective_ocr_lang": effective_langs,
    }


@contextmanager
def heartbeat(deadline_seconds: float = 1800.0):
    """Keep progress alive, with a hard bound so a hung worker cannot run forever.

    Multi-batch conversions call the yielded ``reset`` between batches: a
    long textbook is allowed to finish, while one stalled conversion still
    exits after the bounded window instead of hanging indefinitely.
    """
    stop = threading.Event()
    deadline = [time.monotonic() + deadline_seconds]

    def reset() -> None:
        deadline[0] = time.monotonic() + deadline_seconds

    def report():
        while not stop.wait(15):
            if time.monotonic() >= deadline[0]:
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
        yield reset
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
    for item, _level in _iter_document_items(document):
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
        profile_dir = tmp_path / "lo-profile"
        command = [
            soffice,
            "--headless",
            "--norestore",
            "--nolockcheck",
            f"-env:UserInstallation={profile_dir.as_uri()}",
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


_PPTX_A = "{http://schemas.openxmlformats.org/drawingml/2006/main}"
_PPTX_P = "{http://schemas.openxmlformats.org/presentationml/2006/main}"
_PPTX_R = "{http://schemas.openxmlformats.org/officeDocument/2006/relationships}"
_PPTX_REL = "{http://schemas.openxmlformats.org/package/2006/relationships}"


def _pptx_part_rels(zf: zipfile.ZipFile, part: str) -> list[tuple[str, str, str]]:
    directory, filename = posixpath.split(part)
    rels_path = posixpath.join(directory, "_rels", filename + ".rels")
    if rels_path not in zf.namelist():
        return []
    root = ET.fromstring(zf.read(rels_path))
    return [
        (
            rel.attrib.get("Id", ""),
            rel.attrib.get("Type", ""),
            rel.attrib.get("Target", ""),
        )
        for rel in root.findall(f"{_PPTX_REL}Relationship")
    ]


def _pptx_resolve(part: str, target: str) -> str:
    return posixpath.normpath(posixpath.join(posixpath.dirname(part), target))


def _pptx_notes_text(notes_xml: bytes) -> str:
    root = ET.fromstring(notes_xml)
    shapes: list[str] = []
    for shape in root.findall(f".//{_PPTX_P}sp"):
        ph = shape.find(f"./{_PPTX_P}nvSpPr/{_PPTX_P}nvPr/{_PPTX_P}ph")
        placeholder_type = ph.attrib.get("type", "") if ph is not None else ""
        if placeholder_type in {"sldNum", "hdr", "ftr", "dt", "sldImg"}:
            continue
        paragraphs: list[str] = []
        for paragraph in shape.findall(f"./{_PPTX_P}txBody/{_PPTX_A}p"):
            pieces: list[str] = []
            for node in paragraph.iter():
                if node.tag == f"{_PPTX_A}t" and node.text:
                    pieces.append(node.text)
                elif node.tag == f"{_PPTX_A}br":
                    pieces.append("\n")
            line = "".join(pieces).strip()
            if line:
                paragraphs.append(line)
        if paragraphs:
            shapes.append("\n".join(paragraphs))
    return "\n\n".join(shapes).strip()


def extract_pptx_speaker_notes(source: Path) -> dict[int, str]:
    """Return `{slide_number: speaker_notes_text}` from a PPTX package.

    Uses only standard-library zip/XML parsing so it works wherever Docling
    handles a presentation, independent of whether the converter exported
    notes. Empty or footer-only notes are omitted.
    """
    try:
        with zipfile.ZipFile(source) as zf:
            names = set(zf.namelist())
            slides: list[str] = []
            presentation = "ppt/presentation.xml"
            if presentation in names:
                rels = {
                    rel_id: target
                    for rel_id, rel_type, target in _pptx_part_rels(zf, presentation)
                    if rel_type.endswith("/slide")
                }
                root = ET.fromstring(zf.read(presentation))
                for slide_id in root.findall(
                    f"./{_PPTX_P}sldIdLst/{_PPTX_P}sldId"
                ):
                    target = rels.get(slide_id.attrib.get(f"{_PPTX_R}id", ""))
                    if target:
                        slides.append(_pptx_resolve(presentation, target))
            if not slides:
                slides = sorted(
                    (
                        name
                        for name in names
                        if name.startswith("ppt/slides/slide")
                        and name.endswith(".xml")
                    ),
                    key=lambda name: int(
                        "".join(ch for ch in posixpath.basename(name) if ch.isdigit())
                        or "0"
                    ),
                )
            notes: dict[int, str] = {}
            for slide_index, slide_path in enumerate(slides, start=1):
                if slide_path not in names:
                    continue
                note_path = None
                for _rel_id, rel_type, target in _pptx_part_rels(zf, slide_path):
                    if rel_type.endswith("/notesSlide"):
                        candidate = _pptx_resolve(slide_path, target)
                        if candidate in names:
                            note_path = candidate
                            break
                if note_path is None:
                    continue
                text = _pptx_notes_text(zf.read(note_path))
                if text:
                    notes[slide_index] = text
            return notes
    except (OSError, zipfile.BadZipFile, ET.ParseError, ValueError):
        return {}


def append_pptx_speaker_notes(
    pages: list[dict], notes_by_slide: dict[int, str]
) -> None:
    """Attach extracted speaker notes to their paginated slide blocks."""
    for slide_number, notes in notes_by_slide.items():
        for page in pages:
            if int(page.get("page", 0)) == slide_number:
                page["blocks"].append(
                    {
                        "text": notes,
                        "bbox": [0.0, 0.0, 0.0, 0.0],
                        "label": "speaker_notes",
                        "heading": False,
                        "level": 0,
                        "table": False,
                        "source_ref": f"speaker-notes:slide-{slide_number}",
                        "source_provenance": [
                            {"slide": slide_number, "speaker_notes": True}
                        ],
                    }
                )
                break


_DOCX_W = "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}"
_CHART_C = "{http://schemas.openxmlformats.org/drawingml/2006/chart}"


def _docx_plain_text(element: ET.Element, skip_text_boxes: bool = True) -> str:
    parts: list[str] = []

    def walk(node: ET.Element) -> None:
        if skip_text_boxes and node.tag == f"{_DOCX_W}txbxContent":
            return
        if node.tag in {f"{_DOCX_W}t", f"{_PPTX_A}t"} and node.text:
            parts.append(node.text)
        for child in node:
            walk(child)

    walk(element)
    return "".join(parts).strip()


def _docx_textbox_texts(paragraph: ET.Element) -> list[str]:
    texts: list[str] = []
    for box in paragraph.iter(f"{_DOCX_W}txbxContent"):
        paragraphs: list[str] = []
        for para in box.iter(f"{_DOCX_W}p"):
            line = _docx_plain_text(para, skip_text_boxes=False)
            if line:
                paragraphs.append(line)
        text = "\n".join(paragraphs).strip()
        if text and (not texts or texts[-1] != text):
            texts.append(text)
    return texts


def _chart_cache_values(container: ET.Element | None) -> list[str]:
    if container is None:
        return []
    points: list[tuple[int, str]] = []
    for point in container.iter(f"{_CHART_C}pt"):
        value = point.find(f"{_CHART_C}v")
        if value is not None and value.text:
            try:
                index = int(point.attrib.get("idx", len(points)))
            except ValueError:
                index = len(points)
            points.append((index, value.text.strip()))
    points.sort(key=lambda pair: pair[0])
    return [value for _, value in points]


def _docx_chart_text(chart_xml: bytes) -> str:
    root = ET.fromstring(chart_xml)
    lines: list[str] = []
    title_node = root.find(f".//{_CHART_C}title")
    if title_node is not None:
        title = " ".join(
            node.text.strip()
            for node in title_node.iter()
            if node.tag in {f"{_PPTX_A}t", f"{_CHART_C}v"} and node.text and node.text.strip()
        )
        if title:
            lines.append(f"Chart: {title}")
    for series in root.iter(f"{_CHART_C}ser"):
        title_node = series.find(f".//{_CHART_C}tx")
        series_title = ""
        if title_node is not None:
            for node in title_node.iter():
                if node.tag == f"{_CHART_C}v" and node.text:
                    series_title = node.text.strip()
                    break
                if node.tag == f"{_PPTX_A}t" and node.text:
                    series_title += node.text
        categories = _chart_cache_values(series.find(f"{_CHART_C}cat"))
        values = _chart_cache_values(series.find(f"{_CHART_C}val"))
        pairs: list[str] = []
        count = max(len(categories), len(values))
        for index in range(count):
            category = categories[index] if index < len(categories) else f"#{index + 1}"
            value = values[index] if index < len(values) else ""
            pairs.append(f"{category}={value}" if value else category)
        if pairs:
            prefix = f"{series_title}: " if series_title else ""
            lines.append(prefix + "; ".join(pairs))
    return "\n".join(lines).strip()


def extract_docx_supplemental_blocks(source: Path) -> list[dict]:
    """Recover OOXML content Docling may skip: text boxes, SmartArt, charts.

    Returns ordered `{text, source_ref, label, anchor}` items. Duplicate text
    boxes from Word's AlternateContent choice/fallback are de-duplicated.
    """
    items: list[dict] = []
    seen: set[tuple[str, str]] = set()

    def add(text: str, source_ref: str, label: str, anchor: str) -> None:
        text = text.strip()
        key = (text, source_ref)
        if text and key not in seen:
            seen.add(key)
            items.append(
                {
                    "text": text,
                    "source_ref": source_ref,
                    "label": label,
                    "anchor": anchor,
                }
            )

    try:
        with zipfile.ZipFile(source) as zf:
            names = set(zf.namelist())
            document = "word/document.xml"
            if document in names:
                root = ET.fromstring(zf.read(document))
                body = root.find(f"{_DOCX_W}body")
                anchor = ""
                box_index = 0
                if body is not None:
                    for paragraph in body.iter(f"{_DOCX_W}p"):
                        outside = _docx_plain_text(paragraph)
                        boxes = _docx_textbox_texts(paragraph)
                        if boxes:
                            for text in boxes:
                                box_index += 1
                                add(
                                    text,
                                    f"docx-textbox:{box_index}",
                                    "textbox",
                                    anchor or outside,
                                )
                        if outside:
                            anchor = outside
            for name in sorted(names):
                if (
                    not name.startswith("word/diagrams/")
                    or not name.startswith(("word/diagrams/data",))
                    or not name.endswith(".xml")
                ):
                    continue
                root = ET.fromstring(zf.read(name))
                paragraphs: list[str] = []
                for para in root.iter(f"{_PPTX_A}p"):
                    line = _docx_plain_text(para, skip_text_boxes=False)
                    if line:
                        paragraphs.append(line)
                if paragraphs:
                    add(
                        "\n".join(paragraphs),
                        f"docx-smartart:{posixpath.basename(name)}",
                        "smartart",
                        "",
                    )
            for name in sorted(names):
                if not name.startswith("word/charts/chart") or not name.endswith(".xml"):
                    continue
                text = _docx_chart_text(zf.read(name))
                if text:
                    add(
                        text,
                        f"docx-chart:{posixpath.basename(name)}",
                        "chart",
                        "",
                    )
    except (OSError, zipfile.BadZipFile, ET.ParseError, ValueError):
        return []
    return items


def append_docx_supplemental_blocks(
    pages: list[dict], items: list[dict]
) -> None:
    """Attach recovered DOCX blocks to the page containing their anchor text."""
    if not pages or not items:
        return

    def norm(text: str) -> str:
        return " ".join(text.lower().split())

    existing_text = norm(
        "\n".join(
            str(block.get("text") or "")
            for page in pages
            for block in page.get("blocks", [])
        )
    )
    for item in items:
        text = str(item.get("text") or "").strip()
        if not text:
            continue
        normalized_text = norm(text)
        if normalized_text and normalized_text in existing_text:
            continue
        target = pages[0]
        anchor = norm(str(item.get("anchor") or ""))
        if anchor:
            for page in pages:
                if any(
                    anchor in norm(str(block.get("text") or ""))
                    or norm(str(block.get("text") or "")) in anchor
                    for block in page.get("blocks", [])
                    if str(block.get("text") or "").strip()
                ):
                    target = page
                    break
        target.setdefault("blocks", []).append(
            {
                "text": text,
                "bbox": [0.0, 0.0, 0.0, 0.0],
                "label": str(item.get("label") or "supplemental"),
                "heading": False,
                "level": 0,
                "table": False,
                "source_ref": str(item.get("source_ref") or "docx-supplemental"),
                "source_provenance": [
                    {
                        "source": str(item.get("label") or "supplemental"),
                        "anchor": str(item.get("anchor") or ""),
                    }
                ],
            }
        )


def convert_material(args, converter=None) -> dict:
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
        if converter is None:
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
    if source_format == "pptx":
        append_pptx_speaker_notes(pages, extract_pptx_speaker_notes(args.pdf))
    elif source_format == "docx":
        append_docx_supplemental_blocks(
            pages, extract_docx_supplemental_blocks(args.pdf)
        )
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
        default=32,
        help="pages per conversion; larger batches keep the Docling pipeline full",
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
