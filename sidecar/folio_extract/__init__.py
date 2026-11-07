"""Folio extraction sidecar.

Speaks JSONL on stdout, writes files, keeps no state.

    python -m folio_extract probe
    python -m folio_extract extract --pdf book.pdf --out out/ [--dpi 140] [--no-page-images]
"""

__version__ = "0.1.0"
