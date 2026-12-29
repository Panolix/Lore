"""Orientation preflight for scanned PDF pages.

Tesseract OSD reliably detects 90/180/270-degree page rotations on rendered
scans, but Docling/RapidOCR layout detection can fail badly on a sideways page.
This module detects rotated scanned pages and lets the extractor rotate them
before Docling and PyMuPDF rendering run. Born-digital pages and text pages are
skipped, so clean PDFs pay no OCR cost.
"""

from __future__ import annotations

import os
import re
import subprocess
import tempfile
from collections.abc import Callable
from pathlib import Path

_OSD_ROTATE = re.compile(r"^\s*Rotate:\s*(\d+)\s*$", re.MULTILINE)
_OSD_CONFIDENCE = re.compile(
    r"^\s*Orientation confidence:\s*([0-9]+(?:\.[0-9]+)?)\s*$", re.MULTILINE
)

DEFAULT_OSD_DPI = 200
DEFAULT_MIN_CONFIDENCE = 3.0
MIN_NATIVE_TEXT_CHARS = 40
DEFAULT_DESKEW_DPI = 150
DEFAULT_DESKEW_MIN_ANGLE = 1.5
DEFAULT_DESKEW_MAX_ANGLE = 12.0
DEFAULT_DESKEW_MIN_RATIO = 1.25


def enabled() -> bool:
    value = os.environ.get("LORE_DISABLE_ORIENTATION_PREFLIGHT", "").strip().lower()
    return value not in {"1", "true", "yes", "on"}


def deskew_enabled() -> bool:
    """Small-angle deskew is opt-in after the Exp3 verification A/B showed
    mixed OCR results on tilted pages (see docs/FINDINGS_AND_EXPERIMENTS.md)."""
    value = os.environ.get("LORE_ENABLE_DESKEW", "").strip().lower()
    return value in {"1", "true", "yes", "on"}


def estimate_skew_angle(
    gray,
    *,
    min_angle: float = DEFAULT_DESKEW_MIN_ANGLE,
    max_angle: float = DEFAULT_DESKEW_MAX_ANGLE,
    min_ratio: float = DEFAULT_DESKEW_MIN_RATIO,
) -> float:
    """Return the clockwise rotation (degrees) that deskews a scanned page.

    Uses a projection-profile variance check: crisp text lines produce strong
    peaks in the row-darkness histogram, which blur when a page is tilted.
    The search is coarse-to-fine over +-max_angle, and only returns an angle
    when it lies in the small-angle band and its peak variance is clearly
    higher than the upright profile (guards tables/graphics from false deskew).
    """
    import numpy as np
    from PIL import Image

    arr = np.asarray(gray, dtype=np.float32)
    if arr.ndim != 2 or min(arr.shape) < 24:
        return 0.0
    height, width = arr.shape
    target_width = 520
    if width > target_width:
        target_height = max(1, int(round(height * target_width / width)))
        image = Image.fromarray(arr.astype(np.uint8)).resize(
            (target_width, target_height), Image.Resampling.BILINEAR
        )
    else:
        image = Image.fromarray(arr.astype(np.uint8))

    def profile_variance(angle: float) -> float:
        rotated = image.rotate(
            angle, resample=Image.Resampling.BILINEAR, fillcolor=255
        )
        pixels = np.asarray(rotated, dtype=np.float32)
        threshold = min(180.0, float(np.percentile(pixels, 35)))
        rows = (pixels < threshold).sum(axis=1)
        return float(rows.var())

    baseline = profile_variance(0.0)
    if baseline <= 0.0:
        return 0.0
    candidates: list[tuple[float, float]] = [(baseline, 0.0)]
    coarse_steps = int(round(max_angle))
    for step in range(-coarse_steps, coarse_steps + 1):
        angle = float(step)
        if step == 0:
            continue
        candidates.append((profile_variance(angle), angle))
    best_variance, best_angle = max(candidates)
    for offset in (-0.75, -0.5, -0.25, 0.25, 0.5, 0.75):
        angle = best_angle + offset
        if abs(angle) > max_angle + 0.25:
            continue
        candidates.append((profile_variance(angle), angle))
    best_variance, best_angle = max(candidates)
    if abs(best_angle) < min_angle or abs(best_angle) > max_angle:
        return 0.0
    if best_variance / baseline < min_ratio:
        return 0.0
    return round(best_angle, 2)


