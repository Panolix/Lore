"""Lore extraction sidecar.

Speaks JSONL on stdout, writes files, keeps no state.

    python -m lore_extract probe
    python -m lore_extract extract --pdf book.pdf --out out/ [--dpi 140]
"""

from __future__ import annotations

from . import __version__

import argparse
import csv
import difflib
import hashlib
import io
import json
import os
import re
import shutil
import statistics
import subprocess
import sys
import tempfile
import threading
import time
from dataclasses import dataclass, field
from pathlib import Path
from types import SimpleNamespace

try:
    from . import docling_backend, formula_preflight, orientation
    from .textclean import collapse_repeated_table_cells, join_soft_hyphenation
except ImportError:  # pragma: no cover - direct script execution
    import docling_backend  # type: ignore[no-redef]
    import formula_preflight  # type: ignore[no-redef]
    import orientation  # type: ignore[no-redef]
    from textclean import collapse_repeated_table_cells, join_soft_hyphenation  # type: ignore[no-redef]


_EMIT_LOCK = threading.Lock()


def emit(**payload) -> None:
    line = json.dumps(payload, ensure_ascii=False) + "\n"
    with _EMIT_LOCK:
        sys.stdout.write(line)
        sys.stdout.flush()


def log(message: str) -> None:
    print(message, file=sys.stderr, flush=True)


def start_heartbeat(interval: float = 15.0):
    """Emit keep-alive events while blocking OCR/Docling work runs."""
    stop = threading.Event()

    def beat() -> None:
        while not stop.wait(interval):
            emit(event="heartbeat")

    thread = threading.Thread(target=beat, daemon=True)
    thread.start()
    return stop, thread


def stop_heartbeat(handle) -> None:
    stop, thread = handle
    stop.set()
    thread.join(timeout=2.0)


def _write_text_atomic(path: Path, text: str) -> None:
    """Write UTF-8 text via a sibling temp file so a crash never truncates it."""
    path.parent.mkdir(parents=True, exist_ok=True)
    handle, temporary = tempfile.mkstemp(
        dir=path.parent, prefix=f".{path.name}.", suffix=".tmp"
    )
    try:
        with os.fdopen(handle, "w", encoding="utf-8") as file:
            file.write(text)
            file.flush()
            os.fsync(file.fileno())
        os.replace(temporary, path)
    except BaseException:
        try:
            os.unlink(temporary)
        except OSError:
            pass
        raise


def sha256_file(path: Path, chunk: int = 1 << 20) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        while block := handle.read(chunk):
            digest.update(block)
    return digest.hexdigest()


def load_pymupdf():
    try:
        import pymupdf  # type: ignore

        return pymupdf
    except ImportError:
        try:
            import fitz  # type: ignore

            return fitz
        except ImportError:
            return None


def find_tesseract() -> str | None:
    """Return a Tesseract binary and make sure its folder is on PATH.

    GUI launches often start with a smaller PATH than a shell, and the Windows
    installer does not always add itself to PATH. Looking in the default
    locations makes OCR work without manual setup. `LORE_TESSERACT` overrides a
    user-local portable/current build when an older system copy also exists.
    """
    override = os.environ.get("LORE_TESSERACT")
    if override:
        candidate = Path(override).expanduser()
        if candidate.is_file():
            parent = str(candidate.parent)
            current_path = os.environ.get("PATH", "")
            parts = current_path.split(os.pathsep) if current_path else []
            if parent not in parts:
                os.environ["PATH"] = (
                    f"{parent}{os.pathsep}{current_path}" if current_path else parent
                )
            return str(candidate)

    found = shutil.which("tesseract")
    if found:
        return found

    return _find_tesseract_in_default_locations()


def _find_tesseract_in_default_locations() -> str | None:
    candidates: list[Path] = []
    if sys.platform == "win32":
        for root in (
            os.environ.get("ProgramFiles"),
            os.environ.get("ProgramFiles(x86)"),
            os.environ.get("LOCALAPPDATA"),
        ):
            if root:
                candidates.append(Path(root) / "Tesseract-OCR" / "tesseract.exe")
    elif sys.platform == "darwin":
        candidates.extend(
            [
                Path("/opt/homebrew/bin/tesseract"),
                Path("/usr/local/bin/tesseract"),
                Path("/usr/bin/tesseract"),
            ]
        )
    else:
        candidates.extend(
            [Path("/usr/bin/tesseract"), Path("/usr/local/bin/tesseract")]
        )

    for candidate in candidates:
        if candidate.is_file():
            parent = str(candidate.parent)
            current_path = os.environ.get("PATH", "")
            parts = current_path.split(os.pathsep) if current_path else []
            if parent not in parts:
                os.environ["PATH"] = (
                    f"{parent}{os.pathsep}{current_path}" if current_path else parent
                )
            return str(candidate)
    return None


def tessdata_dirs(tesseract: str) -> list[Path]:
    """Places a downloaded language pack may live, most specific first."""
    dirs: list[Path] = []
    override = os.environ.get("LORE_TESSDATA")
    if override:
        dirs.append(Path(override).expanduser())

    # A checkout can carry its own tessdata without touching Program Files.
    dirs.append(Path(__file__).resolve().parent.parent / "tessdata")

    if sys.platform == "win32":
        local = os.environ.get("LOCALAPPDATA")
        if local:
            dirs.append(Path(local) / "Lore" / "tessdata")
    elif sys.platform == "darwin":
        dirs.append(
            Path.home() / "Library" / "Application Support" / "Lore" / "tessdata"
        )
    else:
        data = os.environ.get("XDG_DATA_HOME")
        dirs.append(
            (Path(data) if data else Path.home() / ".local" / "share")
            / "lore"
            / "tessdata"
        )

    dirs.append(Path(tesseract).resolve().parent / "tessdata")

    unique: list[Path] = []
    for directory in dirs:
        if directory not in unique:
            unique.append(directory)
    return unique


def _no_window_kwargs() -> dict[str, int]:
    """Suppress transient console windows when spawning helpers from Windows GUI apps."""
    if os.name == "nt":
        flag = getattr(subprocess, "CREATE_NO_WINDOW", 0)
        if flag:
            return {"creationflags": flag}
    return {}


def tessdata_languages(tesseract: str, tessdata: Path | None) -> set[str]:
    command = [tesseract]
    if tessdata is not None:
        command.extend(["--tessdata-dir", str(tessdata)])
    command.append("--list-langs")
    try:
        proc = subprocess.run(
            command,
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=30,
            check=False,
            **_no_window_kwargs(),
        )
    except Exception:
        return set()
    if proc.returncode != 0:
        return set()
    # Different Tesseract builds put the "List of available languages"
    # header on stdout or stderr; filter every line like the Rust parser
    # instead of assuming stdout line 0 is a header.
    output = (proc.stdout or "") + "\n" + (proc.stderr or "")
    return {
        line.strip()
        for line in output.splitlines()
        if re.fullmatch(r"[A-Za-z0-9_]+", line.strip())
    }


def pick_tessdata(tesseract: str, language: str) -> tuple[Path | None, set[str]]:
    """Choose a tessdata folder that contains every requested language.

    A German pack downloaded into Lore's data folder must not hide the
    English pack that ships with Tesseract, so a candidate is accepted only
    when the whole `deu+eng` request is present there.
    """
    wanted = {part for part in language.split("+") if part}
    for directory in tessdata_dirs(tesseract):
        if not directory.is_dir():
            continue
        # `tsv` is a config file, not a built-in output mode. A language folder
        # without configs/tsv makes Tesseract exit before writing any rows.
        if not (directory / "configs" / "tsv").is_file():
            continue
        available = tessdata_languages(tesseract, directory)
        if wanted and wanted.issubset(available):
            return directory, available

    fallback = Path(tesseract).resolve().parent / "tessdata"
    return None, tessdata_languages(tesseract, fallback if fallback.is_dir() else None)


def pick_ocr_language(requested: str, available: set[str]) -> str:
    parts = [part for part in requested.split("+") if part]
    if parts and all(part in available for part in parts):
        return requested
    if "eng" in available:
        return "eng"
    return next(iter(sorted(available)), "eng")


def recommended_ocr_dpi(page, requested: int) -> int:
    """Cap OCR upscaling at about twice the scan's native resolution.

    A 72 dpi full-page image rendered at 300 dpi is four times larger but
    contains no extra detail; Tesseract's accuracy is unchanged and the pass
    costs four times the pixels. Real 300 dpi scans still get the configured
    DPI.
    """
    requested = max(150, min(requested, 600))
    try:
        images = [
            (int(image[2]), int(image[3]))
            for image in page.get_images(full=True)
            if int(image[2]) > 0 and int(image[3]) > 0
        ]
    except Exception:
        return requested
    if not images:
        return requested

    width_px, height_px = max(images, key=lambda size: size[0] * size[1])
    width_in = page.rect.width / 72.0
    height_in = page.rect.height / 72.0
    if width_in <= 0 or height_in <= 0:
        return requested
    native_dpi = max(width_px / width_in, height_px / height_in)
    return max(150, min(requested, int(round(native_dpi * 2))))


def _largest_image_dpi(images, width_in: float, height_in: float) -> float | None:
    big = [(w, h) for _, w, h in images if w >= 600 and h >= 600]
    if not big:
        return None
    width_px, height_px = max(big, key=lambda size: size[0] * size[1])
    return max(width_px / width_in, height_px / height_in)


def _image_pixels(page) -> list[tuple[int, int, int]]:
    try:
        return [
            (int(image[0]), int(image[2]), int(image[3]))
            for image in page.get_images(full=True)
            if int(image[2]) > 0 and int(image[3]) > 0
        ]
    except Exception:
        return []


def _page_text_chars(page) -> int | None:
    try:
        return len(page.get_text("text").strip())
    except Exception:
        # Synthetic test/mock pages may not provide get_text. Preserve the
        # conservative native-resolution cap in that case.
        return None


def _image_coverage(
    page, page_area: float, images: list[tuple[int, int, int]]
) -> float | None:
    """Largest fraction of the page covered by one image, or None when unavailable."""
    try:
        rects_for = page.get_image_rects
    except AttributeError:
        return None
    if page_area <= 0:
        return None
    largest = 0.0
    for xref, width_px, height_px in images:
        if width_px < 600 or height_px < 600:
            continue
        try:
            rects = rects_for(xref)
        except Exception:
            rects = []
        for rect in rects:
            area = max(0.0, float(rect.width)) * max(0.0, float(rect.height))
            if area / page_area > largest:
                largest = area / page_area
    return largest


def recommended_render_dpi(page, requested: int, max_edge_px: int = 2000) -> int:
    """Cap rendered reader page-image DPI at native scan size and a max edge.

    Scanned PDFs sometimes store a 2025x2771 px JPEG inside a 2025x2771 pt page
    box (28x38 in). Rendering at 140 dpi produces a 3938x5389 px (13+ MB) PNG
    per page even though the source scan contains far fewer pixels.
    """
    requested = max(48, min(int(requested), 300))
    width_in = float(page.rect.width) / 72.0
    height_in = float(page.rect.height) / 72.0
    if width_in <= 0 or height_in <= 0:
        return requested

    max_dpi = float(requested)
    max_edge_in = max(width_in, height_in)
    min_edge_in = max(min(width_in, height_in), 1e-6)
    aspect_ratio = max_edge_in / min_edge_in
    # Foldout timelines/banners can be many times wider than tall. Keeping the
    # 2000px cap there produces unreadable ~50 dpi pages, while the file is
    # still modest because the short edge stays small. Allow a larger long edge
    # only for extreme panoramic pages.
    edge_cap_px = 6000 if max_edge_px == 2000 and aspect_ratio >= 3.0 else max_edge_px
    if edge_cap_px > 0 and max_edge_in > 0:
        max_dpi = min(max_dpi, edge_cap_px / max_edge_in)

    images = _image_pixels(page)
    if images:
        native_dpi = _largest_image_dpi(images, width_in, height_in)
        if native_dpi is not None and native_dpi > 0:
            # Only cap by native resolution when the image covers most of the
            # page (a scanned textbook page) or the page has negligible vector
            # text. A small inline photo on a crisp vector page must not lower
            # the whole page render DPI.
            text_chars = _page_text_chars(page)
            coverage = _image_coverage(
                page, float(page.rect.width) * float(page.rect.height), images
            )
            if text_chars is None or coverage is None:
                # Compatibility fallback for lightweight page doubles: keep
                # the historical conservative cap.
                if text_chars is None or text_chars < 50 or coverage is None:
                    max_dpi = min(max_dpi, native_dpi)
            elif text_chars < 50 or coverage >= 0.60:
                max_dpi = min(max_dpi, native_dpi)

    return max(36, int(round(max_dpi)))


def recommended_figure_dpi(page, rect, requested: int, max_edge_px: int = 1600) -> int:
    """Cap cropped figure DPI at the source scan's native resolution and max edge."""
    requested = max(48, min(int(requested), 600))
    crop_w_in = float(rect.width) / 72.0
    crop_h_in = float(rect.height) / 72.0
    max_crop_in = max(crop_w_in, crop_h_in)
    if max_crop_in <= 0:
        return requested

    max_dpi = float(requested)
    if max_edge_px > 0:
        max_dpi = min(max_dpi, max_edge_px / max_crop_in)

    width_in = float(page.rect.width) / 72.0
    height_in = float(page.rect.height) / 72.0
    images = _image_pixels(page)
    if width_in > 0 and height_in > 0 and images:
        big = [image for image in images if image[1] >= 600 and image[2] >= 600]
        crop_area = max(1.0, float(rect.width) * float(rect.height))
        capped = False
        try:
            rects_for = page.get_image_rects
            get_rects = True
        except AttributeError:
            rects_for = None
            get_rects = False
        if get_rects:
            for xref, width_px, height_px in big:
                try:
                    image_rects = rects_for(xref)
                except Exception:
                    image_rects = []
                for image_rect in image_rects:
                    overlap = fitz_rect_intersection(rect, image_rect)
                    if overlap <= 0:
                        continue
                    # Cap only when this image dominates the crop. This keeps
                    # vector diagrams sharp without upscaling an embedded scan.
                    if overlap / crop_area >= 0.50:
                        displayed_w_in = max(1e-6, float(image_rect.width) / 72.0)
                        displayed_h_in = max(1e-6, float(image_rect.height) / 72.0)
                        native_dpi = max(
                            width_px / displayed_w_in, height_px / displayed_h_in
                        )
                        if native_dpi > 0:
                            max_dpi = min(max_dpi, native_dpi)
                        capped = True
                        break
                if capped:
                    break
        elif len(images) == 1 and big:
            # Compatibility fallback when geometry helpers are unavailable.
            native_dpi = max(images[0][1] / width_in, images[0][2] / height_in)
            if native_dpi > 0:
                max_dpi = min(max_dpi, native_dpi)

    return max(36, int(round(max_dpi)))


def fitz_rect_intersection(a, b) -> float:
    """Area of the intersection of two rect-like objects (PDF points)."""
    try:
        ax0, ay0, ax1, ay1 = (
            float(a.x0),
            float(a.y0),
            float(a.x1),
            float(a.y1),
        )
        bx0, by0, bx1, by1 = (
            float(b.x0),
            float(b.y0),
            float(b.x1),
            float(b.y1),
        )
    except Exception:
        return 0.0
    width = max(0.0, min(ax1, bx1) - max(ax0, bx0))
    height = max(0.0, min(ay1, by1) - max(ay0, by0))
    return width * height


_SPELLED_NUM_WORD = (
    r"(?:zero|one|two|three|four|five|six|seven|eight|nine|ten|eleven|twelve|"
    r"thirteen|fourteen|fifteen|sixteen|seventeen|eighteen|nineteen|"
    r"twenty|thirty|forty|fifty|sixty|seventy|eighty|ninety|hundred|and|"
    r"eins|ein|zwei|drei|vier|fünf|sechs|sieben|acht|neun|zehn|elf|zwölf|"
    r"zwanzig|dreißig|vierzig|fünfzig|sechzig|siebzig|achtzig|neunzig|hundert|und)"
)
_SPELLED_FOOTER_RE = re.compile(
    rf"^(?:\d{{1,3}}\s+)?{_SPELLED_NUM_WORD}(?:[\s-]*{_SPELLED_NUM_WORD}){{0,8}}(?:\s+\d{{1,3}})?$",
    re.IGNORECASE,
)


def is_spelled_page_number_footer(text: str) -> bool:
    """Return True for footers like '122 one hundred and twenty-two'."""
    compact = " ".join(str(text or "").split()).strip()
    if not compact or len(compact) > 64:
        return False
    lower = compact.lower()
    if not any(
        word in lower for word in ("hundred", "ty", "teen", "hundert", "zig")
    ) and not re.search(r"\d", compact):
        return False
    return _SPELLED_FOOTER_RE.fullmatch(compact) is not None


def is_ocr_garbage_block(block: dict) -> bool:
    """Conservatively detect photo/border OCR hallucinations on OCR pages.

    Never drops headings, IPA pronunciation blocks, digits/formulas, or normal
    prose. Targets pure-symbol blobs ('|', '> >', '|}'), low-confidence single
    stray characters, and repetitive 1-2 character photo-texture soup.
    """
    if block.get("heading") or block.get("type") in ("heading", "table"):
        return False
    text = " ".join(str(block.get("text") or "").split()).strip()
    if not text:
        return True
    # Preserve pronunciation entries like "dolphin ['dɔlfɪn] Delfin".
    if re.search(r"\[[^\]]{2,40}\]", text):
        return False

    alnum_chars = sum(1 for ch in text if ch.isalnum())
    if alnum_chars == 0:
        return True

    conf = block.get("confidence")
    conf_val = float(conf) if isinstance(conf, (int, float)) else None

    # Lone non-digit symbol/letter noise from image textures.
    if len(text) == 1 and not text.isdigit():
        if conf_val is None or conf_val < 0.70:
            return True

    tokens = text.split()
    # Very low confidence OCR fragments / photo-texture hallucinations.
    if conf_val is not None and conf_val < 0.40:
        if conf_val < 0.30:
            return True
        alpha_ratio = sum(1 for ch in text if ch.isalpha()) / max(1, len(text))
        short_ratio = sum(1 for tok in tokens if len(tok) <= 2) / max(1, len(tokens))
        if len(tokens) <= 6 or alpha_ratio < 0.65 or short_ratio >= 0.35:
            return True

    # Symbol soup: >= 4 tokens and at least half carry no letters or digits
    # (e.g. "D > > > D P > F > D >", "> ik =) F > > > P"). Equations and
    # fill-in-the-blank worksheet lines contain operator/blank tokens, but
    # inequality/pipe noise (`<`, `>`, `|`) must remain symbol evidence.
    if len(tokens) >= 4:
        sym_tokens = sum(
            1
            for tok in tokens
            if not any(ch.isalnum() for ch in tok)
            and not re.fullmatch(r"[=+\-×÷()]+", tok)
            and not re.fullmatch(r"_+", tok)
        )
        if sym_tokens / len(tokens) >= 0.50:
            return True

    # Repetitive 1-2 char photo-texture soup
    # (e.g. "N An An A A A Ar rt A a A nn...", "Ree ge ae ae a ee ae...").
    if len(tokens) >= 6:
        short_tokens = sum(1 for tok in tokens if len(tok) <= 2)
        if short_tokens / len(tokens) >= 0.65 and not any(
            ch.isdigit() or ch in "=+-×÷/" for ch in text
        ):
            return True

    # Long repeating single-letter/O-noise like "OOOOOOODC O05 pe oO py".
    if (
        len(text) >= 10
        and len(tokens) >= 3
        and re.search(r"([A-Za-z0-9])\1{4,}", text)
        and (conf_val is None or conf_val < 0.75)
    ):
        return True

    return False


def pymupdf_version(module) -> str:
    version = getattr(module, "__version__", None)
    if version:
        return str(version)
    doc = getattr(module, "__doc__", "") or ""
    return doc.strip().splitlines()[0] if doc.strip() else "unknown"


def normalize(text: str) -> str:
    return re.sub(r"\s+", " ", text).strip().lower()


def _split_markdown_row(line: str) -> list[str]:
    """Split a Markdown table row on unescaped pipes, preserving ``\\|``."""
    placeholder = "\x00"
    protected = line.strip().strip("|").replace("\\|", placeholder)
    return [cell.replace(placeholder, "\\|") for cell in protected.split("|")]


def compact_table(text: str) -> str:
    """Rewrite a padded Markdown table so cells have single spaces.

    Docling pads columns to the widest cell, which can make a header line
    thousands of characters of spaces. That padding wastes tokens and makes row
    chunks impossible to size.
    """
    rows: list[str] = []
    for line in text.splitlines():
        stripped = line.strip()
        if not stripped.startswith("|"):
            continue
        cells = [
            join_soft_hyphenation(re.sub(r"\s+", " ", cell.strip()))
            for cell in _split_markdown_row(stripped)
        ]
        if cells and all(re.fullmatch(r":?-{3,}:?", cell) for cell in cells):
            cells = ["---"] * len(cells)
        else:
            cells = collapse_repeated_table_cells(cells)
        rows.append("| " + " | ".join(cells) + " |")
    return "\n".join(rows) if rows else text


