import os
import sys
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))

from lore_extract import docling_backend, docling_worker  # noqa: E402
from lore_extract.main import (  # noqa: E402
    compact_table,
    needs_tesseract_fallback,
    pick_extractor,
    split_table_text,
    table_blocks,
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

    def test_table_section_rows_become_group_headings(self):
        table = (
            "| kind | example | note |\n"
            "| --- | --- | --- |\n"
            "| | 3.1 Active and passive | Aktiv |\n"
            "| Active | John wrote | 1971 |\n"
            "| | 3.2 The passive: use | Gebrauch |\n"
            "| 1 | It was scored | minute |"
        )
        parts = table_blocks(table)

        self.assertEqual(len(parts), 2)
        self.assertEqual(parts[0]["heading"], "3.1 Active and passive")
        self.assertEqual(parts[1]["heading"], "3.2 The passive: use")
        self.assertIn("John wrote", parts[0]["text"])
        self.assertIn("It was scored", parts[1]["text"])
        # The header repeats, so a group still reads as a table.
        for part in parts:
            self.assertTrue(part["text"].startswith("| kind | example | note |"))

    def test_table_header_can_be_the_section_label(self):
        table = (
            "| 3.1 Active and passive | 3.1 Active and passive | Aktiv |\n"
            "| --- | --- | --- |\n"
            "| Active | John wrote | 1971 |"
        )
        parts = table_blocks(table)

        self.assertEqual(parts[0]["heading"], "3.1 Active and passive")

    def test_table_section_heading_is_not_repeated_after_a_split(self):
        rows = "\n".join(f"| row {index} | {'x' * 60} |" for index in range(40))
        table = (
            "| a | b |\n| --- | --- |\n| | 9.9 A long section |\n" + rows
        )
        parts = table_blocks(table, limit=500)

        self.assertGreater(len(parts), 1)
        self.assertEqual(parts[0]["heading"], "9.9 A long section")
        self.assertTrue(all(part["heading"] is None for part in parts[1:]))


class FallbackTests(unittest.TestCase):
    def test_pdf_batch_refs_have_scopes_and_shifted_source_provenance(self):
        converter = mock.Mock()
        converter.convert.return_value = SimpleNamespace(document=object())
        args = SimpleNamespace(pdf=Path("source.pdf"),first_page=9,last_page=16,batch_pages=8)
        normalized = [{"page":1,"blocks":[{"text":"table","source_ref":"#/tables/0","source_provenance":[{"page_no":1}]}]}]
        with mock.patch.object(docling_worker,"build_converter",return_value=converter),mock.patch.object(docling_worker,"normalize",return_value=normalized):
            result = docling_worker.convert(args)
        self.assertEqual(result["pages"][0]["page"],9)
        block = result["pages"][0]["blocks"][0]
        self.assertEqual(block["source_ref"],"#/tables/0")
        self.assertEqual(block["source_scope"],"docling-pages-9-16")
        self.assertEqual(block["source_provenance"][0]["page_no"],9)

    def test_empty_docling_page_needs_tesseract(self):
        self.assertTrue(needs_tesseract_fallback([]))
        self.assertTrue(needs_tesseract_fallback([{"text": "short"}]))
        self.assertTrue(
            needs_tesseract_fallback([{"text": ""}, {"text": "14 chars here"}])
        )

    def test_real_text_does_not_need_tesseract(self):
        self.assertFalse(
            needs_tesseract_fallback([{"text": "a full paragraph of real text" * 3}])
        )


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
