"""Two-sided formula-loss preflight for born-digital and scanned STEM PDF pages.

The detector deliberately requires evidence on both sides:

1. the source page contains clear math signals (math fonts, math characters,
   or clusters of small glyph-like vector outlines outside figures), and
2. the extracted text lost a meaningful share of the source math content
   (empty/short Docling formula items, low numeric retention, or low math
   symbol retention outside figures), or a scanned STEM page shows equation
   cues together with low OCR confidence / garbled math symbols.

Clean humanities and worksheet pages stay out of triage because they lack a
real math source signal and their numeric/symbol content survives.
"""

from __future__ import annotations

import re
import statistics
import unicodedata
from dataclasses import dataclass

MATH_FONT_TOKENS = (
    "cmmi",
    "cmsy",
    "cmex",
    "cambriamath",
    "stix",
    "mtex",
    "symbol",
    "euclid",
    "latinmodernmath",
)

# Math symbol inventory. Dashes, section signs and standalone degree marks are
# deliberately not counted as math symbols (they are ordinary prose punctuation
# in German history and worksheets).
MATH_CHARS = frozenset(
    "∑∫√∞≈≠≤≥±×÷∂∇∈∉∀∃→↔⇒⇔∝∠⊥∥"
    "αβγδεζηθλμνξπρστυφχψωΔΣΠΩ"
)
VECTOR_MATH_CHARS = MATH_CHARS | frozenset("=+<>^_")
NON_MATH_PUNCT = frozenset("–—§")

_NUM_RE = re.compile(r"(?<![\w.])\d+(?:[.,]\d+)?(?![\w.])")
_TOKEN_RE = re.compile(r"[a-zäöüß]{3,}|\d+(?:[.,]\d+)?", re.IGNORECASE)
_LATEX_RE = re.compile(
    r"\\\((?:.|\n)*?\\\)|\$(?:.|\n)*?\$|\\frac|\\begin|\\sum|\\int"
)
_EQUATION_CUE_RE = re.compile(
    r"\\\((?:.|\n)*?\\\)|\\\[(?:.|\n)*?\\\]"
    r"|\\frac|\\sqrt|\\sum|\\int|\\lim"
    r"|\b(?:sin|cos|tan|lim|log|exp)\s*(?:\(|[0-9θxαβπ])"
    r"|=\s*[-+()]?\s*\d"
    r"|\d\s*[=+\-×÷^]\s*\d"
    r"|[A-Za-zα-ωΑ-Ω]\s*=\s*(?:[A-Za-zα-ωΑ-Ω](?![A-Za-zα-ωΑ-Ω0-9])|\d)"
    r"|[∞∑∫√∂∇]"
)


@dataclass(frozen=True)
class FormulaPageSignals:
    source_math: bool
    math_font: bool
    math_char_signal: bool
    vector_glyph_runs: int
    vector_glyphs_in_runs: int
    math_symbols_raw: int
    math_symbols_extracted: int
    numeric_retention: float
    symbol_retention: float
    lexical_coverage: float
    latex_markers_extracted: int
    formula_loss: bool
    empty_formula_items: int = 0
    short_formula_items: int = 0
    equation_cues: int = 0
    garbled_symbol_ratio: float = 0.0
    ocr_low_confidence: bool = False
    scanned_stem_branch: bool = False


def _normalize(text: str) -> str:
    return unicodedata.normalize("NFKC", text or "")


def count_math_chars(text: str) -> int:
    normalized = _normalize(text)
    return sum(
        1
        for ch in normalized
        if ch in MATH_CHARS or 0x1D400 <= ord(ch) <= 0x1D7FF
    )


def has_math_font(font_names: list[str] | tuple[str, ...] | str) -> bool:
    if isinstance(font_names, str):
        fonts = font_names.lower()
    else:
        fonts = " ".join(str(name) for name in font_names).lower()
    return any(token in fonts for token in MATH_FONT_TOKENS)


