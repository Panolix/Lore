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

# Additional German/English function words that follow a suspended hyphen
# ("Vor- statt Nachteile", "mit- ohne Risiko") ONLY when an explicit space
# follows the hyphen (`- `). Do NOT merge these into COORDINATING_RIGHT:
# newline wraps such as "da-\nmit", "ent-\ngegen", "da-\nfür", "Werk-\nstatt",
# "an-\nstatt", "ab-\nsondern" must still join into single words.
SPACE_COORDINATING_RIGHT = frozenset(
    {
        "statt",
        "anstatt",
        "beziehungsweise",
        "respektive",
        "ohne",
        "gegen",
        "für",
        "aber",
        "sondern",
        "nicht",
        "versus",
        "vs",
        "mit",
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

# Preserve productive compounds ("self-\ncontrol") except for known closed
# forms split at that exact syllable boundary. Broader prefixes
# ("anti-", "eu-", "pre-") would damage real wraps such as "anti-\nfaschistisch".
NEWLINE_PRESERVED_PREFIXES = frozenset({"self", "well"})
_CLOSED_WRAPS = frozenset(
    {
        "selfish",
        "selfishly",
        "selfishness",
        "selfless",
        "selflessly",
        "selflessness",
        "selfsame",
        "wellness",
        "wellspring",
        "wellsprings",
        "wellhead",
        "wellheads",
        "sowie",
    }
)

_NEWLINE_HYPHEN = re.compile(
    r"([A-Za-zÄÖÜäöüß0-9]+)-[ \t]*\r?\n[ \t]*([A-Za-zÄÖÜäöüß0-9]+)"
)
_SPACE_HYPHEN = re.compile(r"([A-Za-zÄÖÜäöüß0-9]{2,})- +([A-Za-zÄÖÜäöüß0-9]{2,})")
# A Unicode soft hyphen at the end of a wrapped line is a pure break hint:
# "pass\u00ad\nive" must join to "passive", not leave "pass\nive".
_SOFT_HYPHEN_BREAK = re.compile(r"\u00ad[ \t]*\r?\n[ \t]*")
# Some PDF text layers use a discretionary hyphen even for the retained
# hyphen in coordinated compounds. Span joining may already have flattened
# the newline to a space, or removed it entirely.
_SOFT_COORDINATION = re.compile(
    r"\b([A-Za-zÄÖÜäöüß]{3,})\u00ad[ \t]*(?:\r?\n[ \t]*)?"
    r"(?=(?:und|oder)\b[ \t]+[A-ZÄÖÜ])"
)
# Inflectional endings productive German compound adjectives take. Used to
# recognise "deutsch-\nfranzösischen" as a compound, not as a wrapped word.
_ADJECTIVE_INFLECTIONS = frozenset(
    {
        "",
        "e",
        "en",
        "er",
        "es",
        "em",
        "ern",
        "ere",
        "eren",
        "erer",
        "eres",
        "erem",
    }
)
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
# Vocabulary/dictionary lines with IPA transcriptions use "|" as an entry
# separator ("Frühstück | have breakfast"); do not treat that as pronoun "I".
_IPA_ENTRY = re.compile(r"\[[^\]]{2,40}\]")
_OCR_PIPE_PRONOUN = re.compile(
    r"(?:(?<=^)|(?<=[\s(\"'“‘]))\|(?=(?:['’](?:m|ve|ll|d)\b)|\s+(?:"
    r"am|was|were|have|had|will|would|can|could|shall|should|shouldn['’]t|"
    r"couldn['’]t|wouldn['’]t|won['’]t|can['’]t|don['’]t|didn['’]t|haven['’]t|"
    r"do|did|know|knew|think|thought|want|wanted|wonder|wondered|ask|asked|"
    r"like|liked|love|loved|enjoy|hate|need|needed|feel|felt|hope|hoped|"
    r"mean|meant|believe|wish|guess|suppose|remember|used|got|went|saw|made|"
    r"said|told|arrived|study|studied|speak|spoke|live|lived|read|write|wrote|"
    r"learn|learned|play|played|work|worked|watch|watched|use|listen|start|"
    r"finish|try|help|meet|see|hear|call|talk|visit|"
    r"just|really|always|never|also|still|often|only"
    r")\b)"
)
# InDesign/BPB-style German PDFs often omit the hyphen character from the text
# layer at line breaks ("Entnazifizie\nrung" -> "Entnazifizie rung",
# "Einig\nkeit" -> "Einig keit"). Only join strictly bound German suffixes that
# cannot stand alone as normal words, and exclude short function words on the left.
_BOUND_SUFFIX_BREAK = re.compile(
    r"\b([A-Za-zÄÖÜäöüß]{3,})(?:[ \t]|\r?\n)("
    r"igkeit|keiten|heiten|schaft|schaften|tion|tionen|sion|sionen|"
    r"lichkeit|lichkeiten|keit|heit|ung|ungen|tät|taet|ismus|ismen|nis|nisse|nissen|"
    r"ieren|ierte|ierten|iertem|ierter|lich|liche|lichen|lichem|licher|"
    r"isch|ische|ischen|ischem|ischer|mern"
    r")\b"
)
_BOUND_RUNG_BREAK = re.compile(
    r"\b([A-Za-zÄÖÜäöüß]{4,}(?:ie|e|ä|a|o|u))(?:[ \t]|\r?\n)(rung|rungen)\b"
)
_NON_STEM_LEFT = frozenset(
    {
        "der",
        "die",
        "das",
        "den",
        "dem",
        "des",
        "einer",
        "eines",
        "einem",
        "einen",
        "und",
        "oder",
        "aber",
        "doch",
        "auch",
        "noch",
        "nur",
        "schon",
        "sehr",
        "nicht",
        "ohne",
        "über",
        "unter",
        "nach",
        "vor",
        "für",
        "mit",
        "von",
        "vom",
        "zum",
        "zur",
        "bei",
        "aus",
        "auf",
        "wie",
        "was",
        "wer",
        "als",
        "bis",
        "war",
        "ist",
        "sind",
        "hat",
        "the",
        "and",
        "for",
        "one",
        "some",
        "more",
        "this",
        "that",
        "have",
        "were",
        "make",
        "take",
        "give",
        "come",
        "from",
        "with",
        "into",
        "each",
        "like",
        "every",
        "above",
        "below",
        "endung",
        "silbe",
        "suffix",
        "wort",
        "wörter",
        "form",
        "formen",
        "bilde",
        "ergänze",
        "white",
        "black",
        "upper",
        "lower",
    }
)
_KNOWN_SPLIT_PROPER = (
    (re.compile(r"\bBran[ \t]+den[ \t]+burg\b"), "Brandenburg"),
    (re.compile(r"\bBranden[ \t]+burg\b"), "Brandenburg"),
    (re.compile(r"\bMecklen[ \t]+burg\b"), "Mecklenburg"),
    (re.compile(r"\bVorpom[ \t]+mern\b"), "Vorpommern"),
)


def _is_compound_adjective_form(word: str) -> bool:
    w = word.lower()
    if w in COMPOUND_ADJECTIVES:
        return True
    return any(
        w.startswith(adj) and w[len(adj) :] in _ADJECTIVE_INFLECTIONS
        for adj in COMPOUND_ADJECTIVES
    )


def _is_compound_adjective(left: str, right: str) -> bool:
    return _is_compound_adjective_form(left) or _is_compound_adjective_form(right)


def _join_newline_break(match: re.Match[str]) -> str:
    left, right = match.group(1), match.group(2)
    if left[-1].isdigit() or right[0].isdigit():
        return f"{left}-{right}"
    if right.islower() and (left + right).lower() in _CLOSED_WRAPS:
        return left + right
    # A wrapped line can hide the space after a coordination hyphen:
    # "Staats-\nund" -> "Staats- und", "pre-\nand" -> "pre- and". Require a
    # word-like left side so hyphenated names such as "Ot-\nto" join instead.
    if right.lower() in COORDINATING_RIGHT and (len(left) >= 3 or left[:1].islower()):
        return f"{left}- {right}"
    if right[0].isupper():
        return f"{left}-{right}"
    # Avoid blocking legitimate German wraps like "Deutsch-\nland" or
    # "Zusammen-\narbeit" when the right half is a lowercase continuation.
    if _is_compound_adjective_form(left) and _is_compound_adjective_form(right):
        return f"{left}-{right}"
    if left.lower() in NEWLINE_PRESERVED_PREFIXES:
        return f"{left}-{right}"
    return left + right


def _join_space_break(match: re.Match[str]) -> str:
    left, right = match.group(1), match.group(2)
    if left[-1].isdigit() or right[0].isdigit():
        return f"{left}-{right}"
    if right.islower() and (left + right).lower() in _CLOSED_WRAPS:
        return left + right
    if right.lower() in COORDINATING_RIGHT or right.lower() in SPACE_COORDINATING_RIGHT:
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
    """Repair ``|`` misread for English pronoun ``I`` outside tables and IPA entries."""
    if not text or "|" not in text:
        return text
    lines: list[str] = []
    for line in text.split("\n"):
        stripped = line.lstrip()
        # Never modify Markdown table rows (`| col1 | col2 |`) or IPA glossary lines.
        if (
            stripped.startswith("| ")
            and line.count("|") >= 2
            and stripped.rstrip().endswith("|")
        ) or _IPA_ENTRY.search(line):
            lines.append(line)
        else:
            lines.append(_OCR_PIPE_PRONOUN.sub("I", line))
    return "\n".join(lines)


def _join_bound_suffix(match: re.Match[str]) -> str:
    left, right = match.group(1), match.group(2)
    if left.lower() in _NON_STEM_LEFT:
        return match.group(0)
    return left + right


def fix_zero_hyphen_breaks(text: str) -> str:
    """Repair German words split by spaces or newlines when a PDF omits line-break hyphens."""
    if not text or (" " not in text and "\t" not in text and "\n" not in text):
        return text
    for pattern, replacement in _KNOWN_SPLIT_PROPER:
        text = pattern.sub(replacement, text)
    text = _BOUND_SUFFIX_BREAK.sub(_join_bound_suffix, text)
    text = _BOUND_RUNG_BREAK.sub(_join_bound_suffix, text)
    return text


_UNICODE_HYPHENS = str.maketrans(
    {
        "\u2010": "-",  # hyphen
        "\u2011": "-",  # non-breaking hyphen
    }
)
# Only convert U+2212 (minus sign) to ASCII hyphen when it immediately ends a
# wrapped word at a line break, preserving inline math/unit minus signs.
_LINEBREAK_MINUS = re.compile(r"(?<=[^\W\d_])\u2212(?=[ \t]*\r?\n)")
_LIGATURES = str.maketrans(
    {
        "ﬀ": "ff",
        "ﬁ": "fi",
        "ﬂ": "fl",
        "ﬃ": "ffi",
        "ﬄ": "ffl",
        "ﬅ": "st",
        "ﬆ": "st",
    }
)


_FORMULA_SYMBOLS = {
    "alpha": "α",
    "beta": "β",
    "gamma": "γ",
    "delta": "δ",
    "Delta": "Δ",
    "epsilon": "ε",
    "theta": "θ",
    "lambda": "λ",
    "mu": "μ",
    "nu": "ν",
    "pi": "π",
    "rho": "ρ",
    "sigma": "σ",
    "tau": "τ",
    "phi": "φ",
    "omega": "ω",
    "Omega": "Ω",
    "times": "×",
    "cdot": "·",
    "div": "÷",
    "pm": "±",
    "mp": "∓",
    "le": "≤",
    "leq": "≤",
    "ge": "≥",
    "geq": "≥",
    "neq": "≠",
    "ne": "≠",
    "approx": "≈",
    "equiv": "≡",
    "infty": "∞",
    "sum": "Σ",
    "prod": "Π",
    "int": "∫",
    "sqrt": "√",
    "partial": "∂",
    "nabla": "∇",
    "in": "∈",
    "notin": "∉",
    "subset": "⊂",
    "cup": "∪",
    "cap": "∩",
    "forall": "∀",
    "exists": "∃",
    "to": "→",
    "rightarrow": "→",
    "leftarrow": "←",
    "Rightarrow": "⇒",
    "circ": "°",
    "degree": "°",
}


def format_formula_text(text: str) -> str:
    """Clean CodeFormulaV2 LaTeX into compact, searchable formula text.

    The CodeFormulaV2 tokenizer emits character-separated digits and operators
    ("( 5 3 . 0 \\ m )"). Keep readable math symbols and compact numeric
    tokens so indexed values like 53.0 and 18.1 are searchable as words.
    """
    text = re.sub(r"\s+", " ", str(text or "").strip())
    if not text:
        return ""
    text = re.sub(r"\\begin\{array\}\s*(?:\{[^{}]*\})?\s*", "", text)
    text = re.sub(r"\\end\{array\}", "", text)
    text = text.replace("\\\\", "; ")
    text = re.sub(r"\s*([_^{}()\[\]])\s*", r"\1", text)
    text = re.sub(r"\\m\{m\}", "m", text)
    for command in ("mathrm", "mathbf", "mathit", "text", "mbox", "operatorname"):
        text = re.sub(r"\\" + command + r"\s*\{([^{}]*)\}", r"\1", text)
        text = re.sub(r"\\" + command + r"\s+([A-Za-z])", r"\1", text)

    def replace_command(match: re.Match[str]) -> str:
        name = match.group(1)
        if name == "m":
            return "m"
        if name in {"left", "right", "displaystyle", "limits"}:
            return ""
        return _FORMULA_SYMBOLS.get(name, name)

    text = re.sub(r"\\([A-Za-z]+)", replace_command, text)
    text = re.sub(r"\\[,;:! ]\s*", " ", text)
    text = text.replace("&", " ")
    for _ in range(3):
        text = re.sub(r"(?<=[0-9.,%])\s+(?=[0-9.,%])", "", text)
    text = re.sub(r"([_^])\{([^{}]+)\}", r"\1\2", text)
    text = text.replace("{", "").replace("}", "")
    text = re.sub(r"\s*([=+])\s*", r" \1 ", text)
    text = re.sub(r"\s+([.;,])", r"\1", text)
    return re.sub(r"\s+", " ", text).strip()


def join_soft_hyphenation(text: str) -> str:
    """Repair line-break hyphen artifacts without touching real compounds.

    Examples:
        ``En- de`` -> ``Ende``; ``Zusammen- wachsen`` -> ``Zusammenwachsen``;
        ``Pots-\\ndamer`` -> ``Potsdamer``;
        ``Staats- und`` stays; ``Baden-\\nWürttemberg`` stays hyphenated;
        ``DDR- Bürgern`` -> ``DDR-Bürgern``; ``pre- and`` stays;
        ``Entnazifizie rung`` -> ``Entnazifizierung``.
    """
    if not text:
        return text
    text = strip_pdf_artifacts(text)
    if "\u2212" in text:
        text = _LINEBREAK_MINUS.sub("-", text)
    text = text.translate(_UNICODE_HYPHENS).translate(_LIGATURES)
    if "\u00ad" in text:
        text = _SOFT_COORDINATION.sub(r"\1- ", text)
        text = _SOFT_HYPHEN_BREAK.sub("", text)
        text = text.replace("\u00ad", "")
    if "-" in text:
        text = _NEWLINE_HYPHEN.sub(_join_newline_break, text)
        text = _SPACE_HYPHEN.sub(_join_space_break, text)
    text = fix_ordinal_date_spacing(text)
    text = fix_zero_hyphen_breaks(text)
    text = fix_ocr_pipe_pronoun(text)
    return text
