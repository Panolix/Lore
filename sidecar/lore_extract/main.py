"""Lore extraction sidecar.

Speaks JSONL on stdout, writes files, keeps no state.

    python -m lore_extract probe
    python -m lore_extract extract --pdf book.pdf --out out/ [--dpi 140]
"""

from __future__ import annotations

import argparse
import csv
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
import time
from pathlib import Path


def emit(**payload) -> None:
    sys.stdout.write(json.dumps(payload, ensure_ascii=False) + "\n")
    sys.stdout.flush()


def log(message: str) -> None:
    print(message, file=sys.stderr, flush=True)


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
    locations makes OCR work without manual setup.
    """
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
        candidates.extend([Path("/usr/bin/tesseract"), Path("/usr/local/bin/tesseract")])

    for candidate in candidates:
        if candidate.is_file():
            os.environ["PATH"] = (
                f"{candidate.parent}{os.pathsep}" + os.environ.get("PATH", "")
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
        dirs.append(Path.home() / "Library" / "Application Support" / "Lore" / "tessdata")
    else:
        data = os.environ.get("XDG_DATA_HOME")
        dirs.append((Path(data) if data else Path.home() / ".local" / "share") / "lore" / "tessdata")

    dirs.append(Path(tesseract).resolve().parent / "tessdata")

    unique: list[Path] = []
    for directory in dirs:
        if directory not in unique:
            unique.append(directory)
    return unique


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
        )
    except Exception:  # noqa: BLE001
        return set()
    if proc.returncode != 0:
        return set()
    lines = [line.strip() for line in proc.stdout.splitlines() if line.strip()]
    return {line for line in lines[1:] if re.fullmatch(r"[A-Za-z0-9_]+", line)}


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
    except Exception:  # noqa: BLE001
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


def pymupdf_version(module) -> str:
    version = getattr(module, "__version__", None)
    if version:
        return str(version)
    doc = getattr(module, "__doc__", "") or ""
    return doc.strip().splitlines()[0] if doc.strip() else "unknown"


def normalize(text: str) -> str:
    return re.sub(r"\s+", " ", text).strip().lower()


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
    )
    return 0


# ------------------------------------------------------------------- text


def page_blocks(page, textpage=None) -> tuple[list[dict], list[float]]:
    """Text blocks with size and bold hints. Returns (blocks, span_sizes)."""
    data = page.get_text("dict", textpage=textpage) if textpage is not None else page.get_text("dict")
    blocks: list[dict] = []
    sizes: list[float] = []

    for raw in data.get("blocks", []):
        if raw.get("type") != 0:
            continue

        parts: list[str] = []
        max_size = 0.0
        bold = False

        for line in raw.get("lines", []):
            for span in line.get("spans", []):
                text = span.get("text", "")
                if not text.strip():
                    continue
                parts.append(text)
                size = float(span.get("size", 0.0))
                sizes.append(size)
                max_size = max(max_size, size)
                if int(span.get("flags", 0)) & 16:
                    bold = True

        text = " ".join(parts).strip()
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

    return blocks, sizes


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
    unit_mentions = len(re.findall(r"(?im)^unit\s+[0-9a-z]\b", page_text))
    overview_markers = sum(
        marker in page_text.lower() for marker in ("skills file", "grammar file", "dictionary")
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
        if re.match(r"^unit\s+[0-9a-z]\b", lower) and len(words) <= 8:
            level = 1
        elif lower.startswith(("grammar file", "skills file", "dictionary", "wordbank")) and len(
            words
        ) <= 8:
            level = 1
        elif re.match(r"^part\s+[a-c]\b", lower) and len(words) <= 5:
            level = 2
        elif re.match(r"^gf\s+\d", lower) and len(words) <= 12:
            level = 2
        elif re.match(r"^\d{1,2}\.\d{1,2}\s+[A-Z]", text) and 2 <= len(words) <= 10:
            level = 2
        elif re.match(r"^\d{1,2}\s+[A-Z].{2,60}$", text) and 2 <= len(words) <= 8:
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


def detect_printed_page(blocks: list[dict], page_height: float) -> str | None:
    """Find a standalone page number at the top or bottom of the page.

    Scanned books often have no PDF page labels, so the number printed on the
    page is the only reliable citation. OCR may attach punctuation; accept a
    short number-ish token in the margin.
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
        if re.fullmatch(r"\d{1,4}", text):
            candidates.append(text)
            continue
        if re.fullmatch(r"[^\w]{0,3}\d{1,4}[^\w]{0,3}", text):
            match = re.search(r"\d{1,4}", text)
            if match:
                candidates.append(match.group(0))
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
            )

        proc = run(language)
        if proc.returncode != 0 and language != "eng":
            proc = run("eng")
        if proc.returncode != 0:
            return None, None

        return _ocr_blocks_from_rows(parse_tesseract_tsv(proc.stdout), dpi)
    except Exception:  # noqa: BLE001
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
    lines: dict[tuple[int, int, int], list[tuple[float, float, str, float, float]]] = {}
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
            (left, top, text, width, height)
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
    paragraphs: dict[tuple[int, int], list[tuple[int, list[float], str, float]]] = {}

    def add_segment(line: int, words: list[tuple[float, float, str, float, float]]) -> None:
        if not words:
            return
        left = min(word[0] for word in words)
        top = min(word[1] for word in words)
        right = max(word[0] + word[3] for word in words)
        bottom = max(word[1] + word[4] for word in words)
        text = " ".join(word[2] for word in words)
        paragraphs.setdefault((block, paragraph), []).append(
            (line, [left, top, right, bottom], text, bottom - top)
        )

    for (block, paragraph, line), words in lines.items():
        words.sort(key=lambda word: word[0])
        current: list[tuple[float, float, str, float, float]] = []
        for word in words:
            if current and word[0] - (current[-1][0] + current[-1][3]) > gap_threshold:
                add_segment(line, current)
                current = []
            current.append(word)
        add_segment(line, current)

    def split_point(segments: list[tuple[int, list[float], str, float]]) -> float | None:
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
        run: list[tuple[int, list[float], str, float]] = []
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
    lines: list[tuple[int, list[float], str, float]], scale: float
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
    return {
        "text": text,
        "bbox": [round(value * scale, 1) for value in bbox],
        "size": round(statistics.median(line[3] for line in lines) * scale, 1),
        "bold": False,
    }


