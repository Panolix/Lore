"""Lore extraction sidecar.

Speaks JSONL on stdout, writes files, keeps no state.

    python -m lore_extract probe
    python -m lore_extract extract --pdf book.pdf --out out/ [--dpi 140] [--no-page-images]
"""

__version__ = "1.0.12"
