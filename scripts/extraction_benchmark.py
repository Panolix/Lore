#!/usr/bin/env python3
"""Reusable A/B extraction benchmark for Lore.

Runs the real `lore add` pipeline for several extractor variants on a list of
PDF page ranges and writes aggregate metrics (never document content) to JSON
and Markdown. Use it to compare Docling, PyMuPDF, OCR engines or settings on
representative school/textbook material.

Example cases file:
[
  {
    "id": "lehrplan-englisch-table",
    "source": "/path/to/curriculum.pdf",
    "pages": [16, 17],
    "language": "de",
    "variants": [
      {"name": "docling", "args": ["--extractor", "docling"]},
      {"name": "pymupdf", "args": ["--extractor", "pymupdf"]}
    ]
  }
]

Usage:
  python3 scripts/extraction_benchmark.py cases.json --report-dir /tmp/bench \
      --lore target/debug/lore
"""

from __future__ import annotations

import argparse
import json
import os
import shutil
import sqlite3
import subprocess
import sys
import tempfile
import time
from contextlib import closing
from collections import Counter
from pathlib import Path


def default_python() -> str:
    app = Path("/Applications/Lore.app/Contents/Resources/python/bin/python3")
    return str(app) if app.is_file() else sys.executable


def parse_table_rows(markdown: str) -> int:
    rows = 0
    for line in markdown.splitlines():
        line = line.strip()
        if not line.startswith("|"):
            continue
        cells = [cell.strip() for cell in line.strip("|").split("|")]
        if cells and all(cell and set(cell) <= set("-: ") for cell in cells):
            continue
        rows += 1
    return max(0, rows - 1)  # header


def collect_metrics(vault: Path) -> dict:
    books = sorted((vault / "books").glob("*"))
    if len(books) != 1:
        raise ValueError(f"expected one material, found {len(books)}")
    book = books[0]
    metrics: dict = {"book_folder": book.name}

    def load(name: str):
        return json.loads((book / name).read_text(encoding="utf-8-sig"))

    def records(name: str):
        with (book / name).open(encoding="utf-8-sig") as stream:
            return [json.loads(line) for line in stream if line.strip()]

    health = load("health.json")
    meta = load("meta.json")
    figures = load("figures.json")
    blocks = records("blocks.jsonl")
    chunks = records("chunks.jsonl")
    if not isinstance(figures, list) or meta.get("figures") != len(figures):
        raise ValueError("figure count disagrees with manifest")
    if any(not (book / figure["path"]).is_file() for figure in figures):
        raise ValueError("missing figure image")

    block_types = Counter(block.get("type") for block in blocks)
    table_rows = sum(
        parse_table_rows(block.get("text") or "")
        for block in blocks
        if block.get("type") == "table"
    )
    kind_counts = Counter(chunk.get("kind") for chunk in chunks)
    chapters = sorted({chunk.get("chapter") for chunk in chunks if chunk.get("chapter")})
    pages = int(meta.get("pages") or 0)
    chars = int(meta.get("chars") or 0)
    metrics.update(
        {
            "pages": pages,
            "chars": chars,
            "chars_per_page": round(chars / pages, 1) if pages else 0,
            "blocks": len(blocks),
            "paragraphs": block_types.get("paragraph", 0),
            "headings": block_types.get("heading", 0),
            "tables": block_types.get("table", 0),
            "table_rows": table_rows,
            "figures": len(figures),
            "figures_without_caption": sum(
                1 for figure in figures if not figure.get("caption")
            ),
            "chunks": len(chunks),
            "chapters": len(chapters),
            "chunk_kinds": dict(kind_counts),
            "tiny_chunks": sum(1 for chunk in chunks if int(chunk.get("tokens") or 0) < 15),
            "printed_pages_found": int(
                (health.get("metrics") or {}).get("printed_pages_found") or 0
            ),
            "ocr_pages": int(meta.get("ocr_pages") or 0),
            "low_confidence_pages": int(
                (health.get("metrics") or {}).get("low_confidence_pages") or 0
            ),
            "health_issues": [
                {"code": issue.get("code"), "count": issue.get("count")}
                for issue in health.get("issues", [])
            ],
            "extractor": meta.get("extractor"),
            "tool": meta.get("tool"),
            "ocr_backend": meta.get("ocr_backend"),
            "title": meta.get("title"),
        }
    )
    db_path = vault / ".lore" / "state.sqlite"
    with closing(sqlite3.connect(db_path.resolve().as_uri() + "?mode=ro", uri=True)) as conn:
        metrics["chunks_db"] = conn.execute("SELECT COUNT(*) FROM chunks").fetchone()[0]
    if metrics["chunks_db"] != len(chunks):
        raise ValueError("chunk count disagrees with the index")
    return metrics