def _figure_contains(
    rect: tuple[float, float, float, float],
    figure_bboxes: list[tuple[float, float, float, float]] | None,
) -> bool:
    if not figure_bboxes:
        return False
    x0, y0, x1, y1 = rect
    cx, cy = (x0 + x1) / 2.0, (y0 + y1) / 2.0
    area = max(0.0, x1 - x0) * max(0.0, y1 - y0)
    for fx0, fy0, fx1, fy1 in figure_bboxes:
        if fx0 <= cx <= fx1 and fy0 <= cy <= fy1:
            return True
        overlap_w = max(0.0, min(x1, fx1) - max(x0, fx0))
        overlap_h = max(0.0, min(y1, fy1) - max(y0, fy0))
        if area > 0.0 and overlap_w * overlap_h >= 0.5 * area:
            return True
    return False


def vector_glyph_clusters(
    drawings: list[dict],
    page_width: float = 612.0,
    page_height: float = 792.0,
    *,
    font_height: float = 10.0,
    figure_bboxes: list[tuple[float, float, float, float]] | None = None,
) -> tuple[int, int]:
    """Return `(run_count, glyphs_in_runs)` for glyph-like vector outlines.

    Only small filled/thin-stroked paths with glyph-like heights relative to the
    page's median font height are eligible. Paths inside figure bboxes are
    ignored, and runs need horizontal baseline alignment of at least four
    glyphs. Charts, rules, bullets and table borders do not form such runs.
    """
    font_height = max(4.0, float(font_height or 10.0))
    min_height = 0.35 * font_height
    max_height = 2.2 * font_height
    max_width = 4.0 * font_height
    max_stroke = 0.30 * font_height
    glyphs: list[tuple[float, float, float, float]] = []
    for drawing in drawings or []:
        try:
            rect = drawing.get("rect")
            if rect is None or len(rect) != 4:
                continue
            x0, y0, x1, y1 = (float(value) for value in rect)
            width = x1 - x0
            height = y1 - y0
            kind = str(drawing.get("type") or "")
            stroke = float(drawing.get("width") or 0.0)
            items = drawing.get("items") or []
        except (TypeError, ValueError, AttributeError):
            continue
        if not items:
            continue
        if not (min_height <= height <= max_height):
            continue
        if not (0.12 * font_height <= width <= max_width):
            continue
        if stroke < 0.0 or stroke > max_stroke:
            continue
        if "f" not in kind and not ("s" in kind and 0.0 < stroke <= max_stroke):
            continue
        if "f" not in kind and "s" not in kind:
            continue
        if _figure_contains((x0, y0, x1, y1), figure_bboxes):
            continue
        glyphs.append((x0, y0, x1, y1))
    if not glyphs:
        return 0, 0

    y_tolerance = max(1.2, 0.30 * font_height)
    gap_tolerance = max(1.5 * font_height, page_width * 0.025)
    lines: list[dict] = []
    for x0, y0, x1, y1 in sorted(glyphs, key=lambda box: ((box[1] + box[3]) / 2, box[0])):
        center_y = (y0 + y1) / 2.0
        matched = False
        for line in reversed(lines):
            if abs(line["y"] - center_y) <= y_tolerance:
                line["boxes"].append((x0, x1, center_y, y1 - y0))
                line["y"] = (
                    line["y"] * (len(line["boxes"]) - 1) + center_y
                ) / len(line["boxes"])
                matched = True
                break
            if line["y"] < center_y - y_tolerance:
                break
        if not matched:
            lines.append(
                {"y": center_y, "boxes": [(x0, x1, center_y, y1 - y0)]}
            )

    runs = 0
    in_runs = 0
    for line in lines:
        boxes = sorted(line["boxes"])
        current = [boxes[0]]
        for previous, nxt in zip(boxes, boxes[1:]):
            gap = nxt[0] - previous[1]
            if -0.15 * font_height <= gap <= gap_tolerance:
                current.append(nxt)
            else:
                if len(current) >= 4 and _baseline_aligned(current, y_tolerance):
                    runs += 1
                    in_runs += len(current)
                current = [nxt]
        if len(current) >= 4 and _baseline_aligned(current, y_tolerance):
            runs += 1
            in_runs += len(current)
    return runs, in_runs


