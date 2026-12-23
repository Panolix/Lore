#!/usr/bin/env python3
"""Ground-truth OCR benchmark on a synthetic image-only ("scanned") PDF.

Renders one or more pages of a clean digital PDF to bitmaps, wraps them in an
image-only PDF, then runs Lore's OCR variants through the real `lore add`
pipeline. Output text is scored against the source PDF's text layer using
word error rate (WER), character error rate (CER) and umlaut retention.

Requires PyMuPDF in the interpreter used to run this script (for example the
bundled Lore app Python) and the built `lore` CLI.

Example:
  /Applications/Lore.app/Contents/Resources/python/bin/python3 \
      scripts/ocr_scan_benchmark.py --source material.pdf --page 1 \
      --lore target/debug/lore --report-dir /tmp/ocr-bench
"""

from __future__ import annotations

import argparse
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

WORD_RE = re.compile(r"[A-Za-zÄÖÜäöüß0-9]+")


def normalize_words(text: str) -> list[str]:
    text = text.replace("\u00ad", "")
    text = re.sub(r"<!--.*?-->", " ", text, flags=re.S)
    text = re.sub(r"^\s*#{1,6}\s*", " ", text, flags=re.M)
    return [word.lower() for word in WORD_RE.findall(text)]


def levenshtein(a: list[str], b: list[str]) -> int:
    if len(a) < len(b):
        a, b = b, a
    previous = list(range(len(b) + 1))
    for i, token_a in enumerate(a, 1):
        current = [i]
        for j, token_b in enumerate(b, 1):
            current.append(
                min(
                    previous[j] + 1,
                    current[j - 1] + 1,
                    previous[j - 1] + (token_a != token_b),
                )
            )
        previous = current
    return previous[-1]


def make_synthetic_scan(source: Path, pages: list[int], destination: Path, dpi: int) -> None:
    import pymupdf

    src = pymupdf.open(source)
    out = pymupdf.open()
    for page_number in pages:
        page = src[page_number - 1]
        pixmap = page.get_pixmap(dpi=dpi, colorspace=pymupdf.csGRAY, alpha=False)
        target = out.new_page(width=page.rect.width, height=page.rect.height)
        target.insert_image(target.rect, stream=pixmap.tobytes("png"))
    out.save(destination, deflate=True, garbage=3)
    out.close()
    src.close()


def read_output_text(vault: Path) -> str:
    books = sorted((vault / "books").glob("*"))
    if not books:
        return ""
    book_md = books[0] / "book.md"
    return book_md.read_text(encoding="utf-8") if book_md.is_file() else ""