def run_case(
    case: dict,
    work_root: Path,
    python: str,
    docling_python: str,
    sidecar: Path,
    lore: Path,
) -> dict:
    source = Path(case["source"]).expanduser()
    if not source.is_file():
        return {"id": case["id"], "error": f"source not found: {source}"}
    pages = case.get("pages")
    results = []
    for variant in case["variants"]:
        name = variant["name"]
        vault = work_root / f"{case['id']}__{name}"
        if vault.exists():
            shutil.rmtree(vault)
        command = [
            str(lore),
            "add",
            str(source),
            "--vault",
            str(vault),
            "--no-embed",
            "--force",
        ]
        if case.get("title"):
            command += ["--title", str(case["title"])]
        if case.get("language"):
            command += ["--language", str(case["language"])]
        if case.get("subject"):
            command += ["--subject", str(case["subject"])]
        if case.get("type"):
            command += ["--type", str(case["type"])]
        if pages:
            command += ["--first-page", str(pages[0]), "--last-page", str(pages[1])]
        command += list(variant.get("args") or [])
        env = os.environ.copy()
        env["LORE_PYTHON"] = python
        env["LORE_DOCLING_PYTHON"] = docling_python
        env["LORE_SIDECAR"] = str(sidecar)
        started = time.perf_counter()
        try:
            proc = subprocess.run(
                command,
                capture_output=True,
                text=True,
                timeout=case.get("timeout_seconds", 900),
                env=env,
                check=False,
            )
            elapsed = round(time.perf_counter() - started, 2)
            if proc.returncode != 0:
                results.append(
                    {
                        "variant": name,
                        "status": "failed",
                        "seconds": elapsed,
                        "stderr_tail": (proc.stderr or proc.stdout or "")[-800:],
                    }
                )
                continue
            try:
                metrics = collect_metrics(vault)
            except (OSError, ValueError, TypeError, AttributeError, KeyError, sqlite3.Error) as error:
                results.append({"variant": name, "status": "invalid", "seconds": elapsed,
                                "stderr_tail": f"invalid extraction output: {error}"})
                continue
            metrics.update(
                {
                    "variant": name,
                    "args": variant.get("args") or [],
                    "status": "ok",
                    "seconds": elapsed,
                }
            )
            results.append(metrics)
        except subprocess.TimeoutExpired:
            results.append(
                {
                    "variant": name,
                    "status": "timeout",
                    "seconds": case.get("timeout_seconds", 900),
                }
            )
    return {
        "id": case["id"],
        "source_name": source.name,
        "pages": pages,
        "language": case.get("language"),
        "variants": results,
    }