# ------------------------------------------------------------------ extract


def cmd_extract(args: argparse.Namespace) -> int:
    pdf = Path(args.pdf).expanduser().resolve()
    out = Path(args.out).expanduser().resolve()

    # Keep a malformed command from asking Tesseract for a 20,000 dpi page.
    args.dpi = max(72, min(args.dpi, 600))
    args.ocr_dpi = max(150, min(args.ocr_dpi, 600))
    args.ocr_psm = max(1, min(args.ocr_psm, 13))
    args.figure_dpi = max(72, min(args.figure_dpi, 600))

    if not pdf.is_file():
        emit(event="error", message=f"PDF not found: {pdf}")
        return 2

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

    try:
        return _extract(args, pdf, out, doc, started)
    except Exception as exc:  # noqa: BLE001
        emit(event="error", message=f"{type(exc).__name__}: {exc}")
        return 5
    finally:
        doc.close()


def _extract(args, pdf: Path, out: Path, doc, started: float) -> int:
    source_pages = doc.page_count
    if source_pages > args.max_pages:
        emit(
            event="error",
            message=(
                f"PDF has {source_pages} pages; the configured limit is {args.max_pages}. "
                "Raise --max-pages if this is intentional."
            ),
        )
        return 6
    first_page = max(1, args.first_page or 1)
    last_page = min(source_pages, args.last_page or source_pages)
    if last_page < first_page:
        emit(event="error", message="the page range is empty")
        return 7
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
    log(
        f"extracting pages {first_page}-{last_page} ({pages_total}) from {pdf.name}"
    )

    # The outline is often the best structure a PDF has; keep it even when the
    # font-size heuristics guessed wrong.
    try:
        outline = [
            {"level": int(item[0]), "title": str(item[1]), "page": int(item[2])}
            for item in doc.get_toc(simple=True)
        ]
    except Exception:  # noqa: BLE001
        outline = []

    pages: list[dict] = []
    all_sizes: list[float] = []
    rendered = 0
    ocr_pages = 0
    tesseract = find_tesseract()
    ocr_available = tesseract is not None
    ocr_warned = False
    ocr_tessdata: Path | None = None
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
                f"using '{ocr_language}'. Run scripts/fetch-tessdata.ps1 to add German."
            )
            emit(
                event="warn",
                page=None,
                code="ocr_language_missing",
                message=(
                    f"OCR language '{args.ocr_language}' is not installed; "
                    f"using '{ocr_language}'. German umlauts and ß will be unreliable."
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

    for index, page in enumerate(doc, start=1):
        if index < first_page or index > last_page:
            continue
        blocks, sizes = page_blocks(page)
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
                    except Exception as exc:  # noqa: BLE001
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
        except Exception:  # noqa: BLE001
            printed_page = None
        printed_from_pdf = bool(printed_page)
        if not printed_page:
            printed_page = detect_printed_page(blocks, float(page.rect.height))

        pages.append(
            {
                "page": index,
                "printed_page": printed_page or None,
                "printed_from_pdf": printed_from_pdf,
                "ocr_confidence": ocr_confidence,
                "ocr_dpi": ocr_page_dpi,
                "blocks": blocks,
                "width": round(float(page.rect.width), 1),
                "height": round(float(page.rect.height), 1),
                "ocr": ocr_used,
            }
        )

        if args.page_images:
            pixmap = page.get_pixmap(dpi=args.dpi, alpha=False)
            pixmap.save(page_dir / f"page-{index:04d}.png")
            rendered += 1

        emit(event="progress", page=index - first_page + 1, total=pages_total)

    body_size = statistics.median(all_sizes) if all_sizes else 10.0
    margins = repeated_margins(pages, pages_total)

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
        # overwrite a real PDF page label (roman front matter, custom labels).
        for page in pages:
            if page.get("printed_from_pdf"):
                continue
            printed = int(page["page"]) + page_offset
            page["printed_page"] = str(printed) if printed > 0 else None

    title = args.title or (doc.metadata or {}).get("title") or pdf.stem
    author = (doc.metadata or {}).get("author") or None

    parts: list[str] = [f"# {title}\n"]
    block_rows: list[str] = []
    page_labels: list[dict] = []
    total_chars = 0
    needs_ocr = 0
    removed_margins: dict[str, int] = {}

    for page in pages:
        index = page["page"]
        ocr = bool(page.get("ocr"))
        tier = 1 if ocr else 0
        tool = "pymupdf ocr" if ocr else f"pymupdf {version}"
        kept: list[dict] = []
        page_chars = 0
        page_parts: list[str] = [f"\n<!-- lore:page {index} -->\n"]
        # Font sizes from Tesseract are not layout information. Treat OCR pages
        # as body text so OCR noise cannot become hundreds of headings; the
        # chunker still finds exercises from numbered text.
        classifications = (
            classify_ocr_blocks(page["blocks"])
            if ocr
            else classify_blocks(page["blocks"], body_size)
        )

        for block, (heading, level) in zip(page["blocks"], classifications):
            key = normalize(block["text"])
            if key in margins:
                removed_margins[key] = removed_margins.get(key, 0) + 1
                continue

            block["heading"] = heading
            block["level"] = level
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

        if page_chars < 40:
            needs_ocr += 1
            emit(
                event="warn",
                page=index,
                code="no_text",
                message=f"only {page_chars} characters on page {index}",
            )

        for order, block in enumerate(kept, start=1):
            block_rows.append(
                json.dumps(
                    {
                        "block_id": f"p{index:04d}_b{order:03d}",
                        "page": index,
                        "printed_page": page.get("printed_page"),
                        "type": "heading" if block["heading"] else "paragraph",
                        "bbox": block["bbox"],
                        "reading_order": order,
                        "text": block["text"],
                        "size": block["size"],
                        "bold": block["bold"],
                        "level": block["level"],
                        "tier": tier,
                        "tool": tool,
                        "confidence": 1.0,
                    },
                    ensure_ascii=False,
                )
            )

        page_labels.append(
            {
                "page": index,
                "printed_page": page.get("printed_page"),
                "printed_from_pdf": page.get("printed_from_pdf", False),
                "chars": page_chars,
                "needs_ocr": page_chars < 40,
                "ocr": ocr,
                "ocr_confidence": page.get("ocr_confidence"),
                "ocr_dpi": page.get("ocr_dpi"),
                "width": page["width"],
                "height": page["height"],
                "blocks": len(kept),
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

    (out / "book.md").write_text("".join(parts), encoding="utf-8")
    # blocks.jsonl is the canonical layout record; page labels and per-page
    # stats live in meta.json so there is no second copy of the text.
    (out / "blocks.jsonl").write_text("\n".join(block_rows) + "\n", encoding="utf-8")

    figures = 0
    if args.figures:
        figures = extract_figures(doc, figure_dir, out, args)

    duration_ms = int((time.perf_counter() - started) * 1000)
    meta = {
        "title": title,
        "author": author,
        "pages": pages_total,
        "source_pages": source_pages,
        "first_page": first_page,
        "last_page": last_page,
        "chars": total_chars,
        "needs_ocr": needs_ocr,
        "ocr_pages": ocr_pages,
        "ocr_backend": "tesseract" if ocr_pages else None,
        "figures": figures,
        "body_size": round(float(body_size), 1),
        "source": pdf.name,
        "source_sha256": sha256_file(pdf),
        "extractor": "pymupdf",
        "tool": f"pymupdf {version}",
        "dpi": args.dpi,
        "page_images": rendered,
        "ocr_dpi": args.ocr_dpi,
        "ocr_language": ocr_language,
        "ocr_language_available": ocr_language_available,
        "ocr_tessdata": str(ocr_tessdata) if ocr_tessdata else None,
        "page_offset": page_offset,
        "outline": outline,
        "page_labels": page_labels,
        "duration_ms": duration_ms,
        "extracted_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
    }
    (out / "meta.json").write_text(
        json.dumps(meta, indent=2, ensure_ascii=False), encoding="utf-8"
    )

    emit(
        event="done",
        pages=pages_total,
        chars=total_chars,
        images=rendered,
        figures=figures,
        needs_ocr=needs_ocr,
        ocr_pages=ocr_pages,
        title=title,
        markdown="book.md",
        duration_ms=duration_ms,
        tool=f"pymupdf {version}",
    )
    return 0


def extract_figures(doc, figure_dir: Path, out: Path, args) -> int:
    """Crop embedded raster images. Vector diagrams are not captured yet.

    Figure ids are page-local (`p0004-f01`) so a filter change on page 9 cannot
    shift the ids of figures on page 4. The pipeline prefixes them with the
    book slug before they reach SQLite.
    """
    records: list[dict] = []
    seen: dict[tuple, int] = {}
    total = 0

    for page_number, page in enumerate(doc, start=1):
        used: set[tuple[int, int, int, int]] = set()
        candidates: list[tuple[object, int]] = []

        for image in page.get_images(full=True):
            xref = int(image[0])
            try:
                rects = page.get_image_rects(xref)
            except Exception:  # noqa: BLE001
                continue

            for item in rects:
                rect = item[0] if isinstance(item, tuple) else item
                if rect.width < 80 or rect.height < 60:
                    continue
                # A scanned book is one image per page. That is the page image,
                # not a figure crop; cropping it again adds hundreds of MB.
                page_area = float(page.rect.width) * float(page.rect.height)
                if page_area > 0 and (float(rect.width) * float(rect.height)) / page_area >= 0.85:
                    continue
                candidates.append((rect, xref))

        # Reading order: top to bottom, then left to right.
        candidates.sort(key=lambda item: (round(float(item[0].y0)), round(float(item[0].x0))))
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
                break

            local += 1
            total += 1
            name = f"p{page_number:04d}-f{local:02d}"
            path = figure_dir / f"{name}.png"
            try:
                pixmap = page.get_pixmap(clip=rect, dpi=args.figure_dpi, alpha=False)
                pixmap.save(path)
            except Exception as exc:  # noqa: BLE001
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

    (out / "figures.json").write_text(
        json.dumps(records, indent=2, ensure_ascii=False), encoding="utf-8"
    )
    return len(records)


# ---------------------------------------------------------------------- main


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(prog="lore_extract")
    sub = parser.add_subparsers(dest="command", required=True)

    probe = sub.add_parser("probe", help="report interpreter and dependency status")
    probe.set_defaults(func=cmd_probe)

    extract = sub.add_parser("extract", help="extract a PDF into a book folder")
    extract.add_argument("--pdf", required=True)
    extract.add_argument("--out", required=True)
    extract.add_argument("--title", default=None, help="display title for book.md and meta.json")
    extract.add_argument("--first-page", type=int, default=None)
    extract.add_argument("--last-page", type=int, default=None)
    extract.add_argument("--dpi", type=int, default=140)
    extract.add_argument("--ocr-dpi", type=int, default=300)
    extract.add_argument("--figure-dpi", type=int, default=170)
    extract.add_argument("--max-pages", type=int, default=5000)
    extract.add_argument("--max-figures", type=int, default=5000)
    extract.add_argument("--no-page-images", dest="page_images", action="store_false")
    extract.add_argument("--no-figures", dest="figures", action="store_false")
    extract.add_argument("--no-ocr", dest="ocr", action="store_false")
    extract.add_argument(
        "--ocr-confidence",
        action=argparse.BooleanOptionalAction,
        default=True,
        help="use Tesseract TSV for OCR geometry and confidence; disable to use PyMuPDF's OCR text layer",
    )
    extract.add_argument("--ocr-psm", type=int, default=3, help="Tesseract page segmentation mode")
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