TABLE_CHUNK_CHARS = 1800

# A table row whose cell is a grammar-file section label ("3.1 Active and
# passive", "3.2The passive: use"). Docling swallows these into table cells, so
# they have to be recovered as headings or the whole section is lost.
TABLE_SECTION = re.compile(r"^\d{1,2}\.\d{1,2}\s*[A-Z].{0,60}$")
# Inside table rows require a space after the number: this avoids treating
# clock times in TV listings ("6.10Raumschiff Enterprise") as section labels.
TABLE_SECTION_BODY = re.compile(r"^\d{1,2}\.\d{1,2}\s+[A-Z].{0,60}$")


def section_label(cell: str) -> str:
    """Normalise a table section label: `3.2The passive` -> `3.2 The passive`."""
    return re.sub(r"^(\d{1,2}\.\d{1,2})\s*", r"\1 ", cell.strip()).strip()


def _looks_garbled_text(blocks: list[dict]) -> bool:
    """Detect broken PDF text layers (replacement/control garbage or non-alnum noise)."""
    joined = "".join(block.get("text", "") for block in blocks)
    non_space = [ch for ch in joined if not ch.isspace()]
    if len(non_space) < 40:
        return False
    broken = sum(
        1
        for ch in non_space
        if ch == "\ufffd" or (ord(ch) < 32) or (0x7F <= ord(ch) <= 0x9F)
    )
    if broken / len(non_space) > 0.15:
        return True
    if len(non_space) >= 80:
        alnum = sum(1 for ch in non_space if ch.isalnum())
        if alnum / len(non_space) < 0.30:
            return True
    return False


def _page_has_oversized_picture(
    page_no: int, page_area: float, pictures: list[dict] | None
) -> bool:
    """True when a single detected picture spans most of the page (e.g. tilted text cards)."""
    if page_area <= 0 or not pictures:
        return False
    for item in pictures:
        if not isinstance(item, dict) or int(item.get("page") or 0) != page_no:
            continue
        bbox = item.get("bbox") or []
        if len(bbox) != 4:
            continue
        try:
            x0, y0, x1, y1 = (float(value) for value in bbox)
        except (TypeError, ValueError):
            continue
        area = max(0.0, x1 - x0) * max(0.0, y1 - y0)
        if area / page_area >= 0.60:
            return True
    return False


def needs_tesseract_fallback(
    blocks: list[dict],
    threshold: int = 40,
    native_chars: int = 0,
    used_full_page_ocr: bool = False,
    has_oversized_picture: bool = False,
) -> bool:
    """True when an extractor missed text, returned garbled encoding, or collapsed a page.

    Sparse pages whose extracted text matches a genuinely sparse PDF text layer
    (e.g. chapter openers with 29/32 characters) are NOT retried blindly. On
    the other hand, extreme shortfalls (<20% of a substantial native text layer)
    or pages collapsed into one oversized picture still trigger fallback even
    when full-page OCR already ran. Tables are excluded because replacing
    Docling's structured cells with OCR text would lose their structure.
    """
    chars = sum(len(block.get("text", "")) for block in blocks)
    if _looks_garbled_text(blocks):
        return True
    has_tables = any(
        block.get("table") or block.get("type") == "table" for block in blocks
    )
    if has_tables:
        # Keep structured cells, but do not suppress OCR repair for a page
        # where Docling only captured a tiny table and missed most of the text.
        # The caller merges accepted OCR non-table blocks with these tables.
        if native_chars < 100:
            return False
        return chars < native_chars * 0.75
    if chars < threshold:
        # Respect genuinely sparse pages (photo chapter openers, covers) when
        # Docling already captured most of the PDF text layer.
        if (
            chars > 0
            and 10 <= native_chars < 100
            and chars >= native_chars * 0.65
            and not has_oversized_picture
        ):
            return False
        return True
    if has_oversized_picture and chars < 250 and native_chars >= 250:
        return True
    if used_full_page_ocr:
        # Avoid false-positive overwrites against a slightly different pre-baked
        # OCR layer, while still catching catastrophic layout drops (e.g. 1-19%).
        if native_chars >= 200 and chars < native_chars * 0.20:
            return True
        return False
    if native_chars < 100:
        return False
    return chars < native_chars * 0.75


def _bbox_overlap_ratio(block: dict, table: dict) -> float:
    try:
        b = [float(v) for v in (block.get("bbox") or [])]
        t = [float(v) for v in (table.get("bbox") or [])]
        if len(b) != 4 or len(t) != 4:
            return 0.0
        area = max(0.0, b[2] - b[0]) * max(0.0, b[3] - b[1])
        if area <= 0:
            return 0.0
        iw = max(0.0, min(b[2], t[2]) - max(b[0], t[0]))
        ih = max(0.0, min(b[3], t[3]) - max(b[1], t[1]))
        return (iw * ih) / area
    except (TypeError, ValueError):
        return 0.0


def _merge_ocr_with_table_blocks(
    tables: list[dict], ocr_blocks: list[dict]
) -> list[dict]:
    """Keep structured Docling tables and add OCR only for other regions."""
    extras = [
        block
        for block in ocr_blocks
        if not any(_bbox_overlap_ratio(block, table) >= 0.5 for table in tables)
    ]
    merged = list(tables) + extras

    def reading_key(block: dict):
        try:
            bbox = [float(v) for v in (block.get("bbox") or [])]
        except (TypeError, ValueError):
            bbox = []
        if len(bbox) != 4:
            return (1, 0.0, 0.0)
        return (0, bbox[1], bbox[0])

    # Preserve table row order while interleaving OCR paragraphs around it.
    return sorted(merged, key=reading_key)


def _should_accept_tesseract_fallback(
    docling_chars: int,
    ocr_blocks: list[dict] | None,
    ocr_confidence: float | None,
    native_chars: int = 0,
    has_oversized_picture: bool = False,
) -> bool:
    """Gate Tesseract replacement so photo noise cannot clobber clean short text."""
    if not ocr_blocks:
        return False
    ocr_chars = sum(len(block.get("text", "")) for block in ocr_blocks)
    if ocr_chars <= 0:
        return False
    # Never replace existing text with low-confidence noise (which would also
    # trigger search exclusion below 50%).
    if docling_chars > 0 and ocr_confidence is not None and ocr_confidence < 55.0:
        return False
    if docling_chars == 0 and ocr_confidence is not None and ocr_confidence < 45.0:
        return False
    if docling_chars < 40:
        if 10 <= native_chars < 100 and docling_chars >= native_chars * 0.65:
            # Keep Docling on sparse pages unless Tesseract is both confident
            # and substantially more complete.
            return (
                ocr_confidence is None or ocr_confidence >= 75.0
            ) and ocr_chars > max(docling_chars + 15, int(native_chars * 1.1))
        return True
    if has_oversized_picture and docling_chars < 250 and ocr_chars >= docling_chars * 2:
        return ocr_confidence is None or ocr_confidence >= 60.0
    return ocr_chars > docling_chars and (
        ocr_confidence is None or ocr_confidence >= 60.0
    )


def table_blocks(text: str, limit: int = TABLE_CHUNK_CHARS) -> list[dict]:
    """Split a Markdown table into row groups, one per N.N section label.

    Returns `[{"heading": str | None, "text": markdown}]`. The heading is only
    set on the first chunk of a group so a section starts exactly once.

    A reconstructed grammar table can be several thousand characters, which
    would become one oversized retrieval unit. Docling also swallows section
    labels ("3.2 The passive: use") into table cells, so those rows are
    recovered here as headings — otherwise the section is lost.
    """
    lines = [line.strip() for line in compact_table(text).splitlines() if line.strip()]
    if len(lines) < 3 or not all(line.startswith("|") for line in lines):
        return [{"heading": None, "text": text}]

    header = [lines[0]]
    body = lines[1:]
    if re.fullmatch(r"\|[\s:|-]+\|?", body[0]):
        header.append(body[0])
        body = body[1:]
    prefix = "\n".join(header)

    # The first line is often the section label itself ("3.1 Active and passive").
    header_cells = [cell.strip() for cell in _split_markdown_row(header[0])]
    heading: str | None = next(
        (section_label(cell) for cell in header_cells if TABLE_SECTION.match(cell)),
        None,
    )
    body_sections: list[str | None] = []
    for row in body:
        cells = [cell.strip() for cell in _split_markdown_row(row)]
        body_sections.append(
            next((cell for cell in cells if TABLE_SECTION_BODY.match(cell)), None)
        )
    # Section labels only make sense when they partition rows into groups.
    # If every body row is a label (or a body row has no sibling rows that
    # justify a group), keep the original table instead of manufacturing one
    # heading per row.
    section_count = sum(1 for section in body_sections if section)
    valid_groups = 0 < section_count < len(body)
    groups: list[tuple[str | None, list[str]]] = []
    rows: list[str] = []
    if valid_groups:
        for row, section in zip(body, body_sections):
            if section:
                if rows:
                    groups.append((heading, rows))
                    rows = []
                heading = section_label(section)
            rows.append(row)
        if rows:
            groups.append((heading, rows))
    elif body:
        groups.append((heading, list(body)))

    out: list[dict] = []
    for group_heading, group_rows in groups:
        current: list[str] = []
        size = len(prefix)
        for row in group_rows:
            if current and size + len(row) + 1 > limit:
                out.append(
                    {
                        "heading": group_heading,
                        "text": prefix + "\n" + "\n".join(current),
                    }
                )
                group_heading = None
                current = []
                size = len(prefix)
            current.append(row)
            size += len(row) + 1
        if current:
            out.append(
                {"heading": group_heading, "text": prefix + "\n" + "\n".join(current)}
            )
    return out or [{"heading": None, "text": text}]


def split_table_text(text: str, limit: int = TABLE_CHUNK_CHARS) -> list[str]:
    """Split a Markdown table into header-repeating row groups."""
    return [part["text"] for part in table_blocks(text, limit)]


def table_looks_like_misread_prose(markdown: str) -> bool:
    """Detect layout boxes that Docling's table model turned into prose tables.

    A genuine data table has labels/numbers and usually a header. When the
    header is empty and cells are long paragraphs, or whole columns are
    duplicated side by side, the model has misread running text as a grid;
    keeping those pipes duplicates content and destroys reading order.
    """
    rows: list[list[str]] = []
    for line in markdown.splitlines():
        line = line.strip()
        if not line.startswith("|"):
            continue
        cells = [cell.strip() for cell in _split_markdown_row(line)]
        if (
            cells
            and all(cell and set(cell) <= set("-: ") for cell in cells)
            and any("-" in cell for cell in cells)
        ):
            continue
        rows.append(cells)
    if len(rows) < 2:
        return False
    width = max(len(row) for row in rows)
    rows = [row + [""] * (width - len(row)) for row in rows]
    header, data = rows[0], rows[1:]
    long_cell = any(len(cell) > 80 for row in rows for cell in row)
    if not long_cell:
        return False
    empty_header = all(not cell for cell in header)
    duplicate_columns = any(
        any(column) and column == other
        for index, column in enumerate(
            [[row[col] for row in data] for col in range(width)]
        )
        for other in [[row[col] for row in data] for col in range(index + 1, width)]
    )
    return empty_header or duplicate_columns


@dataclass
class ExtractRun:
    """Everything the output writer needs, whichever extractor filled it."""

    args: argparse.Namespace
    pdf: Path
    out: Path
    doc: object
    started: float
    version: str = "unknown"
    extractor: str = "pymupdf"
    tool: str = "pymupdf"
    ocr_tool: str = "pymupdf ocr"
    text_tool: str = "pymupdf"
    first_page: int = 1
    last_page: int = 1
    outline: list[dict] = field(default_factory=list)
    pages: list[dict] = field(default_factory=list)
    sizes: list[float] = field(default_factory=list)
    rendered: int = 0
    ocr_pages: int = 0
    ocr_backend: str | None = None
    ocr_engine: str = "auto"
    ocr_device: str = "auto"
    ocr_runtime: str | None = None
    ocr_language: str = "deu+eng"
    ocr_language_requested: str | None = None
    ocr_language_available: bool = True
    ocr_tessdata: Path | None = None
    source_format: str = "pdf"
    location_kind: str = "page"
    figures_override: list[dict] | None = None


def pick_extractor(requested: str) -> str:
    """Resolve `auto`: Docling when it is installed, otherwise PyMuPDF."""
    if requested != "auto":
        return requested
    return "docling" if docling_backend.available() else "pymupdf"


def page_range(args, doc) -> tuple[int, int] | None:
    source_pages = doc.page_count
    if source_pages > args.max_pages:
        emit(
            event="error",
            message=(
                f"PDF has {source_pages} pages; the configured limit is {args.max_pages}. "
                "Raise --max-pages if this is intentional."
            ),
        )
        return None
    first_page = max(1, args.first_page or 1)
    last_page = min(source_pages, args.last_page or source_pages)
    if last_page < first_page:
        emit(event="error", message="the page range is empty")
        return None
    return first_page, last_page


# --------------------------------------------------------------------- probe


def cmd_probe(_args: argparse.Namespace) -> int:
    module = load_pymupdf()
    tesseract = find_tesseract()
    languages: set[str] = set()
    tessdata: Path | None = None
    if tesseract:
        tessdata, languages = pick_tessdata(tesseract, "deu+eng")
    emit(
        event="probe",
        ok=module is not None,
        python=f"{sys.version_info.major}.{sys.version_info.minor}.{sys.version_info.micro}",
        executable=sys.executable,
        pymupdf=None if module is None else pymupdf_version(module),
        ocr=tesseract is not None,
        ocr_languages=sorted(languages),
        ocr_tessdata=str(tessdata) if tessdata else None,
        docling=docling_backend.available(),
        docling_version=docling_backend.version(),
        docling_python=docling_backend.interpreter()
        if docling_backend.available()
        else None,
        extractor=pick_extractor("auto"),
    )
    return 0


# ------------------------------------------------------------------- text


def page_blocks(page, textpage=None) -> tuple[list[dict], list[float]]:
    """Text blocks with size and bold hints. Returns (blocks, span_sizes)."""
    data = (
        page.get_text("dict", textpage=textpage)
        if textpage is not None
        else page.get_text("dict")
    )
    blocks: list[dict] = []
    sizes: list[float] = []

    for raw in data.get("blocks", []):
        if raw.get("type") != 0:
            continue

        line_texts: list[str] = []
        max_size = 0.0
        bold = False

        for line in raw.get("lines", []):
            line_parts: list[str] = []
            for span in line.get("spans", []):
                text = span.get("text", "")
                size = float(span.get("size", 0.0))
                sizes.append(size)
                max_size = max(max_size, size)
                if int(span.get("flags", 0)) & 16:
                    bold = True
                if text:
                    line_parts.append(text)
            line_text = "".join(line_parts).strip()
            if line_text:
                line_texts.append(line_text)

        text = "\n".join(line_texts).strip()
        if not text:
            continue

        blocks.append(
            {
                "text": text,
                "bbox": [round(float(v), 1) for v in raw.get("bbox", (0, 0, 0, 0))],
                "size": round(max_size, 1),
                "bold": bold,
            }
        )

    return _merge_line_blocks(_dedupe_overlapping_blocks(blocks)), sizes


_LINE_ITEM_RE = re.compile(r"^\s*(?:\d{1,2}\s*[\n.)]\s*|[A-Za-z]\)\s+|[•·▪–-]\s+)")
_SENTENCE_END_RE = re.compile(r"[.!?][\"“”'»)]?\s*$")
_SENTENCE_START_RE = re.compile(r"[A-ZÄÖÜ]|[\"„“'»]")
_MAX_MERGED_BLOCK_CHARS = 1600


def _box_x_overlap(a: list[float], b: list[float]) -> float:
    """Horizontal overlap of two boxes relative to the narrower one."""
    left = max(float(a[0]), float(b[0]))
    right = min(float(a[2]), float(b[2]))
    if right <= left:
        return 0.0
    narrower = min(float(a[2]) - float(a[0]), float(b[2]) - float(b[0]))
    return (right - left) / max(1.0, narrower)


def _same_paragraph(cur: dict, nxt: dict) -> bool:
    a, b = cur.get("bbox") or [0, 0, 0, 0], nxt.get("bbox") or [0, 0, 0, 0]
    if float(b[1]) < float(a[1]) - 1.0:
        return False
    if _box_x_overlap(a, b) < 0.55:
        return False
    ha = max(1.0, float(a[3]) - float(a[1]))
    hb = max(1.0, float(b[3]) - float(b[1]))
    gap = float(b[1]) - float(a[3])
    if gap > max(3.5, 0.45 * min(ha, hb)):
        return False
    if gap < -max(2.5, 0.30 * min(ha, hb)):
        return False
    if bool(cur.get("bold")) != bool(nxt.get("bold")):
        return False
    sa = float(cur.get("size") or 0.0)
    sb = float(nxt.get("size") or 0.0)
    if abs(sa - sb) > max(0.9, 0.16 * max(sa, sb)):
        return False
    next_text = str(nxt.get("text") or "").lstrip()
    if _LINE_ITEM_RE.match(next_text):
        return False
    cur_text = str(cur.get("text") or "").rstrip()
    if _SENTENCE_END_RE.search(cur_text) and _SENTENCE_START_RE.match(next_text):
        return False
    if len(cur_text) + len(next_text) + 1 > _MAX_MERGED_BLOCK_CHARS:
        return False
    return True


def _merge_line_blocks(blocks: list[dict]) -> list[dict]:
    """Join spatially consecutive line fragments into paragraph blocks.

    PDF text layers often store every visual line as its own PyMuPDF block.
    Keeping them separate fragments headings, headlines and chunks, so join
    lines in the same column when spacing, font size, weight and reading order
    agree. Paragraph starts (numbered items, sentence boundaries) and column
    changes stay separate; text keeps newlines so dehyphenation still applies.
    """
    merged: list[dict] = []
    for block in blocks:
        if merged and _same_paragraph(merged[-1], block):
            cur = merged[-1]
            cur_text = str(cur.get("text") or "")
            next_text = str(block.get("text") or "").lstrip()
            ca, cb = len(cur_text), len(next_text)
            size_a = float(cur.get("size") or 0.0)
            size_b = float(block.get("size") or 0.0)
            a, b = cur.get("bbox") or [0, 0, 0, 0], block.get("bbox") or [0, 0, 0, 0]
            cur["text"] = cur_text.rstrip() + "\n" + next_text
            cur["bbox"] = [
                round(min(float(a[0]), float(b[0])), 1),
                round(min(float(a[1]), float(b[1])), 1),
                round(max(float(a[2]), float(b[2])), 1),
                round(max(float(a[3]), float(b[3])), 1),
            ]
            cur["size"] = round(
                (size_a * max(1, ca) + size_b * max(1, cb)) / max(1, ca + cb), 1
            )
            continue
        merged.append(dict(block))
    return merged


def _box_overlap_ratio(a: list[float], b: list[float]) -> float:
    """Intersection over the smaller block, so slightly shifted duplicates match."""
    x0 = max(float(a[0]), float(b[0]))
    y0 = max(float(a[1]), float(b[1]))
    x1 = min(float(a[2]), float(b[2]))
    y1 = min(float(a[3]), float(b[3]))
    if x1 <= x0 or y1 <= y0:
        return 0.0
    intersection = (x1 - x0) * (y1 - y0)
    area_a = max(1.0, (float(a[2]) - float(a[0])) * (float(a[3]) - float(a[1])))
    area_b = max(1.0, (float(b[2]) - float(b[0])) * (float(b[3]) - float(b[1])))
    return intersection / min(area_a, area_b)


def _dedupe_overlapping_blocks(blocks: list[dict]) -> list[dict]:
    """Drop overlapping duplicate text layers before line/paragraph assembly.

    Some scanned PDFs carry two OCR text layers drawn at the same coordinates,
    often with slightly different line breaks or truncation. PyMuPDF returns
    both, so without this guard the duplicated lines end up inside paragraphs
    and chunks. Only blocks with strongly overlapping boxes and matching
    (equal, prefix or contained) text are merged; repeated table cells or
    headings at different positions are kept.
    """
    keys = [
        " ".join(str(block.get("text") or "").split()).casefold() for block in blocks
    ]
    kept: list[dict] = []
    kept_keys: list[str] = []
    for block, key in zip(blocks, keys):
        if not key:
            kept.append(block)
            kept_keys.append(key)
            continue
        duplicate = False
        for index, (existing, existing_key) in enumerate(zip(kept, kept_keys)):
            if not existing_key:
                continue
            ratio = _box_overlap_ratio(block["bbox"], existing["bbox"])
            if ratio < 0.6:
                continue
            if key == existing_key:
                duplicate = True
                break
            if ratio < 0.75 or len(key) < 12 or len(existing_key) < 12:
                continue
            if existing_key.startswith(key) or key in existing_key:
                duplicate = True
                break
            if key.startswith(existing_key) or existing_key in key:
                # The new block is longer than an overlapping existing block.
                # If it also contains text of another overlapping kept block it
                # is a merged artifact spanning several lines from the duplicate
                # layer, so drop it instead of replacing the cleaner blocks.
                also_covers_other = any(
                    other != index
                    and other_key
                    and _box_overlap_ratio(block["bbox"], kept[other]["bbox"]) >= 0.75
                    and (other_key in key or key in other_key)
                    for other, other_key in enumerate(kept_keys)
                )
                if not also_covers_other and len(key) > len(existing_key):
                    kept[index] = block
                    kept_keys[index] = key
                duplicate = True
                break
        if not duplicate:
            kept.append(block)
            kept_keys.append(key)
    return kept