def detect_page_skews(
    doc,
    first_page: int,
    last_page: int,
    *,
    dpi: int = DEFAULT_DESKEW_DPI,
    min_angle: float = DEFAULT_DESKEW_MIN_ANGLE,
    max_angle: float = DEFAULT_DESKEW_MAX_ANGLE,
    min_ratio: float = DEFAULT_DESKEW_MIN_RATIO,
    skip_pages: set[int] | None = None,
    log: Callable[[str], None] | None = None,
) -> dict[int, float]:
    """Detect small-angle skew on scanned pages that still need OCR.

    Returns clockwise correction angles keyed by 1-based page number. Pages
    handled by 90/180/270 rotation preflight are skipped, as are born-digital
    pages and pages with no embedded images.
    """
    if not deskew_enabled():
        return {}
    try:
        import numpy as np
    except Exception:
        return {}
    skipped = set(skip_pages or ())
    skews: dict[int, float] = {}
    failures: list[int] = []
    for page_number in range(max(1, first_page), min(last_page, doc.page_count) + 1):
        if page_number in skipped:
            continue
        try:
            page = doc[page_number - 1]
            if len((page.get_text("text") or "").strip()) >= MIN_NATIVE_TEXT_CHARS:
                continue
            if not page.get_images(full=True):
                continue
            pixmap = page.get_pixmap(dpi=dpi, colorspace="gray", alpha=False)
            gray = np.frombuffer(pixmap.samples, dtype=np.uint8).reshape(
                pixmap.height, pixmap.width
            )
            angle = estimate_skew_angle(
                gray,
                min_angle=min_angle,
                max_angle=max_angle,
                min_ratio=min_ratio,
            )
            if abs(angle) >= min_angle:
                skews[page_number] = angle
        except Exception:
            failures.append(page_number)
            continue
    if failures and log is not None:
        listed = ", ".join(str(page) for page in failures[:8])
        suffix = "..." if len(failures) > 8 else ""
        log(f"deskew detection failed on pages {listed}{suffix}")
    return skews


def _deskew_pixmap_to_png(page, angle: float, dpi: int = 200) -> tuple[int, int, bytes]:
    """Render a page, rotate the bitmap by `angle`, and return PNG bytes."""
    import io

    from PIL import Image

    pixmap = page.get_pixmap(dpi=dpi, colorspace="rgb", alpha=False)
    image = Image.frombytes("RGB", (pixmap.width, pixmap.height), pixmap.samples)
    rotated = image.rotate(
        angle, resample=Image.Resampling.BICUBIC, expand=False, fillcolor=(255, 255, 255)
    )
    buffer = io.BytesIO()
    rotated.save(buffer, format="PNG")
    return pixmap.width, pixmap.height, buffer.getvalue()


def apply_doc_deskews(doc, skews: dict[int, float]) -> None:
    """Replace skewed pages in an open PyMuPDF document with deskewed bitmaps."""
    if not skews:
        return
    for page_number, angle in sorted(skews.items()):
        if not (1 <= page_number <= doc.page_count):
            continue
        page = doc[page_number - 1]
        _w, _h, png = _deskew_pixmap_to_png(page, angle)
        width = float(page.rect.width)
        height = float(page.rect.height)
        doc.delete_page(page_number - 1)
        new_page = doc.new_page(pno=page_number - 1, width=width, height=height)
        new_page.insert_image(new_page.rect, stream=png)