def default_python() -> str:
    app = Path("/Applications/Lore.app/Contents/Resources/python/bin/python3")
    return str(app) if app.is_file() else sys.executable


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__ or "")
    parser.add_argument("--source", required=True)
    parser.add_argument("--page", type=int, default=1)
    parser.add_argument("--last-page", type=int, default=None)
    parser.add_argument("--dpi", type=int, default=200)
    parser.add_argument("--language", choices=("de", "en"), default="de")
    parser.add_argument("--variant", action="append", help="Run only this named variant (repeatable)")
    parser.add_argument("--lore", default="target/debug/lore")
    parser.add_argument("--python", default=default_python())
    parser.add_argument("--docling-python", default=None)
    parser.add_argument("--sidecar", default=str(Path(__file__).resolve().parent.parent / "sidecar"))
    parser.add_argument("--report-dir", required=True)
    args = parser.parse_args()

    source = Path(args.source).expanduser().resolve()
    last_page = args.last_page or args.page
    pages = list(range(args.page, last_page + 1))
    report_dir = Path(args.report_dir).expanduser()
    report_dir.mkdir(parents=True, exist_ok=True)
    work = Path(tempfile.mkdtemp(prefix="lore-ocr-bench-"))
    try:
        synthetic = report_dir / "synthetic-scan.pdf"
        make_synthetic_scan(source, pages, synthetic, args.dpi)

        import pymupdf

        with pymupdf.open(source) as doc:
            source_pages = [doc[p - 1].get_text() for p in pages]
        reference_pages = [normalize_words(text) for text in source_pages]
        reference = normalize_words("\n".join(source_pages))
        if not reference:
            parser.error("reference pages have no text layer for scoring")
        reference_umlauts = sum(
            1 for word in reference if any(ch in word for ch in "äöüß")
        )

        variants = [
            {"name": "docling-auto", "args": ["--extractor", "docling"]},
            {
                "name": "docling-tesseract",
                "args": ["--extractor", "docling", "--ocr-engine", "tesseract"],
            },
            {
                "name": "docling-rapidocr",
                "args": ["--extractor", "docling", "--ocr-engine", "rapidocr"],
            },
            {
                "name": "docling-rapidocr-torch",
                "args": ["--extractor", "docling", "--ocr-engine", "rapidocr-torch"],
            },
            {"name": "pymupdf", "args": ["--extractor", "pymupdf"]},
        ]
        if args.variant:
            unknown = set(args.variant) - {row["name"] for row in variants}
            if unknown:
                parser.error(f"unknown OCR variants: {sorted(unknown)}")
            variants = [row for row in variants if row["name"] in args.variant]
        python = args.python
        docling_python = args.docling_python or python
        lore = str(Path(args.lore).expanduser().resolve())
        sidecar = str(Path(args.sidecar).expanduser().resolve())
        results = []
        for variant in variants:
            vault = work / variant["name"]
            command = [
                lore,
                "add",
                str(synthetic),
                "--vault",
                str(vault),
                "--no-embed",
                "--force",
                "--language",
                args.language,
                "--title",
                "OCR benchmark scan",
            ] + variant["args"]
            env = os.environ.copy()
            env["LORE_PYTHON"] = python
            env["LORE_DOCLING_PYTHON"] = docling_python
            env["LORE_SIDECAR"] = sidecar
            started = time.perf_counter()
            try:
                proc = subprocess.run(
                    command, capture_output=True, text=True, timeout=600, env=env, check=False
                )
            except subprocess.TimeoutExpired:
                results.append({"variant": variant["name"], "status": "timeout"})
                continue
            elapsed = round(time.perf_counter() - started, 2)
            if proc.returncode != 0:
                results.append(
                    {
                        "variant": variant["name"],
                        "status": "failed",
                        "seconds": elapsed,
                        "stderr_tail": (proc.stderr or proc.stdout or "")[-600:],
                    }
                )
                continue
            output = read_output_text(vault)
            # Keep historical whole-Markdown scores, including the title.
            # Also score pages independently so text cannot migrate between
            # citations and still count as a correct transcription.
            hypothesis = normalize_words(output)
            sections = re.split(r"(?m)^<!-- lore:page (\d+) -->\s*$", output)
            positions = [int(value) for value in sections[1::2]]
            if positions != list(range(1, len(pages) + 1)):
                results.append({"variant": variant["name"], "status": "invalid page markers"})
                continue
            page_errors = sum(
                levenshtein(words, normalize_words(body))
                for words, body in zip(reference_pages, sections[2::2], strict=True)
            )
            word_distance = levenshtein(reference, hypothesis)
            char_distance = levenshtein(list(" ".join(reference)), list(" ".join(hypothesis)))
            hyp_umlauts = sum(1 for word in hypothesis if any(ch in word for ch in "äöüß"))
            meta_path = next((vault / "books").glob("*/meta.json"), None)
            meta = json.loads(meta_path.read_text()) if meta_path and meta_path.is_file() else {}
            results.append(
                {
                    "variant": variant["name"],
                    "status": "ok",
                    "seconds": elapsed,
                    "reference_words": len(reference),
                    "hypothesis_words": len(hypothesis),
                    "wer": round(word_distance / max(1, len(reference)), 4),
                    "page_wer": round(page_errors / len(reference), 4),
                    "cer": round(char_distance / max(1, len(" ".join(reference))), 4),
                    "reference_umlaut_words": reference_umlauts,
                    "hypothesis_umlaut_words": hyp_umlauts,
                    "ocr_pages": meta.get("ocr_pages"),
                    "ocr_backend": meta.get("ocr_backend"),
                    "ocr_engine": meta.get("ocr_engine"),
                    "ocr_runtime": meta.get("ocr_runtime"),
                }
            )
            print(
                f"{variant['name']:<20} {elapsed:>6}s WER={results[-1]['wer']:.3f} "
                f"CER={results[-1]['cer']:.3f} umlauts {hyp_umlauts}/{reference_umlauts} "
                f"backend={meta.get('ocr_backend')} runtime={meta.get('ocr_runtime')}",
                flush=True,
            )

        payload = {
            "source_name": source.name,
            "pages": pages,
            "scan_dpi": args.dpi,
            "language": args.language,
            "results": results,
        }
        (report_dir / "ocr_report.json").write_text(
            json.dumps(payload, indent=2, ensure_ascii=False) + "\n", encoding="utf-8"
        )
        lines = [
            "# OCR scan benchmark",
            "",
            f"Synthetic {args.dpi} DPI grayscale scan of pages {pages[0]}–{pages[-1]}.",
            "",
            "| Variant | Status | s | WER | Page WER | CER | Umlaut words | OCR backend | Runtime |",
            "| --- | --- | ---: | ---: | ---: | ---: | ---: | --- | --- |",
        ]
        for result in results:
            if result.get("status") != "ok":
                lines.append(f"| {result['variant']} | {result.get('status')} | | | | | | | |")
                continue
            lines.append(
                "| {variant} | ok | {seconds} | {wer:.3f} | {page_wer:.3f} | {cer:.3f} | {hyp}/{ref} | {backend} | {runtime} |".format(
                    page_wer=result["page_wer"],
                    variant=result["variant"],
                    seconds=result["seconds"],
                    wer=result["wer"],
                    cer=result["cer"],
                    hyp=result["hypothesis_umlaut_words"],
                    ref=result["reference_umlaut_words"],
                    backend=result.get("ocr_backend") or "–",
                    runtime=result.get("ocr_runtime") or "–",
                )
            )
        (report_dir / "ocr_report.md").write_text("\n".join(lines) + "\n", encoding="utf-8")
        print(report_dir / "ocr_report.md")
    finally:
        shutil.rmtree(work, ignore_errors=True)
    return int(any(result["status"] != "ok" for result in results))


if __name__ == "__main__":
    raise SystemExit(main())