def repeated_margins(pages: list[dict], page_count: int) -> set[str]:
    """Headers and footers: first/last block text repeated across many pages.

    Only the first and last block are candidates, so a repeated exercise label
    in the body is never removed. The threshold is deliberately conservative:
    a short worksheet must not lose its only "Aufgabe" heading.
    """
    counts: dict[str, int] = {}

    for page in pages:
        blocks = page["blocks"]
        if not blocks:
            continue
        for candidate in (blocks[0]["text"], blocks[-1]["text"]):
            key = normalize(candidate)
            if 2 <= len(key) <= 120:
                counts[key] = counts.get(key, 0) + 1

    threshold = max(5, int(page_count * 0.4))
    return {text for text, count in counts.items() if count >= threshold}


def classify_blocks(blocks: list[dict], body_size: float) -> list[tuple[bool, int]]:
    """Classify a page, then demote bold labels that have no body under them.

    A bold short line is often an exercise label ("Aufgabe 3") or a term. It is
    only a level-3 section when the page continues with real body text before
    the next heading. Otherwise the chunker would create hundreds of one-line
    sections.
    """
    result = [classify_block(block, body_size) for block in blocks]

    for index, (heading, level) in enumerate(result):
        if not heading or level != 3:
            continue

        body_chars = 0
        for next_index in range(index + 1, min(index + 6, len(blocks))):
            next_heading, _ = result[next_index]
            if next_heading:
                break
            body_chars += len(blocks[next_index]["text"].strip())
            if body_chars >= 120:
                break

        if body_chars < 120:
            result[index] = (False, 0)

    return result


def classify_block(block: dict, body_size: float) -> tuple[bool, int]:
    """Return (is_heading, level)."""
    text = block["text"]
    size = block["size"]

    if len(text) > 160:
        return False, 0
    if len(text) > 60 and text.endswith((".", ",", ";", ":")):
        return False, 0

    if size >= body_size * 1.55:
        return True, 1
    if size >= body_size * 1.22:
        return True, 2
    if block["bold"] and size >= body_size * 1.02 and len(text) < 90:
        return True, 3

    return False, 0


OCR_HEADINGS = {
    "practice",
    "looking at language",
    "language help",
    "access to words",
    "access to cultures",
    "speaking course",
    "background file",
    "your task",
    "study skills",
    "skills",
    "language",
    "grammar",
    "vocabulary",
    "text file",
    "wordbank",
}


def classify_ocr_blocks(blocks: list[dict]) -> list[tuple[bool, int]]:
    """Text-only headings for OCR pages where font sizes are meaningless."""
    result: list[tuple[bool, int]] = [(False, 0)] * len(blocks)

    # Contents pages list "Unit 4" and similar entries. Treating those as
    # chapter headings poisons the chapter of every following page, so a page
    # full of dotted leaders is a table of contents, not structure.
    page_text = "\n".join(block.get("text", "") for block in blocks)
    # A contents page lists bare "Unit 3" lines. A body page can also mention
    # "Unit 1: p. 14, exercise 2" twice as a cross-reference, so only a
    # standalone unit line counts towards the contents guard.
    unit_mentions = len(re.findall(r"(?im)^unit\s+[0-9a-z]\s*$", page_text))
    overview_markers = sum(
        marker in page_text.lower()
        for marker in ("skills file", "grammar file", "dictionary")
    )
    if (
        page_text.count("....") >= 4
        or page_text.count("…") >= 8
        or unit_mentions >= 2
        or overview_markers >= 3
    ):
        return result

    for index, block in enumerate(blocks):
        text = block.get("text", "").strip()
        if not text or len(text) > 70:
            continue
        lower = text.lower().rstrip(":").strip()
        words = lower.split()
        level = 0
        if (
            re.match(r"^unit\s+[0-9a-z]\b", lower)
            and len(words) <= 8
            and not re.search(r"[:;]|\bp\.\s*\d|exercise", lower)
        ):
            level = 1
        elif (
            lower.startswith(("grammar file", "skills file", "dictionary", "wordbank"))
            and len(words) <= 8
        ):
            level = 1
        elif re.match(r"^part\s+[a-c]\b", lower) and len(words) <= 5:
            level = 2
        elif re.match(r"^gf\s+\d", lower) and len(words) <= 12:
            level = 2
        elif (
            re.match(r"^\d{1,2}\.\d{1,2}\s*[A-ZÄÖÜ]", text)
            and 2 <= len(words) <= 10
            and not text.rstrip().endswith((".", "!", "?"))
        ):
            level = 2
        elif (
            re.match(r"^\d{1,2}\s+[A-ZÄÖÜ].{2,60}$", text)
            and 2 <= len(words) <= 8
            and not text.rstrip().endswith((".", "!", "?"))
        ):
            level = 2
        elif lower in OCR_HEADINGS:
            level = 2

        if level == 0:
            continue

        body_chars = 0
        for next_block in blocks[index + 1 : index + 6]:
            if next_block.get("heading"):
                break
            body_chars += len(next_block.get("text", "").strip())
            if body_chars >= 120:
                break
        if body_chars >= 120:
            result[index] = (True, level)

    return result


def _margin_page_candidate(text: str) -> str | None:
    """Extract a page number from a running header/footer line.

    Many textbooks print the page number inside the running header, e.g.
    "5 Informationen zur politischen Bildung Nr. 341/2019" or "4 2019 GY – EN"
    or "GY – EN 2019 5". Only 1-3 digit numbers count (4-digit years are not
    page numbers), and the number must be a separate token at either edge.
    """
    compact = " ".join(text.split())
    if not compact:
        return None
    if re.fullmatch(r"\d{1,4}", compact):
        return compact
    if re.fullmatch(r"[^\w]{0,3}\d{1,4}[^\w]{0,3}", compact):
        match = re.search(r"\d{1,4}", compact)
        return match.group(0) if match else None
    words = compact.split()
    # A running header/footer has context around the number; reject short
    # label+number lines like "Kapitel 3" or "Seite 10".
    if len(words) >= 3:
        leading = re.match(r"^(\d{1,3})\s+\S", compact)
        if leading:
            return leading.group(1)
    if len(words) >= 4:
        trailing = re.search(r"(?:^|\s)(\d{1,3})$", compact)
        if trailing and words[-2].lower() not in {
            "bis",
            "to",
            "von",
            "from",
            "und",
            "and",
            "oder",
            "or",
            "seite",
            "page",
            "kapitel",
            "chapter",
        }:
            return trailing.group(1)
    return None


def detect_printed_page(
    blocks: list[dict], page_height: float, page_number: int | None = None
) -> str | None:
    """Find a page number at the top or bottom of the page.

    Scanned books often have no PDF page labels, so the number printed on the
    page is the only reliable citation. Accept a short number-ish token in the
    margin as well as running headers/footers that embed the page number
    ("5 Informationen zur politischen Bildung …"). `page_number` (the physical
    PDF index) guards against mistaking a numbered section header like
    "1 Einleitung" for the page number.
    """
    candidates: list[str] = []
    for block in blocks:
        text = block.get("text", "").strip()
        bbox = block.get("bbox") or [0, 0, 0, 0]
        center_y = (float(bbox[1]) + float(bbox[3])) / 2
        height = float(bbox[3]) - float(bbox[1])
        if height > page_height * 0.05:
            continue
        if not (center_y < page_height * 0.10 or center_y > page_height * 0.90):
            continue
        # Roman numerals from OCR are mostly single letters from logos or
        # decorations. Keep numeric page numbers only; PDF page labels still
        # cover real roman numbering.
        candidate = _margin_page_candidate(text)
        if not candidate:
            continue
        if page_number is not None and candidate.isdigit():
            if abs(int(candidate) - page_number) > 60:
                continue
        candidates.append(candidate)
    return candidates[-1] if candidates else None


def tesseract_ocr_blocks(
    page,
    dpi: int,
    language: str,
    tesseract: str,
    psm: int = 3,
    tessdata: Path | None = None,
) -> tuple[list[dict] | None, float | None]:
    """OCR one page with Tesseract and return paragraph blocks plus confidence.

    One TSV pass gives geometry, text and word confidence together, so scans do
    not need a second OCR pass just to measure quality.

    Tesseract's own block and paragraph numbers are the page reading order.
    Sorting every line by its y coordinate mixes the left and right columns of
    a two-column grammar table into one stream, so keep the layout groups.
    """
    handle, name = tempfile.mkstemp(suffix=".png")
    os.close(handle)
    path = Path(name)
    try:
        pixmap = page.get_pixmap(dpi=dpi, alpha=False)
        pixmap.save(path)

        def run(lang: str):
            command = [
                tesseract,
                str(path),
                "stdout",
                "-l",
                lang,
                "--psm",
                str(psm),
            ]
            if tessdata is not None:
                command.extend(["--tessdata-dir", str(tessdata)])
            command.append("tsv")
            return subprocess.run(
                command,
                capture_output=True,
                text=True,
                encoding="utf-8",
                errors="replace",
                timeout=240,
                check=False,
                **_no_window_kwargs(),
            )

        proc = run(language)
        if proc.returncode != 0 and language != "eng":
            proc = run("eng")
        if proc.returncode != 0:
            return None, None

        return _ocr_blocks_from_rows(parse_tesseract_tsv(proc.stdout), dpi)
    except Exception as error:
        log(f"tesseract ocr failed: {error}")
        return None, None
    finally:
        path.unlink(missing_ok=True)


def parse_tesseract_tsv(text: str) -> list[dict]:
    """Parse TSV without CSV quote rules.

    Tesseract word text can start with a quotation mark. With the default CSV
    dialect that opens a quoted field and swallows the following TSV rows, so
    raw rows with tabs and confidence numbers appear inside a paragraph.
    """
    return list(
        csv.DictReader(
            io.StringIO(text.lstrip("\ufeff")),
            delimiter="\t",
            quoting=csv.QUOTE_NONE,
        )
    )


def _ocr_blocks_from_rows(
    rows: list[dict], dpi: int
) -> tuple[list[dict] | None, float | None]:
    """Turn Tesseract TSV rows into paragraphs, preserving page layout.

    The important part is `block_num`/`par_num`: they carry Tesseract's reading
    order. Sorting every line by its y coordinate puts the left and right
    columns of a two-column page into one interleaved stream.
    """
    scale = 72.0 / dpi
    # key -> words in the order Tesseract emitted them (left to right)
    lines: dict[
        tuple[int, int, int], list[tuple[float, float, str, float, float, float]]
    ] = {}
    confidence: list[float] = []

    for row in rows:
        if row.get("level") != "5":
            continue
        text = (row.get("text") or "").strip()
        if not text:
            continue
        try:
            conf = float(row.get("conf", "-1"))
            left = float(row.get("left", 0))
            top = float(row.get("top", 0))
            width = float(row.get("width", 0))
            height = float(row.get("height", 0))
            block = int(row.get("block_num", "0"))
            paragraph = int(row.get("par_num", "0"))
            line = int(row.get("line_num", "0"))
        except ValueError:
            continue
        if conf >= 0:
            confidence.append(conf)
        lines.setdefault((block, paragraph, line), []).append(
            (left, top, text, width, height, conf)
        )

    if not lines:
        # Tesseract succeeded but found no words: this is a photo, a blank page
        # or a page number too small to read. Do not fall back to PyMuPDF OCR;
        # on a full-page photo that only produces lines of random characters.
        return [], None

    # A line can still span both columns when the gutter is narrow. Split a
    # line at a gap much wider than a word space, then group the resulting
    # segments by column inside each Tesseract paragraph.
    gap_threshold = 120.0 * dpi / 150.0
    paragraphs: dict[
        tuple[int, int], list[tuple[int, list[float], str, float, list[float]]]
    ] = {}

    def add_segment(
        line: int, words: list[tuple[float, float, str, float, float, float]]
    ) -> None:
        if not words:
            return
        left = min(word[0] for word in words)
        top = min(word[1] for word in words)
        right = max(word[0] + word[3] for word in words)
        bottom = max(word[1] + word[4] for word in words)
        text = " ".join(word[2] for word in words)
        confs = [word[5] for word in words if word[5] >= 0]
        paragraphs.setdefault((block, paragraph), []).append(
            (line, [left, top, right, bottom], text, bottom - top, confs)
        )

    for (block, paragraph, line), words in lines.items():
        words.sort(key=lambda word: word[0])
        current: list[tuple[float, float, str, float, float, float]] = []
        for word in words:
            if current and word[0] - (current[-1][0] + current[-1][3]) > gap_threshold:
                add_segment(line, current)
                current = []
            current.append(word)
        add_segment(line, current)

    def split_point(
        segments: list[tuple[int, list[float], str, float, list[float]]],
    ) -> float | None:
        if len(segments) < 2:
            return None
        by_left = sorted(segments, key=lambda item: item[1][0])
        widest = 0.0
        split_at = 0.0
        for previous, following in zip(by_left, by_left[1:]):
            gap = following[1][0] - previous[1][2]
            if gap > widest:
                widest = gap
                split_at = (previous[1][2] + following[1][0]) / 2
        return split_at if widest > gap_threshold else None

    ordered = sorted(paragraphs.items())
    blocks: list[dict] = []
    index = 0
    while index < len(ordered):
        group = ordered[index][1]
        split_at = split_point(group)
        if split_at is None:
            group.sort(key=lambda item: (item[1][1], item[1][0]))
            blocks.append(_ocr_paragraph(group, scale))
            index += 1
            continue

        # Adjacent multi-column paragraphs form one table-like run. Keep all
        # left-column lines together, then the right column, instead of
        # alternating row by row. A single header line with a wide space
        # ("1   Para Practice") is not a table, so it stays whole.
        run: list[tuple[int, list[float], str, float, list[float]]] = []
        end = index
        while end < len(ordered) and split_point(ordered[end][1]) is not None:
            run.extend(ordered[end][1])
            end += 1
        has_multiline = any(
            len({item[0] for item in ordered[position][1]}) >= 2
            for position in range(index, end)
        )
        if not has_multiline:
            for position in range(index, end):
                paragraph = ordered[position][1]
                paragraph.sort(key=lambda item: (item[0], item[1][0], item[1][1]))
                blocks.append(_ocr_paragraph(paragraph, scale))
            index = end
            continue

        run_split = split_point(run)
        if run_split is None:
            run_split = split_at
        left = [item for item in run if item[1][0] < run_split]
        right = [item for item in run if item[1][0] >= run_split]
        if left and right:
            for column in (left, right):
                column.sort(key=lambda item: (item[1][1], item[1][0]))
                blocks.append(_ocr_paragraph(column, scale))
            index = end
        else:
            group.sort(key=lambda item: (item[1][1], item[1][0]))
            blocks.append(_ocr_paragraph(group, scale))
            index += 1

    return blocks, round(statistics.median(confidence), 1) if confidence else None


def _ocr_paragraph(
    lines: list[tuple[int, list[float], str, float, list[float]]], scale: float
) -> dict:
    bbox = [
        min(line[1][0] for line in lines),
        min(line[1][1] for line in lines),
        max(line[1][2] for line in lines),
        max(line[1][3] for line in lines),
    ]
    text = " ".join(line[2] for line in lines)
    # The German model writes the IPA short-i as dotless i (U+0131). Inside a
    # pronunciation bracket the correct symbol is small capital I (U+026A).
    text = re.sub(
        r"\[[^\]]*\]", lambda match: match.group(0).replace("\u0131", "\u026a"), text
    )
    # German dictionaries write "Verkäufer/in" and "Schüler/innen". FTS splits
    # on the slash, so a search for "Verkäuferin" would miss the page. Expand
    # the gender form; the page image remains the authority for the print form.
    text = re.sub(r"(?<=[A-Za-zÄÖÜäöüß])/innen\b", "innen", text)
    text = re.sub(r"(?<=[A-Za-zÄÖÜäöüß])/in\b", "in", text)
    confs = [c for line in lines for c in line[4]]
    block_conf = round(statistics.median(confs) / 100.0, 3) if confs else None
    result = {
        "text": text,
        "bbox": [round(value * scale, 1) for value in bbox],
        "size": round(statistics.median(line[3] for line in lines) * scale, 1),
        "bold": False,
    }
    if block_conf is not None:
        result["confidence"] = block_conf
    return result


# ------------------------------------------------------------------ extract


def cmd_extract(args: argparse.Namespace) -> int:
    pdf = Path(args.source).expanduser().resolve()
    out = Path(args.out).expanduser().resolve()

    # Keep a malformed command from asking Tesseract for a 20,000 dpi page.
    args.dpi = max(72, min(args.dpi, 600))
    args.ocr_dpi = max(150, min(args.ocr_dpi, 600))
    args.ocr_psm = max(1, min(args.ocr_psm, 13))
    args.figure_dpi = max(72, min(args.figure_dpi, 600))

    if not pdf.is_file():
        emit(event="error", message=f"Material not found: {pdf}")
        return 2

    if pdf.suffix.lower() not in {
        ".pdf",
        ".docx",
        ".pptx",
        ".png",
        ".jpg",
        ".jpeg",
        ".tif",
        ".tiff",
        ".bmp",
    }:
        emit(
            event="error",
            message="Unsupported material format; choose PDF, DOCX, PPTX, PNG, JPEG, TIFF or BMP",
        )
        return 2
    if pdf.suffix.lower() != ".pdf":
        try:
            if args.extractor == "pymupdf":
                emit(
                    event="error",
                    message="Office and image imports require Docling, not the PDF-only PyMuPDF path",
                )
                return 3
            if not docling_backend.available():
                emit(
                    event="error",
                    message="Office/image imports require Docling. Run scripts/install-docling.ps1 on Windows or scripts/install-docling.sh on macOS/Linux, or set LORE_DOCLING_PYTHON to an installed environment.",
                )
                return 3
            heartbeat = start_heartbeat()
            try:
                return _extract_material(args, pdf, out, time.perf_counter())
            finally:
                stop_heartbeat(heartbeat)
        except Exception as exc:  # noqa: BLE001
            emit(event="error", message=f"{type(exc).__name__}: {exc}")
            return 5

    module = load_pymupdf()
    if module is None:
        emit(
            event="error",
            message=(
                "PyMuPDF is not installed for this interpreter. "
                "Run: python -m pip install pymupdf"
            ),
        )
        return 3

    started = time.perf_counter()
    try:
        doc = module.open(pdf)
    except Exception as exc:  # noqa: BLE001
        emit(event="error", message=f"cannot open PDF: {exc}")
        return 4
    if not doc.is_pdf:
        doc.close()
        emit(
            event="error",
            message="The file is not a PDF; use the correct source extension instead of renaming an image or Office file",
        )
        return 4

    extractor = pick_extractor(args.extractor)
    if extractor == "docling" and not docling_backend.available():
        emit(
            event="error",
            message=(
                "the Docling extractor is selected but Docling is not installed "
                "for this interpreter. Install it with 'pip install docling' "
                "(CUDA torch for speed) or set LORE_DOCLING_PYTHON to a "
                "Docling environment, or pass --extractor pymupdf."
            ),
        )
        doc.close()
        return 3

    heartbeat = start_heartbeat()
    try:
        if extractor == "docling":
            return _extract_docling(args, pdf, out, doc, started)
        return _extract(args, pdf, out, doc, started)
    except Exception as exc:  # noqa: BLE001
        emit(event="error", message=f"{type(exc).__name__}: {exc}")
        return 5
    finally:
        stop_heartbeat(heartbeat)
        oriented_pdf = getattr(args, "orientation_pdf", None)
        if oriented_pdf:
            try:
                Path(oriented_pdf).unlink(missing_ok=True)
            except OSError:
                pass
        doc.close()


