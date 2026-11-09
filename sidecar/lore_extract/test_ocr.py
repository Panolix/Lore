import os
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))

from lore_extract.main import (  # noqa: E402
    _ocr_blocks_from_rows,
    classify_ocr_blocks,
    find_tesseract,
    parse_tesseract_tsv,
    recommended_ocr_dpi,
)


def word(block, paragraph, line, left, top, text, conf=95.0, width=40, height=20):
    return {
        "level": "5",
        "block_num": str(block),
        "par_num": str(paragraph),
        "line_num": str(line),
        "left": str(left),
        "top": str(top),
        "width": str(width),
        "height": str(height),
        "conf": str(conf),
        "text": text,
    }


class OcrLayoutTests(unittest.TestCase):
    def test_user_local_tesseract_override_wins_over_path(self):
        with tempfile.TemporaryDirectory() as folder:
            binary = Path(folder) / "tesseract.exe"
            binary.write_bytes(b"fixture")
            with mock.patch.dict(os.environ, {"LORE_TESSERACT": str(binary)}):
                self.assertEqual(find_tesseract(), str(binary))

    def test_two_columns_keep_tesseract_block_order(self):
        # Both lines start at the same y. A global y-sort would interleave them.
        rows = [
            word(1, 1, 1, 10, 100, "left"),
            word(2, 1, 1, 900, 100, "right"),
            word(1, 1, 2, 10, 140, "column"),
            word(2, 1, 2, 900, 140, "column"),
        ]
        blocks, confidence = _ocr_blocks_from_rows(rows, 72)

        self.assertEqual(
            [block["text"] for block in blocks],
            ["left column", "right column"],
        )
        self.assertEqual(confidence, 95.0)

    def test_words_are_joined_left_to_right(self):
        rows = [
            word(1, 1, 1, 80, 100, "world"),
            word(1, 1, 1, 10, 100, "hello"),
        ]
        blocks, _ = _ocr_blocks_from_rows(rows, 72)
        self.assertEqual(blocks[0]["text"], "hello world")

    def test_multiline_wide_gap_splits_columns(self):
        rows = [
            word(1, 1, 1, 10, 100, "left1", width=40),
            word(1, 1, 1, 900, 100, "right1", width=40),
            word(1, 1, 2, 10, 140, "left2", width=40),
            word(1, 1, 2, 900, 140, "right2", width=40),
        ]
        blocks, _ = _ocr_blocks_from_rows(rows, 72)
        self.assertEqual(
            [block["text"] for block in blocks],
            ["left1 left2", "right1 right2"],
        )

    def test_single_line_wide_gap_is_not_a_table(self):
        rows = [
            word(1, 1, 1, 10, 100, "1", width=30),
            word(1, 1, 1, 900, 100, "Para Practice", width=200),
        ]
        blocks, _ = _ocr_blocks_from_rows(rows, 72)
        self.assertEqual([block["text"] for block in blocks], ["1 Para Practice"])

    def test_german_umlauts_survive_tsv_parsing(self):
        rows = [word(1, 1, 1, 10, 100, "Übung für Länder")]
        blocks, _ = _ocr_blocks_from_rows(rows, 72)
        self.assertEqual(blocks[0]["text"], "Übung für Länder")

    def test_dotless_i_inside_pronunciation_becomes_small_capital_i(self):
        rows = [word(1, 1, 1, 10, 100, "['dıstrıkt] district")]
        blocks, _ = _ocr_blocks_from_rows(rows, 72)
        self.assertEqual(blocks[0]["text"], "['dɪstrɪkt] district")

    def test_german_gender_slashes_are_searchable_words(self):
        rows = [word(1, 1, 1, 10, 100, "Verkäufer/in und Schüler/innen")]
        blocks, _ = _ocr_blocks_from_rows(rows, 72)
        self.assertEqual(blocks[0]["text"], "Verkäuferin und Schülerinnen")

    def test_quote_in_word_does_not_swallow_following_tsv_rows(self):
        header = (
            "level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\t"
            "left\ttop\twidth\theight\tconf\ttext"
        )
        raw = (
            header
            + "\n5\t1\t1\t1\t1\t1\t10\t10\t20\t20\t90\t\"quote\n"
            + "5\t1\t1\t1\t1\t2\t40\t10\t20\t20\t90\tnext\n"
        )
        rows = parse_tesseract_tsv(raw)
        self.assertEqual([row["text"] for row in rows], ['"quote', "next"])

    def test_contents_page_does_not_create_chapter_headings(self):
        blocks = [
            {"text": "Unit 3 Big dreams - small steps .... 56"},
            {"text": "Unit 4 Connecting in English .... 76"},
            {"text": "Grammar File .... 149"},
            {"text": "Dictionary .... 204"},
        ]
        self.assertEqual(classify_ocr_blocks(blocks), [(False, 0)] * 4)

    def test_unit_overview_page_does_not_create_chapter_headings(self):
        blocks = [
            {"text": "Unit 3"},
            {"text": "Big dreams - small steps"},
            {"text": "Unit 4"},
            {"text": "Connecting in English"},
            {"text": "Skills File 122"},
            {"text": "Grammar File 148"},
            {"text": "Dictionary English - German 204"},
        ]
        self.assertEqual(classify_ocr_blocks(blocks), [(False, 0)] * 7)

    def test_cross_references_do_not_make_a_page_a_contents_page(self):
        # A body page can cite "Unit 1: p. 14" twice; only bare "Unit 3" lines
        # are a table of contents.
        blocks = [
            {"text": "GF 1 The tenses Die Zeitformen"},
            {"text": "Unit 1: p. 14, exercise 2"},
            {"text": "Some body text follows here."},
            {"text": "Unit 2: p. 40, exercise 5"},
            {"text": "More body text that is long enough to count as a paragraph."},
        ]
        result = classify_ocr_blocks(blocks)
        self.assertEqual(result[0], (True, 2))

    def test_low_resolution_scan_is_not_upscaled_to_300(self):
        class Page:
            rect = type("Rect", (), {"width": 2025.0, "height": 2771.0})()

            def get_images(self, full=True):
                return [(1, 0, 2025, 2771, 8, 0, 0, "")]

        self.assertEqual(recommended_ocr_dpi(Page(), 300), 150)


if __name__ == "__main__":
    unittest.main()