def _baseline_aligned(
    boxes: list[tuple[float, float, float, float]], tolerance: float
) -> bool:
    centers = [box[2] for box in boxes]
    return max(centers) - min(centers) <= tolerance


def _numeric_tokens(text: str) -> set[str]:
    normalized = _normalize(text)
    return {match.group(0) for match in _NUM_RE.finditer(normalized)}


def _lexical_tokens(text: str) -> set[str]:
    normalized = _normalize(text).lower()
    return set(_TOKEN_RE.findall(normalized))


def _math_symbol_counts(text: str) -> dict[str, int]:
    normalized = _normalize(text)
    counts: dict[str, int] = {}
    for index, ch in enumerate(normalized):
        if ch in NON_MATH_PUNCT:
            continue
        if ch == "°":
            previous = normalized[index - 1] if index > 0 else ""
            if previous.isdigit():
                counts[ch] = counts.get(ch, 0) + 1
            continue
        if ch in VECTOR_MATH_CHARS:
            counts[ch] = counts.get(ch, 0) + 1
    return counts


def _equation_cue_count(text: str) -> int:
    normalized = _normalize(text)
    return len(_EQUATION_CUE_RE.findall(normalized))


def _garbled_symbol_ratio(text: str) -> float:
    compact = [ch for ch in _normalize(text) if not ch.isspace()]
    if not compact:
        return 0.0
    garbled = sum(
        1
        for ch in compact
        if ch == "\ufffd"
        or ch in "$\\{}~|^_"
        or (0xE000 <= ord(ch) <= 0xF8FF)
    )
    return garbled / len(compact)