def parse_osd_result(stdout: str) -> tuple[int, float]:
    """Return (clockwise correction, confidence) from tesseract OSD.

    Tesseract's `Rotate:` field is the clockwise correction to apply to make
    the page upright (verified on the sideways cold-smoke page 6: `Rotate: 90`
    fixed the page when added to the PDF page rotation).
    """
    rotate_match = _OSD_ROTATE.search(stdout or "")
    confidence_match = _OSD_CONFIDENCE.search(stdout or "")
    if not rotate_match or not confidence_match:
        return 0, 0.0
    rotate = int(rotate_match.group(1)) % 360
    if rotate not in {0, 90, 180, 270}:
        return 0, 0.0
    try:
        confidence = float(confidence_match.group(1))
    except ValueError:
        return 0, 0.0
    return rotate, confidence


def format_rotations(rotations: dict[int, int]) -> str:
    return ",".join(
        f"{page}:{rotation}" for page, rotation in sorted(rotations.items())
    )


def parse_rotations(value: str) -> dict[int, int]:
    rotations: dict[int, int] = {}
    for item in (value or "").split(","):
        item = item.strip()
        if not item:
            continue
        page_text, _, rotation_text = item.partition(":")
        try:
            page = int(page_text)
            rotation = int(rotation_text) % 360
        except ValueError:
            continue
        if page > 0 and rotation in {90, 180, 270}:
            rotations[page] = rotation
    return rotations


def detect_page_rotations(
    doc,
    first_page: int,
    last_page: int,
    tesseract: str | None,
    tessdata: Path | None,
    *,
    dpi: int = DEFAULT_OSD_DPI,
    min_confidence: float = DEFAULT_MIN_CONFIDENCE,
    log: Callable[[str], None] | None = None,
) -> dict[int, int]:
    """Detect clockwise rotations for low-text scanned pages in the range."""
    if not enabled() or not tesseract or tessdata is None:
        return {}
    tessdata = Path(tessdata)
    if not (tessdata / "osd.traineddata").is_file():
        return {}
    rotations: dict[int, int] = {}
    osd_failures: list[int] = []
    for page_number in range(max(1, first_page), min(last_page, doc.page_count) + 1):
        try:
            page = doc[page_number - 1]
            if len((page.get_text("text") or "").strip()) >= MIN_NATIVE_TEXT_CHARS:
                continue
            if not page.get_images(full=True):
                continue
            pixmap = page.get_pixmap(dpi=dpi, colorspace="gray")
            handle, image_path = tempfile.mkstemp(prefix="lore-osd-", suffix=".png")
            os.close(handle)
            try:
                pixmap.save(image_path)
                completed = subprocess.run(
                    [
                        tesseract,
                        image_path,
                        "stdout",
                        "--tessdata-dir",
                        str(tessdata),
                        "-l",
                        "osd",
                        "--psm",
                        "0",
                    ],
                    capture_output=True,
                    text=True,
                    timeout=90,
                    check=False,
                    **(
                        {"creationflags": subprocess.CREATE_NO_WINDOW}
                        if os.name == "nt"
                        and hasattr(subprocess, "CREATE_NO_WINDOW")
                        else {}
                    ),
                )
            finally:
                try:
                    os.unlink(image_path)
                except OSError:
                    pass
            if completed.returncode != 0:
                osd_failures.append(page_number)
                continue
            rotate, confidence = parse_osd_result(completed.stdout)
            if rotate in {90, 180, 270} and confidence >= min_confidence:
                rotations[page_number] = rotate
        except Exception:
            osd_failures.append(page_number)
            continue
    if osd_failures and log is not None:
        listed = ", ".join(str(page) for page in osd_failures[:8])
        suffix = "..." if len(osd_failures) > 8 else ""
        log(f"orientation OSD failed or was unreadable on pages {listed}{suffix}")
    return rotations


def rotate_doc_pages(doc, rotations: dict[int, int]) -> None:
    """Apply clockwise rotations to an open PyMuPDF document in memory."""
    for page_number, rotation in sorted(rotations.items()):
        if 1 <= page_number <= doc.page_count:
            page = doc[page_number - 1]
            page.set_rotation((int(page.rotation) + rotation) % 360)