def _apply_orientation_preflight(
    args,
    doc,
    first_page: int,
    last_page: int,
    tesseract: str | None,
    tessdata: Path | None,
    pdf: Path | None = None,
) -> int:
    """Rotate sideways scanned pages before extraction and report the count."""
    if not getattr(args, "ocr", True) or pdf is None:
        return 0
    rotations = orientation.detect_page_rotations(
        doc, first_page, last_page, tesseract, tessdata, log=log
    )
    skews = orientation.detect_page_skews(
        doc, first_page, last_page, skip_pages=set(rotations), log=log
    )
    if not rotations and not skews:
        return 0
    args.orientation_pdf = None
    handle, rotated_path = tempfile.mkstemp(prefix="lore-oriented-", suffix=".pdf")
    os.close(handle)
    target = Path(rotated_path)
    if skews:
        written = orientation.write_oriented_pdf(pdf, rotations, skews, target)
    else:
        written = orientation.write_rotated_pdf(pdf, rotations, target)
    if written:
        args.orientation_pdf = rotated_path
    else:
        try:
            os.unlink(rotated_path)
        except OSError:
            pass
        log("orientation preflight could not write a rotated PDF; keeping pages unchanged")
        return 0
    orientation.rotate_doc_pages(doc, rotations)
    if skews:
        orientation.apply_doc_deskews(doc, skews)
    args.orientation_rotations = orientation.format_rotations(rotations)
    for page_number, rotation in sorted(rotations.items()):
        emit(
            event="warn",
            page=page_number,
            code="page_orientation_rotated",
            message=f"rotated scanned page {page_number} by {rotation} degrees after orientation detection",
        )
    for page_number, angle in sorted(skews.items()):
        emit(
            event="warn",
            page=page_number,
            code="page_deskewed",
            message=f"deskewed scanned page {page_number} by {angle} degrees",
        )
    if rotations:
        log(
            "orientation preflight rotated scanned pages: "
            + ", ".join(
                f"{page}:{rotation}°" for page, rotation in sorted(rotations.items())
            )
        )
    if skews:
        log(
            "orientation preflight deskewed scanned pages: "
            + ", ".join(f"{page}:{angle}°" for page, angle in sorted(skews.items()))
        )
    return len(rotations) + len(skews)


def _extract(args, pdf: Path, out: Path, doc, started: float) -> int:
    bounded = page_range(args, doc)
    if bounded is None:
        return 7
    first_page, last_page = bounded
    pages_total = last_page - first_page + 1
    version = "unknown"
    try:
        import pymupdf as _pm

        version = pymupdf_version(_pm)
    except Exception:  # noqa: BLE001
        try:
            import fitz as _pm

            version = pymupdf_version(_pm)
        except Exception:  # noqa: BLE001
            pass

    out.mkdir(parents=True, exist_ok=True)
    page_dir = out / "pages"
    figure_dir = out / "figures"
    if args.page_images:
        page_dir.mkdir(parents=True, exist_ok=True)
    if args.figures:
        figure_dir.mkdir(parents=True, exist_ok=True)

    emit(event="start", pages=pages_total, backend="pymupdf", tool=f"pymupdf {version}")
    log(f"extracting pages {first_page}-{last_page} ({pages_total}) from {pdf.name}")

    # The outline is often the best structure a PDF has; keep it even when the
    # font-size heuristics guessed wrong.
    try:
        outline = [
            {"level": int(item[0]), "title": str(item[1]), "page": int(item[2])}
            for item in doc.get_toc(simple=True)
        ]
    except Exception:
        outline = []

    pages: list[dict] = []
    all_sizes: list[float] = []
    rendered = 0
    ocr_pages = 0
    tesseract = find_tesseract()
    ocr_available = tesseract is not None
    ocr_warned = False
    ocr_tessdata: Path | None = None
    requested_ocr_language = args.ocr_language
    ocr_language = args.ocr_language
    ocr_language_available = True

    if args.ocr and tesseract:
        ocr_tessdata, available = pick_tessdata(tesseract, args.ocr_language)
        ocr_language = pick_ocr_language(args.ocr_language, available)
        if ocr_language != args.ocr_language:
            ocr_language_available = False
            log(
                f"OCR language '{args.ocr_language}' is not installed "
                f"(available: {', '.join(sorted(available)) or 'none'}); "
                f"using '{ocr_language}'. Install the missing Tesseract language pack before the next extraction."
            )
            emit(
                event="warn",
                page=None,
                code="ocr_language_missing",
                message=(
                    f"OCR language '{args.ocr_language}' is not installed; "
                    f"using '{ocr_language}'. Characters from the requested language may be misrecognized."
                ),
            )

    if args.ocr and not ocr_available:
        ocr_warned = True
        emit(
            event="warn",
            page=None,
            code="ocr_unavailable",
            message="Tesseract is not installed; scanned pages keep their page images only",
        )

    if args.ocr:
        _apply_orientation_preflight(
            args, doc, first_page, last_page, tesseract, ocr_tessdata, pdf
        )

    render_pages: list[tuple[int, int]] = []
    # Resumable page-batch checkpointing for long scans (ROADMAP Priority 5):
    # keyed by PDF fingerprint + extraction args so a stale checkpoint is ignored.
    explicit_ckpt = getattr(args, "checkpoint", None)
    ckpt_path = Path(explicit_ckpt) if explicit_ckpt else (out / "extract-checkpoint.json")
    pdf_stat = pdf.stat()
    ckpt_key = {
        "pdf_name": pdf.name,
        "pdf_size": pdf_stat.st_size,
        "pdf_mtime_ns": getattr(pdf_stat, "st_mtime_ns", int(pdf_stat.st_mtime * 1e9)),
        "first_page": first_page,
        "last_page": last_page,
        "ocr": bool(args.ocr),
        "ocr_language": ocr_language,
        "ocr_dpi": int(args.ocr_dpi),
        "ocr_confidence": bool(args.ocr_confidence),
        "ocr_psm": int(getattr(args, "ocr_psm", 0) or 0),
        "deskew": os.environ.get("LORE_ENABLE_DESKEW", ""),
        "disable_orientation": os.environ.get("LORE_DISABLE_ORIENTATION_PREFLIGHT", ""),
        "sidecar_version": __version__,
    }
    ckpt_pages: dict[int, dict] = {}
    ckpt_sizes: list[float] = []
    if ckpt_path.is_file():
        try:
            saved = json.loads(ckpt_path.read_text(encoding="utf-8"))
            if saved.get("key") == ckpt_key and isinstance(saved.get("pages"), list):
                for entry in saved["pages"]:
                    pno = int(entry.get("page", 0))
                    if first_page <= pno <= last_page:
                        ckpt_pages[pno] = entry
                if isinstance(saved.get("sizes"), list):
                    ckpt_sizes = [float(s) for s in saved["sizes"] if isinstance(s, (int, float))]
                if ckpt_pages:
                    log(f"resuming extraction from checkpoint ({len(ckpt_pages)}/{pages_total} pages)")
        except Exception:
            ckpt_pages = {}
            ckpt_sizes = []
    if ckpt_sizes:
        all_sizes.extend(ckpt_sizes)

    for index, page in enumerate(doc, start=1):
        if index < first_page or index > last_page:
            continue
        if index in ckpt_pages:
            saved_page = ckpt_pages[index]
            pages.append(saved_page)
            if saved_page.get("ocr"):
                ocr_pages += 1
            if args.page_images:
                render_pages.append((index, recommended_render_dpi(page, args.dpi)))
            emit(event="progress", page=index - first_page + 1, total=pages_total)
            continue
        blocks, sizes = page_blocks(page)
        has_text_layer = len(page.get_text("text").strip()) >= 40
        ocr_used = False
        ocr_confidence = None
        ocr_page_dpi = None

        if args.ocr and ocr_available and sum(len(b["text"]) for b in blocks) < 40:
            # Preferred path: one Tesseract TSV pass gives paragraph geometry,
            # text and word confidence together. If that fails, fall back to
            # PyMuPDF's OCR text layer (no confidence).
            ocr_page_dpi = recommended_ocr_dpi(page, args.ocr_dpi)
            if args.ocr_confidence and tesseract:
                ocr_blocks, ocr_confidence = tesseract_ocr_blocks(
                    page,
                    ocr_page_dpi,
                    ocr_language,
                    tesseract,
                    args.ocr_psm,
                    ocr_tessdata,
                )
                if ocr_blocks is not None:
                    blocks = ocr_blocks
                    ocr_used = True
                    ocr_pages += 1

            if not ocr_used:
                for language in (ocr_language, "eng"):
                    try:
                        textpage = page.get_textpage_ocr(
                            language=language, dpi=ocr_page_dpi, full=True
                        )
                        blocks, sizes = page_blocks(page, textpage)
                        ocr_used = True
                        ocr_pages += 1
                        break
                    except Exception as exc:
                        if language == ocr_language:
                            log(f"OCR ({language}) failed on page {index}: {exc}")
                        continue
            if not ocr_used and not ocr_warned:
                ocr_warned = True
                ocr_available = False
                emit(
                    event="warn",
                    page=index,
                    code="ocr_unavailable",
                    message="Tesseract is not available; scanned pages keep their page images only",
                )

        if not ocr_used:
            all_sizes.extend(sizes)
        try:
            printed_page = page.get_label()
        except Exception:
            printed_page = None
        printed_from_pdf = bool(printed_page)
        if not printed_page:
            printed_page = detect_printed_page(
                blocks, float(page.rect.height), page_number=index
            )

        pages.append(
            {
                "page": index,
                "printed_page": printed_page or None,
                "printed_from_pdf": printed_from_pdf,
                "ocr_confidence": ocr_confidence,
                "ocr_dpi": ocr_page_dpi,
                "has_text_layer": has_text_layer,
                "blocks": blocks,
                "width": round(float(page.rect.width), 1),
                "height": round(float(page.rect.height), 1),
                "ocr": ocr_used,
            }
        )

        if args.page_images:
            render_pages.append((index, recommended_render_dpi(page, args.dpi)))

        if len(pages) % 10 == 0 or index == last_page:
            try:
                ckpt_path.parent.mkdir(parents=True, exist_ok=True)
                tmp_ckpt = ckpt_path.parent / f".{ckpt_path.name}.{os.getpid()}.tmp"
                tmp_ckpt.write_text(
                    json.dumps(
                        {"key": ckpt_key, "pages": pages, "sizes": all_sizes},
                        ensure_ascii=False,
                    ),
                    encoding="utf-8",
                )
                tmp_ckpt.replace(ckpt_path)
            except Exception:
                pass

        emit(event="progress", page=index - first_page + 1, total=pages_total)

    if args.page_images:
        rendered = _render_page_images(
            doc,
            Path(args.orientation_pdf)
            if getattr(args, "orientation_pdf", None)
            else pdf,
            page_dir,
            render_pages,
        )

    result = _finalize(
        ExtractRun(
            args=args,
            pdf=pdf,
            out=out,
            doc=doc,
            started=started,
            version=version,
            tool=f"pymupdf {version}",
            extractor="pymupdf",
            ocr_tool="pymupdf ocr",
            text_tool=f"pymupdf {version}",
            first_page=first_page,
            last_page=last_page,
            outline=outline,
            pages=pages,
            sizes=all_sizes,
            rendered=rendered,
            ocr_pages=ocr_pages,
            ocr_backend="tesseract" if ocr_pages else None,
            ocr_engine="tesseract",
            ocr_device="cpu",
            ocr_runtime="tesseract" if ocr_pages else None,
            ocr_language=ocr_language,
            ocr_language_requested=requested_ocr_language,
            ocr_language_available=ocr_language_available,
            ocr_tessdata=ocr_tessdata,
        )
    )
    try:
        ckpt_path.unlink(missing_ok=True)
    except OSError:
        pass
    return result


def _sample_page_indices(first_page: int, last_page: int, limit: int = 12) -> list[int]:
    total = last_page - first_page + 1
    if total <= limit:
        return list(range(first_page, last_page + 1))
    step = (total - 1) / max(1, limit - 1)
    return sorted({first_page + round(i * step) for i in range(limit)})


_OCR_CREATOR_RE = re.compile(
    r"(ocrmypdf|tesseract|rapidocr|abbyy|omnipage|paperless|ocr)", re.IGNORECASE
)


def _is_scanned_ocr_pdf(doc, first_page: int, last_page: int) -> tuple[bool, bool]:
    """Detect whether a PDF range consists of scanned page bitmaps and whether
    the existing invisible OCR layer looks hidden/garbled."""
    sample = _sample_page_indices(first_page, last_page)
    scanned = 0
    noisy_or_hidden = 0
    meta = getattr(doc, "metadata", None) or {}
    meta_blob = " ".join(
        str(meta.get(key) or "") for key in ("creator", "producer", "keywords")
    )
    ocr_generated_meta = bool(_OCR_CREATOR_RE.search(meta_blob))
    for page_no in sample:
        try:
            page = doc[page_no - 1]
            page_area = float(page.rect.width) * float(page.rect.height)
            if page_area <= 0:
                continue
            full_image = False
            for img in page.get_images(full=True):
                try:
                    rects = page.get_image_rects(int(img[0]))
                except Exception:
                    continue
                for item in rects:
                    rect = item[0] if isinstance(item, tuple) else item
                    if (float(rect.width) * float(rect.height)) / page_area >= 0.75:
                        full_image = True
                        break
                if full_image:
                    break
            if not full_image:
                continue
            scanned += 1
            font_names = " ".join(
                str(f[3]).lower() for f in page.get_fonts() if len(f) > 3
            )
            text = page.get_text("text") or ""
            has_hidden_ocr = "occulta" in font_names or "glyphlessfont" in font_names
            has_cjk = any("\u4e00" <= ch <= "\u9fff" for ch in text)
            if has_hidden_ocr or has_cjk or len(text.strip()) < 40:
                noisy_or_hidden += 1
        except Exception:
            continue
    is_scanned = scanned > 0 and scanned >= (len(sample) + 1) // 2
    return is_scanned, (noisy_or_hidden > 0 or (is_scanned and ocr_generated_meta))


_RENDER_FITZ = None
_RENDER_DOC = None


def _render_worker_init(pdf_path: str) -> None:
    """Open a private PDF handle in a spawned rendering worker."""
    global _RENDER_FITZ, _RENDER_DOC
    module = load_pymupdf()
    if module is None:
        raise RuntimeError("PyMuPDF is not installed for this interpreter")
    _RENDER_FITZ = module
    _RENDER_DOC = module.open(pdf_path)


def _render_page_job(job: tuple[int, int, str]) -> tuple[int, int]:
    index, dpi, path = job
    page = _RENDER_DOC[index - 1]
    pixmap = page.get_pixmap(dpi=dpi, alpha=False)
    pixmap.save(path)
    return pixmap.width, pixmap.height


def _render_figure_job(
    job: tuple[int, int, tuple[float, float, float, float], int, str],
) -> tuple[int, int, int, str | None]:
    job_index, page_no, bounds, dpi, path = job
    try:
        page = _RENDER_DOC[page_no - 1]
        rect = _RENDER_FITZ.Rect(*bounds) & page.rect
        pixmap = page.get_pixmap(clip=rect, dpi=dpi, alpha=False)
        # Match the sequential path: tiny crops are rejected before writing.
        if pixmap.width >= 48 and pixmap.height >= 48:
            pixmap.save(path)
        return job_index, pixmap.width, pixmap.height, None
    except Exception as exc:  # noqa: BLE001 - reported per figure by the caller
        return job_index, 0, 0, str(exc)


def _render_worker_count(job_count: int) -> int:
    """Number of rendering subprocesses (1 keeps the sequential loop).

    PyMuPDF's render/PNG encode is CPU bound and holds the GIL, so threads do
    not scale. Spawned sidecar subprocesses each open the PDF themselves and
    write byte-identical PNGs. Enabled on macOS and Windows; other platforms
    keep the existing single-process path. Spawn safety comes from the
    `__main__` guard in `lore_extract/__main__.py`.
    """
    if sys.platform not in {"darwin", "win32"} or job_count < 8:
        return 1
    cpus = os.cpu_count() or 1
    if cpus < 2:
        return 1
    return max(1, min(8, cpus, job_count))


def _render_page_images(
    doc, pdf: Path, page_dir: Path, pages: list[tuple[int, int]]
) -> int:
    """Render reader page images for `(page_index, dpi)` pairs."""
    if not pages:
        return 0
    page_dir.mkdir(parents=True, exist_ok=True)
    jobs = [
        (index, dpi, str(page_dir / f"page-{index:04d}.png")) for index, dpi in pages
    ]
    workers = _render_worker_count(len(jobs))
    if workers > 1:
        try:
            import multiprocessing

            context = multiprocessing.get_context("spawn")
            with context.Pool(
                processes=workers,
                initializer=_render_worker_init,
                initargs=(str(pdf),),
            ) as pool:
                pool.map(_render_page_job, jobs, chunksize=1)
            return len(jobs)
        except Exception as exc:  # noqa: BLE001 - fall back to the exact loop
            log(f"parallel page rendering failed ({exc}); rendering sequentially")
    for index, dpi, path in jobs:
        page = doc[index - 1]
        pixmap = page.get_pixmap(dpi=dpi, alpha=False)
        pixmap.save(path)
    return len(jobs)


def _render_figure_crops(
    doc,
    pdf: Path | None,
    candidates: list[dict],
    fitz_module,
) -> list[tuple[int, int, str | None]]:
    """Render figure crops and return `(width, height, error)` in input order."""
    if not candidates:
        return []
    payload = [
        (
            position,
            int(candidate["page"]),
            (
                float(candidate["rect"].x0),
                float(candidate["rect"].y0),
                float(candidate["rect"].x1),
                float(candidate["rect"].y1),
            ),
            int(candidate["dpi"]),
            str(candidate["path"]),
        )
        for position, candidate in enumerate(candidates)
    ]
    workers = _render_worker_count(len(payload))
    if workers > 1 and pdf is not None:
        try:
            import multiprocessing

            context = multiprocessing.get_context("spawn")
            with context.Pool(
                processes=workers,
                initializer=_render_worker_init,
                initargs=(str(pdf),),
            ) as pool:
                rendered = pool.map(_render_figure_job, payload, chunksize=1)
            rendered.sort(key=lambda row: row[0])
            return [(width, height, error) for _, width, height, error in rendered]
        except Exception as exc:  # noqa: BLE001 - fall back to the exact loop
            log(f"parallel figure rendering failed ({exc}); rendering sequentially")
    results: list[tuple[int, int, str | None]] = []
    for _, page_no, bounds, dpi, path in payload:
        try:
            page = doc[page_no - 1]
            rect = fitz_module.Rect(*bounds) & page.rect
            pixmap = page.get_pixmap(clip=rect, dpi=dpi, alpha=False)
            if pixmap.width >= 48 and pixmap.height >= 48:
                pixmap.save(path)
            results.append((pixmap.width, pixmap.height, None))
        except Exception as exc:  # noqa: BLE001 - reported per figure by the caller
            results.append((0, 0, str(exc)))
    return results


def _render_docling_pdf_pictures(
    doc, raw_pictures: list[dict], figure_dir: Path, args, pdf: Path | None = None
) -> list[dict]:
    """Render crisp crops from the source PDF for pictures found by Docling."""
    fitz = load_pymupdf()
    if fitz is None:
        raise RuntimeError("PyMuPDF is not installed for this interpreter")

    seen_boxes: set[tuple[int, int, int, int, int]] = set()
    by_page_count: dict[int, int] = {}
    figure_dir.mkdir(parents=True, exist_ok=True)
    candidates: list[dict] = []
    for item in raw_pictures:
        if len(candidates) >= args.max_figures:
            break
        page_no = int(item.get("page") or 0)
        if page_no < 1 or page_no > doc.page_count:
            continue
        bbox = item.get("bbox") or []
        if len(bbox) != 4:
            continue
        page = doc[page_no - 1]
        rect = (
            fitz.Rect(float(bbox[0]), float(bbox[1]), float(bbox[2]), float(bbox[3]))
            & page.rect
        )
        if rect.width < 36 or rect.height < 36:
            continue
        page_area = float(page.rect.width) * float(page.rect.height)
        if (
            page_area > 0
            and (float(rect.width) * float(rect.height)) / page_area >= 0.85
        ):
            continue
        # Small pictures confined to the running-header band are ornaments,
        # chapter motifs or logos, not content figures.
        if (
            float(rect.y1) <= float(page.rect.height) * 0.12
            and rect.width <= 120
            and rect.height <= 80
        ):
            continue
        key = (
            page_no,
            round(rect.x0),
            round(rect.y0),
            round(rect.x1),
            round(rect.y1),
        )
        if key in seen_boxes:
            continue
        seen_boxes.add(key)

        local = by_page_count.get(page_no, 0) + 1
        by_page_count[page_no] = local
        figure_id = f"p{page_no:04d}-f{local:02d}"
        try:
            fig_dpi = recommended_figure_dpi(page, rect, args.figure_dpi)
        except Exception as exc:
            log(f"docling figure {figure_id} failed: {exc}")
            continue
        candidates.append(
            {
                "item": item,
                "figure_id": figure_id,
                "page": page_no,
                "rect": rect,
                "dpi": fig_dpi,
                "path": figure_dir / f"{figure_id}.png",
            }
        )

    records: list[dict] = []
    rendered = _render_figure_crops(doc, pdf, candidates, fitz)
    for candidate, (width, height, error) in zip(candidates, rendered):
        figure_id = candidate["figure_id"]
        if error is not None:
            log(f"docling figure {figure_id} failed: {error}")
            continue
        if width < 48 or height < 48:
            continue
        rect = candidate["rect"]
        item = candidate["item"]
        records.append(
            {
                "figure_id": figure_id,
                "page": candidate["page"],
                "path": f"figures/{figure_id}.png",
                "bbox": [
                    round(float(rect.x0), 1),
                    round(float(rect.y0), 1),
                    round(float(rect.x1), 1),
                    round(float(rect.y1), 1),
                ],
                "width": width,
                "height": height,
                "caption": item.get("caption"),
                "ai_generated": False,
                "reviewed": False,
                "source_ref": item.get("source_ref"),
                "source_provenance": item.get("source_provenance", []),
                "caption_refs": item.get("caption_refs", []),
            }
        )
    return records


