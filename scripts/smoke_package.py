"""Run with the staged Python and CLI, with no developer sidecar overrides."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

from make_sample import bio_book


def main():
    exe = Path(sys.argv[1]).resolve(strict=True)
    with tempfile.TemporaryDirectory(prefix="lore-package-") as directory:
        root = Path(directory)
        env = {k: v for k, v in os.environ.items() if not k.startswith("LORE_")}
        env.update(HOME=directory, USERPROFILE=directory, APPDATA=directory,
                   LOCALAPPDATA=directory, PYTHONNOUSERSITE="1", HF_HUB_OFFLINE="1")
        env.pop("PYTHONPATH", None)

        def cli(*args):
            return subprocess.check_output(
                [exe, "--vault", root / "vault", *args], cwd=root, env=env,
                timeout=120, encoding="utf-8",
            )

        pdf = root / "biology.pdf"
        bio_book(pdf)
        cli("add", pdf, "--extractor", "pymupdf", "--language", "de", "--no-embed")
        hits = json.loads(cli("search", "Chloroplasten", "--no-rerank", "--json"))
        if not any(hit["source_location"]["kind"] == "page" for hit in hits["results"]):
            raise RuntimeError("packaged CLI did not return a citable PDF passage")
        print("Packaged PDF extraction and keyword search passed")


if __name__ == "__main__":
    main()
