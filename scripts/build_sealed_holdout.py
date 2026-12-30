#!/usr/bin/env python3
"""Build the 24-page sealed holdout corpus from openly licensed sources.

The corpus is intentionally *outside* Core-194 / Ext-18 / Dev-Cold. PDFs are
not committed; rebuild them into a temporary directory with a Python that has
PyMuPDF, Pillow and numpy (for example Lore's Docling environment):

    python scripts/build_sealed_holdout.py --out /tmp/lore-roadmap/holdout_pdfs

Every source URL, source SHA-256, page selection and reference output SHA-256
is recorded below and in ``manifest.json`` so the exact corpus can be rebuilt.
Only page selections and small deterministic slices are stored; the full
source PDFs stay in the local download cache.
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

# Source licence summary:
#   bpb (Bundeszentrale für politische Bildung), IzPB 366 Europäische Union:
#     free educational publication, reuse for teaching/research with attribution.
#   lehrerfortbildung-bw.de worksheets: free educational material, attribution.
#   OpenStax World History Vol. 2, Biology 2e, Calculus Vol. 1: CC BY 4.0
#     (attribution: OpenStax, Rice University).
SOURCES = {
    "bpb_eu": {
        "url": "https://www.bpb.de/system/files/dokument_pdf/BPB_IzpB_366_Europaeische_Union_gesamt_barr.pdf",
        "sha256": "57fc532ef43a2aa194a0d0fffb86d5f4d6ff42650dc6be8b3481eff62e13930f",
        "title": "bpb IzPB 366 Europäische Union (2/2026)",
    },
    "bw_modals": {
        "url": "https://lehrerfortbildung-bw.de/u_sprachlit/englisch/gym/bp2016/fb3/2_med/3_diff/5_modal/310_sm_help_modals.pdf",
        "sha256": "09b1b1aee48fe25abdf67e748501f51be8b953d403f7da9c5d8095dbe2c6bc3a",
        "title": "Lehrerfortbildung BW – How to use modals (Sprachmittlung G8)",
    },
    "bw_grammar": {
        "url": "https://lehrerfortbildung-bw.de/u_sprachlit/englisch/bs/6bg/6bg3/grammar/grammar_revision.pdf",
        "sha256": "496289c4be449f0aaf8e972a82e9d0f92acf2738e65e25d2e7f7d7cc4836d1dc",
        "title": "Lehrerfortbildung BW – Grammar revision (6BG Klasse 10)",
    },
    "os_wh2": {
        "url": "https://assets.openstax.org/oscms-prodcms/media/documents/World_History_Volume_2-WEB.pdf",
        "sha256": "57be7ba027ed9f66d9e4594493f56e6a9028bd72c166e62dcd07e72a5266f948",
        "title": "OpenStax World History Volume 2, from 1400 (CC BY 4.0)",
    },
    "os_bio2e": {
        "url": "https://assets.openstax.org/oscms-prodcms/media/documents/Biology-2e_-_WEB.pdf",
        "sha256": "4d1f413fd779f114838cdaeab7859dcb2922ca7529230d3bfd7d36a77b4e27b6",
        "title": "OpenStax Biology 2e (CC BY 4.0)",
    },
    "os_calc1": {
        "url": "https://assets.openstax.org/oscms-prodcms/media/documents/calculus-volume-1_-_WEB.pdf",
        "sha256": "7303513c1927b9b6d04d150502e769cc1821638a24c774e2f6bba82bf9875990",
        "title": "OpenStax Calculus Volume 1 (CC BY 4.0)",
    },
}

# 1-based source page selections. Scan page labels in eval specs refer to the
# positions in the generated slice PDFs.
OUTPUTS = [
    {
        "file": "sealed-holdout-german-eu.pdf",
        "ingest_title": "Sealed Holdout German EU Institutions",
        "language": "de",
        "subject": "Politik",
        "slices": [("bpb_eu", [17, 19, 27, 28, 42, 48])],
    },
    {
        "file": "sealed-holdout-english-grammar.pdf",
        "ingest_title": "Sealed Holdout English Grammar Worksheets",
        "language": "en",
        "subject": "English",
        "slices": [("bw_modals", [1, 2]), ("bw_grammar", [2, 3, 4, 5])],
    },
    {
        "file": "sealed-holdout-english-humanities.pdf",
        "ingest_title": "Sealed Holdout English Humanities Science",
        "language": "en",
        "subject": "History and Biology",
        "slices": [("os_wh2", [40, 41, 121, 200]), ("os_bio2e", [67, 152])],
    },
    {
        "file": "sealed-holdout-stem-calculus.pdf",
        "ingest_title": "Sealed Holdout Calculus Formulas",
        "language": "en",
        "subject": "Mathematics",
        "slices": [("os_calc1", [130, 260, 401])],
    },
]

# Image-only 200 dpi camera/scan degradation of distinct unseen Calculus pages.
SCAN_OUTPUT = {
    "file": "sealed-holdout-stem-scans.pdf",
    "ingest_title": "Sealed Holdout Scanned Calculus Formulas",
    "language": "en",
    "subject": "Mathematics",
    "source": "os_calc1",
    "pages": [131, 261, 400],
    "dpi": 200,
    "angles_deg": [1.6, -1.9, 1.25],
    "seed": 20261230,
    "jpeg_quality": 82,
    "contrast": 0.88,
    "noise_sigma": 4.5,
    "blur": 0.35,
    "shadow": "left-to-right 0.72..1.0 linear illumination gradient plus 0.10 radial vignette",
}

# Reference hashes from the 2026-12-30 build (PyMuPDF 2.2, Pillow 13, numpy 2.5).
REFERENCE_OUTPUT_SHA256 = {
    "sealed-holdout-german-eu.pdf": "859a637caad5f26486d98ba9dc065f7697a4eeeabaecc53836014a92bcd1c367",
    "sealed-holdout-english-grammar.pdf": "c3ba6f9f5695610468c4fc0db503012875b0c713f4541a0c7398ce782f4f8966",
    "sealed-holdout-english-humanities.pdf": "fae8c02e336da71191e4ed8307be347e87409d9782264a9de0bf189c3f58a0b9",
    "sealed-holdout-stem-calculus.pdf": "98cec9041478a39fb09e4517c7987d70a882c420f1cff1a375345afdf157c8ce",
    "sealed-holdout-stem-scans.pdf": "0a67c392e3fe7fc14a240fe819258919f0395cf645ea345ab7737bed11de4c25",
}


def sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1 << 20), b""):
            digest.update(chunk)
    return digest.hexdigest()


def download(url: str, dest: Path) -> None:
    if dest.exists() and dest.stat().st_size > 1024:
        return
    dest.parent.mkdir(parents=True, exist_ok=True)
    tmp = dest.with_suffix(dest.suffix + ".part")
    request = urllib.request.Request(url, headers={"User-Agent": "Mozilla/5.0 (Lore sealed holdout builder)"})
    with urllib.request.urlopen(request, timeout=180) as response, tmp.open("wb") as out:
        shutil.copyfileobj(response, out)
    tmp.replace(dest)


def verify_sources(raw: Path) -> None:
    for name, meta in SOURCES.items():
        dest = raw / f"{name}.pdf"
        download(meta["url"], dest)
        actual = sha256_file(dest)
        if actual != meta["sha256"]:
            raise SystemExit(f"source hash mismatch for {name}: {actual} != {meta['sha256']}")


def slice_page_numbers(raw: Path, sources: list[tuple[str, list[int]]]) -> pymupdf.Document:
    out = pymupdf.open()
    for name, pages in sources:
        source = pymupdf.open(raw / f"{name}.pdf")
        for page in pages:
            if page < 1 or page > source.page_count:
                raise ValueError(f"{name} has {source.page_count} pages; asked for {page}")
            out.insert_pdf(source, from_page=page - 1, to_page=page - 1)
        source.close()
    return out


def save_doc(doc: pymupdf.Document, dest: Path) -> str:
    doc.save(dest, garbage=4, deflate=True)
    doc.close()
    return sha256_file(dest)


def build_degraded_scans(raw: Path, spec: dict, dest: Path) -> str:
    rng = np.random.default_rng(spec["seed"])
    source = pymupdf.open(raw / f"{spec['source']}.pdf")
    page_w, page_h = 8.5 * spec["dpi"], 11.0 * spec["dpi"]
    out = pymupdf.open()
    for index, page_number in enumerate(spec["pages"]):
        pix = source[page_number - 1].get_pixmap(dpi=spec["dpi"], colorspace=pymupdf.csRGB)
        img = Image.frombytes("RGB", [pix.width, pix.height], pix.samples).convert("L")
        img = ImageEnhance.Contrast(img).enhance(spec["contrast"])
        arr = np.asarray(img).astype(np.float32)
        arr = arr + rng.normal(0, spec["noise_sigma"], arr.shape)
        h, w = arr.shape
        yy, xx = np.mgrid[0:h, 0:w]
        gradient = 0.72 + 0.28 * (xx / max(w - 1, 1))
        vignette = 1.0 - 0.10 * (((xx - w / 2) / (w / 2)) ** 2 + ((yy - h / 2) / (h / 2)) ** 2)
        arr = np.clip(arr * gradient * vignette, 0, 255).astype(np.uint8)
        img = Image.fromarray(arr).filter(ImageFilter.GaussianBlur(spec["blur"]))
        img = img.rotate(
            spec["angles_deg"][index],
            resample=Image.Resampling.BICUBIC,
            expand=True,
            fillcolor=244,
        )
        canvas = Image.new("L", (int(page_w), int(page_h)), 244)
        img.thumbnail((int(page_w), int(page_h)), Image.Resampling.LANCZOS)
        canvas.paste(img, ((canvas.width - img.width) // 2, (canvas.height - img.height) // 2))
        jpg = io.BytesIO()
        canvas.save(jpg, format="JPEG", quality=spec["jpeg_quality"])
        page = out.new_page(width=8.5 * 72, height=11.0 * 72)
        page.insert_image(page.rect, stream=jpg.getvalue())
    source.close()
    return save_doc(out, dest)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, required=True, help="Folder for generated holdout PDFs")
    parser.add_argument("--raw", type=Path, default=None, help="Download cache (default <out>/raw)")
    parser.add_argument("--verify-only", action="store_true", help="Only verify source downloads")
    args = parser.parse_args()

    out = args.out.expanduser().resolve()
    raw = (args.raw or out / "raw").expanduser().resolve()
    out.mkdir(parents=True, exist_ok=True)
    raw.mkdir(parents=True, exist_ok=True)
    verify_sources(raw)
    if args.verify_only:
        print("sources verified")
        return

    fixtures: dict[str, dict] = {}
    for spec in OUTPUTS:
        doc = slice_page_numbers(raw, spec["slices"])
        dest = out / spec["file"]
        digest = save_doc(doc, dest)
        pages = sum(len(pages) for _, pages in spec["slices"])
        fixtures[spec["file"]] = {
            "ingest_title": spec["ingest_title"],
            "language": spec["language"],
            "subject": spec["subject"],
            "pages": pages,
            "source_pages": [
                {"source": name, "pages": pages, "url": SOURCES[name]["url"], "sha256": SOURCES[name]["sha256"]}
                for name, pages in spec["slices"]
            ],
            "sha256": digest,
        }
        if digest != REFERENCE_OUTPUT_SHA256.get(spec["file"]):
            print(f"note: {spec['file']} sha256 {digest}")

    scan_dest = out / SCAN_OUTPUT["file"]
    scan_digest = build_degraded_scans(raw, SCAN_OUTPUT, scan_dest)
    fixtures[SCAN_OUTPUT["file"]] = {
        "ingest_title": SCAN_OUTPUT["ingest_title"],
        "language": SCAN_OUTPUT["language"],
        "subject": SCAN_OUTPUT["subject"],
        "pages": len(SCAN_OUTPUT["pages"]),
        "source_pages": [
            {
                "source": SCAN_OUTPUT["source"],
                "pages": SCAN_OUTPUT["pages"],
                "url": SOURCES[SCAN_OUTPUT["source"]]["url"],
                "sha256": SOURCES[SCAN_OUTPUT["source"]]["sha256"],
            }
        ],
        "degradation": {k: v for k, v in SCAN_OUTPUT.items() if k not in ("file", "ingest_title", "language", "subject")},
        "sha256": scan_digest,
    }
    if scan_digest != REFERENCE_OUTPUT_SHA256.get(SCAN_OUTPUT["file"]):
        print(f"note: {SCAN_OUTPUT['file']} sha256 {scan_digest}")

    manifest = {
        "total_pages": sum(item["pages"] for item in fixtures.values()),
        "sources": SOURCES,
        "fixtures": fixtures,
        "reference_output_sha256": REFERENCE_OUTPUT_SHA256,
    }
    (out / "manifest.json").write_text(json.dumps(manifest, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(json.dumps({name: {"pages": item["pages"], "sha256": item["sha256"]} for name, item in fixtures.items()}, indent=2))


if __name__ == "__main__":
    main()