def analyze_formula_loss(
    raw_text: str,
    extracted_text: str,
    font_names: list[str] | tuple[str, ...] | str = (),
    drawings: list[dict] | None = None,
    page_width: float = 612.0,
    page_height: float = 792.0,
    *,
    figure_bboxes: list[tuple[float, float, float, float]] | None = None,
    font_height: float = 10.0,
    empty_formula_items: int = 0,
    short_formula_items: int = 0,
    ocr_confidence: float | None = None,
    ocr_confidence_p10: float | None = None,
    ocr_low_conf_char_ratio: float | None = None,
    is_ocr_page: bool = False,
) -> FormulaPageSignals:
    raw_text = raw_text or ""
    extracted_text = extracted_text or ""
    empty_formula_items = max(0, int(empty_formula_items or 0))
    short_formula_items = max(0, int(short_formula_items or 0))
    figure_boxes = [
        tuple(float(value) for value in box)
        for box in (figure_bboxes or [])
        if len(box) == 4
    ]

    raw_len = max(len(raw_text), 1)
    raw_math_hits = count_math_chars(raw_text)
    raw_math_distinct = len({ch for ch in raw_text if ch in MATH_CHARS})
    math_font = has_math_font(font_names)
    math_char_signal = (
        (raw_math_hits / raw_len) * 1000.0 >= 6.0 or raw_math_distinct >= 3
    )
    runs, in_runs = vector_glyph_clusters(
        drawings or [],
        page_width,
        page_height,
        font_height=font_height,
        figure_bboxes=figure_boxes,
    )
    vector_signal = runs >= 6 and in_runs >= 24

    raw_symbols = _math_symbol_counts(raw_text)
    extracted_symbols = _math_symbol_counts(extracted_text)
    math_symbols_raw = sum(raw_symbols.values())
    math_symbols_extracted = sum(extracted_symbols.values())
    if math_symbols_raw:
        matched_symbols = sum(
            min(count, extracted_symbols.get(ch, 0))
            for ch, count in raw_symbols.items()
        )
        symbol_retention = matched_symbols / math_symbols_raw
    else:
        symbol_retention = 1.0

    raw_numbers = _numeric_tokens(raw_text)
    extracted_numbers = _numeric_tokens(extracted_text)
    numeric_retention = (
        len(raw_numbers & extracted_numbers) / len(raw_numbers)
        if raw_numbers
        else 1.0
    )

    raw_lexical = _lexical_tokens(raw_text)
    extracted_lexical = _lexical_tokens(extracted_text)
    lexical_coverage = (
        len(raw_lexical & extracted_lexical) / len(raw_lexical)
        if raw_lexical
        else 1.0
    )

    latex_markers = len(_LATEX_RE.findall(extracted_text))
    equation_cues = _equation_cue_count(extracted_text)
    garbled_ratio = _garbled_symbol_ratio(extracted_text)
    confidence = None
    if ocr_confidence is not None:
        confidence = float(ocr_confidence)
        if confidence > 1.5:
            confidence /= 100.0
    p10 = None
    if ocr_confidence_p10 is not None:
        p10 = float(ocr_confidence_p10)
        if p10 > 1.5:
            p10 /= 100.0
    low_confidence = bool(
        (confidence is not None and confidence < 0.85)
        or (p10 is not None and p10 < 0.62)
        or (
            ocr_low_conf_char_ratio is not None
            and float(ocr_low_conf_char_ratio) > 0.08
        )
    )
    confidence_signal = low_confidence or garbled_ratio >= 0.04
    scanned_stem_branch = bool(
        (is_ocr_page or not raw_text.strip())
        and (
            empty_formula_items >= 1
            or (short_formula_items >= 1 and confidence_signal)
            or (
                equation_cues >= 2
                and confidence_signal
                and (len(extracted_text.strip()) >= 80 or empty_formula_items >= 1)
            )
        )
    )

    source_math = bool(
        math_font
        or math_char_signal
        or vector_signal
        or scanned_stem_branch
    )
    inline_vector_loss = bool(
        vector_signal
        and latex_markers == 0
        and math_symbols_extracted < max(4.0, in_runs * 0.05)
    )
    loss_signal = bool(
        empty_formula_items >= 1
        or numeric_retention < 0.75
        or (math_symbols_raw > 0 and symbol_retention < 0.60)
        or scanned_stem_branch
        or inline_vector_loss
    )
    formula_loss = bool(source_math and loss_signal)

    return FormulaPageSignals(
        source_math=source_math,
        math_font=bool(math_font),
        math_char_signal=bool(math_char_signal),
        vector_glyph_runs=runs,
        vector_glyphs_in_runs=in_runs,
        math_symbols_raw=math_symbols_raw,
        math_symbols_extracted=math_symbols_extracted,
        numeric_retention=round(numeric_retention, 4),
        symbol_retention=round(symbol_retention, 4),
        lexical_coverage=round(lexical_coverage, 4),
        latex_markers_extracted=latex_markers,
        formula_loss=formula_loss,
        empty_formula_items=empty_formula_items,
        short_formula_items=short_formula_items,
        equation_cues=equation_cues,
        garbled_symbol_ratio=round(garbled_ratio, 4),
        ocr_low_confidence=low_confidence,
        scanned_stem_branch=scanned_stem_branch,
    )


def page_image_bboxes(page) -> list[tuple[float, float, float, float]]:
    """Return raster image bboxes on a page, for figure exclusion."""
    try:
        infos = page.get_image_info() or []
    except Exception:
        return []
    boxes: list[tuple[float, float, float, float]] = []
    for info in infos:
        bbox = info.get("bbox") if isinstance(info, dict) else None
        if not bbox or len(bbox) != 4:
            continue
        try:
            box = tuple(float(value) for value in bbox)
        except (TypeError, ValueError):
            continue
        if box[2] > box[0] and box[3] > box[1]:
            boxes.append(box)
    return boxes