def markdown_report(cases: list[dict]) -> str:
    lines = [
        "# Extraction benchmark report",
        "",
        "Generated by `scripts/extraction_benchmark.py` using the real `lore add` pipeline.",
        "Metrics are aggregate counts only; no document text is stored in this report.",
        "",
    ]
    none = "–"
    for case in cases:
        pages = case.get("pages")
        page_label = f"pages {pages[0]}–{pages[1]}" if pages else "all pages"
        lines.append(f"## {case['id']} ({page_label})")
        if case.get("error"):
            lines.append(f"ERROR: {case['error']}")
            lines.append("")
            continue
        lines.append(
            "| Variant | Status | s | Chars/p | Headings | Tables (rows) | Figures | Chunks (chapters) | OCR p | Printed p | Low conf | Health issues |"
        )
        lines.append("| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- |")
        for result in case["variants"]:
            if result.get("status") != "ok":
                lines.append(
                    f"| {result['variant']} | {result.get('status')} | {result.get('seconds')} | {none} | {none} | {none} | {none} | {none} | {none} | {none} | {none} | {result.get('stderr_tail', '')[:120]} |"
                )
                continue
            issues = ", ".join(
                f"{item['code']}×{item['count']}" for item in result.get("health_issues", [])
            ) or none
            lines.append(
                "| {variant} | ok | {seconds} | {cpp} | {headings} | {tables} ({rows}) | {figures} | {chunks} ({chapters}) | {ocr} | {printed}/{pages} | {low} | {issues} |".format(
                    variant=result["variant"],
                    seconds=result["seconds"],
                    cpp=result["chars_per_page"],
                    headings=result["headings"],
                    tables=result["tables"],
                    rows=result["table_rows"],
                    figures=result["figures"],
                    chunks=result["chunks"],
                    chapters=result["chapters"],
                    ocr=result["ocr_pages"],
                    printed=result["printed_pages_found"],
                    pages=result["pages"],
                    low=result["low_confidence_pages"],
                    issues=issues,
                )
            )
        lines.append("")
    return "\n".join(lines)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__ or "")
    parser.add_argument("cases", help="JSON file with benchmark cases")
    parser.add_argument("--report-dir", required=True)
    parser.add_argument("--lore", default="target/debug/lore")
    parser.add_argument("--python", default=default_python())
    parser.add_argument("--docling-python", default=None)
    parser.add_argument("--sidecar", default=str(Path(__file__).resolve().parent.parent / "sidecar"))
    parser.add_argument("--work-dir", default=None, help="Optional folder to keep temporary vaults")
    args = parser.parse_args()

    report_dir = Path(args.report_dir).expanduser()
    report_dir.mkdir(parents=True, exist_ok=True)
    work_dir = (
        Path(args.work_dir).expanduser()
        if args.work_dir
        else Path(tempfile.mkdtemp(prefix="lore-bench-"))
    )
    work_dir.mkdir(parents=True, exist_ok=True)
    cases = json.loads(Path(args.cases).read_text(encoding="utf-8"))
    lore = Path(args.lore).expanduser().resolve()
    sidecar = Path(args.sidecar).expanduser().resolve()
    python = args.python
    docling_python = args.docling_python or python
    results = []
    for case in cases:
        print(f"== {case['id']}", flush=True)
        result = run_case(case, work_dir, python, docling_python, sidecar, lore)
        results.append(result)
        for variant in result.get("variants", []):
            if variant.get("status") == "ok":
                print(
                    f"  {variant['variant']:<22} {variant['seconds']:>6}s "
                    f"chars/p={variant['chars_per_page']} headings={variant['headings']} "
                    f"tables={variant['tables']}({variant['table_rows']}) "
                    f"figures={variant['figures']} chunks={variant['chunks']} "
                    f"chapters={variant['chapters']} issues={variant['health_issues']}",
                    flush=True,
                )
            else:
                print(f"  {variant['variant']:<22} {variant.get('status')}: {variant.get('stderr_tail', '')[:160]}", flush=True)
    (report_dir / "report.json").write_text(
        json.dumps(results, indent=2, ensure_ascii=False) + "\n", encoding="utf-8"
    )
    (report_dir / "report.md").write_text(markdown_report(results), encoding="utf-8")
    if not args.work_dir:
        shutil.rmtree(work_dir, ignore_errors=True)
    print(f"report: {report_dir / 'report.md'}")
    return 0 if results and all(
        case.get("variants") and all(row["status"] == "ok" for row in case["variants"])
        for case in results
    ) else 1


if __name__ == "__main__":
    raise SystemExit(main())