def reorder_two_column_blocks(blocks: list[dict], page_width: float) -> list[dict]:
    """Order a rotated page's two-column blocks left column first, then right.

    Only applies when the geometry shows two clean non-overlapping x clusters
    with a gutter and no block spanning the gutter. Ambiguous layouts keep the
    original Docling order.
    """
    if len(blocks) < 4 or page_width <= 0:
        return blocks
    items: list[tuple[float, float, float, float, int, dict]] = []
    for index, block in enumerate(blocks):
        bbox = block.get("bbox") or []
        if len(bbox) != 4:
            return blocks
        try:
            x0, y0, x1, y1 = (float(value) for value in bbox)
        except (TypeError, ValueError):
            return blocks
        if x1 <= x0 or y1 <= y0:
            return blocks
        items.append((x0, y0, x1, y1, index, block))
    min_gap = max(4.0, page_width * 0.01)
    intervals = sorted(((x0, x1) for x0, _, x1, _, _, _ in items))
    segments: list[list[float]] = []
    for x0, x1 in intervals:
        if not segments or x0 > segments[-1][1] + min_gap:
            segments.append([x0, x1])
        else:
            segments[-1][1] = max(segments[-1][1], x1)
    if len(segments) != 2:
        return blocks
    left_end, right_start = segments[0][1], segments[1][0]
    left: list[tuple[float, float, int, dict]] = []
    right: list[tuple[float, float, int, dict]] = []
    for x0, y0, x1, _, index, block in items:
        crosses_gutter = x0 < right_start and x1 > left_end
        if crosses_gutter:
            return blocks
        if x1 <= left_end + 0.5:
            left.append((y0, x0, index, block))
        elif x0 >= right_start - 0.5:
            right.append((y0, x0, index, block))
        else:
            return blocks
    if not left or not right:
        return blocks
    left.sort(key=lambda item: (item[0], item[1], item[2]))
    right.sort(key=lambda item: (item[0], item[1], item[2]))
    return [item[3] for item in left] + [item[3] for item in right]


def write_rotated_pdf(source: Path, rotations: dict[int, int], target: Path) -> bool:
    """Write a rotated copy of a PDF for the Docling worker."""
    if not rotations:
        return False
    try:
        try:
            import pymupdf  # type: ignore
        except ImportError:
            import fitz as pymupdf  # type: ignore
        with pymupdf.open(str(source)) as doc:
            rotate_doc_pages(doc, rotations)
            doc.save(str(target))
        return True
    except Exception:
        return False


def write_oriented_pdf(
    source: Path,
    rotations: dict[int, int],
    skews: dict[int, float],
    target: Path,
) -> bool:
    """Write a PDF copy with rotations and small-angle deskewed pages applied."""
    if not rotations and not skews:
        return False
    if not skews:
        return write_rotated_pdf(source, rotations, target)
    try:
        try:
            import pymupdf  # type: ignore
        except ImportError:
            import fitz as pymupdf  # type: ignore
        with pymupdf.open(str(source)) as doc:
            out = pymupdf.open()
            try:
                for index in range(doc.page_count):
                    page_number = index + 1
                    if page_number in skews:
                        _w, _h, png = _deskew_pixmap_to_png(
                            doc[index], skews[page_number]
                        )
                        new_page = out.new_page(
                            width=float(doc[index].rect.width),
                            height=float(doc[index].rect.height),
                        )
                        new_page.insert_image(new_page.rect, stream=png)
                        continue
                    out.insert_pdf(doc, from_page=index, to_page=index)
                    if page_number in rotations:
                        out[-1].set_rotation(
                            (int(out[-1].rotation) + int(rotations[page_number])) % 360
                        )
                out.save(str(target))
            finally:
                out.close()
        return True
    except Exception:
        return False
