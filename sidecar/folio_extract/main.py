from __future__ import annotations

import argparse
import hashlib
import json
import sys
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


def pymupdf_version(module) -> str:
    version = getattr(module, "__version__", None)
    if version:
        return str(version)
    doc = getattr(module, "__doc__", "") or ""
    return doc.strip().splitlines()[0] if doc.strip() else "unknown"


def cmd_probe(_args: argparse.Namespace) -> int:
    module = load_pymupdf()
    emit(
        event="probe",
        ok=module is not None,
        python=f"{sys.version_info.major}.{sys.version_info.minor}.{sys.version_info.micro}",
        executable=sys.executable,
        pymupdf=None if module is None else pymupdf_version(module),
    )
    return 0


def cmd_extract(args: argparse.Namespace) -> int:
    pdf = Path(args.pdf).expanduser().resolve()
    out = Path(args.out).expanduser().resolve()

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
    except Exception as exc:  # noqa: BLE001 - surface any PDF error to the caller
        emit(event="error", message=f"cannot open PDF: {exc}")
        return 4

    try:
        return _extract(args, pdf, out, doc, module, started)
    except Exception as exc:  # noqa: BLE001
        emit(event="error", message=f"{type(exc).__name__}: {exc}")
        return 5
    finally:
        doc.close()


def _extract(args, pdf: Path, out: Path, doc, module, started: float) -> int:
    pages = doc.page_count
    version = pymupdf_version(module)

    out.mkdir(parents=True, exist_ok=True)
    page_dir = out / "pages"
    if args.page_images:
        page_dir.mkdir(parents=True, exist_ok=True)

    emit(event="start", pages=pages, backend="pymupdf", tool=f"pymupdf {version}")
    log(f"extracting {pages} pages from {pdf.name} at {args.dpi} dpi")

    title = (doc.metadata or {}).get("title") or pdf.stem
    author = (doc.metadata or {}).get("author") or None

    parts: list[str] = [f"# {title}\n"]
    page_rows: list[str] = []
    total_chars = 0
    rendered = 0
    needs_ocr = 0

    for index, page in enumerate(doc, start=1):
        text = (page.get_text("text", sort=True) or "").strip()
        chars = len(text)
        total_chars += chars

        # A page with almost no text is either a scan or a full-page graphic.
        page_needs_ocr = chars < 40
        if page_needs_ocr:
            needs_ocr += 1
            emit(
                event="warn",
                page=index,
                code="no_text",
                message=f"only {chars} characters on page {index}",
            )

        if args.page_images:
            pixmap = page.get_pixmap(dpi=args.dpi, alpha=False)
            pixmap.save(page_dir / f"page-{index:04d}.png")
            rendered += 1

        page_rows.append(
            json.dumps(
                {
                    "page": index,
                    "chars": chars,
                    "needs_ocr": page_needs_ocr,
                    "width": round(page.rect.width, 1),
                    "height": round(page.rect.height, 1),
                },
                ensure_ascii=False,
            )
        )
        parts.append(f"\n<!-- folio:page {index} -->\n\n{text}\n")

        emit(event="progress", page=index, total=pages)

    (out / "book.md").write_text("".join(parts), encoding="utf-8")
    (out / "pages.jsonl").write_text("\n".join(page_rows) + "\n", encoding="utf-8")

    duration_ms = int((time.perf_counter() - started) * 1000)
    meta = {
        "title": title,
        "author": author,
        "pages": pages,
        "chars": total_chars,
        "needs_ocr": needs_ocr,
        "source": pdf.name,
        "source_sha256": sha256_file(pdf),
        "extractor": "pymupdf",
        "tool": f"pymupdf {version}",
        "dpi": args.dpi,
        "page_images": rendered,
        "duration_ms": duration_ms,
        "extracted_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
    }
    (out / "meta.json").write_text(
        json.dumps(meta, indent=2, ensure_ascii=False), encoding="utf-8"
    )

    emit(
        event="done",
        pages=pages,
        chars=total_chars,
        images=rendered,
        needs_ocr=needs_ocr,
        title=title,
        markdown="book.md",
        duration_ms=duration_ms,
        tool=f"pymupdf {version}",
    )
    return 0


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(prog="folio_extract")
    sub = parser.add_subparsers(dest="command", required=True)

    probe = sub.add_parser("probe", help="report interpreter and dependency status")
    probe.set_defaults(func=cmd_probe)

    extract = sub.add_parser("extract", help="extract a PDF into a book folder")
    extract.add_argument("--pdf", required=True)
    extract.add_argument("--out", required=True)
    extract.add_argument("--dpi", type=int, default=140)
    extract.add_argument("--no-page-images", dest="page_images", action="store_false")
    extract.set_defaults(page_images=True)
    extract.set_defaults(func=cmd_extract)

    return parser


def main(argv: list[str] | None = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)
    return args.func(args)


if __name__ == "__main__":
    raise SystemExit(main())
