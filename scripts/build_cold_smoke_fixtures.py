#!/usr/bin/env python3
"""Build the Priority A cold-smoke fixture PDFs from openly licensed sources.

Outputs four PDFs that match the frozen `eval/cold-smoke-*.jsonl` page labels:

* grammar_worksheets.pdf     14 pages (englischtipps.com, CC BY-SA 4.0)
* openstax_physics_sample.pdf  7 pages (OpenStax Physics, CC BY 4.0)
* serlo_analysis_sample.pdf     7 pages (Serlo Analysis Eins, CC BY-SA 4.0)
* messy_scans.pdf              12 degraded/scanned pages derived from the above

The messy pages use a deterministic PIL degradation pipeline (noise, vignette,
blur, JPEG and fixed rotations including one 90-degree page) so page and text
ground truth stay identical to the clean slices.

Run with the bundled/installed Python that has pymupdf, Pillow and numpy:

    python3 scripts/build_cold_smoke_fixtures.py --out /tmp/lore-cold-fixtures
"""

from __future__ import annotations

import argparse
import hashlib
import io
import json
import shutil
import urllib.request
from pathlib import Path

import numpy as np
import pymupdf
from PIL import Image, ImageEnhance, ImageFilter

SOURCES = {
    "passiv": "https://englischtipps.com/wp-content/uploads/2021/08/Das-Passiv-in-allen-Zeiten.pdf",
    "past_progressive": "https://englischtipps.com/wp-content/uploads/2021/08/Simple-past-and-past-progressive.pdf",
    "adjective_adverb": "https://englischtipps.com/wp-content/uploads/2021/07/adjective-or-adverb.pdf",
    "serlo": "https://upload.wikimedia.org/wikipedia/commons/4/42/Analysis_Eins.pdf",
    "openstax": "https://assets.openstax.org/oscms-prodcms/media/documents/Physics_-_WEB.pdf",
}

# 1-based source page selections; the page labels in eval/cold-smoke-*.jsonl
# refer to positions in the resulting PDFs (scan pages).
GRAMMAR_SLICES = [
    ("passiv", list(range(1, 6))),
    ("past_progressive", list(range(1, 6))),
    ("adjective_adverb", list(range(1, 5))),
]
PHYSICS_PAGES = [45, 59, 123, 179, 184, 210, 252]
SERLO_PAGES = [96, 140, 159, 163, 183, 191, 286]

MESSY_ANGLES = [1.8, -2.0, 1.0, -1.4, 0.7, 90.0, -1.2, 1.6, -2.4, 1.2, -0.8, 2.1]
MESSY_SOURCES = [
    ("grammar", [1, 2, 3, 4]),
    ("physics", [1, 2, 3, 4]),
    ("serlo", [1, 2, 3, 4]),
]


def download(url: str, dest: Path) -> None:
    if dest.exists() and dest.stat().st_size > 0:
        return
    dest.parent.mkdir(parents=True, exist_ok=True)
    tmp = dest.with_suffix(dest.suffix + ".part")
    request = urllib.request.Request(url, headers={"User-Agent": "Mozilla/5.0 (Lore cold-smoke fixture builder)"})
    with urllib.request.urlopen(request, timeout=120) as response, tmp.open("wb") as out:
        shutil.copyfileobj(response, out)
    tmp.replace(dest)


def slice_pages(src: Path, pages: list[int], dest: Path) -> None:
    source = pymupdf.open(src)
    out = pymupdf.open()
    for page in pages:
        if page < 1 or page > source.page_count:
            raise ValueError(f"{src.name} has {source.page_count} pages; asked for page {page}")
        out.insert_pdf(source, from_page=page - 1, to_page=page - 1)
    out.save(dest, garbage=4, deflate=True)
    out.close()
    source.close()


def build_clean(raw: Path, out: Path) -> dict[str, Path]:
    grammar_parts = out / "_grammar_parts"
    grammar_parts.mkdir(exist_ok=True)
    part_paths = []
    for index, (name, pages) in enumerate(GRAMMAR_SLICES):
        part = grammar_parts / f"{index}_{name}.pdf"
        slice_pages(raw / f"{name}.pdf", pages, part)
        part_paths.append(part)
    grammar = out / "grammar_worksheets.pdf"
    merged = pymupdf.open()
    for part in part_paths:
        doc = pymupdf.open(part)
        merged.insert_pdf(doc)
        doc.close()
    merged.save(grammar, garbage=4, deflate=True)
    merged.close()
    shutil.rmtree(grammar_parts)

    physics = out / "openstax_physics_sample.pdf"
    slice_pages(raw / "openstax.pdf", PHYSICS_PAGES, physics)
    serlo = out / "serlo_analysis_sample.pdf"
    slice_pages(raw / "serlo.pdf", SERLO_PAGES, serlo)
    return {"grammar": grammar, "physics": physics, "serlo": serlo}


