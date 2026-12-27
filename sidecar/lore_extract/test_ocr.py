import os
import sys
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))

from lore_extract.main import (
    _dedupe_overlapping_blocks,
    _heading_noise_reason,
    _merge_line_blocks,
    _ocr_blocks_from_rows,
    _render_worker_count,
    classify_ocr_blocks,
    find_tesseract,
    is_ocr_garbage_block,
    is_spelled_page_number_footer,
    parse_tesseract_tsv,
    recommended_figure_dpi,
    recommended_ocr_dpi,
    recommended_render_dpi,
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
    def test_render_workers_parallelize_only_larger_macos_and_windows_jobs(self):
        for platform in ("darwin", "win32"):
            with (
                self.subTest(platform=platform),
                mock.patch.object(sys, "platform", platform),
                mock.patch.object(os, "cpu_count", return_value=10),
            ):
                self.assertEqual(_render_worker_count(20), 8)
                self.assertEqual(_render_worker_count(8), 8)
                self.assertEqual(_render_worker_count(7), 1)
            with (
                self.subTest(platform=platform),
                mock.patch.object(sys, "platform", platform),
                mock.patch.object(os, "cpu_count", return_value=None),
            ):
                self.assertEqual(_render_worker_count(20), 1)
        with (
            mock.patch.object(sys, "platform", "linux"),
            mock.patch.object(os, "cpu_count", return_value=10),
        ):
            self.assertEqual(_render_worker_count(20), 1)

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
            + '\n5\t1\t1\t1\t1\t1\t10\t10\t20\t20\t90\t"quote\n'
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

    def test_recommended_render_dpi_caps_oversized_scans_and_keeps_normal_a4(self):
        class GiantScanPage:
            rect = type("Rect", (), {"width": 2025.0, "height": 2771.0})()

            def get_images(self, full=True):
                return [(1, 0, 2025, 2771, 8, 0, 0, "")]

        class NormalA4Page:
            rect = type("Rect", (), {"width": 595.0, "height": 842.0})()

            def get_images(self, full=True):
                return []

        dpi = recommended_render_dpi(GiantScanPage(), 140, max_edge_px=2000)
        rendered_max_edge = (2771.0 / 72.0) * dpi
        self.assertLessEqual(rendered_max_edge, 2020)
        self.assertLess(dpi, 72)
        self.assertEqual(
            recommended_render_dpi(NormalA4Page(), 140, max_edge_px=2000), 140
        )

        class WideFoldoutPage:
            rect = SimpleNamespace(width=2918.0, height=596.0)

            def get_images(self, full=True):
                return []

        self.assertEqual(
            recommended_render_dpi(WideFoldoutPage(), 140, max_edge_px=2000), 140
        )

    def test_render_dpi_does_not_cap_vector_page_for_inline_photo(self):
        class Rect:
            x0, y0, x1, y1 = 100.0, 100.0, 300.0, 300.0
            width = 200.0
            height = 200.0

        class Page:
            rect = SimpleNamespace(width=595.0, height=842.0)

            def get_images(self, full=True):
                return [(7, 0, 640, 640, 8, 0, 0, "")]

            def get_text(self, _kind):
                return "A full vector textbook page with crisp body text and a single inline photo."

            def get_image_rects(self, _xref):
                return [Rect()]

        self.assertEqual(recommended_render_dpi(Page(), 140), 140)

    def test_render_dpi_caps_full_page_scan_and_figure_crop_at_native_size(self):
        class Rect:
            x0, y0, x1, y1 = 348.0, 300.0, 696.0, 614.0
            width = 348.0
            height = 314.0

        class ScanPage:
            rect = SimpleNamespace(width=595.0, height=842.0)

            def get_images(self, full=True):
                return [(9, 0, 725, 655, 8, 0, 0, "")]

            def get_text(self, _kind):
                return "x" * 5000

            def get_image_rects(self, _xref):
                # 725x655 px displayed at 348x314 pt -> native ~150 dpi.
                return [Rect()]

        # A full-page image on a text-layer page still caps because it covers
        # the whole page.
        class FullPageScan(ScanPage):
            def get_image_rects(self, _xref):
                return [
                    SimpleNamespace(
                        x0=0.0, y0=0.0, x1=595.0, y1=842.0, width=595.0, height=842.0
                    )
                ]

        self.assertLess(recommended_render_dpi(FullPageScan(), 140), 100)
        self.assertEqual(recommended_figure_dpi(ScanPage(), Rect(), 170), 150)

    def test_recommended_figure_dpi_caps_oversized_scanned_crops(self):
        class GiantScanPage:
            rect = type("Rect", (), {"width": 2025.0, "height": 2771.0})()

            def get_images(self, full=True):
                return [(1, 0, 2025, 2771, 8, 0, 0, "")]

        rect = type("Rect", (), {"width": 1670.5, "height": 690.6})()
        dpi = recommended_figure_dpi(GiantScanPage(), rect, 170, max_edge_px=1600)
        self.assertLessEqual((1670.5 / 72.0) * dpi, 1620)
        self.assertLessEqual(dpi, 72)

        small_rect = type("Rect", (), {"width": 334.0, "height": 397.0})()
        self.assertEqual(recommended_figure_dpi(GiantScanPage(), small_rect, 170), 72)

    def test_ocr_blocks_preserve_real_per_block_confidence(self):
        rows = [
            word(1, 1, 1, 10, 100, "Clean", conf=96.0),
            word(1, 1, 1, 60, 100, "text", conf=92.0),
            word(2, 1, 1, 10, 200, "Fuzzy", conf=42.0),
            word(2, 1, 1, 60, 200, "scan", conf=38.0),
        ]
        blocks, page_conf = _ocr_blocks_from_rows(rows, 72)
        self.assertEqual(blocks[0]["confidence"], 0.94)
        self.assertEqual(blocks[1]["confidence"], 0.4)
        self.assertIsNotNone(page_conf)

    def test_is_ocr_garbage_block_drops_photo_noise_and_keeps_real_content(self):
        garbage = [
            {"text": "|", "confidence": 0.4},
            {"text": "|}", "confidence": 0.3},
            {"text": "®", "confidence": 0.5},
            {"text": "ß", "confidence": 0.3},
            {"text": "D > > > D P > F > D >", "confidence": 0.45},
            {"text": "N An An A A A Ar rt A a A nn An Ar Ai", "confidence": 0.5},
            {"text": "Ree ge ae ae a ee ae gt a a a a a a", "confidence": 0.5},
            {"text": "OOOOOOODC O05 pe oO py", "confidence": 0.4},
        ]
        for block in garbage:
            self.assertTrue(is_ocr_garbage_block(block), f"should drop {block!r}")

        keep = [
            {
                "text": "1 On the way to Sydney",
                "type": "heading",
                "heading": True,
                "confidence": 0.6,
            },
            {"text": "12", "confidence": 0.9},
            {"text": "dolphin ['dɔlfɪn] Delfin", "confidence": 0.6},
            {"text": "a + b = c / 2 + 1", "confidence": 0.8},
            {
                "text": "Stay in The Rocks, the lively historical quarter.",
                "confidence": 0.96,
            },
            {"text": "A", "confidence": 0.95},
        ]
        for block in keep:
            self.assertFalse(is_ocr_garbage_block(block), f"should keep {block!r}")

    def test_is_ocr_garbage_block_keeps_equations_and_fill_blank_lines(self):
        for text in (
            "( x + y ) = ( a - b )",
            "a) ___ + ___ = ___",
            "3x + 5 = 20",
        ):
            self.assertFalse(
                is_ocr_garbage_block({"text": text, "confidence": 0.8}),
                f"should keep {text!r}",
            )
        for text in (
            "D > > > D P > F > D >",
            "> ik =) F > > > P",
            "> > > >",
        ):
            self.assertTrue(
                is_ocr_garbage_block({"text": text, "confidence": 0.45}),
                f"should drop {text!r}",
            )

    def test_is_spelled_page_number_footer(self):
        self.assertTrue(is_spelled_page_number_footer("122 one hundred and twenty-two"))
        self.assertTrue(is_spelled_page_number_footer("one hundred and twenty-three"))
        self.assertTrue(is_spelled_page_number_footer("two hundred and thirty-eight"))
        self.assertTrue(is_spelled_page_number_footer("einhundertzweiundzwanzig 122"))
        self.assertTrue(is_spelled_page_number_footer("8 eight"))
        self.assertTrue(is_spelled_page_number_footer("12 zwölf"))
        self.assertFalse(
            is_spelled_page_number_footer("Sydney has more than 100 beaches")
        )
        self.assertFalse(
            is_spelled_page_number_footer("One hundred years ago in Australia")
        )
        self.assertFalse(is_spelled_page_number_footer("Unit 1"))

    def test_url_headings_rejected_and_ultra_low_conf_fragments_dropped(self):
        self.assertEqual(_heading_noise_reason("www.cornelsen.de www.vwv.de"), "url")
        self.assertEqual(_heading_noise_reason("https://example.org/test"), "url")
        self.assertIsNone(_heading_noise_reason("2. Europa im Aufbruch"))
        self.assertIsNone(_heading_noise_reason("U.S. History"))

        self.assertTrue(
            is_ocr_garbage_block(
                {
                    "text": "i ee gemacht: RS Zins en a ae niten, Termin fı",
                    "confidence": 0.232,
                }
            )
        )
        self.assertTrue(
            is_ocr_garbage_block({"text": "per Post ee “ Er", "confidence": 0.32})
        )
        self.assertFalse(
            is_ocr_garbage_block(
                {"text": '„Wirtschaftswunder" im Westen', "confidence": 0.572}
            )
        )


class DedupeOverlappingBlockTests(unittest.TestCase):
    def test_overlapping_duplicate_layers_are_collapsed(self):
        blocks = [
            {"text": "Einführung in das Thema", "bbox": [34, 324, 163, 335]},
            {
                "text": "Jedes Kapitel beginnt mit einer Auftaktdoppelseite.",
                "bbox": [29, 338, 301, 349],
            },
            {
                "text": "Einführung in das Thema\nMethode\nJedes Kapitel beginnt mit einer Auftaktdoppelseite.",
                "bbox": [29, 324, 365, 349],
            },
            {"text": "Einführung in das Thema", "bbox": [34, 324, 163, 335]},
        ]
        kept = _dedupe_overlapping_blocks(blocks)
        self.assertEqual(
            [block["text"] for block in kept],
            [
                "Einführung in das Thema",
                "Jedes Kapitel beginnt mit einer Auftaktdoppelseite.",
            ],
        )

    def test_prefix_duplicate_keeps_longer_text_once(self):
        blocks = [
            {"text": "Die Mauer war ein Symbol der Teilung", "bbox": [10, 10, 100, 20]},
            {
                "text": "Die Mauer war ein Symbol der Teilung Berlins.",
                "bbox": [10, 10, 200, 20],
            },
        ]
        kept = _dedupe_overlapping_blocks(blocks)
        self.assertEqual(
            [block["text"] for block in kept],
            ["Die Mauer war ein Symbol der Teilung Berlins."],
        )

    def test_repeated_text_at_distinct_positions_is_kept(self):
        blocks = [
            {"text": "Berlin", "bbox": [10, 10, 40, 20]},
            {"text": "Berlin", "bbox": [110, 10, 140, 20]},
            {"text": "Berlin", "bbox": [210, 200, 240, 210]},
        ]
        self.assertEqual(len(_dedupe_overlapping_blocks(blocks)), 3)


class MergeLineBlockTests(unittest.TestCase):
    def test_merges_consecutive_body_lines_in_same_column(self):
        blocks = [
            {
                "text": "Erste Zeile des Absatzes",
                "bbox": [30, 100, 300, 112],
                "size": 9.0,
                "bold": False,
            },
            {
                "text": "zweite Zeile des Absatzes",
                "bbox": [30, 112.5, 300, 124.5],
                "size": 9.2,
                "bold": False,
            },
            {
                "text": "dritte Zeile.",
                "bbox": [30, 125, 220, 137],
                "size": 9.1,
                "bold": False,
            },
        ]
        merged = _merge_line_blocks(blocks)
        self.assertEqual(len(merged), 1)
        self.assertEqual(
            merged[0]["text"],
            "Erste Zeile des Absatzes\nzweite Zeile des Absatzes\ndritte Zeile.",
        )
        self.assertEqual(merged[0]["bbox"], [30.0, 100.0, 300.0, 137.0])

    def test_keeps_columns_and_font_changes_separate(self):
        blocks = [
            {
                "text": "linke Spalte",
                "bbox": [30, 100, 200, 112],
                "size": 9.0,
                "bold": False,
            },
            {
                "text": "rechte Spalte",
                "bbox": [320, 100, 500, 112],
                "size": 9.0,
                "bold": False,
            },
            {
                "text": "Große Überschrift",
                "bbox": [30, 200, 400, 226],
                "size": 18.0,
                "bold": False,
            },
            {
                "text": "Fließtext darunter",
                "bbox": [30, 228, 400, 240],
                "size": 9.0,
                "bold": False,
            },
        ]
        merged = _merge_line_blocks(blocks)
        self.assertEqual(len(merged), 4)

    def test_splits_numbered_items_and_paragraph_boundaries(self):
        blocks = [
            {
                "text": "Ein vollständiger Satz endet hier.",
                "bbox": [30, 100, 300, 112],
                "size": 9.0,
                "bold": False,
            },
            {
                "text": "Neuer Absatz beginnt danach",
                "bbox": [30, 112, 300, 124],
                "size": 9.0,
                "bold": False,
            },
            {"text": "1", "bbox": [30, 130, 38, 138], "size": 9.0, "bold": False},
            {
                "text": "Aufgabe eins",
                "bbox": [30, 140, 300, 152],
                "size": 9.0,
                "bold": False,
            },
            {
                "text": "2\nAufgabe zwei",
                "bbox": [30, 160, 300, 172],
                "size": 9.0,
                "bold": False,
            },
        ]
        merged = _merge_line_blocks(blocks)
        self.assertEqual(
            [block["text"] for block in merged],
            [
                "Ein vollständiger Satz endet hier.",
                "Neuer Absatz beginnt danach",
                "1\nAufgabe eins",
                "2\nAufgabe zwei",
            ],
        )

    def test_large_vertical_gap_stays_separate(self):
        blocks = [
            {
                "text": "Ende des Absatzes",
                "bbox": [30, 100, 300, 112],
                "size": 9.0,
                "bold": False,
            },
            {
                "text": "Nächster Abschnitt",
                "bbox": [30, 150, 300, 162],
                "size": 9.0,
                "bold": False,
            },
        ]
        self.assertEqual(len(_merge_line_blocks(blocks)), 2)

    def test_zero_hyphen_newline_only_break(self):
        from lore_extract.textclean import fix_zero_hyphen_breaks

        self.assertEqual(
            fix_zero_hyphen_breaks("Entnazifizie\nrung"),
            "Entnazifizierung",
        )
        self.assertEqual(
            fix_zero_hyphen_breaks("Einig\nkeit"),
            "Einigkeit",
        )
        # Paragraph breaks (double newline) and unrelated words stay untouched.
        self.assertEqual(
            fix_zero_hyphen_breaks("Entnazifizie\n\nrung"),
            "Entnazifizie\n\nrung",
        )
        self.assertEqual(
            fix_zero_hyphen_breaks("Haus\nbaum"),
            "Haus\nbaum",
        )


if __name__ == "__main__":
    unittest.main()
