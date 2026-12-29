#!/usr/bin/env python3
"""Extraction metrics for the Priority A cold-smoke vault.

Computes per-page CER/WER between the degraded scan book and the clean source
PDF text layer (plus clean-vs-PDF baselines), a word-LCS reading-order proxy,
content probes, table-block summaries and chunk hygiene. It does not replace
CDM/TRM/TEDS/FATA reference tools; the report records these as proxies.

Example:
    python3 scripts/cold_smoke_extraction_metrics.py \
        --vault /tmp/lore-cold-smoke/vault \
        --fixtures /tmp/lore-cold-fixtures \
        --out /tmp/lore-cold-smoke/extraction_metrics.json
"""

from __future__ import annotations

import argparse
import json
import re
import unicodedata
from pathlib import Path

import pymupdf

G = "cold-smoke-english-grammar-worksheets"
PH = "college-physics-sample"
SE = "analysis-eins-sample"
M = "messy-scanned-worksheets"


def load_blocks(vault: Path, book: str) -> dict[str, list[dict]]:
    pages: dict[str, list[dict]] = {}
    with (vault / "books" / book / "blocks.jsonl").open(encoding="utf-8") as handle:
        for line in handle:
            block = json.loads(line)
            pages.setdefault(str(block.get("page")), []).append(block)
    for page_blocks in pages.values():
        page_blocks.sort(key=lambda block: block.get("reading_order", 0))
    return pages


def page_text(pages: dict[str, list[dict]], page: str) -> str:
    return " ".join((block.get("text") or "") for block in pages.get(str(page), []))


def norm(text: str, casefold: bool = True) -> str:
    text = unicodedata.normalize("NFKC", text or "").replace("\u00ad", "")
    text = re.sub(r"\s+", " ", text).strip()
    return text.casefold() if casefold else text


def lev(a: str, b: str) -> int:
    if a == b:
        return 0
    if len(a) < len(b):
        a, b = b, a
    prev = list(range(len(b) + 1))
    for i, ca in enumerate(a, 1):
        cur = [i]
        for j, cb in enumerate(b, 1):
            cur.append(min(prev[j] + 1, cur[j - 1] + 1, prev[j - 1] + (ca != cb)))
        prev = cur
    return prev[-1]


def cer(ref: str, hyp: str) -> float:
    r, h = norm(ref), norm(hyp)
    return lev(r, h) / max(1, len(r))


def cer_bag(ref: str, hyp: str) -> float:
    r, h = sorted(norm(ref)), sorted(norm(hyp))
    return lev(r, h) / max(1, len(r))


def wer(ref: str, hyp: str) -> float:
    r, h = norm(ref).split(), norm(hyp).split()
    return lev(r, h) / max(1, len(r))


def lcs_words(a: str, b: str) -> float:
    ref, hyp = norm(a).split(), norm(b).split()
    prev = [0] * (len(hyp) + 1)
    for x in ref:
        cur = [0]
        for j, y in enumerate(hyp, 1):
            cur.append(prev[j - 1] + 1 if x == y else max(prev[j], cur[j - 1]))
        prev = cur
    return prev[-1] / max(1, len(ref))


def typography_errors(clean: str, messy: str) -> dict[str, int]:
    chars = "äöüßÄÖÜẞ„“"
    missing = {ch: max(0, clean.count(ch) - messy.count(ch)) for ch in chars}
    return {k: v for k, v in missing.items() if v}


def messy_page_for(book: str, page: str) -> str | None:
    p = int(page)
    if p > 4:
        return None
    if book == G:
        return str(p)
    if book == PH:
        return str(p + 4)
    if book == SE:
        return str(p + 8)
    return None