def degrade(clean: dict[str, Path], dest: Path) -> None:
    rng = np.random.default_rng(42)
    scan = pymupdf.open()
    index = 0
    for name, pages in MESSY_SOURCES:
        doc = pymupdf.open(clean[name])
        for page_number in pages:
            pix = doc[page_number - 1].get_pixmap(dpi=150, colorspace=pymupdf.csRGB)
            img = Image.frombytes("RGB", [pix.width, pix.height], pix.samples)
            img = ImageEnhance.Contrast(img.convert("L")).enhance(0.82)
            arr = np.asarray(img).astype(np.float32)
            arr = arr + rng.normal(0, 7, arr.shape)
            h, w = arr.shape
            yy, xx = np.mgrid[0:h, 0:w]
            vignette = 1.0 - 0.18 * (((xx - w / 2) / (w / 2)) ** 2 + ((yy - h / 2) / (h / 2)) ** 2)
            arr = np.clip(arr * vignette, 0, 255).astype(np.uint8)
            img = Image.fromarray(arr).filter(ImageFilter.GaussianBlur(0.35))
            img = img.rotate(MESSY_ANGLES[index], resample=Image.Resampling.BICUBIC, expand=True, fillcolor=245)
            jpg = io.BytesIO()
            img.save(jpg, format="JPEG", quality=80)
            page = scan.new_page(width=595, height=842)
            page.insert_image(page.rect, stream=jpg.getvalue())
            index += 1
        doc.close()
    scan.save(dest, deflate=True)
    scan.close()


def sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1 << 20), b""):
            digest.update(chunk)
    return digest.hexdigest()


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, required=True, help="Folder for generated fixture PDFs")
    parser.add_argument("--raw", type=Path, default=None, help="Download cache (default <out>/raw)")
    args = parser.parse_args()

    out = args.out.expanduser().resolve()
    raw = (args.raw or out / "raw").expanduser().resolve()
    out.mkdir(parents=True, exist_ok=True)
    raw.mkdir(parents=True, exist_ok=True)

    for name, url in SOURCES.items():
        download(url, raw / f"{name}.pdf")
    clean = build_clean(raw, out)
    messy = out / "messy_scans.pdf"
    degrade(clean, messy)

    manifest = {
        "license_notes": {
            "englischtipps.com": "CC BY-SA 4.0 (printed in each worksheet footer)",
            "OpenStax Physics (TEA)": "CC BY 4.0",
            "Serlo Analysis Eins": "CC BY-SA 4.0",
        },
        "sources": SOURCES,
        "fixtures": {
            "grammar_worksheets.pdf": {
                "pages": 14,
                "selection": "Das Passiv 1-5, Simple past/past progressive 1-5, Adjectives/adverbs 1-4",
                "sha256": sha256(clean["grammar"]),
            },
            "openstax_physics_sample.pdf": {"pages": len(PHYSICS_PAGES), "source_pages": PHYSICS_PAGES, "sha256": sha256(clean["physics"])},
            "serlo_analysis_sample.pdf": {"pages": len(SERLO_PAGES), "source_pages": SERLO_PAGES, "sha256": sha256(clean["serlo"])},
            "messy_scans.pdf": {
                "pages": 12,
                "copy_pages": ["grammar_worksheets 1-4", "openstax_physics_sample 1-4", "serlo_analysis_sample 1-4"],
                "rotations_deg": MESSY_ANGLES,
                "degradation": "PIL grayscale contrast 0.82, Gaussian noise sigma 7 (seed 42), radial vignette 0.18, Gaussian blur 0.35, JPEG q80, 150 DPI",
                "sha256": sha256(messy),
            },
        },
        "ingest_titles": {
            "grammar_worksheets.pdf": "Cold Smoke English Grammar Worksheets",
            "openstax_physics_sample.pdf": "College Physics Sample",
            "serlo_analysis_sample.pdf": "Analysis Eins Sample",
            "messy_scans.pdf": "Messy Scanned Worksheets",
        },
    }
    (out / "manifest.json").write_text(json.dumps(manifest, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(manifest["fixtures"], ensure_ascii=False, indent=2))


if __name__ == "__main__":
    main()
