import os
import sys
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))

from lore_extract import docling_backend  # noqa: E402
from lore_extract.main import (  # noqa: E402
    compact_table,
    pick_extractor,
    split_table_text,
)


class TableLayoutTests(unittest.TestCase):
    def test_compact_table_removes_alignment_padding(self):
        # Docling pads columns to the widest cell, which used to turn one
        # table header into thousands of spaces.
        source = (
            "| a" + " " * 60 + "| b |\n"
            "|" + "-" * 60 + "|" + "-" * 3 + "|\n"
            "| x   y | z |"
        )
        self.assertEqual(
            compact_table(source),
            "| a | b |\n| --- | --- |\n| x y | z |",
        )

    def test_compact_table_keeps_escaped_pipes(self):
        source = "| a\\|b | c |\n| --- | --- |\n| 1 | 2 |"
        self.assertEqual(
            compact_table(source),
            "| a\\|b | c |\n| --- | --- |\n| 1 | 2 |",
        )

    def test_split_table_repeats_the_header_on_every_part(self):
        rows = "\n".join(f"| row {index} | value {index} |" for index in range(60))
        text = "| term | meaning |\n| --- | --- |\n" + rows
        parts = split_table_text(text, limit=200)

        self.assertGreater(len(parts), 1)
        for part in parts:
            self.assertTrue(part.startswith("| term | meaning |\n| --- | --- |"))
            self.assertLessEqual(len(part), 400)

    def test_split_table_leaves_plain_text_alone(self):
        self.assertEqual(split_table_text("just a paragraph"), ["just a paragraph"])

    def test_split_table_leaves_a_short_table_alone(self):
        table = "| a | b |\n| --- | --- |\n| 1 | 2 |"
        self.assertEqual(split_table_text(table, limit=2000), [table])


class ExtractorSelectionTests(unittest.TestCase):
    def test_explicit_backends_are_not_rewritten(self):
        self.assertEqual(pick_extractor("pymupdf"), "pymupdf")
        self.assertEqual(pick_extractor("docling"), "docling")

    def test_auto_falls_back_when_docling_is_missing(self):
        with mock.patch.object(docling_backend, "available", return_value=False):
            self.assertEqual(pick_extractor("auto"), "pymupdf")
        with mock.patch.object(docling_backend, "available", return_value=True):
            self.assertEqual(pick_extractor("auto"), "docling")

    def test_missing_external_interpreter_is_ignored(self):
        with mock.patch.dict(
            os.environ, {"LORE_DOCLING_PYTHON": "C:/does/not/exist/python.exe"}
        ):
            self.assertIsNone(docling_backend.external_python())

    def test_external_interpreter_wins_over_the_sidecar_python(self):
        with mock.patch.dict(
            os.environ, {"LORE_DOCLING_PYTHON": sys.executable}
        ):
            self.assertEqual(docling_backend.external_python(), sys.executable)
            self.assertEqual(docling_backend.interpreter(), sys.executable)


if __name__ == "__main__":
    unittest.main()
