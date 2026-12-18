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
# so the hyphen is real and must not be swallowed ("Staats- und", "oder", ...).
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
    }
)

# Productive hyphenated adjective pairs ("deutsch-französisch", ...). These
# are commonly split after the hyphen across a line; joining them would invent
# a word.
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

_NEWLINE_HYPHEN = re.compile(
    r"([A-Za-zÄÖÜäöüß0-9]+)-[ \t]*\n[ \t]*([A-Za-zÄÖÜäöüß0-9]+)"
)
_SPACE_HYPHEN = re.compile(r"([A-Za-zÄÖÜäöüß]+)- +([A-Za-zÄÖÜäöüß]+)")


def _is_compound_adjective(left: str, right: str) -> bool:
    return left.lower() in COMPOUND_ADJECTIVES or right.lower() in COMPOUND_ADJECTIVES


def _join_newline_break(match: re.Match[str]) -> str:
    left, right = match.group(1), match.group(2)
    if right[0].isupper() or right.lower() in COORDINATING_RIGHT:
        return f"{left}-{right}"
    if _is_compound_adjective(left, right):
        return f"{left}-{right}"
    return left + right


def _join_space_break(match: re.Match[str]) -> str:
    left, right = match.group(1), match.group(2)
    if right.lower() in COORDINATING_RIGHT:
        return f"{left}- {right}"
    if right[0].isupper():
        # "DDR- Bürgern", "EU- Zone" -> "DDR-Bürgern", "EU-Zone"
        return f"{left}-{right}"
    if _is_compound_adjective(left, right):
        return f"{left}-{right}"
    return left + right


def join_soft_hyphenation(text: str) -> str:
    """Repair line-break hyphen artifacts without touching real compounds.

    Examples:
        ``En- de`` -> ``Ende``; ``Zusammen- wachsen`` -> ``Zusammenwachsen``;
        ``Pots-\\ndamer`` -> ``Potsdamer``;
        ``Staats- und`` stays; ``Baden-\\nWürttemberg`` stays hyphenated;
        ``DDR- Bürgern`` -> ``DDR-Bürgern``.
    """
    if not text or ("-" not in text and "\u00ad" not in text):
        return text
    text = text.replace("\u00ad", "")
    text = _NEWLINE_HYPHEN.sub(_join_newline_break, text)
    text = _SPACE_HYPHEN.sub(_join_space_break, text)
    return text