def _page_font_sizes(page) -> tuple[list[str], float]:
    fonts: list[str] = []
    sizes: list[float] = []
    try:
        fonts = [str(entry[3]) for entry in page.get_fonts() if len(entry) > 3]
    except Exception:
        fonts = []
    try:
        data = page.get_text("dict")
        for block in data.get("blocks", []) or []:
            for line in block.get("lines", []) or []:
                for span in line.get("spans", []) or []:
                    if str(span.get("text") or "").strip():
                        size = float(span.get("size") or 0.0)
                        if size >= 4.0:
                            sizes.append(size)
    except Exception:
        sizes = []
    median_size = statistics.median(sizes) if sizes else 10.0
    return fonts, float(median_size)


def _text_outside_figures(
    page,
    raw_text: str,
    figure_bboxes: list[tuple[float, float, float, float]] | None,
) -> str:
    if not figure_bboxes:
        return raw_text
    try:
        data = page.get_text("dict")
    except Exception:
        return raw_text
    kept: list[str] = []
    for block in data.get("blocks", []) or []:
        for line in block.get("lines", []) or []:
            for span in line.get("spans", []) or []:
                text = str(span.get("text") or "")
                if not text:
                    continue
                box = span.get("bbox") or []
                try:
                    rect = tuple(float(value) for value in box)
                except (TypeError, ValueError):
                    kept.append(text)
                    continue
                if len(rect) == 4 and _figure_contains(rect, figure_bboxes):
                    continue
                kept.append(text)
    joined = " ".join(kept).strip()
    return joined or raw_text


def page_formula_signals(
    page,
    extracted_text: str,
    *,
    figure_bboxes: list[tuple[float, float, float, float]] | None = None,
    empty_formula_items: int = 0,
    short_formula_items: int = 0,
    ocr_confidence: float | None = None,
    ocr_confidence_p10: float | None = None,
    ocr_low_conf_char_ratio: float | None = None,
    is_ocr_page: bool = False,
) -> FormulaPageSignals:
    """Inspect one PyMuPDF page and return its formula-loss signals."""
    try:
        raw_text = page.get_text("text") or ""
    except Exception:
        raw_text = ""
    fonts, font_height = _page_font_sizes(page)
    page_width = float(getattr(page.rect, "width", 612.0) or 612.0)
    page_height = float(getattr(page.rect, "height", 792.0) or 792.0)
    boxes = list(figure_bboxes or [])
    for box in page_image_bboxes(page):
        if box not in boxes:
            boxes.append(box)
    outside_raw = _text_outside_figures(page, raw_text, boxes)

    math_font = has_math_font(fonts)
    raw_len = max(len(outside_raw), 1)
    raw_math_hits = count_math_chars(outside_raw)
    raw_math_distinct = len({ch for ch in outside_raw if ch in MATH_CHARS})
    text_signal = (
        math_font
        or (raw_math_hits / raw_len) * 1000.0 >= 6.0
        or raw_math_distinct >= 3
    )
    drawings: list[dict] = []
    if not text_signal:
        try:
            drawings = page.get_cdrawings() or []
        except Exception:
            drawings = []
    return analyze_formula_loss(
        outside_raw,
        extracted_text,
        fonts,
        drawings,
        page_width,
        page_height,
        figure_bboxes=boxes,
        font_height=font_height,
        empty_formula_items=empty_formula_items,
        short_formula_items=short_formula_items,
        ocr_confidence=ocr_confidence,
        ocr_confidence_p10=ocr_confidence_p10,
        ocr_low_conf_char_ratio=ocr_low_conf_char_ratio,
        is_ocr_page=is_ocr_page,
    )
