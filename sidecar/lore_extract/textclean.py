"""Small, dependency-free text cleanup helpers shared by the extractors.

Layout models and OCR layers often turn a word broken at a line end into
``Wort- wort`` or ``Wort-\\nwort`` instead of keeping the word together. Joining
those soft breaks fixes search tokens and readability, while real German
coordinating compounds (``Staats- und``, ``in- und ausländisch``) and proper
hyphenated names (``Baden-Württemberg``, ``DDR-Bürgern``) must stay intact.
"""

from __future__ import annotations

import re

# After a hyphenated break these lowercase words begin a new coordinated part,
# so the hyphen is real and must not be swallowed ("Staats- und", "pre- and").
COORDINATING_RIGHT = frozenset(
    {
        "und",
        "oder",
        "bis",
        "bzw",
        "sowie",
        "wie",
        "als",
        "vom",
        "zum",
        "zur",
        "and",
        "or",
        "to",
        "nor",
    }
)

# Productive hyphenated adjective pairs and common German/English prefixes
# ("deutsch-französisch", "self-control", "NS-Regime", "DDR-Bürgern").
COMPOUND_ADJECTIVES = frozenset(
    {
        "deutsch",
        "sowjetisch",
        "amerikanisch",
        "britisch",
        "französisch",
        "polnisch",
        "englisch",
        "russisch",
        "tschechisch",
        "österreichisch",
        "israelisch",
        "arabisch",
        "jüdisch",
        "westdeutsch",
        "ostdeutsch",
    }
)

COMPOUND_PREFIXES = frozenset(
    {
        "self",
        "well",
        "non",
        "multi",
        "cross",
        "mid",
        "pre",
        "post",
        "anti",
        "long",
        "short",
        "two",
        "high",
        "low",
        "ns",
        "us",
        "eu",
        "ddr",
        "brd",
        "spd",
        "cdu",
        "csu",
        "fdp",
        "sed",
    }
)

_NEWLINE_HYPHEN = re.compile(
    r"([A-Za-zÄÖÜäöüß0-9]+)-[ \t]*\n[ \t]*([A-Za-zÄÖÜäöüß0-9]+)"
)
_SPACE_HYPHEN = re.compile(r"([A-Za-zÄÖÜäöüß]{2,})- +([A-Za-zÄÖÜäöüß]{2,})")
_GERMAN_ORDINAL_DATE = re.compile(
    r"\b(\d{1,2})\.(Januar|Februar|März|Maerz|April|Mai|Juni|Juli|August|"
    r"September|Oktober|November|Dezember)\b"
)
# ASCII bell/control chars (excluding \t, \n, \r) and Unicode Private Use Area
# glyphs (e.g. \x07, \ue101, \ue102 icon bullets in publisher PDFs).
_CONTROL_AND_PUA = re.compile(r"[\x00-\x08\x0b\x0c\x0e-\x1f\ue000-\uf8ff]+")
_MULTI_HSPACE = re.compile(r"[ \t]{2,}")
# Common OCR confusion in English textbook scans where pronoun "I" is read as "|".
# Restricted strictly to non-table lines and followed by unambiguous English verbs/auxiliaries.
_OCR_PIPE_PRONOUN = re.compile(
    r"(?:(?<=^)|(?<=[\s(\"'“‘]))\|(?=\s+(?:"
    r"am|was|were|have|had|will|would|can|could|shall|should|shouldn['’]t|"
    r"couldn['’]t|wouldn['’]t|won['’]t|can['’]t|don['’]t|didn['’]t|haven['’]t|"
    r"do|did|know|knew|think|thought|want|wanted|wonder|wondered|ask|asked|"
    r"like|liked|need|needed|feel|felt|hope|hoped|mean|meant|believe|wish|"
    r"guess|suppose|remember|used|got|went|saw|made|said|told|arrived|"
    r"just|really|always|never|also|still|often|only"
    r")\b)"
)


def _is_compound_adjective(left: str, right: str) -> bool:
    ll = left.lower()
    rl = right.lower()
    return ll in COMPOUND_ADJECTIVES or rl in COMPOUND_ADJECTIVES