PROBES = [
    ("passive_table_rows", G, "1", ["will-future", "going-to-future", "present perfect", "past progressive"]),
    ("passive_formation_rule", G, "1", ["to be", "past participle"]),
    ("personal_passive_rule", G, "1", ["personal passive", "given books"]),
    ("passive_exercise_rewrite", G, "2", ["Rewrite", "personal passive", "necklace"]),
    ("passive_translation", G, "3", ["Der Dieb wird gerade", "Polizei", "verhaftet"]),
    ("gap_text_globe", G, "4", ["Shakespeare", "Globe", "Lord Chamberlain"]),
    ("physics_volume_formula", PH, "1", ["volume of stack", "length", "width", "height"]),
    ("physics_uncertainty", PH, "2", ["42.188 km", "uncertainty", "speed limit"]),
    ("physics_rock_graphs", PH, "3", ["cliff", "velocity", "acceleration", "0.5 s"]),
    ("physics_vector_components", PH, "4", ["Figure 5.25", "53.0 m", "34.0 m"]),
    ("serlo_limit_theorems", SE, "1", ["Grenzwertsätze", "Faktorregel", "Summenregel", "Quotientenregel"]),
    ("serlo_accumulation", SE, "2", ["Häufungspunkte", "lim sup", "lim inf"]),
    ("serlo_remainder", SE, "3", ["Restglieder", "Nullfolge", "lim"]),
    ("serlo_factor_rule", SE, "4", ["Faktorregel", "Partialsummen", "konvergente Reihe"]),
]


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--vault", type=Path, required=True, help="Cold-smoke vault folder")
    parser.add_argument("--fixtures", type=Path, required=True, help="Folder produced by build_cold_smoke_fixtures.py")
    parser.add_argument("--out", type=Path, required=True, help="Output JSON path")
    args = parser.parse_args()

    vault = args.vault.expanduser().resolve()
    fixtures_dir = args.fixtures.expanduser().resolve()
    fixtures = {
        "grammar": pymupdf.open(fixtures_dir / "grammar_worksheets.pdf"),
        "physics": pymupdf.open(fixtures_dir / "openstax_physics_sample.pdf"),
        "serlo": pymupdf.open(fixtures_dir / "serlo_analysis_sample.pdf"),
    }
    pages_by_book = {book: load_blocks(vault, book) for book in [G, PH, SE, M]}

    def pdf_text(fx: str, page: int) -> str:
        return fixtures[fx][page - 1].get_text("text")

    result: dict = {
        "method": {
            "cer": "Unicode NFKC, lowercased, whitespace-collapsed Levenshtein / reference chars",
            "cer_bag": "same but characters sorted (isolates character errors from ordering)",
            "wer": "word-level Levenshtein / reference words",
            "order_ratio": "word-level LCS / clean reference words (reading-order proxy)",
            "references": "clean fixture PDF text layer for both clean and messy runs; clean-Lore extraction also recorded",
        },
        "fixtures": {},
        "messy": {},
    }

    clean_map = [(G, "grammar", i, str(i)) for i in range(1, 15)] + \
                [(PH, "physics", i, str(i)) for i in range(1, 8)] + \
                [(SE, "serlo", i, str(i)) for i in range(1, 8)]
    for book, fx, p, _ in clean_map:
        lore = page_text(pages_by_book[book], p)
        ref = pdf_text(fx, p)
        result["fixtures"].setdefault(book, {})[str(p)] = {
            "pdf_chars": len(ref),
            "lore_chars": len(lore),
            "cer_vs_pdf": round(cer(ref, lore), 4),
            "cer_bag_vs_pdf": round(cer_bag(ref, lore), 4),
            "wer_vs_pdf": round(wer(ref, lore), 4),
            "order_ratio_vs_pdf": round(lcs_words(ref, lore), 4),
        }

    messy_map = [(str(i), "grammar", i) for i in range(1, 5)] + \
                [(str(i), "physics", i - 4) for i in range(5, 9)] + \
                [(str(i), "serlo", i - 8) for i in range(9, 13)]
    for mp, fx, p in messy_map:
        mess = page_text(pages_by_book[M], mp)
        ref = pdf_text(fx, p)
        clean_book = {"grammar": G, "physics": PH, "serlo": SE}[fx]
        clean_lore = page_text(pages_by_book[clean_book], str(p))
        result["messy"][mp] = {
            "source": f"{fx}:{p}",
            "messy_chars": len(mess),
            "pdf_chars": len(ref),
            "cer_vs_pdf": round(cer(ref, mess), 4),
            "cer_bag_vs_pdf": round(cer_bag(ref, mess), 4),
            "wer_vs_pdf": round(wer(ref, mess), 4),
            "cer_vs_clean_lore": round(cer(clean_lore, mess), 4),
            "wer_vs_clean_lore": round(wer(clean_lore, mess), 4),
            "order_ratio_vs_pdf": round(lcs_words(ref, mess), 4),
            "order_ratio_vs_clean_lore": round(lcs_words(clean_lore, mess), 4),
            "typography_missing": typography_errors(ref, mess),
        }

    result["probes"] = {}
    for label, book, page, tokens in PROBES:
        mp = messy_page_for(book, page)
        if mp is None:
            continue
        clean_txt = norm(page_text(pages_by_book[book], page))
        messy_txt = norm(page_text(pages_by_book[M], mp))
        result["probes"][label] = {
            "clean_page": page,
            "messy_page": mp,
            "clean_present": {t: norm(t) in clean_txt for t in tokens},
            "messy_present": {t: norm(t) in messy_txt for t in tokens},
        }

    messy_p6 = norm(page_text(pages_by_book[M], "6"))
    nums = re.findall(r"\b(?:25|26|27|28|29|30|31|32|33|34|35|36|37)\s*\.", messy_p6)
    result["reading_order"] = {
        "messy_page_6_number_sequence": nums[:25],
        "expected_is_ascending": nums[:25] == sorted(nums[:25], key=lambda s: int(s.split(".")[0])) if nums else False,
        "clean_page_2_order_ratio": result["fixtures"][PH]["2"]["order_ratio_vs_pdf"],
        "messy_page_6_order_ratio": result["messy"]["6"]["order_ratio_vs_pdf"],
    }

    def table_blocks(book: str, page: str) -> list[dict]:
        return [
            {
                "block_id": b.get("block_id"),
                "has_table_data": bool(b.get("table_data")),
                "table_markdown": b.get("table_markdown"),
                "rows": len(b.get("table_data") or []),
            }
            for b in pages_by_book[book].get(str(page), [])
            if b.get("type") == "table" or b.get("table_markdown")
        ]

    result["tables"] = {
        "clean_grammar_p1": table_blocks(G, "1"),
        "clean_grammar_p6": table_blocks(G, "6"),
        "clean_serlo_p1": table_blocks(SE, "1"),
        "messy_p1": table_blocks(M, "1"),
    }

    audit: dict[str, dict] = {}
    for book, pages in pages_by_book.items():
        numbers = sorted(int(p) for p in pages if p.isdigit())
        figures_path = vault / "books" / book / "figures.json"
        audit[book] = {
            "pages": len(numbers),
            "min": numbers[0] if numbers else None,
            "max": numbers[-1] if numbers else None,
            "missing": [i for i in range(1, (numbers[-1] if numbers else 0) + 1) if i not in numbers],
            "chunks": sum(1 for _ in (vault / "books" / book / "chunks.jsonl").open(encoding="utf-8")),
            "figures": len(json.loads(figures_path.read_text(encoding="utf-8"))) if figures_path.exists() else 0,
        }
    result["page_audit"] = audit

    chunk_hygiene: dict[str, dict] = {}
    for book in [G, PH, SE, M]:
        chunks = [
            json.loads(line)
            for line in (vault / "books" / book / "chunks.jsonl").open(encoding="utf-8")
        ]
        ends_mid = sum(
            1
            for c in chunks
            if not (c.get("text") or "").strip().endswith((".", "!", "?", ":", ";", "|"))
        )
        tiny = sum(1 for c in chunks if c.get("tokens", 0) < 30)
        chunk_hygiene[book] = {
            "chunks": len(chunks),
            "ends_without_terminal_punct": ends_mid,
            "tiny_under_30_tokens": tiny,
            "avg_tokens": round(sum(c.get("tokens", 0) for c in chunks) / max(1, len(chunks)), 1),
        }
    result["chunk_hygiene"] = chunk_hygiene

    args.out.expanduser().parent.mkdir(parents=True, exist_ok=True)
    args.out.write_text(json.dumps(result, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(f"wrote {args.out}")


if __name__ == "__main__":
    main()