def _is_toc_like_page(blocks: list[dict]) -> bool:
    joined = "\n".join(block.get("text", "") for block in blocks)
    lower = joined.lower()
    if "inhaltsverzeichnis" in lower or "table of contents" in lower:
        return True
    # A bare "Contents"/"Inhalt" line only counts when it is the page title
    # (near the top), not an ordinary word ("Inhalt" = content) mid-page.
    first_lines = [
        line.strip().lower() for line in joined.splitlines() if line.strip()
    ][:3]
    if any(
        re.fullmatch(r"(contents|inhalt|sommaire|índice)", line) for line in first_lines
    ):
        return True
    if joined.count("....") >= 4 or joined.count("…") >= 8:
        return True
    return False


def _dedupe_repeated_heading(text: str) -> str:
    """Collapse exact double-rendered display headings ('Title Title' -> 'Title')."""
    stripped = text.strip()
    words = stripped.split()
    if len(words) >= 4 and len(words) % 2 == 0:
        half = len(words) // 2
        if words[:half] == words[half:]:
            return " ".join(words[:half])
    return text


def _fix_column_y_order(blocks: list[dict], page_width: float) -> list[dict]:
    """Stabilize reading order for adjacent blocks stacked in the same column.

    Layout models occasionally emit two vertically adjacent paragraphs or list
    lines in the same column out of Y order (e.g. a task before the paragraph
    directly above it, or 1989 before 1976/1980). Only maximal contiguous runs
    whose bounding boxes share substantial horizontal overlap are sorted;
    column transitions and wide spanning blocks are left untouched.
    """
    if len(blocks) < 2 or page_width <= 0:
        return blocks

    def rect(block: dict) -> tuple[float, float, float, float] | None:
        bbox = block.get("bbox") or []
        if len(bbox) != 4:
            return None
        try:
            x0, y0, x1, y1 = (float(v) for v in bbox)
        except (TypeError, ValueError):
            return None
        if x1 <= x0 or y1 <= y0:
            return None
        return (x0, y0, x1, y1)

    def same_column(
        a: tuple[float, float, float, float], b: tuple[float, float, float, float]
    ) -> bool:
        wa, wb = a[2] - a[0], b[2] - b[0]
        if wa >= page_width * 0.70 or wb >= page_width * 0.70:
            return False
        overlap = max(0.0, min(a[2], b[2]) - max(a[0], b[0]))
        return overlap >= min(wa, wb) * 0.65

    out: list[dict] = []
    run_items: list[tuple[dict, tuple[float, float, float, float]]] = []

    def flush_run() -> None:
        if len(run_items) > 1:
            # Preserve heading-before-body order and fix true Y inversions (>4pt).
            run_items.sort(key=lambda pair: (round(pair[1][1] / 4.0) * 4.0, pair[1][0]))
        out.extend(item for item, _ in run_items)
        run_items.clear()

    for block in blocks:
        r = rect(block) if block.get("type") != "table" else None
        if r is None:
            flush_run()
            out.append(block)
            continue
        if not run_items or same_column(run_items[0][1], r):
            run_items.append((block, r))
        else:
            flush_run()
            run_items.append((block, r))
    flush_run()
    return out


SHORT_BLOCK_RELAXED_MATERIALS = frozenset(
    {"worksheet", "workbook", "answer-key", "handout"}
)