def _join_newline_break(match: re.Match[str]) -> str:
    left, right = match.group(1), match.group(2)
    if right[0].isupper() or right.lower() in COORDINATING_RIGHT:
        return f"{left}-{right}"
    # Avoid blocking legitimate German wraps like "Deutsch-\nland" or
    # "anti-\nfaschistisch" when the right half is a lowercase continuation.
    if left.lower() in COMPOUND_ADJECTIVES and right.lower() in COMPOUND_ADJECTIVES:
        return f"{left}-{right}"
    return left + right


def _join_space_break(match: re.Match[str]) -> str:
    left, right = match.group(1), match.group(2)
    if right.lower() in COORDINATING_RIGHT:
        return f"{left}- {right}"
    if right[0].isupper():
        # "DDR- Bürgern", "EU- Zone" -> "DDR-Bürgern", "EU-Zone"
        return f"{left}-{right}"
    if _is_compound_adjective(left, right) or left.lower() in COMPOUND_PREFIXES:
        return f"{left}-{right}"
    return left + right


def fix_ordinal_date_spacing(text: str) -> str:
    """Restore missing spaces after German ordinal day dots (``17.Juli`` -> ``17. Juli``)."""
    if not text or "." not in text:
        return text
    return _GERMAN_ORDINAL_DATE.sub(r"\1. \2", text)


def collapse_repeated_table_cells(cells: list[str], min_len: int = 16) -> list[str]:
    """Blank adjacent identical long cells created by merged-cell OCR/layout tables."""
    if len(cells) < 2:
        return cells
    out: list[str] = []
    prev_norm: str | None = None
    for cell in cells:
        norm = re.sub(r"\s+", " ", cell.strip())
        if prev_norm is not None and len(norm) >= min_len and norm == prev_norm:
            out.append("")
        else:
            out.append(cell)
            prev_norm = norm
    return out


def strip_pdf_artifacts(text: str) -> str:
    """Remove non-printing control chars and Private Use Area icon glyphs from text."""
    if not text or not _CONTROL_AND_PUA.search(text):
        return text
    cleaned_lines: list[str] = []
    for line in text.split("\n"):
        if _CONTROL_AND_PUA.search(line):
            line = _CONTROL_AND_PUA.sub(" ", line)
            line = _MULTI_HSPACE.sub(" ", line).strip()
        cleaned_lines.append(line)
    return "\n".join(cleaned_lines)


def fix_ocr_pipe_pronoun(text: str) -> str:
    """Repair ``|`` misread for English pronoun ``I`` outside Markdown table rows."""
    if not text or "|" not in text:
        return text
    lines: list[str] = []
    for line in text.split("\n"):
        stripped = line.lstrip()
        # Never modify Markdown table rows (`| col1 | col2 |`).
        if stripped.startswith("| ") and line.count("|") >= 2 and stripped.rstrip().endswith("|"):
            lines.append(line)
        else:
            lines.append(_OCR_PIPE_PRONOUN.sub("I", line))
    return "\n".join(lines)


def join_soft_hyphenation(text: str) -> str:
    """Repair line-break hyphen artifacts without touching real compounds.

    Examples:
        ``En- de`` -> ``Ende``; ``Zusammen- wachsen`` -> ``Zusammenwachsen``;
        ``Pots-\\ndamer`` -> ``Potsdamer``;
        ``Staats- und`` stays; ``Baden-\\nWürttemberg`` stays hyphenated;
        ``DDR- Bürgern`` -> ``DDR-Bürgern``; ``pre- and`` stays.
    """
    if not text:
        return text
    text = strip_pdf_artifacts(text)
    if "-" in text or "\u00ad" in text:
        text = text.replace("\u00ad", "")
        text = _NEWLINE_HYPHEN.sub(_join_newline_break, text)
        text = _SPACE_HYPHEN.sub(_join_space_break, text)
    text = fix_ordinal_date_spacing(text)
    text = fix_ocr_pipe_pronoun(text)
    return text