def _is_layout_fragmented(
    blocks: list[dict], is_toc: bool = False, material_type: str = "book"
) -> bool:
    """Detect pages where OCR sliced tilted cards or heavily overlapped blocks.

    Word confidence alone misses tilted text cards that Tesseract slices into
    dozens of vertical sub-columns (often reporting >90% confidence). Flagging
    these pages lets Vision Rescue recover clean reading order.

    Worksheets and workbooks naturally have many short task boxes; relax the
    short-block density rule there so clean pages are not sent to rescue.
    """
    if is_toc:
        return False
    non_table = [
        b
        for b in blocks
        if b.get("type") != "table" and str(b.get("text") or "").strip()
    ]
    if len(non_table) < 6:
        return False
    lengths = sorted(len(str(b.get("text") or "").strip()) for b in non_table)
    median_len = lengths[len(lengths) // 2]
    # Vertical slicing signature (e.g. tilted cards segmented into short strips).
    fragments = sum(
        1
        for b in non_table
        if (str(b.get("text") or "").strip()[:1].islower())
        or str(b.get("text") or "").strip().endswith("-")
    )
    relaxed = str(material_type or "").strip().lower() in SHORT_BLOCK_RELAXED_MATERIALS
    if relaxed:
        if len(non_table) >= 80 and median_len < 35 and fragments >= 20:
            return True
    elif len(non_table) >= 35 and median_len < 55 and fragments >= 10:
        return True
    # Heavy overlapping non-table bounding boxes (>=4 pairs >35% min-area overlap).
    rects: list[tuple[float, float, float, float]] = []
    for b in non_table:
        bb = b.get("bbox") or []
        if len(bb) != 4:
            continue
        try:
            x0, y0, x1, y1 = (float(v) for v in bb)
        except (TypeError, ValueError):
            continue
        if x1 > x0 and y1 > y0:
            rects.append((x0, y0, x1, y1))
    overlap_pairs = 0
    for i in range(len(rects)):
        ax0, ay0, ax1, ay1 = rects[i]
        a_area = (ax1 - ax0) * (ay1 - ay0)
        for j in range(i + 1, len(rects)):
            bx0, by0, bx1, by1 = rects[j]
            b_area = (bx1 - bx0) * (by1 - by0)
            ix = max(0.0, min(ax1, bx1) - max(ax0, bx0))
            iy = max(0.0, min(ay1, by1) - max(ay0, by0))
            if ix > 0 and iy > 0 and (ix * iy) / min(a_area, b_area) > 0.35:
                overlap_pairs += 1
                if overlap_pairs >= 4:
                    return True
    return False


def _is_ocr_noise_block(text: str) -> bool:
    """Filter halftone photo/collage OCR hallucination blocks without dropping real formulas."""
    stripped = text.strip()
    if not stripped or len(stripped) >= 120 or "$" in stripped or "\\frac" in stripped:
        return False
    # Enriched display formulas use compact subscripts/degrees/integrals and
    # operators; never confuse that math punctuation with photo-texture soup.
    if re.search(r"[=^_θ°√∑∫±≤≥×÷]", stripped) and any(
        ch.isalnum() for ch in stripped
    ):
        return False
    if re.search(r"([A-Za-z])\1{4,}", stripped):
        return True
    tokens = stripped.split()
    alpha_words = [tok for tok in tokens if sum(1 for ch in tok if ch.isalpha()) >= 3]
    if not alpha_words:
        return True
    for tok in alpha_words:
        clean = "".join(ch for ch in tok if ch.isalpha())
        flips = sum(1 for a, b in zip(clean, clean[1:]) if a.islower() and b.isupper())
        if flips >= 3:
            return True
    stray_symbols = sum(1 for ch in stripped if ch in "\\|~^{}")
    single_or_symbol = sum(
        1 for tok in tokens if sum(1 for ch in tok if ch.isalpha()) <= 1
    )
    if stray_symbols >= 2 and single_or_symbol * 2 >= len(tokens):
        return True
    short_tokens = sum(1 for tok in tokens if sum(1 for ch in tok if ch.isalnum()) <= 2)
    if (
        len(tokens) >= 8
        and short_tokens / len(tokens) >= 0.70
        and not any(ch in "=+-*/$" for ch in stripped)
    ):
        return True
    return False


_VOWELS = frozenset("aeiouyäöüéèàâêîôûáíóúñç")
_TRAILING_ARTICLES = frozenset(
    {
        "der",
        "die",
        "das",
        "den",
        "dem",
        "des",
        "ein",
        "eine",
        "einen",
        "einem",
        "einer",
        "eines",
        "the",
        "a",
        "le",
        "la",
        "les",
        "el",
        "los",
        "las",
    }
)
_TRAILING_PARTICLES = frozenset(
    {
        "und",
        "oder",
        "aber",
        "als",
        "im",
        "in",
        "am",
        "an",
        "auf",
        "aus",
        "bei",
        "mit",
        "von",
        "vom",
        "zu",
        "zur",
        "zum",
        "für",
        "über",
        "unter",
        "zwischen",
        "nach",
        "vor",
        "seit",
        "durch",
        "gegen",
        "ohne",
        "um",
        "of",
        "and",
        "or",
        "but",
        "on",
        "at",
        "to",
        "for",
        "with",
        "from",
        "by",
        "as",
        "et",
        "ou",
        "dans",
        "pour",
        "avec",
        "sur",
    }
)


def _heading_noise_reason(text: str) -> str | None:
    """Return a reason when a heading-sized string is a layout/OCR fragment.

    These checks are language-agnostic layout guards, not a dictionary: line
    breaks are allowed to split headings at a hyphen or a trailing article /
    particle ("... in der", "... Länder der"), and OCR noise often produces
    short tokens without vowels ("dr - Jw dnr").
    """
    stripped = text.strip()
    if not stripped:
        return "empty"
    if re.match(r"^(?:https?://|www\.)", stripped, re.IGNORECASE):
        return "url"
    raw_tokens = stripped.split()
    if raw_tokens and all(
        re.fullmatch(
            r"(?:www\.)?[a-z0-9-]+\.(?:de|com|org|net|edu|gov|uk|at|ch|eu|info|io)(?:/\S*)?",
            tok,
        )
        for tok in raw_tokens
    ):
        return "url"
    if stripped.endswith(("-", "–", "—")):
        return "trailing_hyphen"
    tokens = [token for token in stripped.split() if any(ch.isalpha() for ch in token)]
    if tokens and not re.search(r"[.!?;:,\"“”’')\]]$", stripped):
        last = re.sub(
            r"^[^\wÄÖÜäöüß]+|[^\wÄÖÜäöüß]+$", "", stripped.split()[-1]
        ).lower()
        if last in _TRAILING_ARTICLES:
            return "trailing_article"
        if len(tokens) >= 5 and last in _TRAILING_PARTICLES:
            return "trailing_particle"
    if len(tokens) >= 2:
        word_tokens = [
            token for token in tokens if sum(1 for ch in token if ch.isalpha()) >= 2
        ]
        if word_tokens:
            vowel_less = [
                token
                for token in word_tokens
                if not any(ch.lower() in _VOWELS for ch in token if ch.isalpha())
            ]
            if len(vowel_less) == len(word_tokens) and len(word_tokens) >= 2:
                return "vowel_less_tokens"
            if len(vowel_less) >= 3 and len(vowel_less) / len(word_tokens) >= 0.4:
                return "vowel_less_tokens"
    return None


def _is_valid_outline_title(text: str, max_len: int = 140) -> bool:
    """Filter obvious OCR-garbage bookmark titles before using them as hints."""
    stripped = " ".join(str(text).split())
    if not stripped or len(stripped) > max_len:
        return False
    if not (stripped[0].isalnum() or stripped[0] in "\"'„“‚‘«»"):
        return False
    if sum(1 for ch in stripped if ch.isalpha()) < 3:
        return False
    if re.search(r"([A-Za-z])\1{4,}", stripped):
        return False
    compact = "".join(ch for ch in stripped if not ch.isspace())
    if compact and sum(1 for ch in compact if ch.isalnum()) / len(compact) < 0.65:
        return False
    if len(stripped) < 24 and (
        ";" in stripped or stripped.count(")") > stripped.count("(")
    ):
        return False
    return _heading_noise_reason(stripped) is None


def _is_valid_docling_heading(text: str, is_toc: bool) -> bool:
    """Keep real Docling headings while filtering OCR noise, quotes, URLs, and TOC rows."""
    if is_toc:
        return False
    stripped = text.strip()
    if len(stripped) < 3 or len(stripped) > 85:
        return False
    if not stripped[0].isalnum():
        return False
    if "\n" in stripped and len(stripped.splitlines()) > 2:
        return False
    letters = sum(1 for ch in stripped if ch.isalpha())
    if letters < 3:
        return False
    if sum(1 for ch in stripped if ch in "\\|~^") >= 2:
        return False
    lower = stripped.lower()
    if lower.startswith(
        ("http://", "https://", "www.", "internettipp", "q1 ", "q2 ", "q3 ", "q4 ")
    ):
        return False
    if stripped.endswith(".") and not re.match(r"^\d{1,2}\.\s", stripped):
        return False
    # Inline glossary/definition/date labels ending with "*:" or a short
    # single-word/date label ending with ":" ("Term*:", "23. Mai 1949:") are
    # not section headings. Colons inside a title ("Example: The Cold War")
    # and structural headings ("Summary:", "Exercises:", "Key terms:") stay valid.
    if stripped.endswith("*:"):
        return False
    if stripped.endswith(":"):
        stem = stripped[:-1].strip()
        if re.match(r"^\d{1,2}\.\s*[A-Za-zÄÖÜäöüß]+\s+\d{4}$", stem):
            return False
        if re.match(r"^\d{4}(?:\s*[-–/]\s*\d{2,4})?$", stem):
            return False
        if len(stem.split()) <= 2 and stem.lower() not in {
            "summary",
            "zusammenfassung",
            "exercises",
            "exercise",
            "aufgaben",
            "aufgabe",
            "übungen",
            "übung",
            "glossary",
            "glossar",
            "lexikon",
            "vocabulary",
            "wortschatz",
            "key terms",
            "wichtige begriffe",
            "objectives",
            "lernziele",
            "review",
            "fazit",
            "note",
            "hinweis",
            "tip",
            "tipp",
            "tasks",
            "questions",
            "fragen",
            "methods",
            "methode",
        }:
            return False
    if _heading_noise_reason(stripped):
        return False
    return True


def _docling_page_ocr_used(
    args, docling_forced_ocr: bool, used_tesseract_fallback: bool, text_layer: bool
) -> bool:
    """Whether a Docling page's final text came from OCR (incl. Tesseract fallback)."""
    return bool(getattr(args, "ocr", True)) and (
        docling_forced_ocr or used_tesseract_fallback or not text_layer
    )


def _extract_docling(args, pdf: Path, out: Path, doc, started: float) -> int:
    """Collect pages with Docling, then reuse the normal writer.

    Docling supplies reading order, heading labels and real table rows. Page
    images, figures and page labels still come from PyMuPDF so both extractors
    produce the same book folder.
    """
    bounded = page_range(args, doc)
    if bounded is None:
        return 7
    first_page, last_page = bounded
    pages_total = last_page - first_page + 1

    out.mkdir(parents=True, exist_ok=True)
    page_dir = out / "pages"
    if args.page_images:
        page_dir.mkdir(parents=True, exist_ok=True)
    if args.figures:
        (out / "figures").mkdir(parents=True, exist_ok=True)

    tesseract: str | None = find_tesseract()
    tessdata: Path | None = None
    requested_ocr_language = args.ocr_language
    ocr_language = requested_ocr_language
    if tesseract is not None:
        tessdata, available = pick_tessdata(tesseract, requested_ocr_language)
        ocr_language = pick_ocr_language(requested_ocr_language, available)
        if ocr_language != requested_ocr_language:
            log(
                f"OCR language '{requested_ocr_language}' is not installed "
                f"(available: {', '.join(sorted(available)) or 'none'}); "
                f"using '{ocr_language}'."
            )
            emit(
                event="warn",
                page=None,
                code="ocr_language_missing",
                message=(
                    f"OCR language '{requested_ocr_language}' is not installed; "
                    f"using '{ocr_language}'. Characters from the requested language may be misrecognized."
                ),
            )
        # Keep the worker in sync with the fallback that was actually picked.
        args.ocr_language = ocr_language
    if args.ocr_engine == "tesseract":
        if tesseract is None:
            emit(
                event="error",
                message="Docling's Tesseract OCR needs the Tesseract binary",
            )
            return 3
        args.tesseract = tesseract
        args.tessdata = str(tessdata) if tessdata else None

    version = docling_backend.version() or "unknown"
    tool = f"docling {version}"
    is_scanned_pdf, has_hidden_or_noisy_ocr = _is_scanned_ocr_pdf(
        doc, first_page, last_page
    )
    args.force_ocr = bool(
        args.ocr
        and is_scanned_pdf
        and (
            getattr(args, "ocr_engine", "auto")
            in {"rapidocr-torch", "rapidocr", "tesseract"}
            or has_hidden_or_noisy_ocr
        )
    )
    args.orientation_rotations = ""
    scanned_tesseract = tesseract or find_tesseract()
    scanned_tessdata = tessdata
    if scanned_tessdata is None and scanned_tesseract is not None:
        scanned_tessdata, _available = pick_tessdata(
            scanned_tesseract, requested_ocr_language
        )
    _apply_orientation_preflight(
        args,
        doc,
        first_page,
        last_page,
        scanned_tesseract,
        scanned_tessdata,
        pdf,
    )
    rotated_pages = set(
        orientation.parse_rotations(getattr(args, "orientation_rotations", "") or "")
    )
    emit(event="start", pages=pages_total, backend="docling", tool=tool)
    log(
        f"docling extracting pages {first_page}-{last_page} ({pages_total}) from {pdf.name}"
        + (" (full-page OCR)" if args.force_ocr else "")
    )

    last_reported_page = 0

    def report_progress(done: int, _total: int) -> None:
        nonlocal last_reported_page
        if done <= 0:
            return
        page = min(pages_total, max(1, done - first_page + 1))
        if page <= last_reported_page:
            return
        last_reported_page = page
        emit(event="progress", page=page, total=pages_total)

    payload = docling_backend.collect(
        args,
        pdf,
        first_page,
        last_page,
        on_progress=report_progress,
        on_heartbeat=lambda: emit(event="heartbeat"),
        log=log,
    )
    by_page = {int(page["page"]): page for page in payload.get("pages", [])}
    docling_forced_ocr = bool(payload.get("force_ocr", False))

    raw_pictures = payload.get("pictures")
    pages: list[dict] = []
    rendered = 0
    ocr_pages = 0
    fallback_pages = 0
    render_pages: list[tuple[int, int]] = []
    for index in range(first_page, last_page + 1):
        page = doc[index - 1]
        height = float(page.rect.height)
        page_area = float(page.rect.width) * height
        raw = by_page.get(index)
        raw_page = raw or {}
        blocks: list[dict] = []

        for block in (raw or {}).get("blocks", []):
            if block.get("table"):
                for piece_index, piece in enumerate(table_blocks(block["text"])):
                    blocks.append(
                        {
                            "text": piece["text"],
                            "bbox": block["bbox"],
                            "size": 0.0,
                            "bold": False,
                            "heading": False,
                            "level": 0,
                            "type": "table",
                            "heading_before": piece["heading"],
                            "source_ref": block.get("source_ref"),
                            "source_scope": block.get("source_scope"),
                            "source_provenance": block.get("source_provenance", []),
                            "table_data": block.get("table_data")
                            if piece_index == 0
                            else None,
                            "table_markdown": block["text"]
                            if piece_index == 0
                            else None,
                        }
                    )
            else:
                heading = bool(block.get("heading"))
                level = int(block.get("level", 0) or 0) if heading else 0
                blocks.append(
                    {
                        "text": block["text"],
                        "bbox": block["bbox"],
                        "size": 0.0,
                        "bold": False,
                        "heading": heading,
                        "level": level,
                        "type": "heading" if heading else "paragraph",
                        "source_ref": block.get("source_ref"),
                        "source_scope": block.get("source_scope"),
                        "source_provenance": block.get("source_provenance", []),
                    }
                )

        # Docling's table model sometimes turns a layout frame (sidebar or boxed
        # running text) into "tables" whose cells repeat whole paragraphs. Keep
        # real tables, but replace such pages with the native PDF text, which
        # preserves reading order instead of triplicating prose in pipes.
        if any(
            block.get("type") == "table"
            and table_looks_like_misread_prose(block.get("text", ""))
            for block in blocks
        ):
            native_blocks, native_sizes = page_blocks(page)
            page_body = statistics.median(native_sizes) if native_sizes else 10.0
            for block, (heading, level) in zip(
                native_blocks, classify_blocks(native_blocks, page_body)
            ):
                block.update(
                    {
                        "heading": heading,
                        "level": level,
                        "type": "heading" if heading else "paragraph",
                        "source_ref": None,
                        "source_scope": None,
                        "source_provenance": [],
                    }
                )
            if sum(len(block["text"]) for block in native_blocks) >= 40:
                blocks = native_blocks
                emit(
                    event="warn",
                    page=index,
                    code="docling_table_fallback",
                    message=(
                        f"Docling misread page {index} layout as prose tables; "
                        "using the native PDF text on that page"
                    ),
                )

        # Docling sometimes returns nothing for a dense page (its layout model
        # drops the three glossary columns). Never let that page lose its text:
        # fall back to Tesseract for that page only. A page can also have a
        # usable PDF text layer while Docling drops a text box; for non-table
        # pages, compare the native character count and retry when coverage is
        # poor. Tables keep Docling's structured cells.
        native_chars = len(page.get_text("text").strip())
        oversized_picture = _page_has_oversized_picture(index, page_area, raw_pictures)
        confidence = None
        ocr_dpi = None
        used_tesseract_fallback = False
        if (
            args.ocr
            and tesseract is not None
            and needs_tesseract_fallback(
                blocks,
                native_chars=native_chars,
                used_full_page_ocr=docling_forced_ocr,
                has_oversized_picture=oversized_picture,
            )
        ):
            docling_chars = sum(len(block["text"]) for block in blocks)
            ocr_dpi = recommended_ocr_dpi(page, args.ocr_dpi)
            ocr_blocks, confidence = tesseract_ocr_blocks(
                page,
                ocr_dpi,
                ocr_language,
                tesseract,
                args.ocr_psm,
                tessdata,
            )
            if ocr_blocks:
                ocr_blocks = [
                    block
                    for block in ocr_blocks
                    if not _is_ocr_noise_block(block.get("text", ""))
                ]
            if _should_accept_tesseract_fallback(
                docling_chars,
                ocr_blocks,
                confidence,
                native_chars=native_chars,
                has_oversized_picture=oversized_picture,
            ):
                tables = [
                    block
                    for block in blocks
                    if block.get("type") == "table" or block.get("table")
                ]
                if tables:
                    blocks = _merge_ocr_with_table_blocks(tables, ocr_blocks or [])
                else:
                    blocks = ocr_blocks
                fallback_pages += 1
                used_tesseract_fallback = True
                emit(
                    event="warn",
                    page=index,
                    code=(
                        "docling_no_text" if docling_chars < 40 else "docling_low_text"
                    ),
                    message=(
                        f"Docling found {docling_chars} characters "
                        f"({native_chars} in the PDF text layer); "
                        + (
                            "merged Tesseract text for non-table regions and kept "
                            "Docling tables"
                            if tables
                            else "used Tesseract for this page"
                        )
                    ),
                )
            else:
                # Tesseract was rejected (e.g. photo noise or lower quality);
                # do not record its rejected confidence/dpi against Docling's output.
                confidence = None
                ocr_dpi = None

        # Repair line-break hyphen artifacts once for every extractor path
        # (Docling, Tesseract fallback and native blocks) before headings are
        # validated and compared with the PDF outline. Also filter obvious
        # photo-noise blocks emitted by Docling/Tesseract on sparse pages.
        if blocks and not any(block.get("type") == "table" for block in blocks):
            blocks = [
                block
                for block in blocks
                if block.get("type") == "table"
                or not _is_ocr_noise_block(str(block.get("text") or ""))
            ]
        for block in blocks:
            if block.get("type") != "table":
                block["text"] = join_soft_hyphenation(str(block.get("text") or ""))
                if block.get("heading"):
                    block["text"] = _dedupe_repeated_heading(block["text"])
        blocks = _fix_column_y_order(blocks, float(page.rect.width))
        if index in rotated_pages:
            blocks = orientation.reorder_two_column_blocks(
                blocks, float(page.rect.width)
            )

        # Preserve validated Docling headings (`section_header` / `title`), while
        # letting explicit curriculum patterns (`Unit X`, `Grammar file`, `3.1 ...`)
        # set canonical levels when present.
        is_toc = _is_toc_like_page(blocks)
        layout_fragmented = _is_layout_fragmented(
            blocks, is_toc=is_toc, material_type=getattr(args, "material_type", "book")
        )
        for block, (ocr_heading, ocr_level) in zip(blocks, classify_ocr_blocks(blocks)):
            if ocr_heading:
                block["heading"] = True
                block["level"] = ocr_level
                block["type"] = "heading"
            elif block.get("heading") and block.get("type") != "table":
                if _is_valid_docling_heading(block.get("text", ""), is_toc):
                    block["level"] = int(block.get("level") or 2)
                    block["type"] = "heading"
                else:
                    block["heading"] = False
                    block["level"] = 0
                    block["type"] = "paragraph"
            else:
                block["heading"] = False
                block["level"] = 0

        expanded: list[dict] = []
        for block in blocks:
            label = block.pop("heading_before", None)
            if label:
                expanded.append(
                    {
                        "text": label,
                        "bbox": block["bbox"],
                        "size": 0.0,
                        "bold": True,
                        "heading": True,
                        "level": 2,
                        "type": "heading",
                    }
                )
            expanded.append(block)
        blocks = expanded

        try:
            printed_page = page.get_label()
        except Exception:
            printed_page = None
        printed_from_pdf = bool(printed_page)
        if not printed_page:
            printed_page = detect_printed_page(blocks, height, page_number=index)
        if not printed_page:
            raw_blocks, _ = page_blocks(page)
            printed_page = detect_printed_page(raw_blocks, height, page_number=index)

        text_layer = len(page.get_text("text").strip()) >= 40
        ocr_used = _docling_page_ocr_used(
            args, docling_forced_ocr, used_tesseract_fallback, text_layer
        )
        if ocr_used:
            ocr_pages += 1

        pages.append(
            {
                "page": index,
                "printed_page": printed_page or None,
                "printed_from_pdf": printed_from_pdf,
                "ocr_confidence": confidence,
                "ocr_dpi": ocr_dpi,
                "ocr_confidence_mean": raw_page.get("ocr_confidence_mean"),
                "ocr_confidence_p10": raw_page.get("ocr_confidence_p10"),
                "ocr_low_conf_char_ratio": raw_page.get("ocr_low_conf_char_ratio"),
                "docling_formula_items": raw_page.get("docling_formula_items", 0),
                "docling_empty_formula_items": raw_page.get(
                    "docling_empty_formula_items", 0
                ),
                "docling_short_formula_items": raw_page.get(
                    "docling_short_formula_items", 0
                ),
                "has_text_layer": bool(text_layer),
                "layout_fragmented": layout_fragmented,
                "blocks": blocks,
                "width": round(float(page.rect.width), 1),
                "height": round(height, 1),
                "ocr": ocr_used,
                # Headings were already resolved above (keyword classifier plus
                # table section labels), so the writer must keep them.
                "classified": True,
            }
        )

        if args.page_images:
            render_pages.append((index, recommended_render_dpi(page, args.dpi)))

    if args.page_images:
        render_pdf = (
            Path(args.orientation_pdf)
            if getattr(args, "orientation_pdf", None)
            else pdf
        )
        rendered = _render_page_images(doc, render_pdf, page_dir, render_pages)

    if fallback_pages:
        emit(
            event="warn",
            page=None,
            code="docling_fallback",
            message=(
                f"{fallback_pages} page(s) had missing or insufficient Docling text; "
                "Tesseract extracted them instead"
            ),
        )

    figures_override = None
    pictures = _drop_page_background_pictures(payload.get("pictures"), pages)
    if args.figures and pictures:
        render_pdf = (
            Path(args.orientation_pdf)
            if getattr(args, "orientation_pdf", None)
            else pdf
        )
        rendered_figures = _render_docling_pdf_pictures(
            doc, pictures, out / "figures", args, render_pdf
        )
        if rendered_figures:
            figures_override = rendered_figures

    return _finalize(
        ExtractRun(
            args=args,
            pdf=pdf,
            out=out,
            doc=doc,
            started=started,
            version=version,
            extractor="docling",
            tool=tool,
            ocr_tool=tool,
            text_tool=tool,
            first_page=first_page,
            last_page=last_page,
            outline=[
                {"level": int(item[0]), "title": str(item[1]), "page": int(item[2])}
                for item in doc.get_toc(simple=True)
            ],
            pages=pages,
            sizes=[],
            rendered=rendered,
            ocr_pages=ocr_pages,
            ocr_backend=(
                "docling+tesseract"
                if fallback_pages
                else ("docling" if ocr_pages else None)
            ),
            ocr_engine=payload.get("ocr_engine", args.ocr_engine),
            ocr_device=payload.get("ocr_device", args.device),
            ocr_runtime=payload.get("ocr_runtime"),
            ocr_language=ocr_language,
            ocr_language_requested=requested_ocr_language,
            ocr_language_available=ocr_language == requested_ocr_language,
            ocr_tessdata=tessdata,
            figures_override=figures_override,
        )
    )


def _extract_material(args, source: Path, out: Path, started: float) -> int:
    """Use native Docling Office/image backends, never a renamed/fake PDF."""
    out.mkdir(parents=True, exist_ok=True)
    args.material_out = out
    requested_ocr_language = args.ocr_language
    if args.ocr_engine == "tesseract":
        tesseract = find_tesseract()
        if tesseract is None:
            emit(
                event="error",
                message="Tesseract OCR was requested but Tesseract is unavailable",
            )
            return 3
        args.tesseract = tesseract
        tessdata, available = pick_tessdata(tesseract, requested_ocr_language)
        picked_language = pick_ocr_language(requested_ocr_language, available)
        if picked_language != requested_ocr_language:
            log(
                f"OCR language '{requested_ocr_language}' is not installed "
                f"(available: {', '.join(sorted(available)) or 'none'}); "
                f"using '{picked_language}'."
            )
            emit(
                event="warn",
                page=None,
                code="ocr_language_missing",
                message=(
                    f"OCR language '{requested_ocr_language}' is not installed; "
                    f"using '{picked_language}'. Characters from the requested language may be misrecognized."
                ),
            )
        args.ocr_language = picked_language
        args.tessdata = str(tessdata) if tessdata else None
    emit(
        event="start",
        pages=0,
        backend="docling",
        tool=f"docling {docling_backend.version() or 'unknown'}",
    )
    payload = docling_backend.collect(
        args,
        source,
        args.first_page,
        args.last_page,
        on_progress=lambda done, total: emit(event="progress", page=done, total=total),
        on_heartbeat=lambda: emit(event="heartbeat"),
        log=log,
    )
    pages = []
    for raw in payload["pages"]:
        blocks = []
        for block in raw["blocks"]:
            pieces = (
                table_blocks(block["text"])
                if block.get("table")
                else [{"text": block["text"], "heading": None}]
            )
            for piece_index, piece in enumerate(pieces):
                if piece["heading"]:
                    blocks.append(
                        {
                            "text": piece["heading"],
                            "bbox": block["bbox"],
                            "size": 0.0,
                            "bold": True,
                            "heading": True,
                            "level": 2,
                            "type": "heading",
                            "source_ref": block.get("source_ref"),
                            "source_provenance": block.get("source_provenance", []),
                        }
                    )
                blocks.append(
                    {
                        "text": piece["text"],
                        "bbox": block["bbox"],
                        "size": 0.0,
                        "bold": False,
                        "heading": block["heading"],
                        "level": block["level"],
                        "type": "table"
                        if block.get("table")
                        else ("heading" if block["heading"] else "paragraph"),
                        "source_ref": block.get("source_ref"),
                        "source_provenance": block.get("source_provenance", []),
                        "table_data": block.get("table_data")
                        if piece_index == 0
                        else None,
                        "table_markdown": block["text"]
                        if block.get("table") and piece_index == 0
                        else None,
                    }
                )
        pages.append(
            {
                **raw,
                "blocks": blocks,
                "printed_page": None,
                "ocr": payload["source_format"] == "image",
                "classified": True,
            }
        )
    if not pages:
        emit(event="error", message="Docling returned no source positions")
        return 4
    return _finalize(
        ExtractRun(
            args=args,
            pdf=source,
            out=out,
            doc=SimpleNamespace(page_count=len(pages), metadata={}),
            started=started,
            version=docling_backend.version() or "unknown",
            extractor="docling",
            tool=payload["tool"],
            ocr_tool=payload["tool"],
            text_tool=payload["tool"],
            first_page=pages[0]["page"],
            last_page=pages[-1]["page"],
            pages=pages,
            rendered=payload["rendered"],
            ocr_pages=len(pages) if payload["source_format"] == "image" else 0,
            ocr_backend="docling" if payload["source_format"] == "image" else None,
            ocr_engine=payload.get("ocr_engine", args.ocr_engine),
            ocr_device=payload.get("ocr_device", args.device),
            ocr_runtime=payload.get("ocr_runtime"),
            ocr_language=args.ocr_language,
            ocr_language_requested=requested_ocr_language,
            ocr_language_available=not (
                args.ocr_engine == "tesseract"
                and args.ocr_language != requested_ocr_language
            ),
            source_format=payload["source_format"],
            location_kind=payload["location_kind"],
            figures_override=payload["figures"],
        )
    )


def _normalize_outline_text(text: str) -> str:
    return " ".join(str(text).replace("\u00ad", "").split()).lower()


def _build_outline_map(
    outline: list[dict] | None, section_only: bool = False
) -> dict[int, dict[str, int]]:
    """Map bookmark titles to Markdown heading levels (block level 1..3).

    The shallowest bookmark level with at least two entries is the chapter
    level (a single root document title at level 1 is skipped when deeper
    entries exist). Chapters map to block level 1 (`##` in book.md),
    subsections to level 2 (`###`), deeper levels to level 3 (`####`).
    Entries with missing/placeholder pages or obvious OCR-garbage titles are
    ignored individually.

    With ``section_only=True`` every bookmark is treated as a section hint
    (block level 2), never as a chapter. Extraction uses that mode when a
    reliable chapter hierarchy came from the table of contents or chapter
    divider pages.
    """
    entries: list[tuple[int, int, str]] = []
    for item in outline or []:
        if not isinstance(item, dict):
            continue
        try:
            level = int(item.get("level", 0))
            page = int(item.get("page", 0))
        except (TypeError, ValueError):
            continue
        title = str(item.get("title") or "").strip()
        if level >= 1 and page > 0 and title and _is_valid_outline_title(title):
            entries.append((level, page, title))
    if len(entries) < 2:
        return {}
    levels = sorted({level for level, _, _ in entries})
    shallowest = levels[0]
    top_count = sum(1 for level, _, _ in entries if level == shallowest)
    next_count = sum(1 for level, _, _ in entries if level == shallowest + 1)
    chapter_level = shallowest if (top_count >= 2 or next_count < 2) else shallowest + 1
    mapping: dict[int, dict[str, int]] = {}
    for level, page, title in entries:
        if section_only:
            block_level = 2
        else:
            relative = level - chapter_level
            block_level = 1 if relative <= 0 else (2 if relative == 1 else 3)
        mapping.setdefault(page, {})[_normalize_outline_text(title)] = block_level
    return mapping


def _apply_outline_headings(
    blocks: list[dict],
    classifications: list[tuple[bool, int]],
    page_number: int,
    outline_map: dict[int, dict[str, int]],
    outline_enabled: bool,
    page_in_outline_coverage: bool,
) -> list[tuple[bool, int]]:
    """Align heading flags/levels on one page with the PDF bookmark outline."""
    if not outline_map:
        return classifications
    page_map = outline_map.get(page_number, {})
    adjusted: list[tuple[bool, int]] = []
    for block, (heading, level) in zip(blocks, classifications):
        if block.get("type") == "table":
            adjusted.append((heading, level))
            continue
        norm = _normalize_outline_text(block.get("text", ""))
        mapped = page_map.get(norm) if len(norm) <= 160 else None
        if mapped is None and heading and len(norm) >= 4:
            # Bookmark titles often add a subtitle ("Unit 1" vs
            # "Unit 1: Who are you?"); accept a clean prefix on headings.
            for title_norm, title_level in page_map.items():
                if (
                    len(title_norm) > len(norm)
                    and title_norm.startswith(norm)
                    and title_norm[len(norm)] in " :–—-("
                ):
                    mapped = title_level
                    break
        if mapped is not None and (heading or len(norm) <= 120):
            # Existing heading or a short exact paragraph match gets the
            # bookmark hierarchy level (promotes headings the extractor missed).
            heading, level = True, mapped
        elif heading and level <= 1 and outline_enabled and page_in_outline_coverage:
            # Chart titles and other layout-only level-1 bold lines stay
            # visible as subheadings but no longer claim to be chapters.
            level = 2
        adjusted.append((heading, level))
    return adjusted


_TOC_NUMBERED = re.compile(r"^\s*(\d{1,2})[.)]\s+(\S.*?)\s*$")
_TOC_NUMBER_ONLY = re.compile(r"^\s*(\d{1,2})[.)]\s*$")
_TOC_PAGE_ONLY = re.compile(r"^\s*(\d{1,3})\s*$")
_TOC_TRAILING_PAGE = re.compile(r"^(.*?\S)\s+(\d{1,3})\s*$")


def _parse_numbered_toc_lines(lines: list[str]) -> list[dict]:
    """Extract numbered top-level chapter entries from table-of-contents lines.

    Works on native PDF text lines (preferred) or block lines. A chapter entry
    is a numbered line (``1.``/``1)``, or standalone ``8.`` followed by a title
    line) plus wrapped continuation lines followed by a page number line (or an
    inline page number). Only entries with a real title are kept; duplicates by
    chapter number keep the first occurrence.
    """
    entries: list[dict] = []
    index = 0
    total = len(lines)
    while index < total:
        raw = str(lines[index] or "").strip()
        index += 1
        match = _TOC_NUMBERED.match(raw)
        if match:
            number = int(match.group(1))
            rest = match.group(2).strip()
        else:
            num_only = _TOC_NUMBER_ONLY.match(raw)
            if not num_only:
                continue
            number = int(num_only.group(1))
            # Look ahead to the next non-empty line for the wrapped title;
            # reject bare numbers followed immediately by another number/page.
            look = index
            while look < total and not str(lines[look] or "").strip():
                look += 1
            if look >= total:
                continue
            candidate = str(lines[look] or "").strip()
            if (
                _TOC_PAGE_ONLY.match(candidate)
                or _TOC_NUMBERED.match(candidate)
                or _TOC_NUMBER_ONLY.match(candidate)
            ):
                continue
            rest = candidate
            index = look + 1
        if not rest or not (rest[0].isalpha() or rest[0] in "\"'„“‚‘«»("):
            continue
        title_lines = [rest]
        printed_page: int | None = None
        trailing = _TOC_TRAILING_PAGE.match(rest)
        if trailing and len(trailing.group(1).split()) >= 2:
            title_lines = [trailing.group(1).strip()]
            printed_page = int(trailing.group(2))
        if printed_page is None:
            saw_separator = False
            while index < total and len(title_lines) < 5:
                line = str(lines[index] or "").strip()
                index += 1
                if not line:
                    continue
                page_only = _TOC_PAGE_ONLY.match(line)
                if page_only:
                    printed_page = int(page_only.group(1))
                    break
                if _TOC_NUMBERED.match(line) or _TOC_NUMBER_ONLY.match(line):
                    index -= 1
                    break
                trailing = _TOC_TRAILING_PAGE.match(line)
                if trailing and sum(ch.isalpha() for ch in trailing.group(1)) >= 3:
                    # If a separator was seen after a complete title, a line
                    # carrying its own page number is the first subsection
                    # after a missing chapter page number.
                    prev_text = title_lines[-1].rstrip()
                    if (
                        saw_separator
                        and len(prev_text.split()) >= 2
                        and not prev_text.endswith(("-", "–", "—", ":", ",", "/"))
                    ):
                        index -= 1
                        break
                    title_lines.append(trailing.group(1).strip())
                    printed_page = int(trailing.group(2))
                    break
                if sum(ch.isalpha() for ch in line) < 2:
                    # Standalone OCR garbage from a chapter thumbnail between
                    # the title and its subsection list (e.g. "V"): stop before
                    # swallowing the first subsection entry.
                    prev_text = title_lines[-1].rstrip()
                    if len(prev_text.split()) >= 2 and not prev_text.endswith(
                        ("-", "–", "—", ":", ",", "/")
                    ):
                        break
                    saw_separator = True
                    continue
                title_lines.append(line)
        title = " ".join(" ".join(part.split()) for part in title_lines if part).strip()
        title = re.sub(r"\s+([,.;:!?])", r"\1", title)
        # OCR often drops the space in year labels such as "20.Jahrhundert".
        title = re.sub(r"\b(\d{2})\.([A-ZÄÖÜ][a-zäöüß])", r"\1. \2", title)
        if not title or len(title) > 140 or sum(ch.isalpha() for ch in title) < 3:
            continue
        if printed_page is not None and not (1 <= printed_page <= 5000):
            printed_page = None
        entries.append(
            {
                "number": number,
                "title": f"{number}. {title}",
                "text": title,
                "printed_page": printed_page,
            }
        )
    seen: set[int] = set()
    unique: list[dict] = []
    for entry in entries:
        if entry["number"] in seen:
            continue
        seen.add(entry["number"])
        unique.append(entry)
    return unique


def _toc_source_lines(doc, page_no: int, blocks: list[dict]) -> list[str]:
    """Prefer the PDF text layer for TOC pages; fall back to extracted blocks."""
    native = ""
    try:
        native = str(doc[page_no - 1].get_text("text") or "")
    except Exception:
        native = ""
    if len(native.strip()) >= 60:
        return native.splitlines()
    lines: list[str] = []
    for block in blocks:
        lines.extend(str(block.get("text") or "").splitlines())
    return lines


def _collect_toc_chapters(doc, pages: list[dict]) -> tuple[list[dict], set[int]]:
    entries: list[dict] = []
    seen_numbers: set[int] = set()
    toc_pages: set[int] = set()
    for page in pages:
        blocks = page.get("blocks") or []
        if not _is_toc_like_page(blocks):
            continue
        page_no = int(page.get("page") or 0)
        if page_no <= 0:
            continue
        toc_pages.add(page_no)
        for entry in _parse_numbered_toc_lines(_toc_source_lines(doc, page_no, blocks)):
            if entry["number"] in seen_numbers:
                continue
            seen_numbers.add(entry["number"])
            entries.append(entry)
    return entries, toc_pages


def _printed_page_int(value) -> int | None:
    text = str(value or "").strip()
    return int(text) if text.isdigit() else None


def _leading_chapter_number(text: str) -> int | None:
    match = re.match(r"^\s*(\d{1,2})[.)]\s+\S", str(text or ""))
    return int(match.group(1)) if match else None


def _detect_display_openers(
    pages: list[dict], skip_pages: set[int] | None = None
) -> list[dict]:
    """Find chapter-divider pages by layout: near-empty page + huge top title.

    This is the fallback when numbered TOC entries are missing or lack page
    numbers. It deliberately requires very little text on the page, a short
    top-of-page block with a display-sized bounding box per character, and a
    plausible title, so normal text pages are not promoted.
    """
    skip_pages = skip_pages or set()
    openers: list[dict] = []
    for page in pages:
        page_no = int(page.get("page") or 0)
        if page_no in skip_pages:
            continue
        blocks = page.get("blocks") or []
        if not blocks or _is_toc_like_page(blocks):
            continue
        total_nonspace = sum(
            len("".join(str(block.get("text") or "").split())) for block in blocks
        )
        if total_nonspace == 0 or total_nonspace > 250:
            continue
        page_height = float(page.get("height") or 0.0)
        page_width = float(page.get("width") or 0.0)
        candidates: list[tuple[float, float, str, list[float]]] = []
        for block in blocks:
            if block.get("type") == "table":
                continue
            raw_text = join_soft_hyphenation(str(block.get("text") or "").strip())
            text = " ".join(raw_text.split())
            if not text or len(text) > 120:
                continue
            words = text.split()
            if len(words) < 2:
                continue
            bbox = block.get("bbox") or []
            if len(bbox) != 4:
                continue
            try:
                x0, y0, x1, y1 = (float(value) for value in bbox)
            except (TypeError, ValueError):
                continue
            width = max(0.0, x1 - x0)
            height = max(0.0, y1 - y0)
            if width <= 0 or height <= 0:
                continue
            if page_height > 0 and y0 > page_height * 0.30:
                continue
            if page_width > 0 and width < page_width * 0.25:
                continue
            nonspace = len("".join(text.split()))
            if nonspace < 4 or (width * height) / nonspace < 300:
                continue
            if _heading_noise_reason(text) or not _is_valid_outline_title(text):
                continue
            candidates.append((y0, width * height, text, [x0, y0, x1, y1]))
        if candidates:
            candidates.sort(key=lambda item: (item[0], -item[1]))
            top = candidates[0]
            openers.append(
                {
                    "page": page_no,
                    "title": top[2],
                    "bbox": top[3],
                    "source": "display",
                }
            )
    return openers


def _build_chapter_openers(doc, pages: list[dict]) -> list[dict]:
    """Derive chapter openers from numbered TOC entries, with layout fallback.

    TOC entries are mapped from their printed page number to the scan page via
    the page labels computed for the book. Numbered TOC entries without a page
    number, or books without a usable TOC, are matched to display-title divider
    pages discovered from layout. Returns an empty list unless at least two
    chapter openers are found, so books without a chapter hierarchy keep the
    extractor's existing heading levels.
    """
    toc_entries, toc_pages = _collect_toc_chapters(doc, pages)
    printed_to_scan: dict[int, list[int]] = {}
    for page in pages:
        printed = _printed_page_int(page.get("printed_page"))
        if printed is not None:
            printed_to_scan.setdefault(printed, []).append(int(page["page"]))

    openers: dict[int, dict] = {}
    unmatched_entries: list[dict] = []
    for entry in toc_entries:
        scan_page = None
        printed = entry.get("printed_page")
        if printed is not None:
            candidates = printed_to_scan.get(int(printed), [])
            if len(candidates) == 1:
                scan_page = candidates[0]
        if scan_page is None:
            unmatched_entries.append(entry)
        else:
            openers[scan_page] = {
                "page": scan_page,
                "title": entry["title"],
                "source": "toc",
                "number": entry.get("number"),
                "bbox": None,
            }

    display_openers = _detect_display_openers(pages, skip_pages=toc_pages)
    unmatched_displays: list[dict] = []
    for display in display_openers:
        page_no = display["page"]
        if page_no in openers:
            openers[page_no]["bbox"] = display.get("bbox")
            continue
        display_number = _leading_chapter_number(display["title"])
        matched = None
        if display_number is not None:
            matched = next(
                (
                    entry
                    for entry in unmatched_entries
                    if entry["number"] == display_number
                ),
                None,
            )
        if matched is None and unmatched_entries:
            display_text = re.sub(r"^\d{1,2}[.)]\s*", "", display["title"]).lower()
            best_score = 0.0
            for entry in unmatched_entries:
                candidate = entry["text"].lower()
                score = difflib.SequenceMatcher(None, display_text, candidate).ratio()
                if score > best_score:
                    best_score = score
                    matched = entry
            if best_score < 0.6:
                matched = None
        if matched is not None:
            openers[page_no] = {
                "page": page_no,
                "title": matched["title"],
                "source": "toc",
                "number": matched.get("number"),
                "bbox": display.get("bbox"),
            }
            unmatched_entries.remove(matched)
        else:
            unmatched_displays.append(display)

    # Sequence-interpolation pass: if an unmatched sparse divider page sits
    # strictly between two numbered chapter openers (e.g. Ch. 1 and Ch. 3) and
    # exactly one unmatched TOC chapter number fits strictly between them,
    # assign that clean TOC title instead of OCR noise from the decorative font.
    for display in unmatched_displays:
        page_no = display["page"]
        lo_num = max(
            (
                int(o["number"])
                for p, o in openers.items()
                if p < page_no and o.get("number") is not None
            ),
            default=None,
        )
        hi_num = min(
            (
                int(o["number"])
                for p, o in openers.items()
                if p > page_no and o.get("number") is not None
            ),
            default=None,
        )
        between = (
            [
                entry
                for entry in unmatched_entries
                if lo_num < int(entry["number"]) < hi_num
            ]
            if lo_num is not None and hi_num is not None and lo_num < hi_num
            else []
        )
        if len(between) == 1:
            matched = between[0]
            openers[page_no] = {
                "page": page_no,
                "title": matched["title"],
                "source": "toc",
                "number": matched.get("number"),
                "bbox": display.get("bbox"),
            }
            unmatched_entries.remove(matched)
        else:
            openers[page_no] = {
                "page": page_no,
                "title": display["title"],
                "source": "display",
                "number": _leading_chapter_number(display["title"]),
                "bbox": display.get("bbox"),
            }

    if len(openers) < 2 and not (openers and len(toc_entries) >= 2):
        return []
    return sorted(openers.values(), key=lambda opener: opener["page"])


def _demote_overlapping_headings(
    blocks: list[dict], classifications: list[tuple[bool, int]]
) -> list[tuple[bool, int]]:
    """Demote heading blocks whose bounding boxes overlap another heading.

    Form pages and tables misread as stacked headings often produce several
    overlapping "headings" over the same region. Genuine headings never share
    most of their area, so keeping them as plain paragraphs removes fake
    sections without dropping their text.
    """
    boxes: list[tuple[int, list[float]]] = []
    for index, (heading, _level) in enumerate(classifications):
        if not heading or blocks[index].get("type") == "table":
            continue
        bbox = blocks[index].get("bbox") or []
        if len(bbox) == 4:
            boxes.append((index, [float(value) for value in bbox]))

    def box_area(box: list[float]) -> float:
        return max(0.0, box[2] - box[0]) * max(0.0, box[3] - box[1])

    def overlap_ratio(a: list[float], b: list[float]) -> float:
        smaller = min(box_area(a), box_area(b))
        if smaller <= 0:
            return 0.0
        width = max(0.0, min(a[2], b[2]) - max(a[0], b[0]))
        height = max(0.0, min(a[3], b[3]) - max(a[1], b[1]))
        return (width * height) / smaller

    demoted: set[int] = set()
    for first in range(len(boxes)):
        for second in range(first + 1, len(boxes)):
            if overlap_ratio(boxes[first][1], boxes[second][1]) >= 0.3:
                demoted.add(boxes[first][0])
                demoted.add(boxes[second][0])
    if not demoted:
        return classifications
    return [
        (False, 0) if index in demoted else (heading, level)
        for index, (heading, level) in enumerate(classifications)
    ]


def _substantive_opener_paragraph(block: dict) -> bool:
    """Keep real prose on a chapter divider page, drop collage/artwork OCR."""
    if block.get("type") == "table":
        return False
    text = " ".join(str(block.get("text") or "").split())
    if len("".join(text.split())) < 160:
        return False
    return bool(re.search(r"[.!?]", text))


def _numeric_equality(block: dict) -> bool:
    text = str(block.get("text") or "")
    return (
        block.get("type") != "table"
        and "=" in text
        and re.fullmatch(r"[\d\s.,()+*/%×÷−=-]+", text) is not None
        and all(re.search(r"\d", side) for side in text.split("="))
    )


def _chapter_opener_blocks(
    page: dict, title: str, bbox: list[float] | None
) -> tuple[list[dict], list[tuple[bool, int]]]:
    raw_blocks = list(page.get("blocks") or [])
    # Short worked examples on native-text pages can look like sparse
    # dividers. A numeric equality has no alphabetic words, so the collage
    # filter would otherwise discard both the example and its explanation.
    equations = {
        i
        for i, block in enumerate(raw_blocks)
        if not page.get("ocr") and _numeric_equality(block)
    }
    non_noise_blocks = [
        block
        for i, block in enumerate(raw_blocks)
        if i in equations or not _is_ocr_noise_block(str(block.get("text") or ""))
    ]
    total_chars = sum(
        len("".join(str(block.get("text") or "").split())) for block in non_noise_blocks
    )
    if total_chars >= 400:
        # Pages that open a substantial section (e.g. an index/register,
        # methods overview or intro spread) carry real short entries without
        # sentence punctuation. Keep all non-noise blocks instead of dropping them.
        kept = non_noise_blocks
    elif equations:
        kept = [
            block
            for i, block in enumerate(raw_blocks)
            if i in equations
            or _substantive_opener_paragraph(block)
            or (
                i + 1 in equations
                and block.get("type") != "table"
                and len(re.findall(r"\b[^\W\d_]{3,}\b", block.get("text") or "")) >= 4
                and not _is_ocr_noise_block(block.get("text") or "")
            )
        ]
    else:
        kept = [
            block for block in non_noise_blocks if _substantive_opener_paragraph(block)
        ]
    norm_title = _normalize_outline_text(title)
    kept = [
        block
        for block in kept
        if _normalize_outline_text(str(block.get("text") or "")) != norm_title
    ]
    title_block = {
        "text": title,
        "bbox": list(bbox) if bbox else [0.0, 0.0, 0.0, 0.0],
        "size": 0.0,
        "bold": True,
        "heading": True,
        "level": 1,
        "type": "heading",
        "source_ref": None,
        "source_scope": None,
        "source_provenance": [],
    }
    blocks = [title_block, *kept]
    classifications = [(True, 1)] + [
        (bool(block.get("heading")), int(block.get("level") or 0))
        if total_chars >= 400 and block.get("type") != "table"
        else (False, 0)
        for block in kept
    ]
    return blocks, classifications


_CAPTION_FALLBACK_CUE = re.compile(
    r"^(?:abb\b|abbildung\b|fig\b|figure\b|(?:m|q)\s*\d+\b|foto\b|karikatur\b|karte\b|"
    r"grafik\b|source\s*:|quelle\s*:)",
    re.IGNORECASE,
)
_CAPTION_FALLBACK_PHOTO_MARKERS = (
    "foto",
    "photo",
    "karikatur",
    "szenenfoto",
    "plakat",
    "gemälde",
)
_CAPTION_FALLBACK_BAND_PT = 45.0
_CAPTION_FALLBACK_EDGE_TOLERANCE_PT = 2.0
_CAPTION_FALLBACK_MIN_OVERLAP = 0.30


def _has_photo_credit_tail(text: str) -> bool:
    """Match trailing photo/caricature credits like ``Foto, 1961.``.

    Mirrors ``chunk.rs::is_photo_caption`` so German history captions ending
    in a credit line are eligible even when they do not start with a cue word.
    """
    trimmed = text.strip()
    if not trimmed or len(trimmed) > 260:
        return False
    lower = trimmed.lower()
    tail = re.split(r"[.;!?]", lower.rstrip(".) "))[-1].strip()
    return any(
        tail == marker
        or (
            tail.startswith(marker)
            and tail[len(marker) : len(marker) + 1] in (",", " ", "/")
        )
        for marker in _CAPTION_FALLBACK_PHOTO_MARKERS
    )


def _attach_nearby_caption_fallbacks(
    figure_records: list[dict], pages: list[dict]
) -> list[dict]:
    """Attach a nearby caption-cue text block when Docling left a figure caption empty.

    The fallback is deliberately conservative and additive: only figures whose
    ``caption`` is empty/None are considered, only non-table text blocks that
    start with a caption cue or end with a photo/caricature credit are searched
    on the same page, the block must sit within 45 pt immediately below or
    above the figure bbox, and horizontal overlap must cover at least 30% of
    the narrower box. Prose blocks are never modified or removed.
    """
    if not figure_records or not pages:
        return figure_records
    blocks_by_page: dict[int, list[dict]] = {}
    for page in pages:
        if not isinstance(page, dict):
            continue
        try:
            page_no = int(page.get("page") or 0)
        except (TypeError, ValueError):
            continue
        blocks_by_page[page_no] = page.get("blocks") or []
    for record in figure_records:
        if not isinstance(record, dict):
            continue
        if str(record.get("caption") or "").strip():
            continue
        try:
            page_no = int(record.get("page") or 0)
            figure_box = [float(value) for value in (record.get("bbox") or [])]
        except (TypeError, ValueError):
            continue
        if len(figure_box) != 4:
            continue
        figure_width = figure_box[2] - figure_box[0]
        figure_height = figure_box[3] - figure_box[1]
        if figure_width <= 0.0 or figure_height <= 0.0:
            continue
        best: tuple[float, int, str] | None = None
        for index, block in enumerate(blocks_by_page.get(page_no, [])):
            if not isinstance(block, dict):
                continue
            if str(block.get("type") or "").lower() == "table":
                continue
            text = str(block.get("text") or "").strip()
            if not text or not (
                _CAPTION_FALLBACK_CUE.match(text) or _has_photo_credit_tail(text)
            ):
                continue
            try:
                block_box = [float(value) for value in (block.get("bbox") or [])]
            except (TypeError, ValueError):
                continue
            if len(block_box) != 4:
                continue
            block_width = block_box[2] - block_box[0]
            block_height = block_box[3] - block_box[1]
            if block_width <= 0.0 or block_height <= 0.0:
                continue
            overlap = max(
                0.0, min(figure_box[2], block_box[2]) - max(figure_box[0], block_box[0])
            )
            if overlap <= 0.0:
                continue
            if overlap / min(figure_width, block_width) < _CAPTION_FALLBACK_MIN_OVERLAP:
                continue
            below_gap = block_box[1] - figure_box[3]
            above_gap = figure_box[1] - block_box[3]
            gap: float | None = None
            if (
                -_CAPTION_FALLBACK_EDGE_TOLERANCE_PT
                <= below_gap
                <= _CAPTION_FALLBACK_BAND_PT
            ):
                gap = below_gap
            elif (
                -_CAPTION_FALLBACK_EDGE_TOLERANCE_PT
                <= above_gap
                <= _CAPTION_FALLBACK_BAND_PT
            ):
                gap = above_gap
            if gap is None:
                continue
            candidate = (gap, index, text)
            if best is None or candidate[:2] < best[:2]:
                best = candidate
        if best is not None:
            record["caption"] = best[2]
    return figure_records


def _drop_page_background_pictures(
    pictures: list[dict] | None, pages: list[dict]
) -> list[dict]:
    """Drop a Docling "picture" that is just a full-page background over text.

    Some text pages are misclassified as one large picture spanning most of
    the page while text blocks sit entirely inside it. Real full-page artwork
    usually has little body text; only drop when substantial page text lies
    inside the picture.
    """
    by_page = {int(page.get("page") or 0): page for page in pages}

    def box_area(box: list[float]) -> float:
        return max(0.0, box[2] - box[0]) * max(0.0, box[3] - box[1])

    def overlap(a: list[float], b: list[float]) -> float:
        width = max(0.0, min(a[2], b[2]) - max(a[0], b[0]))
        height = max(0.0, min(a[3], b[3]) - max(a[1], b[1]))
        return width * height

    kept: list[dict] = []
    for item in pictures or []:
        if not isinstance(item, dict):
            continue
        page_no = int(item.get("page") or 0)
        bbox = item.get("bbox") or []
        page = by_page.get(page_no)
        if page is None or len(bbox) != 4:
            kept.append(item)
            continue
        try:
            box = [float(value) for value in bbox]
        except (TypeError, ValueError):
            kept.append(item)
            continue
        page_width = float(page.get("width") or 0.0)
        page_height = float(page.get("height") or 0.0)
        if page_width <= 0 or page_height <= 0:
            kept.append(item)
            continue
        blocks = page.get("blocks") or []
        text_chars = 0
        inside_chars = 0
        for block in blocks:
            block_box = block.get("bbox") or []
            chars = len("".join(str(block.get("text") or "").split()))
            text_chars += chars
            if len(block_box) != 4 or chars == 0:
                continue
            try:
                block_rect = [float(value) for value in block_box]
            except (TypeError, ValueError):
                continue
            area = box_area(block_rect)
            if area > 0 and overlap(block_rect, box) / area >= 0.5:
                inside_chars += chars
        picture_share = box_area(box) / (page_width * page_height)
        if (
            picture_share >= 0.5
            and text_chars >= 200
            and inside_chars >= text_chars * 0.5
        ):
            continue
        kept.append(item)
    return kept


def _finalize(run: ExtractRun) -> int:
    """Write book.md, blocks.jsonl, figures and meta.json for any extractor."""
    args = run.args
    pdf = run.pdf
    out = run.out
    doc = run.doc
    pages = run.pages
    pages_total = len(pages)
    first_page = run.first_page
    last_page = run.last_page
    source_pages = doc.page_count
    figure_dir = out / "figures"
    body_size = statistics.median(run.sizes) if run.sizes else 10.0
    margins = (
        repeated_margins(pages, pages_total) if run.source_format == "pdf" else set()
    )

    # If several pages expose a printed number, the offset between the scan
    # position and the printed number is usually constant. Use the median to
    # fill pages where margin OCR missed the number; ignore outliers.
    offsets: list[int] = []
    for page in pages:
        printed = page.get("printed_page")
        if printed and printed.isdigit():
            diff = int(printed) - int(page["page"])
            if -10 <= diff <= 10:
                offsets.append(diff)
    page_offset = int(statistics.median(offsets)) if len(offsets) >= 3 else None
    if page_offset is not None:
        # The offset is more reliable than one noisy OCR margin, but never
        # overwrite a real PDF page label (roman front matter, custom labels),
        # and do not fabricate a printed page number on a sparse back cover.
        for page in pages:
            if page.get("printed_from_pdf"):
                continue
            page_no = int(page["page"])
            page_text_chars = sum(
                len(str(block.get("text") or "").strip())
                for block in (page.get("blocks") or [])
            )
            if (
                page_no == source_pages
                and not page.get("printed_page")
                and page_text_chars < 80
            ):
                page["printed_page"] = None
                continue
            printed = page_no + page_offset
            page["printed_page"] = str(printed) if printed > 0 else None

    title = args.title or (doc.metadata or {}).get("title") or pdf.stem
    author = (doc.metadata or {}).get("author") or None

    parts: list[str] = [f"# {title}\n"]
    block_rows: list[str] = []
    page_labels: list[dict] = []
    total_chars = 0
    needs_ocr = 0
    removed_margins: dict[str, int] = {}

    chapter_openers = (
        _build_chapter_openers(doc, pages) if run.source_format == "pdf" else []
    )
    chapter_mode = bool(chapter_openers)
    opener_by_page = {int(opener["page"]): opener for opener in chapter_openers}
    if chapter_mode:
        # Real chapters come from the TOC / divider pages. Keep the PDF
        # bookmark outline only as section hints, never as chapter overrides.
        outline_map = _build_outline_map(run.outline, section_only=True)
        outline_min_page = min(outline_map) if outline_map else 0
        outline_max_page = max(outline_map) if outline_map else 0
        outline_enabled = False
    else:
        outline_map = (
            _build_outline_map(run.outline) if run.source_format == "pdf" else {}
        )
        outline_min_page = min(outline_map) if outline_map else 0
        outline_max_page = max(outline_map) if outline_map else 0
        # Only reshape heading hierarchy when at least one real chapter-level
        # bookmark matches an extracted block on its page. Outlines that do not
        # correspond to the extracted text leave the extractor's headings alone.
        outline_enabled = False
        if outline_map:
            for page in pages:
                page_map = outline_map.get(page["page"])
                if not page_map:
                    continue
                for block in page["blocks"]:
                    if block.get("type") == "table":
                        continue
                    norm = _normalize_outline_text(block.get("text", ""))
                    if len(norm) <= 160 and page_map.get(norm) == 1:
                        outline_enabled = True
                        break
                if outline_enabled:
                    break

    formula_figures: dict[int, list[tuple[float, float, float, float]]] = {}
    for record in run.figures_override or []:
        if not isinstance(record, dict):
            continue
        try:
            figure_page = int(record.get("page") or 0)
            bbox = record.get("bbox") or []
            if figure_page <= 0 or len(bbox) != 4:
                continue
            box = tuple(float(value) for value in bbox)
        except (TypeError, ValueError):
            continue
        if box[2] > box[0] and box[3] > box[1]:
            formula_figures.setdefault(figure_page, []).append(box)

    for page in pages:
        index = page["page"]
        ocr = bool(page.get("ocr"))
        tier = 1 if ocr else 0
        has_text_layer = bool(page.get("has_text_layer", not ocr))
        tool = run.ocr_tool if ocr else run.text_tool
        kept: list[dict] = []
        page_chars = 0
        page_parts: list[str] = [f"\n<!-- lore:page {index} -->\n"]
        for block in page["blocks"]:
            if block.get("type") != "table":
                block["text"] = join_soft_hyphenation(str(block.get("text") or ""))
        opener = opener_by_page.get(index) if chapter_mode else None
        if opener is not None:
            page["blocks"], classifications = _chapter_opener_blocks(
                page, opener["title"], opener.get("bbox")
            )
        else:
            # Font sizes from Tesseract are not layout information. Treat OCR pages
            # as body text so OCR noise cannot become hundreds of headings; the
            # chunker still finds exercises from numbered text. A page that already
            # carries labels from its extractor keeps them.
            if page.get("classified"):
                classifications = [
                    (bool(block.get("heading")), int(block.get("level", 0) or 0))
                    for block in page["blocks"]
                ]
            elif ocr:
                classifications = classify_ocr_blocks(page["blocks"])
            else:
                classifications = classify_blocks(page["blocks"], body_size)
            classifications = _apply_outline_headings(
                page["blocks"],
                classifications,
                index,
                outline_map,
                outline_enabled,
                outline_min_page <= index <= outline_max_page,
            )
            if chapter_mode:
                # Topic headings open a section/lesson inside the chapter, even
                # when the extractor labelled a page-opening one as title-level.
                classifications = [
                    (heading, 2 if heading and level <= 1 else level)
                    for heading, level in classifications
                ]
            classifications = _demote_overlapping_headings(
                page["blocks"], classifications
            )

        printed_page = page.get("printed_page")
        page_height = float(page.get("height") or 0.0)
        total_blocks = len(page["blocks"])
        for block_idx, (block, (heading, level)) in enumerate(
            zip(page["blocks"], classifications)
        ):
            key = normalize(block["text"])
            if key in margins:
                removed_margins[key] = removed_margins.get(key, 0) + 1
                continue

            bbox = block.get("bbox") or [0.0, 0.0, 0.0, 0.0]
            in_edge_band = page_height > 0 and (
                float(bbox[3]) <= page_height * 0.12
                or float(bbox[1]) >= page_height * 0.88
            )
            at_edge = block_idx < 2 or block_idx >= total_blocks - 2 or in_edge_band
            if at_edge and is_spelled_page_number_footer(block["text"]):
                removed_margins[key] = removed_margins.get(key, 0) + 1
                continue
            if (
                in_edge_band
                and printed_page
                and re.fullmatch(r"\d{1,4}", key)
                and key == str(printed_page).strip()
            ):
                removed_margins[key] = removed_margins.get(key, 0) + 1
                continue

            block["heading"] = heading
            block["level"] = level
            if block.get("type") != "table":
                if heading and _heading_noise_reason(block["text"]) == "url":
                    heading = False
                    level = 0
                    block["heading"] = False
                    block["level"] = 0
                block["type"] = "heading" if heading else "paragraph"
            if ocr and opener is None and is_ocr_garbage_block(block):
                continue
            kept.append(block)
            page_chars += len(block["text"])

            if heading:
                prefix = "#" * min(level + 1, 4)
                page_parts.append(f"\n{prefix} {block['text']}\n")
            else:
                page_parts.append(f"\n{block['text']}\n")

        parts.extend(page_parts)
        total_chars += page_chars
        page["blocks"] = kept

        if page_chars < 40 and opener is None:
            needs_ocr += 1
            emit(
                event="warn",
                page=index,
                code="no_text",
                message=f"only {page_chars} characters on {run.location_kind} {index}",
            )

        for order, block in enumerate(kept, start=1):
            block_rows.append(
                json.dumps(
                    {
                        "block_id": f"p{index:04d}_b{order:03d}",
                        "page": index,
                        "printed_page": page.get("printed_page"),
                        "type": block.get("type")
                        or ("heading" if block["heading"] else "paragraph"),
                        "bbox": block["bbox"],
                        "reading_order": order,
                        "text": block["text"],
                        "size": block["size"],
                        "bold": block["bold"],
                        "level": block["level"],
                        "tier": tier,
                        "has_text_layer": has_text_layer,
                        "tool": tool,
                        "confidence": (
                            float(block["confidence"])
                            if isinstance(block.get("confidence"), (int, float))
                            else 1.0
                        ),
                        "source_location": {
                            "kind": run.location_kind,
                            "position": index,
                        },
                        "source_ref": block.get("source_ref"),
                        "source_scope": block.get("source_scope"),
                        "source_provenance": block.get("source_provenance", []),
                        "table_data": block.get("table_data"),
                        "table_markdown": block.get("table_markdown"),
                    },
                    ensure_ascii=False,
                )
            )

        formula_loss = False
        if (
            run.source_format == "pdf"
            and doc is not None
            and 1 <= index <= int(getattr(doc, "page_count", 0) or 0)
        ):
            extracted_text = "\n".join(
                str(block.get("text") or "") for block in kept
            )
            try:
                formula_loss = bool(
                    formula_preflight.page_formula_signals(
                        doc[index - 1],
                        extracted_text,
                        figure_bboxes=formula_figures.get(index),
                        empty_formula_items=int(
                            page.get("docling_empty_formula_items") or 0
                        ),
                        short_formula_items=int(
                            page.get("docling_short_formula_items") or 0
                        ),
                        ocr_confidence=(
                            page.get("ocr_confidence")
                            if page.get("ocr_confidence") is not None
                            else page.get("ocr_confidence_mean")
                        ),
                        ocr_confidence_p10=page.get("ocr_confidence_p10"),
                        ocr_low_conf_char_ratio=page.get("ocr_low_conf_char_ratio"),
                        is_ocr_page=ocr,
                    ).formula_loss
                )
            except Exception:
                formula_loss = False

        page_labels.append(
            {
                "page": index,
                "printed_page": page.get("printed_page"),
                "printed_from_pdf": page.get("printed_from_pdf", False),
                "chars": page_chars,
                "needs_ocr": page_chars < 40 and opener is None,
                "chapter_opener": opener is not None,
                "ocr": ocr,
                "ocr_confidence": page.get("ocr_confidence"),
                "ocr_dpi": page.get("ocr_dpi"),
                "ocr_confidence_mean": page.get("ocr_confidence_mean"),
                "ocr_confidence_p10": page.get("ocr_confidence_p10"),
                "ocr_low_conf_char_ratio": page.get("ocr_low_conf_char_ratio"),
                "has_text_layer": has_text_layer,
                "layout_fragmented": bool(page.get("layout_fragmented", False)),
                "formula_loss": formula_loss,
                "docling_formula_items": int(page.get("docling_formula_items") or 0),
                "docling_empty_formula_items": int(
                    page.get("docling_empty_formula_items") or 0
                ),
                "docling_short_formula_items": int(
                    page.get("docling_short_formula_items") or 0
                ),
                "width": page["width"],
                "height": page["height"],
                "blocks": len(kept),
                "location_kind": run.location_kind,
                "source_refs": page.get("source_refs", []),
                "section_title": next(
                    (block["text"] for block in kept if block["heading"]), None
                ),
            }
        )

    if removed_margins:
        emit(
            event="warn",
            page=None,
            code="margins",
            message=(
                "removed repeated margins: "
                + ", ".join(
                    f"{text!r} x{count}"
                    for text, count in sorted(
                        removed_margins.items(), key=lambda item: -item[1]
                    )[:8]
                )
            ),
        )

    _write_text_atomic(out / "book.md", "".join(parts))
    # blocks.jsonl is the canonical layout record; page labels and per-page
    # stats live in meta.json so there is no second copy of the text.
    _write_text_atomic(out / "blocks.jsonl", "\n".join(block_rows) + "\n")

    figure_records: list[dict] = []
    if run.figures_override is not None:
        figure_records = drop_decorative_figures(list(run.figures_override))
    elif args.figures:
        figure_records = drop_decorative_figures(
            extract_figures(
                doc,
                figure_dir,
                out,
                args,
                first_page=run.first_page if run.source_format == "pdf" else 1,
                last_page=run.last_page if run.source_format == "pdf" else None,
            )
        )
    figure_records = _attach_nearby_caption_fallbacks(figure_records, pages)
    # One authoritative manifest after filtering, shared by every backend. The
    # PyMuPDF extractor must not write figures.json before decorative filtering,
    # or the manifest keeps records whose PNGs `_prune_pngs` has just deleted.
    _write_text_atomic(
        out / "figures.json",
        json.dumps(figure_records, indent=2, ensure_ascii=False),
    )
    figures = len(figure_records)

    # Remove generated artifacts from an earlier extraction that the current
    # run no longer owns (page-range imports, disabled figures, extractor change).
    kept_figures = {
        Path(str(record.get("path", ""))).name
        for record in figure_records
        if isinstance(record, dict) and record.get("path")
    }
    _prune_pngs(figure_dir, kept_figures)
    if args.page_images:
        kept_pages = {f"page-{int(page['page']):04d}.png" for page in pages}
        _prune_pngs(out / "pages", kept_pages)
    else:
        _prune_pngs(out / "pages", set())
    if run.source_format == "pdf":
        # docling.json belongs to native Office/image imports, not PDFs.
        try:
            (out / "docling.json").unlink(missing_ok=True)
        except OSError:
            pass

    duration_ms = int((time.perf_counter() - run.started) * 1000)
    meta = {
        "title": title,
        "author": author,
        "pages": pages_total,
        "source_pages": source_pages,
        "first_page": first_page,
        "last_page": last_page,
        "chars": total_chars,
        "needs_ocr": needs_ocr,
        "ocr_pages": run.ocr_pages,
        "ocr_backend": run.ocr_backend,
        "ocr_engine": run.ocr_engine,
        "ocr_device": run.ocr_device,
        "ocr_runtime": run.ocr_runtime,
        "figures": figures,
        "body_size": round(float(body_size), 1),
        "source": pdf.name,
        "source_format": run.source_format,
        "location_kind": run.location_kind,
        "position_note": "Word sections follow extraction/document order, not physical printed pages"
        if run.source_format == "docx"
        else None,
        "source_sha256": sha256_file(pdf),
        "extractor": run.extractor,
        "tool": run.tool,
        "dpi": args.dpi,
        "page_images": run.rendered,
        "ocr_dpi": args.ocr_dpi,
        "ocr_language": run.ocr_language,
        "ocr_language_requested": run.ocr_language_requested or run.ocr_language,
        "ocr_language_available": run.ocr_language_available,
        "ocr_tessdata": str(run.ocr_tessdata) if run.ocr_tessdata else None,
        "page_offset": page_offset,
        "outline": (
            [
                {"level": 1, "title": opener["title"], "page": int(opener["page"])}
                for opener in chapter_openers
            ]
            if chapter_mode
            else run.outline
        ),
        "page_labels": page_labels,
        "duration_ms": duration_ms,
        "extracted_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
    }
    _write_text_atomic(
        out / "meta.json", json.dumps(meta, indent=2, ensure_ascii=False)
    )

    emit(
        event="done",
        pages=pages_total,
        chars=total_chars,
        images=run.rendered,
        figures=figures,
        needs_ocr=needs_ocr,
        ocr_pages=run.ocr_pages,
        title=title,
        markdown="book.md",
        duration_ms=duration_ms,
        tool=run.tool,
    )
    return 0


def _prune_pngs(directory: Path, keep: set[str]) -> None:
    """Remove stale generated PNGs while leaving non-image files alone."""
    if not directory.is_dir():
        return
    for entry in directory.iterdir():
        if (
            entry.is_file()
            and entry.suffix.lower() == ".png"
            and entry.name not in keep
        ):
            try:
                entry.unlink()
            except OSError:
                pass


def drop_decorative_figures(records: list[dict]) -> list[dict]:
    """Remove thumbnail grids, QR codes and logo-sized crops from figures.

    A back-cover advert often yields dozens of ~150x200 px cover thumbnails as
    separate "figures". They bloat the vault and would each be sent to a vision
    caption model. Pages with 12+ such small crops are treated as a thumbnail
    grid; tiny crops (QR codes, logos, icons) are skipped everywhere else.
    """
    small_per_page: dict[int, int] = {}
    for record in records:
        width = int(record.get("width") or 0)
        height = int(record.get("height") or 0)
        if width <= 260 and height <= 260:
            page = int(record.get("page") or 0)
            small_per_page[page] = small_per_page.get(page, 0) + 1
    thumbnail_pages = {page for page, count in small_per_page.items() if count >= 12}
    kept: list[dict] = []
    for record in records:
        width = int(record.get("width") or 0)
        height = int(record.get("height") or 0)
        page = int(record.get("page") or 0)
        if page in thumbnail_pages and width <= 260 and height <= 260:
            continue
        if min(width, height) < 110 or width * height < 16000:
            continue
        # Wide, short wordmarks ("bpb: Bundeszentrale ...") are logos too.
        if width <= 320 and height <= 140 and height > 0 and width / height >= 1.8:
            continue
        # Ultra-thin uncaptioned strips spanning the page width/height (e.g.
        # spiral-notebook headers or border ornaments) are decorative banners.
        if not str(record.get("caption") or "").strip():
            if height > 0 and height <= 140 and width / height >= 7.5:
                continue
            if width > 0 and width <= 140 and height / width >= 7.5:
                continue
        kept.append(record)
    return kept


def extract_figures(
    doc,
    figure_dir: Path,
    out: Path,
    args,
    first_page: int = 1,
    last_page: int | None = None,
) -> list[dict]:
    """Crop embedded raster images. Vector diagrams are not captured yet.

    Figure ids are page-local (`p0004-f01`) so a filter change on page 9 cannot
    shift the ids of figures on page 4. The pipeline prefixes them with the
    book slug before they reach SQLite.
    """
    records: list[dict] = []
    seen: dict[tuple, int] = {}
    total = 0
    last_page = doc.page_count if last_page is None else min(last_page, doc.page_count)
    limit_reached = False

    for page_number in range(max(1, first_page), last_page + 1):
        if limit_reached:
            break
        try:
            page = doc[page_number - 1]
        except Exception:
            continue
        used: set[tuple[int, int, int, int]] = set()
        candidates: list[tuple[object, int]] = []

        for image in page.get_images(full=True):
            xref = int(image[0])
            try:
                rects = page.get_image_rects(xref)
            except Exception:
                continue

            for item in rects:
                rect = item[0] if isinstance(item, tuple) else item
                if rect.width < 80 or rect.height < 60:
                    continue
                # A scanned book is one image per page. That is the page image,
                # not a figure crop; cropping it again adds hundreds of MB.
                page_area = float(page.rect.width) * float(page.rect.height)
                if (
                    page_area > 0
                    and (float(rect.width) * float(rect.height)) / page_area >= 0.85
                ):
                    continue
                # Running-header ornaments / chapter motifs are decoration.
                if (
                    float(rect.y1) <= float(page.rect.height) * 0.12
                    and rect.width <= 120
                    and rect.height <= 80
                ):
                    continue
                candidates.append((rect, xref))

        # Reading order: top to bottom, then left to right.
        candidates.sort(
            key=lambda item: (round(float(item[0].y0)), round(float(item[0].x0)))
        )
        local = 0

        for rect, xref in candidates:
            key = (page_number, round(rect.x0), round(rect.y0), xref)
            if key in used:
                continue
            used.add(key)

            # The same image repeated on many pages is decoration (logo, border).
            shape = (round(rect.width), round(rect.height), xref)
            seen[shape] = seen.get(shape, 0) + 1
            if seen[shape] > max(6, doc.page_count // 10):
                continue

            if total >= args.max_figures:
                emit(
                    event="warn",
                    page=page_number,
                    code="figure_limit",
                    message=f"stopped after {args.max_figures} figures",
                )
                limit_reached = True
                break

            local += 1
            total += 1
            name = f"p{page_number:04d}-f{local:02d}"
            path = figure_dir / f"{name}.png"
            try:
                fig_dpi = recommended_figure_dpi(page, rect, args.figure_dpi)
                pixmap = page.get_pixmap(clip=rect, dpi=fig_dpi, alpha=False)
                pixmap.save(path)
            except Exception as exc:
                log(f"figure {name} failed: {exc}")
                continue

            records.append(
                {
                    "figure_id": name,
                    "page": page_number,
                    "path": f"figures/{name}.png",
                    "bbox": [
                        round(float(rect.x0), 1),
                        round(float(rect.y0), 1),
                        round(float(rect.x1), 1),
                        round(float(rect.y1), 1),
                    ],
                    "width": pixmap.width,
                    "height": pixmap.height,
                    "xref": xref,
                    "caption": None,
                    "ai_generated": False,
                }
            )

    # The manifest is written once by `_finalize` after decorative filtering so
    # rejected crops never remain listed after their PNGs are pruned.
    return records


# ---------------------------------------------------------------------- main


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(prog="lore_extract")
    sub = parser.add_subparsers(dest="command", required=True)

    probe = sub.add_parser("probe", help="report interpreter and dependency status")
    probe.set_defaults(func=cmd_probe)

    extract = sub.add_parser("extract", help="extract a PDF into a book folder")
    extract.add_argument("--source", "--pdf", dest="source", required=True)
    extract.add_argument("--out", required=True)
    extract.add_argument(
        "--checkpoint",
        default=None,
        help="persistent checkpoint JSON path outside the staging folder",
    )
    extract.add_argument(
        "--title", default=None, help="display title for book.md and meta.json"
    )
    extract.add_argument(
        "--material-type",
        default="book",
        help="material type (worksheet, workbook, answer-key, handout, book) used for layout triage",
    )
    extract.add_argument("--first-page", type=int, default=None)
    extract.add_argument("--last-page", type=int, default=None)
    extract.add_argument("--dpi", type=int, default=140)
    extract.add_argument("--ocr-dpi", type=int, default=300)
    extract.add_argument("--figure-dpi", type=int, default=170)
    extract.add_argument("--max-pages", type=int, default=5000)
    extract.add_argument("--max-figures", type=int, default=5000)
    extract.add_argument(
        "--extractor",
        default="auto",
        choices=["auto", "pymupdf", "docling"],
        help="auto uses Docling when it is installed, otherwise PyMuPDF + Tesseract",
    )
    extract.add_argument(
        "--device",
        default="auto",
        choices=["auto", "cpu", "cuda"],
        help="Docling inference device",
    )
    extract.add_argument(
        "--table-mode",
        default="accurate",
        choices=["accurate", "fast"],
        help="Docling TableFormer mode",
    )
    extract.add_argument(
        "--ocr-engine",
        default="auto",
        choices=["auto", "rapidocr", "rapidocr-torch", "tesseract"],
        help="OCR engine inside Docling; auto keeps Docling's own default",
    )
    extract.add_argument(
        "--tesseract",
        default=None,
        help="Tesseract binary for Docling OCR (auto-detected)",
    )
    extract.add_argument(
        "--tessdata", default=None, help="tessdata folder for Docling's Tesseract OCR"
    )
    extract.add_argument(
        "--docling-batch", type=int, default=32, help="pages per Docling conversion"
    )
    extract.add_argument("--no-page-images", dest="page_images", action="store_false")
    extract.add_argument("--no-figures", dest="figures", action="store_false")
    extract.add_argument("--no-ocr", dest="ocr", action="store_false")
    extract.add_argument(
        "--ocr-confidence",
        action=argparse.BooleanOptionalAction,
        default=True,
        help="use Tesseract TSV for OCR geometry and confidence; disable to use PyMuPDF's OCR text layer",
    )
    extract.add_argument(
        "--ocr-psm", type=int, default=3, help="Tesseract page segmentation mode"
    )
    extract.add_argument("--ocr-language", default="deu+eng")
    extract.set_defaults(page_images=True, figures=True, ocr=True)
    extract.set_defaults(func=cmd_extract)

    return parser


def main(argv: list[str] | None = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)
    return args.func(args)


if __name__ == "__main__":
    raise SystemExit(main())
