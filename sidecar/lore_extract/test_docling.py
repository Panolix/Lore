import json
import os
import socket
import sys
import tempfile
import threading
import time
import unittest
from contextlib import redirect_stderr
from io import StringIO
from pathlib import Path
from types import SimpleNamespace
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))

from lore_extract import (
    docling_backend,
    docling_daemon,
    docling_worker,
    formula_preflight,
)
from lore_extract.main import (
    _apply_outline_headings,
    _attach_nearby_caption_fallbacks,
    _build_outline_map,
    _chapter_opener_blocks,
    _demote_overlapping_headings,
    _detect_display_openers,
    _docling_page_ocr_used,
    _drop_page_background_pictures,
    _margin_page_candidate,
    _merge_ocr_with_table_blocks,
    _page_has_oversized_picture,
    _parse_numbered_toc_lines,
    _should_accept_tesseract_fallback,
    compact_table,
    detect_printed_page,
    drop_decorative_figures,
    needs_tesseract_fallback,
    pick_extractor,
    split_table_text,
    table_blocks,
    table_looks_like_misread_prose,
)
from lore_extract.textclean import format_formula_text, join_soft_hyphenation


class FigureCaptionFallbackTests(unittest.TestCase):
    def _record(self, caption=None, bbox=None):
        return {
            "figure_id": "book-p0005-f01",
            "page": 5,
            "bbox": bbox or [125.9, 99.4, 430.4, 298.2],
            "caption": caption,
            "caption_refs": None,
        }

    def test_empty_caption_uses_nearby_cue_block_without_touching_prose(self):
        record = self._record()
        pages = [
            {
                "page": 5,
                "blocks": [
                    {
                        "type": "paragraph",
                        "text": "FIGURE 1.25 A bank stack contains one hundred bills.",
                        "bbox": [69.3, 304.3, 499.5, 325.9],
                    },
                    {
                        "type": "paragraph",
                        "text": "Strategy",
                        "bbox": [70.6, 329.8, 116.2, 345.0],
                    },
                ],
            }
        ]
        before = json.dumps(pages, sort_keys=True)
        records = _attach_nearby_caption_fallbacks([record], pages)
        self.assertEqual(
            records[0]["caption"],
            "FIGURE 1.25 A bank stack contains one hundred bills.",
        )
        self.assertIsNone(records[0]["caption_refs"])
        self.assertEqual(json.dumps(pages, sort_keys=True), before)

    def test_existing_caption_is_never_replaced(self):
        record = self._record(caption="Original caption")
        pages = [
            {
                "page": 5,
                "blocks": [
                    {
                        "type": "paragraph",
                        "text": "Abb. 1 Näherer Block",
                        "bbox": [130.0, 300.0, 420.0, 315.0],
                    }
                ],
            }
        ]
        _attach_nearby_caption_fallbacks([record], pages)
        self.assertEqual(record["caption"], "Original caption")

    def test_caption_cues_above_table_blocks_and_geometry_guards(self):
        above = {
            "figure_id": "above",
            "page": 2,
            "bbox": [100.0, 200.0, 300.0, 300.0],
            "caption": None,
        }
        pages = [
            {
                "page": 2,
                "blocks": [
                    {
                        "type": "paragraph",
                        "text": "Quelle: Wikimedia Commons",
                        "bbox": [110.0, 182.0, 290.0, 196.0],
                    },
                    {
                        "type": "table",
                        "text": "Abb. 9 Tabellenblock",
                        "bbox": [110.0, 302.0, 290.0, 310.0],
                    },
                    {
                        "type": "paragraph",
                        "text": "Abb. 9 zu weit entfernt",
                        "bbox": [110.0, 346.0, 290.0, 360.0],
                    },
                    {
                        "type": "paragraph",
                        "text": "Abb. 9 kaum Überlappung",
                        "bbox": [350.0, 305.0, 590.0, 320.0],
                    },
                    {
                        "type": "paragraph",
                        "text": "Fließtext ohne Bildunterschrift",
                        "bbox": [110.0, 305.0, 290.0, 320.0],
                    },
                ],
            }
        ]
        _attach_nearby_caption_fallbacks([above], pages)
        self.assertEqual(above["caption"], "Quelle: Wikimedia Commons")

        # Each rejected candidate above must leave an uncaptioned figure alone.
        lone_record = {
            "figure_id": "lone",
            "page": 3,
            "bbox": [100.0, 200.0, 300.0, 300.0],
            "caption": None,
        }
        rejected_pages = [
            {
                "page": 3,
                "blocks": [
                    {
                        "type": "table",
                        "text": "TABLE 1.1 table caption",
                        "bbox": [100.0, 302.0, 300.0, 315.0],
                    },
                    {
                        "type": "paragraph",
                        "text": "Abb. 3 beyond the 45 pt band",
                        "bbox": [100.0, 346.0, 300.0, 360.0],
                    },
                    {
                        "type": "paragraph",
                        "text": "Abb. 3 narrow overlap",
                        "bbox": [280.0, 302.0, 560.0, 315.0],
                    },
                    {
                        "type": "paragraph",
                        "text": "Plain prose under the figure",
                        "bbox": [100.0, 302.0, 300.0, 315.0],
                    },
                ],
            }
        ]
        _attach_nearby_caption_fallbacks([lone_record], rejected_pages)
        self.assertIsNone(lone_record["caption"])

    def test_whitespace_caption_invalid_boxes_and_case_insensitive_cue(self):
        record = self._record(caption="   \n")
        bad_record = {"figure_id": "bad", "page": 5, "bbox": [1.0, 2.0], "caption": None}
        pages = [
            "not a page",
            {
                "page": 5,
                "blocks": [
                    {
                        "type": "paragraph",
                        "text": "FIG. 2 malformed bbox ignored",
                        "bbox": [130.0, 300.0],
                    },
                    {
                        "type": "paragraph",
                        "text": "fig. 2 case-insensitive cue",
                        "bbox": [130.0, 300.0, 430.0, 316.0],
                    },
                ],
            },
        ]
        records = _attach_nearby_caption_fallbacks([record, bad_record], pages)
        self.assertEqual(records[0]["caption"], "fig. 2 case-insensitive cue")
        self.assertIsNone(records[1]["caption"])

    def test_nearest_cue_block_wins(self):
        record = self._record()
        pages = [
            {
                "page": 5,
                "blocks": [
                    {
                        "type": "paragraph",
                        "text": "Fig. 2 weiter oben",
                        "bbox": [130.0, 40.0, 430.0, 56.0],
                    },
                    {
                        "type": "paragraph",
                        "text": "Fig. 1 direkt darunter",
                        "bbox": [130.0, 300.0, 430.0, 316.0],
                    },
                ],
            }
        ]
        _attach_nearby_caption_fallbacks([record], pages)
        self.assertEqual(record["caption"], "Fig. 1 direkt darunter")

    def test_numbered_m_and_q_cues_match_two_through_nine(self):
        for cue in ["M2–M9 Längsschnitt", "M 4 Detailkarte", "Q7 Grundriss", "Q 9 Skizze"]:
            record = self._record()
            pages = [
                {
                    "page": 5,
                    "blocks": [
                        {
                            "type": "paragraph",
                            "text": cue,
                            "bbox": [130.0, 300.0, 430.0, 316.0],
                        }
                    ],
                }
            ]
            _attach_nearby_caption_fallbacks([record], pages)
            self.assertEqual(record["caption"], cue)

    def test_trailing_german_photo_and_caricature_credits(self):
        for cue in [
            "Der Bundestag in Bonn, 1961. Foto, 1961.",
            "Die Teilung Berlins. Karikatur, 1961.",
            "Mauerbau am 13. August. Foto, 1961",
        ]:
            record = self._record()
            pages = [
                {
                    "page": 5,
                    "blocks": [
                        {
                            "type": "paragraph",
                            "text": cue,
                            "bbox": [130.0, 300.0, 430.0, 316.0],
                        }
                    ],
                }
            ]
            _attach_nearby_caption_fallbacks([record], pages)
            self.assertEqual(record["caption"], cue)

        record = self._record()
        pages = [
            {
                "page": 5,
                "blocks": [
                    {
                        "type": "paragraph",
                        "text": "Die Fotografie zeigt den Bundestag in Bonn im Jahr 1961.",
                        "bbox": [130.0, 300.0, 430.0, 316.0],
                    }
                ],
            }
        ]
        _attach_nearby_caption_fallbacks([record], pages)
        self.assertIsNone(record["caption"])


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
        self.assertEqual(
            compact_table("| region | value |\n| --- | --- |\n| Ge- samt | 21 |"),
            "| region | value |\n| --- | --- |\n| Gesamt | 21 |",
        )

    def test_merge_ocr_with_table_blocks_drops_overlapping_ocr(self):
        table = {
            "text": "| a | b |\n| --- | --- |\n| 1 | 2 |",
            "bbox": [10, 10, 100, 100],
            "type": "table",
        }
        overlapping = {"text": "inside table", "bbox": [20, 20, 60, 60]}
        below = {"text": "below table", "bbox": [10, 150, 100, 180]}
        merged = _merge_ocr_with_table_blocks([table], [overlapping, below])
        self.assertEqual(
            [block["text"] for block in merged], [table["text"], below["text"]]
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

    def test_prose_boxes_misread_as_tables_are_detected_but_real_tables_are_kept(self):
        paragraph = (
            "Im Teil Grundlagen enthält der Lehrplan Ziele und Aufgaben der Oberschule sowie Aussagen zum Unterricht. "
            * 2
        )
        misread = (
            "|  |  |  |\n| --- | --- | --- |\n"
            f"| Grundstruktur | {paragraph} | {paragraph} |"
        )
        self.assertTrue(table_looks_like_misread_prose(misread))
        real = (
            "| Land | Arbeitskosten in Euro |\n| --- | --- |\n"
            "| Schweiz | 58,13 |\n| Norwegen | 49,28 |"
        )
        self.assertFalse(table_looks_like_misread_prose(real))
        empty_header_numbers = (
            "|  | 1998 | 2015 |\n| --- | --- | --- |\n| China | 64,7 | 137,2 |"
        )
        self.assertFalse(table_looks_like_misread_prose(empty_header_numbers))

    def test_running_header_page_numbers_are_detected_without_year_false_positives(
        self,
    ):
        self.assertEqual(
            _margin_page_candidate(
                "5 Informationen zur politischen Bildung Nr. 341/2019"
            ),
            "5",
        )
        self.assertEqual(_margin_page_candidate("GY – EN 2019 17"), "17")
        self.assertEqual(_margin_page_candidate("4 2019 GY – EN"), "4")
        self.assertIsNone(_margin_page_candidate("2019 OS – EN"))
        # School worksheet header must not become printed page 10.
        self.assertIsNone(_margin_page_candidate("Klasse 7 bis 10"))
        self.assertIsNone(_margin_page_candidate("Kapitel 3"))
        self.assertIsNone(_margin_page_candidate("Seite 10"))
        blocks = [
            {"text": "1 Einleitung", "bbox": [0, 5, 100, 12]},
            {"text": "Kapiteltext", "bbox": [50, 200, 500, 400]},
        ]
        # "1 Einleitung" on physical page 120 is a section header, not a page number.
        self.assertIsNone(detect_printed_page(blocks, 842, page_number=120))
        footer = [
            {
                "text": "120 Informationen zur politischen Bildung Nr. 341/2019",
                "bbox": [30, 810, 550, 822],
            }
        ]
        self.assertEqual(detect_printed_page(footer, 842, page_number=120), "120")

    def test_decorative_thumbnail_grids_qr_and_logos_are_dropped_but_figures_kept(self):
        records = [{"page": 68, "width": 145, "height": 200} for _ in range(14)]
        records += [
            {"page": 67, "width": 104, "height": 169},  # FSC logo
            {"page": 67, "width": 118, "height": 117},  # QR code
            {"page": 68, "width": 262, "height": 117},  # bpb wordmark banner
            {"page": 9, "width": 1225, "height": 626},  # real photo
            {"page": 45, "width": 600, "height": 721},  # real chart
        ]
        kept = drop_decorative_figures(records)
        self.assertEqual(
            [(item["page"], item["width"]) for item in kept],
            [(9, 1225), (45, 600)],
        )
        # One small icon on an otherwise normal page is also removed, but a
        # page with fewer than 12 small crops keeps its non-tiny pictures.
        self.assertEqual(
            drop_decorative_figures([{"page": 2, "width": 575, "height": 339}]),
            [{"page": 2, "width": 575, "height": 339}],
        )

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
        table = "| a | b |\n| --- | --- |\n| | 9.9 A long section |\n" + rows
        parts = table_blocks(table, limit=500)

        self.assertGreater(len(parts), 1)
        self.assertEqual(parts[0]["heading"], "9.9 A long section")
        self.assertTrue(all(part["heading"] is None for part in parts[1:]))


class OutlineHeadingTests(unittest.TestCase):
    def test_bookmark_outline_maps_chapters_and_subsections(self):
        outline = [
            {"level": 1, "title": "Whole book", "page": 1},
            {"level": 2, "title": "Kapitel 1: Handel", "page": 4},
            {"level": 3, "title": "Chancen und Risiken", "page": 4},
            {"level": 2, "title": "Kapitel 2: Finanzen", "page": 10},
            {"level": 2, "title": "Placeholder", "page": -1},
        ]
        mapping = _build_outline_map(outline)
        self.assertEqual(mapping[4]["kapitel 1: handel"], 1)
        self.assertEqual(mapping[4]["chancen und risiken"], 2)
        self.assertEqual(mapping[10]["kapitel 2: finanzen"], 1)
        self.assertNotIn(-1, mapping)

    def test_outline_levels_promote_real_headings_and_demote_layout_titles(self):
        outline = [
            {"level": 1, "title": "Whole book", "page": 1},
            {"level": 2, "title": "Kapitel 1: Handel", "page": 4},
            {"level": 3, "title": "Chancen und Risiken", "page": 4},
            {"level": 2, "title": "Kapitel 2: Finanzen", "page": 10},
        ]
        mapping = _build_outline_map(outline)
        blocks = [
            {"type": "heading", "text": "Kapitel 1: Handel"},
            {"type": "heading", "text": "Lohnstückkosten 1998 bis 2015 (Index)"},
            {"type": "paragraph", "text": "Chancen und Risiken"},
            {"type": "table", "text": "Kapitel 2: Finanzen"},
        ]
        classifications = [(True, 1), (True, 1), (False, 0), (False, 7)]
        adjusted = _apply_outline_headings(
            blocks, classifications, 4, mapping, True, True
        )
        self.assertEqual(adjusted[0], (True, 1))
        # A chart title not in the outline stays a heading but becomes a subheading.
        self.assertEqual(adjusted[1], (True, 2))
        # A short paragraph that exactly matches a bookmark is promoted.
        self.assertEqual(adjusted[2], (True, 2))
        # Table blocks are never reshaped into headings.
        self.assertEqual(adjusted[3], (False, 7))

    def test_bookmark_subtitle_keeps_prefix_heading_at_chapter_level(self):
        mapping = _build_outline_map(
            [
                {"level": 1, "title": "Unit 1: Who are you?", "page": 13},
                {"level": 2, "title": "Part A", "page": 14},
                {"level": 1, "title": "Unit 2: Stories", "page": 20},
            ]
        )
        blocks = [{"type": "heading", "text": "Unit 1"}]
        adjusted = _apply_outline_headings(blocks, [(True, 1)], 13, mapping, True, True)
        self.assertEqual(adjusted, [(True, 1)])

    def test_outline_is_inert_when_disabled_or_page_outside_coverage(self):
        mapping = _build_outline_map(
            [
                {"level": 1, "title": "Buch", "page": 1},
                {"level": 2, "title": "Kapitel 1", "page": 4},
                {"level": 2, "title": "Kapitel 2", "page": 9},
            ]
        )
        blocks = [{"type": "heading", "text": "Schaubild"}]
        classifications = [(True, 1)]
        self.assertEqual(
            _apply_outline_headings(blocks, classifications, 4, mapping, False, False),
            [(True, 1)],
        )


class FallbackTests(unittest.TestCase):
    def test_rapidocr_cuda_params_pin_cudnn_search(self):
        cuda_params = docling_worker._rapidocr_cuda_params()
        self.assertEqual(
            cuda_params,
            {
                "EngineConfig.onnxruntime.cuda_ep_cfg.arena_extend_strategy": "kSameAsRequested",
                "EngineConfig.onnxruntime.cuda_ep_cfg.cudnn_conv_algo_search": "DEFAULT",
            },
        )
        cpu_params = docling_worker._rapidocr_cpu_params()
        self.assertEqual(
            cpu_params["EngineConfig.onnxruntime.cuda_ep_cfg.arena_extend_strategy"],
            "kSameAsRequested",
        )
        self.assertEqual(
            cpu_params["EngineConfig.onnxruntime.cuda_ep_cfg.cudnn_conv_algo_search"],
            "DEFAULT",
        )
        self.assertFalse(cpu_params["EngineConfig.onnxruntime.use_cuda"])

    def test_rapidocr_languages_use_a_multilingual_model_for_mixed_latin_text(self):
        self.assertEqual(
            docling_worker.rapidocr_languages("deu+eng", "onnxruntime"), ["latin"]
        )
        self.assertEqual(
            docling_worker.rapidocr_languages("eng", "onnxruntime"), ["en"]
        )
        self.assertEqual(docling_worker.rapidocr_languages("deu+eng", "torch"), ["de"])
        self.assertEqual(docling_worker.rapidocr_languages("eng", "torch"), ["en"])
        self.assertEqual(docling_worker.rapidocr_languages("", "onnxruntime"), ["ch"])
        self.assertEqual(
            docling_worker.rapidocr_languages("osd", "onnxruntime"), ["ch"]
        )
        self.assertEqual(
            docling_worker.rapidocr_languages("latin", "onnxruntime"), ["latin"]
        )

    def test_rapidocr_language_mapping_keeps_cyrillic_as_a_script_model(self):
        self.assertEqual(
            docling_worker.rapidocr_languages("rus+eng", "onnxruntime"), ["cyrillic"]
        )
        self.assertEqual(
            docling_worker.rapidocr_languages("rus+eng", "torch"), ["cyrillic"]
        )

    def test_ocr_engine_choices_include_torch_but_not_unknown_aliases(self):
        from lore_extract.main import build_parser

        for engine in ["auto", "rapidocr", "rapidocr-torch", "tesseract"]:
            args = build_parser().parse_args(
                [
                    "extract",
                    "--source",
                    "book.pdf",
                    "--out",
                    "out",
                    "--ocr-engine",
                    engine,
                ]
            )
            self.assertEqual(args.ocr_engine, engine)
        with self.assertRaises(SystemExit):
            with redirect_stderr(StringIO()):
                build_parser().parse_args(
                    [
                        "extract",
                        "--source",
                        "book.pdf",
                        "--out",
                        "out",
                        "--ocr-engine",
                        "onnxruntime",
                    ]
                )

    def test_ocr_runtime_reports_explicit_choices_without_loading_models(self):
        self.assertEqual(
            docling_worker.ocr_runtime(
                SimpleNamespace(ocr_engine="auto", device="auto")
            ),
            "docling-auto",
        )
        self.assertEqual(
            docling_worker.ocr_runtime(
                SimpleNamespace(ocr_engine="tesseract", device="cpu")
            ),
            "tesseract",
        )

    def test_pdf_batch_refs_have_scopes_and_shifted_source_provenance(self):
        converter = mock.Mock()
        converter.convert.return_value = SimpleNamespace(document=object())
        args = SimpleNamespace(
            pdf=Path("source.pdf"), first_page=9, last_page=16, batch_pages=8
        )
        normalized = [
            {
                "page": 1,
                "blocks": [
                    {
                        "text": "table",
                        "source_ref": "#/tables/0",
                        "source_provenance": [{"page_no": 1}],
                    }
                ],
            }
        ]
        with (
            mock.patch.object(
                docling_worker, "build_converter", return_value=converter
            ),
            mock.patch.object(docling_worker, "normalize", return_value=normalized),
        ):
            result = docling_worker.convert(args)
        self.assertEqual(result["pages"][0]["page"], 9)
        block = result["pages"][0]["blocks"][0]
        self.assertEqual(block["source_ref"], "#/tables/0")
        self.assertEqual(block["source_scope"], "docling-pages-9-16")
        self.assertEqual(block["source_provenance"][0]["page_no"], 9)

    def test_pdf_batch_shifts_pages_when_batch_starts_with_blank_page(self):
        converter = mock.Mock()
        converter.convert.return_value = SimpleNamespace(
            document=SimpleNamespace(pages={1: object(), 2: object()})
        )
        args = SimpleNamespace(
            pdf=Path("source.pdf"), first_page=9, last_page=16, batch_pages=8
        )
        normalized = [
            {
                "page": 2,
                "blocks": [
                    {
                        "text": "after blank page",
                        "source_ref": "#/texts/0",
                        "source_provenance": [{"page_no": 2}],
                    }
                ],
            }
        ]
        with (
            mock.patch.object(
                docling_worker, "build_converter", return_value=converter
            ),
            mock.patch.object(docling_worker, "normalize", return_value=normalized),
        ):
            result = docling_worker.convert(args)
        self.assertEqual(result["pages"][0]["page"], 10)
        self.assertEqual(
            result["pages"][0]["blocks"][0]["source_provenance"][0]["page_no"], 10
        )

    def test_pdf_without_page_range_converts_without_type_error(self):
        converter = mock.Mock()
        converter.convert.return_value = SimpleNamespace(
            document=SimpleNamespace(pages={1: object()})
        )
        args = SimpleNamespace(
            pdf=Path("source.pdf"), first_page=None, last_page=None, batch_pages=8
        )
        normalized = [{"page": 1, "blocks": [{"text": "hello"}]}]
        with (
            mock.patch.object(
                docling_worker, "build_converter", return_value=converter
            ),
            mock.patch.object(docling_worker, "normalize", return_value=normalized),
        ):
            result = docling_worker.convert(args)
        converter.convert.assert_called_once_with(Path("source.pdf"))
        self.assertEqual(result["pages"][0]["page"], 1)

    def test_multi_batch_conversion_resets_heartbeat_window_per_batch(self):
        from contextlib import contextmanager

        converter = mock.Mock()
        converter.convert.return_value = SimpleNamespace(
            document=SimpleNamespace(pages={1: object()})
        )
        args = SimpleNamespace(
            pdf=Path("source.pdf"), first_page=1, last_page=20, batch_pages=8
        )
        normalized = [{"page": 1, "blocks": [{"text": "hello"}]}]
        resets = mock.Mock()

        @contextmanager
        def fake_heartbeat(*_args, **_kwargs):
            yield resets

        with (
            mock.patch.object(docling_worker, "heartbeat", fake_heartbeat),
            mock.patch.object(
                docling_worker, "build_converter", return_value=converter
            ),
            mock.patch.object(docling_worker, "normalize", return_value=normalized),
        ):
            docling_worker.convert(args)
        self.assertEqual(converter.convert.call_count, 3)
        self.assertEqual(resets.call_count, 3)

    def test_empty_docling_page_needs_tesseract(self):
        self.assertTrue(needs_tesseract_fallback([]))
        self.assertTrue(needs_tesseract_fallback([{"text": "short"}]))
        self.assertTrue(
            needs_tesseract_fallback([{"text": ""}, {"text": "14 chars here"}])
        )
        self.assertTrue(
            needs_tesseract_fallback([{"text": "x" * 212}], native_chars=340)
        )
        self.assertFalse(
            needs_tesseract_fallback([{"text": "x" * 1390}], native_chars=1693)
        )
        # A table no longer vetoes OCR when most of the page text is missing;
        # the caller merges OCR non-table blocks while keeping the table.
        self.assertTrue(
            needs_tesseract_fallback(
                [{"text": "x" * 200, "table": True}], native_chars=1000
            )
        )
        self.assertFalse(
            needs_tesseract_fallback(
                [{"text": "x" * 900, "table": True}], native_chars=1000
            )
        )

    def test_real_text_does_not_need_tesseract(self):
        self.assertFalse(
            needs_tesseract_fallback([{"text": "a full paragraph of real text" * 3}])
        )

    def test_garbled_text_layer_triggers_tesseract_fallback(self):
        self.assertTrue(
            needs_tesseract_fallback([{"text": ("\ufffd\x01\x02abc" * 20)}])
        )
        self.assertFalse(
            needs_tesseract_fallback(
                [{"text": "Übungen mit Brüchen und Lösungen: 1/2 + 1/4 = 3/4. " * 3}]
            )
        )

    def test_malformed_lore_progress_line_does_not_abort_collect(self):
        fake_process = mock.Mock()
        fake_process.stderr = iter(
            ["lore-progress\n", "lore-progress bad int\n", "normal log\n"]
        )
        fake_process.poll.return_value = 0
        fake_process.wait.return_value = 0
        with tempfile.TemporaryDirectory() as folder:
            out_json = Path(folder) / "blocks.json"
            out_json.write_text('{"tool":"docling","pages":[]}', encoding="utf-8")
            with (
                mock.patch.object(docling_daemon, "daemon_enabled", return_value=False),
                mock.patch("subprocess.Popen", return_value=fake_process),
                mock.patch("tempfile.TemporaryDirectory") as tmp_dir,
            ):
                tmp_dir.return_value.__enter__.return_value = folder
                args = SimpleNamespace(
                    device="auto",
                    table_mode="accurate",
                    ocr_engine="auto",
                    ocr_language="eng",
                )
                payload = docling_backend.collect(
                    args, Path("book.pdf"), None, None, on_progress=lambda d, t: None
                )
            self.assertEqual(payload["pages"], [])

    def test_collect_terminates_worker_if_callback_raises(self):
        fake_process = mock.Mock()
        fake_process.stderr = iter(["lore-progress 1 2\n"])
        fake_process.poll.return_value = None
        fake_process.wait.return_value = 0
        with tempfile.TemporaryDirectory() as folder:
            with (
                mock.patch.object(docling_daemon, "daemon_enabled", return_value=False),
                mock.patch("subprocess.Popen", return_value=fake_process),
                mock.patch("tempfile.TemporaryDirectory") as tmp_dir,
            ):
                tmp_dir.return_value.__enter__.return_value = folder
                args = SimpleNamespace(
                    device="auto",
                    table_mode="accurate",
                    ocr_engine="auto",
                    ocr_language="eng",
                )

                def boom(_done, _total):
                    raise RuntimeError("abort callback")

                with self.assertRaisesRegex(RuntimeError, "abort callback"):
                    docling_backend.collect(
                        args, Path("book.pdf"), None, None, on_progress=boom
                    )
        fake_process.terminate.assert_called_once()

    def test_collect_retries_with_cpu_ocr_after_rapidocr_cuda_failure(self):
        failed = mock.Mock()
        failed.stderr = iter(
            [
                "onnxruntime.capi.onnxruntime_pybind11_state.Fail: CUDA failure 700: illegal memory access\n",
                "RapidOCR failed\n",
            ]
        )
        failed.poll.return_value = 1
        failed.wait.return_value = 1
        succeeded = mock.Mock()
        succeeded.stderr = iter(["lore-progress 1 1\n"])
        succeeded.poll.return_value = 0
        succeeded.wait.return_value = 0
        logs: list[str] = []
        with tempfile.TemporaryDirectory() as folder:
            out_json = Path(folder) / "blocks.json"
            out_json.write_text('{"tool":"docling","pages":[]}', encoding="utf-8")
            with (
                mock.patch.object(docling_daemon, "daemon_enabled", return_value=False),
                mock.patch(
                    "subprocess.Popen", side_effect=[failed, succeeded]
                ) as popen,
                mock.patch("tempfile.TemporaryDirectory") as tmp_dir,
            ):
                tmp_dir.return_value.__enter__.return_value = folder
                args = SimpleNamespace(
                    device="auto",
                    table_mode="accurate",
                    ocr_engine="auto",
                    ocr_language="eng",
                    force_ocr=True,
                )
                payload = docling_backend.collect(
                    args, Path("book.pdf"), None, None, log=logs.append
                )
            self.assertEqual(payload["pages"], [])
            self.assertEqual(popen.call_count, 2)
            self.assertNotIn(
                "LORE_DOCLING_OCR_CPU", popen.call_args_list[0].kwargs["env"]
            )
            self.assertEqual(
                popen.call_args_list[1].kwargs["env"].get("LORE_DOCLING_OCR_CPU"),
                "1",
            )
            self.assertTrue(any("CPU OCR" in line for line in logs))

    def test_collect_prefers_warm_docling_daemon_when_available(self):
        args = SimpleNamespace(
            device="auto",
            table_mode="accurate",
            ocr_engine="auto",
            ocr_language="eng",
        )
        with tempfile.TemporaryDirectory() as folder:
            with (
                mock.patch.object(docling_daemon, "daemon_enabled", return_value=True),
                mock.patch.object(
                    docling_daemon, "collect_via_daemon", return_value={"pages": [1]}
                ) as daemon,
                mock.patch("subprocess.Popen") as popen,
                mock.patch("tempfile.TemporaryDirectory") as tmp_dir,
            ):
                tmp_dir.return_value.__enter__.return_value = folder
                payload = docling_backend.collect(args, Path("book.pdf"), None, None)
            self.assertEqual(payload, {"pages": [1]})
            daemon.assert_called_once()
            popen.assert_not_called()

    def test_collect_falls_back_to_oneshot_when_daemon_unavailable(self):
        fake_process = mock.Mock()
        fake_process.stderr = iter(["lore-progress 1 1\n"])
        fake_process.poll.return_value = 0
        fake_process.wait.return_value = 0
        args = SimpleNamespace(
            device="auto",
            table_mode="accurate",
            ocr_engine="auto",
            ocr_language="eng",
        )
        with tempfile.TemporaryDirectory() as folder:
            out_json = Path(folder) / "blocks.json"
            out_json.write_text('{"tool":"docling","pages":[]}', encoding="utf-8")
            with (
                mock.patch.object(docling_daemon, "daemon_enabled", return_value=True),
                mock.patch.object(
                    docling_daemon,
                    "collect_via_daemon",
                    side_effect=docling_daemon.DaemonUnavailable("down"),
                ),
                mock.patch("subprocess.Popen", return_value=fake_process),
                mock.patch("tempfile.TemporaryDirectory") as tmp_dir,
            ):
                tmp_dir.return_value.__enter__.return_value = folder
                payload = docling_backend.collect(args, Path("book.pdf"), None, None)
            self.assertEqual(payload["pages"], [])

    def test_collect_falls_back_when_daemon_client_raises_unexpected(self):
        fake_process = mock.Mock()
        fake_process.stderr = iter(["lore-progress 1 1\n"])
        fake_process.poll.return_value = 0
        fake_process.wait.return_value = 0
        args = SimpleNamespace(
            device="auto",
            table_mode="accurate",
            ocr_engine="auto",
            ocr_language="eng",
        )
        logs: list[str] = []
        with tempfile.TemporaryDirectory() as folder:
            out_json = Path(folder) / "blocks.json"
            out_json.write_text('{"tool":"docling","pages":[]}', encoding="utf-8")
            with (
                mock.patch.object(docling_daemon, "daemon_enabled", return_value=True),
                mock.patch.object(
                    docling_daemon,
                    "collect_via_daemon",
                    side_effect=TypeError("unexpected daemon client bug"),
                ),
                mock.patch("subprocess.Popen", return_value=fake_process) as popen,
                mock.patch("tempfile.TemporaryDirectory") as tmp_dir,
            ):
                tmp_dir.return_value.__enter__.return_value = folder
                payload = docling_backend.collect(
                    args, Path("book.pdf"), None, None, log=logs.append
                )
            self.assertEqual(payload["pages"], [])
            popen.assert_called_once()
            self.assertTrue(any("daemon client failed" in line for line in logs), logs)

    def test_collect_retries_oneshot_with_cpu_after_daemon_cuda_failure(self):
        fake_process = mock.Mock()
        fake_process.stderr = iter(["lore-progress 1 1\n"])
        fake_process.poll.return_value = 0
        fake_process.wait.return_value = 0
        args = SimpleNamespace(
            device="auto",
            table_mode="accurate",
            ocr_engine="auto",
            ocr_language="eng",
        )
        with tempfile.TemporaryDirectory() as folder:
            out_json = Path(folder) / "blocks.json"
            out_json.write_text('{"tool":"docling","pages":[]}', encoding="utf-8")
            with (
                mock.patch.object(docling_daemon, "daemon_enabled", return_value=True),
                mock.patch.object(
                    docling_daemon,
                    "collect_via_daemon",
                    side_effect=docling_daemon.DaemonCudaError("CUDA failure RapidOCR"),
                ),
                mock.patch("subprocess.Popen", return_value=fake_process) as popen,
                mock.patch("tempfile.TemporaryDirectory") as tmp_dir,
            ):
                tmp_dir.return_value.__enter__.return_value = folder
                payload = docling_backend.collect(args, Path("book.pdf"), None, None)
            self.assertEqual(payload["pages"], [])
            popen.assert_called_once()
            self.assertEqual(
                popen.call_args.kwargs["env"].get("LORE_DOCLING_OCR_CPU"), "1"
            )

    def test_convert_accepts_prebuilt_converter_for_daemon_reuse(self):
        result_document = SimpleNamespace(
            pages={}, pictures=[], iterate_items=lambda: iter([])
        )
        result = SimpleNamespace(document=result_document)
        converter = mock.Mock()
        converter.convert.return_value = result
        args = SimpleNamespace(
            pdf=Path("book.pdf"),
            first_page=None,
            last_page=None,
            batch_pages=8,
            device="auto",
            table_mode="accurate",
            ocr=True,
            ocr_engine="auto",
            ocr_language="eng",
            force_ocr=False,
            tesseract="tesseract",
            tessdata=None,
            render_pages=False,
            include_figures=False,
            material_out=None,
        )
        with mock.patch.object(docling_worker, "build_converter") as build:
            payload = docling_worker.convert(args, converter=converter)
        build.assert_not_called()
        converter.convert.assert_called_once()
        self.assertEqual(payload["pages"], [])

    def test_normalize_material_tolerates_broken_bbox(self):
        class BrokenBbox:
            def to_top_left_origin(self, _height):
                raise ZeroDivisionError("zero height")

        item = SimpleNamespace(
            label="text",
            text="Resilient paragraph",
            self_ref="#/texts/0",
            prov=[SimpleNamespace(page_no=1, bbox=BrokenBbox())],
        )
        document = SimpleNamespace(pages={}, iterate_items=lambda: iter([(item, 0)]))
        pages = docling_worker.normalize_material(document, "docx")
        self.assertEqual(pages[0]["blocks"][0]["text"], "Resilient paragraph")
        self.assertEqual(pages[0]["blocks"][0]["bbox"], [0.0, 0.0, 0.0, 0.0])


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

    def test_stable_default_environment_is_discovered_without_an_env_var(self):
        with tempfile.TemporaryDirectory() as folder:
            python = Path(folder) / "python.exe"
            python.write_bytes(b"fixture")
            environment = {
                key: value
                for key, value in os.environ.items()
                if key != "LORE_DOCLING_PYTHON"
            }
            with (
                mock.patch.dict(os.environ, environment, clear=True),
                mock.patch.object(
                    docling_backend, "default_python_candidates", return_value=[python]
                ),
            ):
                self.assertEqual(docling_backend.external_python(), str(python))
                self.assertEqual(docling_backend.interpreter(), str(python))

    def test_external_interpreter_wins_over_the_sidecar_python(self):
        with mock.patch.dict(os.environ, {"LORE_DOCLING_PYTHON": sys.executable}):
            self.assertEqual(docling_backend.external_python(), sys.executable)
            self.assertEqual(docling_backend.interpreter(), sys.executable)

    def test_invalid_configured_docling_python_disables_available_and_fails_collect(
        self,
    ):
        with (
            mock.patch.dict(
                os.environ, {"LORE_DOCLING_PYTHON": "C:/does/not/exist/python.exe"}
            ),
            mock.patch("importlib.util.find_spec", return_value=object()),
        ):
            self.assertFalse(docling_backend.available())
            with self.assertRaisesRegex(RuntimeError, "LORE_DOCLING_PYTHON"):
                docling_backend.collect(SimpleNamespace(), Path("book.pdf"), 1, 1)

    def test_external_interpreter_must_import_docling(self):
        with tempfile.TemporaryDirectory() as folder:
            python = Path(folder) / "python.exe"
            python.write_bytes(b"broken-venv")
            failed = SimpleNamespace(returncode=1)
            with (
                mock.patch.object(
                    docling_backend, "external_python", return_value=str(python)
                ),
                mock.patch.object(
                    docling_backend.subprocess, "run", return_value=failed
                ) as run,
            ):
                self.assertFalse(docling_backend.available())
                run.assert_called_once()
            with (
                mock.patch.object(
                    docling_backend, "external_python", return_value=str(python)
                ),
                mock.patch.object(
                    docling_backend.subprocess,
                    "run",
                    return_value=SimpleNamespace(returncode=0),
                ),
            ):
                docling_backend._DOCLING_IMPORT_CACHE.clear()
                self.assertTrue(docling_backend.available())

    def test_libreoffice_pptx_render_returns_zero_when_missing(self):
        with tempfile.TemporaryDirectory() as folder:
            with mock.patch.object(docling_worker, "_find_soffice", return_value=None):
                self.assertEqual(
                    docling_worker._render_pptx_with_libreoffice(
                        Path("slides.pptx"), Path(folder), 10
                    ),
                    0,
                )

    def test_docling_environment_sets_image_size_budget(self):
        with mock.patch.dict(os.environ, {}, clear=True):
            env = docling_backend._environment(SimpleNamespace(ocr_engine="auto"))
        self.assertGreaterEqual(
            int(env["DOCLINGCORE_MAX_IMAGE_DECODED_SIZE"]), 256 * 1024 * 1024
        )

    def test_full_page_ocr_prevents_false_positive_tesseract_overwrite(self):
        self.assertFalse(
            needs_tesseract_fallback(
                [{"text": "x" * 212}], native_chars=500, used_full_page_ocr=True
            )
        )
        self.assertTrue(
            needs_tesseract_fallback(
                [{"text": "\ufffd\x01\x02abc" * 20}],
                native_chars=500,
                used_full_page_ocr=True,
            )
        )

    def test_collect_pdf_pictures_shifts_batch_page_numbers(self):
        class Bbox:
            l, t, r, b = 10.0, 200.0, 110.0, 50.0

            def to_top_left_origin(self, height):
                return SimpleNamespace(
                    l=self.l, t=height - self.t, r=self.r, b=height - self.b
                )

        picture = SimpleNamespace(
            prov=[
                SimpleNamespace(
                    page_no=1,
                    bbox=Bbox(),
                    model_dump=lambda mode="json": {"page_no": 1},
                )
            ],
            self_ref="#/pictures/0",
            captions=[SimpleNamespace(cref="#/texts/4")],
            caption_text=lambda _doc: "Die Aufteilung des Deutschen Reiches.",
        )
        document = SimpleNamespace(
            pages={1: SimpleNamespace(size=SimpleNamespace(width=600.0, height=800.0))},
            pictures=[picture],
        )
        pics = docling_worker._collect_pdf_pictures(document, delta=10)
        self.assertEqual(len(pics), 1)
        self.assertEqual(pics[0]["page"], 11)
        self.assertEqual(pics[0]["bbox"], [10.0, 600.0, 110.0, 750.0])
        self.assertEqual(pics[0]["caption"], "Die Aufteilung des Deutschen Reiches.")
        self.assertEqual(pics[0]["source_provenance"][0]["page_no"], 11)

    def test_is_scanned_ocr_pdf_detects_hidden_occulta_layer(self):
        from lore_extract.main import _is_scanned_ocr_pdf

        class Rect:
            width = 600.0
            height = 840.0

        class FakePage:
            rect = Rect()

            def get_images(self, full=True):
                return [(1, 0, 2500, 3500)]

            def get_image_rects(self, _xref):
                return [Rect()]

            def get_fonts(self):
                return [(1, "ttf", "Type0", "MPDFAA+Occulta", "F2", "Identity-H")]

            def get_text(self, _mode):
                return "Besatzungspolitik " * 10

        is_scanned, noisy_or_hidden = _is_scanned_ocr_pdf([FakePage()], 1, 1)
        self.assertTrue(is_scanned)
        self.assertTrue(noisy_or_hidden)

    def test_docling_heading_validation_preserves_sections_and_skips_toc_and_quotes(
        self,
    ):
        from lore_extract.main import (
            _is_ocr_noise_block,
            _is_toc_like_page,
            _is_valid_docling_heading,
        )

        self.assertTrue(
            _is_toc_like_page([{"text": "Inhaltsverzeichnis\n1. Die Mauer 6"}])
        )
        self.assertTrue(_is_toc_like_page([{"text": "Contents\n1. Introduction 3"}]))
        self.assertFalse(_is_valid_docling_heading("1. Die Mauer", is_toc=True))
        self.assertTrue(_is_valid_docling_heading("Pläne der Alliierten", is_toc=False))
        self.assertTrue(
            _is_valid_docling_heading("Beispiel: Die Kubakrise 1962", is_toc=False)
        )
        self.assertFalse(_is_valid_docling_heading("-dn", is_toc=False))
        self.assertFalse(_is_valid_docling_heading("E \\ A", is_toc=False))
        self.assertFalse(
            _is_valid_docling_heading('„Einverstanden, Herr Präsident."', is_toc=False)
        )
        self.assertTrue(_is_ocr_noise_block("N) \\ Ä\\ N | E 5"))
        self.assertTrue(
            _is_ocr_noise_block("er nannnnnnnE TILL BEnnERnneT pAnnnRARDeIT")
        )
        self.assertTrue(_is_ocr_noise_block("nAnERnERBerF HIAdE;"))
        self.assertFalse(_is_ocr_noise_block("Use LaTeX and BibTeX for citations."))
        self.assertFalse(
            _is_ocr_noise_block("Calculate $x + y = 2$ for $\\frac{1}{2}$.")
        )
        self.assertFalse(
            _is_ocr_noise_block(
                "A_y = A sin θ_A = (53.0 m)(sin 20.0^°); = (53.0 m)(0.342) = 18.1 m"
            )
        )
        self.assertFalse(
            _is_ocr_noise_block(
                "R_x = A_x + B_x = 49.8 m + 15.4 m = 65.2 m"
            )
        )
        self.assertEqual(
            docling_worker._dehyphenate("Abschluss des Pots-\ndamer Abkommens."),
            "Abschluss des Potsdamer Abkommens.",
        )
        self.assertEqual(
            docling_worker._dehyphenate("Landespolitik in Baden-\nWürttemberg."),
            "Landespolitik in Baden-Württemberg.",
        )


class TableSectionsAndTextCleanTests(unittest.TestCase):
    def test_docling_list_item_markers_are_preserved(self):
        item = SimpleNamespace(
            label="list_item",
            text="___________________ hair",
            marker="a)",
            enumerated=True,
        )
        self.assertEqual(
            docling_worker.text_of(item, SimpleNamespace()),
            "a) ___________________ hair",
        )
        already = SimpleNamespace(
            label="list_item", text="1) Already numbered", marker="1)"
        )
        self.assertEqual(
            docling_worker.text_of(already, SimpleNamespace()), "1) Already numbered"
        )

    def test_clock_times_and_all_label_rows_do_not_become_section_headings(self):
        # TV listings / timetable cells that merely look like "6.10 Title"
        # must stay table data; no synthetic heading per row.
        tv_table = (
            "|  | KABEL1 |\n| --- | --- |\n| 8.10 K1 Journal (Wh. v. Mo.) | 4-542-2 |\n"
            "| 8.35 Eine schrecklich nette Familie | 1-337-48 |"
        )
        parts = table_blocks(tv_table, limit=2000)
        self.assertEqual(len(parts), 1)
        self.assertIsNone(parts[0]["heading"])
        self.assertIn("8.10 K1 Journal", parts[0]["text"])

        single_row = (
            "|  | KABEL1 |\n| --- | --- |\n| 6.10Raumschiff Enterprise | 6-368-8 |"
        )
        parts = table_blocks(single_row, limit=2000)
        self.assertEqual(len(parts), 1)
        self.assertIsNone(parts[0]["heading"])

    def test_closed_words_and_real_compounds_survive_wrapping(self):
        for separator in ("-\n", "-\r\n", "- "):
            for left, right in (
                ("self", "ish"),
                ("self", "ishness"),
                ("self", "less"),
                ("well", "ness"),
                ("well", "spring"),
                ("so", "wie"),
            ):
                self.assertEqual(
                    join_soft_hyphenation(left + separator + right), left + right
                )
            for left, right in (("self", "regulated"), ("well", "known")):
                self.assertEqual(
                    join_soft_hyphenation(left + separator + right), left + "-" + right
                )
        for separator in ("\u00ad\n", "\u00ad ", "\u00ad\r\n", "\u00ad"):
            self.assertEqual(
                join_soft_hyphenation("Lehr" + separator + "und Lernmittel"),
                "Lehr- und Lernmittel",
            )
        self.assertEqual(join_soft_hyphenation("Isl\u00ad\nand"), "Island")

    def test_soft_hyphenation_is_repaired_without_breaking_compounds(self):
        self.assertEqual(join_soft_hyphenation("En- de"), "Ende")
        self.assertEqual(join_soft_hyphenation("Zusammen- wachsen"), "Zusammenwachsen")
        self.assertEqual(join_soft_hyphenation("beschäf- tigen"), "beschäftigen")
        self.assertEqual(
            join_soft_hyphenation("Staats- und Wirtschafts- und"),
            "Staats- und Wirtschafts- und",
        )
        self.assertEqual(
            join_soft_hyphenation("Pro- und-Contra-Diskussion"),
            "Pro- und-Contra-Diskussion",
        )
        self.assertEqual(join_soft_hyphenation("DDR- Bürgern"), "DDR-Bürgern")
        self.assertEqual(
            join_soft_hyphenation("Baden- Württemberg"), "Baden-Württemberg"
        )
        self.assertEqual(
            join_soft_hyphenation("deutsch- französischen"), "deutsch-französischen"
        )
        self.assertEqual(
            join_soft_hyphenation("Mauer - Ein Symbol"), "Mauer - Ein Symbol"
        )
        self.assertEqual(join_soft_hyphenation("Pots-\ndamer"), "Potsdamer")
        self.assertEqual(
            join_soft_hyphenation("Baden-\nWürttemberg"), "Baden-Württemberg"
        )
        self.assertEqual(join_soft_hyphenation("Deutsch-\nland"), "Deutschland")
        self.assertEqual(join_soft_hyphenation("Zusammen-\narbeit"), "Zusammenarbeit")
        # Coordination hyphens keep their trailing space across a wrapped line.
        self.assertEqual(
            join_soft_hyphenation("Staats-\nund Regierungschefs"),
            "Staats- und Regierungschefs",
        )
        self.assertEqual(
            join_soft_hyphenation("pre-\nand post-war"), "pre- and post-war"
        )
        # Productive adjective compounds keep the hyphen on a wrapped line,
        # including inflected adjectives.
        self.assertEqual(
            join_soft_hyphenation("deutsch-\nfranzösischen"),
            "deutsch-französischen",
        )
        self.assertEqual(join_soft_hyphenation("self-\ncontrol"), "self-control")
        # Real-world wrapped words and names that look like prefix/coordinating
        # breaks must still join without a spurious hyphen or space.
        self.assertEqual(join_soft_hyphenation("Ot-\nto Grotewohl"), "Otto Grotewohl")
        self.assertEqual(
            join_soft_hyphenation("Eu-\nropäischen Union"), "Europäischen Union"
        )
        self.assertEqual(
            join_soft_hyphenation("anti-\nfaschistischen Parteien"),
            "antifaschistischen Parteien",
        )
        self.assertEqual(
            join_soft_hyphenation("in-\nund ausländisch"), "in- und ausländisch"
        )
        # Explicit soft-hyphen line breaks join the word without a newline.
        self.assertEqual(join_soft_hyphenation("pass\u00ad\nive"), "passive")
        self.assertEqual(join_soft_hyphenation("pass\u00ad\r\nive"), "passive")
        self.assertEqual(join_soft_hyphenation("pas\u00adsive"), "passive")

    def test_numeric_ranges_unicode_hyphens_ligatures_and_metalinguistic_terms(self):
        self.assertEqual(join_soft_hyphenation("1945-\n1949"), "1945-1949")
        self.assertEqual(join_soft_hyphenation("S. 12-\n15"), "S. 12-15")
        self.assertEqual(join_soft_hyphenation("1800- 1850"), "1800-1850")
        self.assertEqual(join_soft_hyphenation("COVID-\n19"), "COVID-19")
        self.assertEqual(join_soft_hyphenation("Schü\u2010\nler"), "Schüler")
        self.assertEqual(join_soft_hyphenation("Schü\u2011\nler"), "Schüler")
        self.assertEqual(join_soft_hyphenation("E\u2011Mail"), "E-Mail")
        self.assertEqual(join_soft_hyphenation("x \u2212 y"), "x \u2212 y")
        self.assertEqual(join_soft_hyphenation("Temp\u2212\neratur"), "Temperatur")
        self.assertEqual(
            join_soft_hyphenation("Vor- statt Nachteile"), "Vor- statt Nachteile"
        )
        self.assertEqual(join_soft_hyphenation("ent-\ngegen"), "entgegen")
        self.assertEqual(join_soft_hyphenation("da-\nmit"), "damit")
        self.assertEqual(join_soft_hyphenation("Werk-\nstatt"), "Werkstatt")
        self.assertEqual(join_soft_hyphenation("da-\nfür"), "dafür")
        self.assertEqual(
            join_soft_hyphenation("|'m happy and |'ve been |'ll go |'d stay"),
            "I'm happy and I've been I'll go I'd stay",
        )
        self.assertEqual(
            join_soft_hyphenation("ﬁnanzen ﬂießen ﬀ ﬃ ﬄ"),
            "finanzen fließen ff ffi ffl",
        )
        # Grammar worksheet terms stay separate.
        self.assertEqual(join_soft_hyphenation("Silbe ung"), "Silbe ung")
        self.assertEqual(join_soft_hyphenation("Endung keit"), "Endung keit")
        self.assertEqual(join_soft_hyphenation("Bilde ung Wörter"), "Bilde ung Wörter")
        # Real BPB splits: genuine words join, cross-column double-space junk
        # does not.
        self.assertEqual(join_soft_hyphenation("Gescheh nisse"), "Geschehnisse")
        self.assertEqual(join_soft_hyphenation("Ein heiten"), "Einheiten")
        self.assertEqual(
            join_soft_hyphenation("Selbstverständ lichkeit"),
            "Selbstverständlichkeit",
        )
        self.assertEqual(join_soft_hyphenation("Berlin  ung"), "Berlin  ung")

    def test_canonical_textclean_fixture(self):
        fixture = Path(__file__).parent / "textclean_cases.json"
        data = json.loads(fixture.read_text(encoding="utf-8"))
        for case in data["cases"]:
            with self.subTest(case=case["name"]):
                self.assertEqual(
                    join_soft_hyphenation(case["input"]), case["expected_dehyp"]
                )

    def test_escaped_pipes_are_preserved_in_table_split_and_misread_checks(self):
        markdown = (
            "| Formula | Meaning |\n"
            "| --- | --- |\n"
            "| a \\| b | pipe |\n"
            "| x |y| | absolute value |"
        )
        compact = compact_table(markdown)
        self.assertIn("a \\| b", compact)
        parts = table_blocks(markdown)
        self.assertEqual(len(parts), 1)
        self.assertIn("a \\| b", parts[0]["text"])
        self.assertFalse(table_looks_like_misread_prose(markdown))


class FinalFigureManifestTests(unittest.TestCase):
    def test_finalize_writes_one_filtered_manifest_and_prunes_rejected_pngs(self):
        import argparse
        import json
        import time

        from lore_extract import main as sidecar_main

        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp)
            figure_dir = out / "figures"
            figure_dir.mkdir()
            (figure_dir / "p0001-f01.png").write_bytes(b"chart")
            (figure_dir / "p0001-f02.png").write_bytes(b"logo")
            pdf = out / "source.pdf"
            pdf.write_bytes(b"not a real pdf")

            kept = {
                "figure_id": "p0001-f01",
                "page": 1,
                "path": "figures/p0001-f01.png",
                "width": 400,
                "height": 300,
                "caption": None,
            }
            # A logo-sized crop rejected by drop_decorative_figures.
            rejected = {
                "figure_id": "p0001-f02",
                "page": 1,
                "path": "figures/p0001-f02.png",
                "width": 80,
                "height": 60,
                "caption": None,
            }
            page = {
                "page": 1,
                "printed_page": None,
                "printed_from_pdf": False,
                "ocr": False,
                "ocr_confidence": None,
                "ocr_dpi": None,
                "blocks": [
                    {
                        "type": "paragraph",
                        "text": "This is a sufficiently long paragraph of body text for extraction testing.",
                        "bbox": [0.0, 0.0, 100.0, 20.0],
                        "size": 10.0,
                        "bold": False,
                    }
                ],
                "width": 200.0,
                "height": 200.0,
            }
            run = sidecar_main.ExtractRun(
                args=argparse.Namespace(
                    title="Test", figures=True, page_images=False, dpi=140, ocr_dpi=300
                ),
                pdf=pdf,
                out=out,
                doc=SimpleNamespace(page_count=1, metadata={}),
                started=time.time(),
                source_format="docx",
                location_kind="section",
                pages=[page],
                sizes=[10.0],
                figures_override=[kept, rejected],
            )
            sidecar_main._finalize(run)

            records = json.loads((out / "figures.json").read_text())
            self.assertEqual([record["figure_id"] for record in records], ["p0001-f01"])
            self.assertTrue((figure_dir / "p0001-f01.png").exists())
            self.assertFalse((figure_dir / "p0001-f02.png").exists())
            meta = json.loads((out / "meta.json").read_text())
            self.assertEqual(meta["figures"], len(records))
            block_line = next(
                line
                for line in (out / "blocks.jsonl").read_text().splitlines()
                if line.strip()
            )
            block_row = json.loads(block_line)
            self.assertTrue(block_row["has_text_layer"])
            # Every retained manifest entry points at an existing PNG.
            for record in records:
                self.assertTrue((out / record["path"]).is_file())

    def test_extract_figures_does_not_write_the_manifest_before_filtering(self):
        import argparse

        from lore_extract import main as sidecar_main

        class EmptyPage:
            rect = SimpleNamespace(width=100.0, height=100.0)

            def get_images(self, full=True):
                return []

        class EmptyDoc:
            page_count = 1

            def __getitem__(self, index):
                return EmptyPage()

        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp)
            figure_dir = out / "figures"
            figure_dir.mkdir()
            records = sidecar_main.extract_figures(
                EmptyDoc(),
                figure_dir,
                out,
                argparse.Namespace(max_figures=10, figure_dpi=170),
                first_page=1,
                last_page=1,
            )
            self.assertEqual(records, [])
            self.assertFalse((out / "figures.json").exists())


class ChapterStructureTests(unittest.TestCase):
    def test_numbered_toc_lines_yield_clean_chapter_titles_and_pages(self):
        lines = [
            "Inhaltsverzeichnis",
            "1. The Wall -",
            "A Symbol of Division",
            "6",
            "2",
            "The Potsdam Conference",
            "8",
            "3. The Cold War begins",
            "108",
            "4. Europe on the move",
            "64",
            "appendix title 250",
        ]
        entries = _parse_numbered_toc_lines(lines)
        self.assertEqual(
            [
                (entry["number"], entry["title"], entry["printed_page"])
                for entry in entries
            ],
            [
                (1, "1. The Wall - A Symbol of Division", 6),
                (3, "3. The Cold War begins", 108),
                (4, "4. Europe on the move", 64),
            ],
        )

    def test_display_openers_require_a_sparse_page_and_large_top_title(self):
        pages = [
            {
                "page": 8,
                "width": 600.0,
                "height": 842.0,
                "printed_page": "6",
                "blocks": [
                    {
                        "type": "heading",
                        "text": "1. Die Mauer - Ein Symbol der Teilung",
                        "level": 2,
                        "bbox": [30.0, 55.0, 543.0, 105.0],
                    },
                ],
            },
            {
                "page": 10,
                "width": 600.0,
                "height": 842.0,
                "printed_page": "8",
                "blocks": [
                    {
                        "type": "heading",
                        "text": "Die Potsdamer Konferenz",
                        "level": 1,
                        "bbox": [45.0, 50.0, 400.0, 80.0],
                    },
                    {
                        "type": "paragraph",
                        "text": "Body text. " * 60,
                        "level": 0,
                        "bbox": [45.0, 100.0, 550.0, 700.0],
                    },
                ],
            },
            {
                "page": 110,
                "width": 600.0,
                "height": 842.0,
                "printed_page": "108",
                "blocks": [
                    {
                        "type": "paragraph",
                        "text": "3. USA und Europa",
                        "level": 0,
                        "bbox": [90.0, 65.0, 360.0, 106.0],
                    },
                ],
            },
        ]
        openers = _detect_display_openers(pages)
        self.assertEqual([opener["page"] for opener in openers], [8, 110])
        self.assertEqual(openers[0]["title"], "1. Die Mauer - Ein Symbol der Teilung")
        self.assertEqual(openers[1]["title"], "3. USA und Europa")

    def test_overlapping_headings_are_demoted_to_paragraphs(self):
        blocks = [
            {
                "type": "heading",
                "text": "Form field one",
                "bbox": [10.0, 10.0, 200.0, 40.0],
            },
            {
                "type": "heading",
                "text": "Form field two",
                "bbox": [10.0, 20.0, 200.0, 50.0],
            },
            {
                "type": "heading",
                "text": "Real heading",
                "bbox": [10.0, 100.0, 200.0, 130.0],
            },
        ]
        classifications = [(True, 2), (True, 2), (True, 2)]
        adjusted = _demote_overlapping_headings(blocks, classifications)
        self.assertEqual(adjusted, [(False, 0), (False, 0), (True, 2)])

    def test_outline_section_only_mode_never_returns_chapter_level(self):
        outline = [
            {"level": 1, "title": "Whole book", "page": 1},
            {"level": 2, "title": "Kapitel 1: Handel", "page": 4},
            {"level": 3, "title": "Chancen und Risiken", "page": 4},
            {"level": 2, "title": "dr - Jw dnr", "page": 5},
        ]
        section_map = _build_outline_map(outline, section_only=True)
        self.assertEqual(section_map[4]["kapitel 1: handel"], 2)
        self.assertEqual(section_map[4]["chancen und risiken"], 2)
        self.assertNotIn("dr - jw dnr", section_map.get(5, {}))

    def test_heading_noise_validation_rejects_fragments_but_keeps_real_titles(self):
        from lore_extract.main import _is_valid_docling_heading

        self.assertFalse(
            _is_valid_docling_heading(
                "2 Darstellung der SPD zum 9.11.1918 in der", is_toc=False
            )
        )
        self.assertFalse(_is_valid_docling_heading("1 UNO-Blauhelm-", is_toc=False))
        self.assertFalse(
            _is_valid_docling_heading("Dnjial sar Jous dr - Jw dnr 'I", is_toc=False)
        )
        self.assertTrue(_is_valid_docling_heading("Gewusst wie", is_toc=False))
        self.assertTrue(
            _is_valid_docling_heading("Widerstand von Anfang an", is_toc=False)
        )

    def test_page_background_picture_is_dropped_but_cover_art_is_kept(self):
        pages = [
            {
                "page": 10,
                "width": 600.0,
                "height": 842.0,
                "blocks": [
                    {"bbox": [60.0, 120.0, 540.0, 700.0], "text": "Body " * 100},
                ],
            },
            {
                "page": 1,
                "width": 600.0,
                "height": 842.0,
                "blocks": [
                    {"bbox": [100.0, 100.0, 300.0, 150.0], "text": "Cover title"}
                ],
            },
        ]
        pictures = [
            {"page": 10, "bbox": [10.0, 30.0, 590.0, 760.0]},  # page background
            {"page": 1, "bbox": [5.0, 80.0, 595.0, 740.0]},  # cover artwork
            {"page": 10, "bbox": [60.0, 300.0, 300.0, 500.0]},  # normal figure
        ]
        kept = _drop_page_background_pictures(pictures, pages)
        self.assertEqual([item["page"] for item in kept], [1, 10])
        self.assertEqual(kept[1]["bbox"], [60.0, 300.0, 300.0, 500.0])


class AccuracyRegressionTests(unittest.TestCase):
    def test_auto_ocr_languages_prefer_latin_for_german_and_mixed_latin(self):
        self.assertEqual(docling_worker.auto_ocr_languages("deu"), ["latin"])
        self.assertEqual(docling_worker.auto_ocr_languages("deu+eng"), ["latin"])
        self.assertEqual(docling_worker.auto_ocr_languages("eng"), ["en"])
        self.assertEqual(docling_worker.auto_ocr_languages("fra"), ["latin"])
        self.assertEqual(docling_worker.auto_ocr_languages("rus+eng"), ["cyrillic"])
        self.assertEqual(docling_worker.auto_ocr_languages(""), [])

    def test_document_index_exports_toc_row_major_and_index_column_major(self):
        def cell(row, col, text):
            return SimpleNamespace(
                start_row_offset_idx=row, start_col_offset_idx=col, text=text
            )

        toc_item = SimpleNamespace(
            label="document_index",
            data=SimpleNamespace(
                num_cols=2,
                table_cells=[
                    cell(0, 0, "Die Potsdamer Konferenz"),
                    cell(0, 1, "8"),
                    cell(1, 0, "„Republik Schwarzenberg“"),
                    cell(1, 1, "12"),
                ],
            ),
        )
        self.assertEqual(
            docling_worker.text_of(toc_item, object()),
            "Die Potsdamer Konferenz 8\n„Republik Schwarzenberg“ 12",
        )

        index_item = SimpleNamespace(
            label="document_index",
            data=SimpleNamespace(
                num_cols=3,
                table_cells=[
                    cell(0, 0, "Aachen 12"),
                    cell(1, 0, "Berlin 15"),
                    cell(0, 1, "Hagen 40"),
                    cell(1, 1, "Mainz 55"),
                    cell(0, 2, "Sachsen 88"),
                ],
            ),
        )
        self.assertEqual(
            docling_worker.text_of(index_item, object()),
            "Aachen 12\nBerlin 15\n\nHagen 40\nMainz 55\n\nSachsen 88",
        )

    def test_sparse_page_matching_native_layer_skips_blind_tesseract_fallback(self):
        # Chapter 4 photo opener: Docling got 29 chars vs 32 native chars.
        self.assertFalse(
            needs_tesseract_fallback(
                [{"text": "Lösungsversuche ür de Nahen e"}],
                native_chars=32,
                used_full_page_ocr=True,
            )
        )
        # Empty Docling page still triggers fallback.
        self.assertTrue(
            needs_tesseract_fallback([], native_chars=32, used_full_page_ocr=True)
        )
        # Catastrophic shortfall (<20% of native) triggers fallback even with full-page OCR.
        self.assertTrue(
            needs_tesseract_fallback(
                [{"text": "x" * 42}], native_chars=3306, used_full_page_ocr=True
            )
        )
        # Page collapsed into one oversized picture triggers fallback.
        self.assertTrue(
            _page_has_oversized_picture(
                240, 600.0 * 800.0, [{"page": 240, "bbox": [0.0, 20.0, 590.0, 770.0]}]
            )
        )
        self.assertTrue(
            needs_tesseract_fallback(
                [{"text": "x" * 111}],
                native_chars=6651,
                used_full_page_ocr=True,
                has_oversized_picture=True,
            )
        )

    def test_tesseract_replacement_rejects_low_confidence_photo_noise(self):
        # p.134: 30.8% noise must NOT replace Docling's 29-char heading.
        self.assertFalse(
            _should_accept_tesseract_fallback(
                docling_chars=29,
                ocr_blocks=[{"text": "Er BREE u N " * 10}],
                ocr_confidence=30.8,
                native_chars=32,
            )
        )
        # p.1 cover: 0% garbage must NOT replace empty/short page.
        self.assertFalse(
            _should_accept_tesseract_fallback(
                docling_chars=0,
                ocr_blocks=[{"text": "papennere eel SOLLE"}],
                ocr_confidence=0.0,
                native_chars=92,
            )
        )
        # Genuine recovery with high confidence IS accepted.
        self.assertTrue(
            _should_accept_tesseract_fallback(
                docling_chars=42,
                ocr_blocks=[{"text": "Real index entry line. " * 20}],
                ocr_confidence=94.0,
                native_chars=3306,
            )
        )

    def test_sparse_chapter_keeps_native_explanation_and_equations(self):
        title = "Kapitel 4: Dezimalzahlen"
        body = [
            "Dezimalzahlen sind eine andere Schreibweise für Brüche.",
            "0,5 = 5/10 = 1/2",
            "0,25 = 25/100 = 1/4",
        ]
        blocks = [{"text": text} for text in [title, *body, "9 | @ @", "1234"]]
        for ocr in (False, True):
            kept, _ = _chapter_opener_blocks(
                {"blocks": blocks, "ocr": ocr}, title, None
            )
            self.assertEqual(
                [b["text"] for b in kept], [title] if ocr else [title, *body]
            )

    def test_chapter_opener_preserves_substantial_index_or_methods_content(self):
        blocks = [
            {
                "type": "paragraph",
                "text": f"Eintrag {i} 12, 14",
                "heading": False,
                "level": 0,
            }
            for i in range(40)
        ]
        kept, classes = _chapter_opener_blocks(
            {"blocks": blocks}, "Register / Index", [0.0, 0.0, 100.0, 30.0]
        )
        self.assertEqual(kept[0]["text"], "Register / Index")
        self.assertEqual(classes[0], (True, 1))
        self.assertEqual(len(kept), 41)

    def test_glossary_trailing_colon_rejected_as_heading_and_banner_dropped(self):
        from lore_extract.main import _is_valid_docling_heading

        self.assertFalse(
            _is_valid_docling_heading("Alliierter Kontrollrat*:", is_toc=False)
        )
        self.assertFalse(_is_valid_docling_heading("23. Mai 1949:", is_toc=False))
        self.assertFalse(_is_valid_docling_heading("CDU:", is_toc=False))
        self.assertTrue(_is_valid_docling_heading("Exercises:", is_toc=False))
        self.assertTrue(_is_valid_docling_heading("Summary:", is_toc=False))
        self.assertTrue(
            _is_valid_docling_heading("Beispiel: Die Kubakrise 1962", is_toc=False)
        )
        self.assertTrue(
            _is_valid_docling_heading("Example: The Cold War", is_toc=False)
        )

        records = [
            {"page": 65, "width": 1216, "height": 117, "caption": ""},  # spiral strip
            {
                "page": 66,
                "width": 1216,
                "height": 117,
                "caption": "Timeline strip",
            },  # captioned
            {"page": 40, "width": 800, "height": 600, "caption": ""},  # real photo
        ]
        kept = drop_decorative_figures(records)
        self.assertEqual(
            [(item["page"], item["height"]) for item in kept], [(66, 117), (40, 600)]
        )

    def test_cross_page_docling_text_item_splits_by_charspan(self):
        class Bbox:
            def to_top_left_origin(self, _h):
                return SimpleNamespace(l=10.0, t=20.0, r=100.0, b=40.0)

        item = SimpleNamespace(
            label="text",
            text="Wg Folgen der Kriege aufklären.",
            self_ref="#/texts/111",
            prov=[
                SimpleNamespace(
                    page_no=7,
                    charspan=(0, 2),
                    bbox=Bbox(),
                    model_dump=lambda mode="json": {"page_no": 7},
                ),
                SimpleNamespace(
                    page_no=8,
                    charspan=(3, 31),
                    bbox=Bbox(),
                    model_dump=lambda mode="json": {"page_no": 8},
                ),
            ],
        )
        document = SimpleNamespace(
            pages={
                7: SimpleNamespace(size=SimpleNamespace(width=600.0, height=800.0)),
                8: SimpleNamespace(size=SimpleNamespace(width=600.0, height=800.0)),
            },
            iterate_items=lambda: iter([(item, 0)]),
        )
        pages = docling_worker.normalize(document)
        self.assertEqual(
            [(p["page"], [b["text"] for b in p["blocks"]]) for p in pages],
            [
                (7, ["Wg"]),
                (8, ["Folgen der Kriege aufklären."]),
            ],
        )

    def test_cross_page_heading_split_preserves_heading_metadata(self):
        class Bbox:
            def to_top_left_origin(self, _h):
                return SimpleNamespace(l=10.0, t=20.0, r=100.0, b=40.0)

        item = SimpleNamespace(
            label="section_header",
            text="Chapter One",
            self_ref="#/texts/1",
            level=2,
            prov=[
                SimpleNamespace(
                    page_no=3,
                    charspan=(0, 7),
                    bbox=Bbox(),
                    model_dump=lambda mode="json": {"page_no": 3},
                ),
                SimpleNamespace(
                    page_no=4,
                    charspan=(8, 12),
                    bbox=Bbox(),
                    model_dump=lambda mode="json": {"page_no": 4},
                ),
            ],
        )
        document = SimpleNamespace(
            pages={
                3: SimpleNamespace(size=SimpleNamespace(width=600.0, height=800.0)),
                4: SimpleNamespace(size=SimpleNamespace(width=600.0, height=800.0)),
            },
            iterate_items=lambda: iter([(item, 0)]),
        )
        pages = docling_worker.normalize(document)
        blocks = [block for page in pages for block in page["blocks"]]
        self.assertEqual([block["text"] for block in blocks], ["Chapter", "One"])
        self.assertTrue(all(block["heading"] for block in blocks))
        self.assertTrue(all(block["level"] == 2 for block in blocks))

    def test_normalize_traverses_picture_children_for_ocr_text(self):
        class Bbox:
            def to_top_left_origin(self, _h):
                return SimpleNamespace(l=10.0, t=20.0, r=100.0, b=40.0)

        picture = SimpleNamespace(
            label="picture",
            text="",
            self_ref="#/pictures/0",
            prov=[
                SimpleNamespace(
                    page_no=5,
                    bbox=Bbox(),
                    model_dump=lambda mode="json": {"page_no": 5},
                )
            ],
        )
        caption = SimpleNamespace(
            label="text",
            text="Tyler had another suggestion.",
            self_ref="#/texts/2",
            prov=[
                SimpleNamespace(
                    page_no=5,
                    bbox=Bbox(),
                    model_dump=lambda mode="json": {"page_no": 5},
                )
            ],
        )

        def iterate(traverse_pictures=False):
            items = [(picture, 0)]
            if traverse_pictures:
                items.append((caption, 1))
            return iter(items)

        document = SimpleNamespace(
            pages={5: SimpleNamespace(size=SimpleNamespace(width=600.0, height=800.0))},
            iterate_items=iterate,
        )
        pages = docling_worker.normalize(document)
        self.assertEqual(
            [block["text"] for block in pages[0]["blocks"]],
            ["Tyler had another suggestion."],
        )

    def test_is_scanned_ocr_pdf_flags_ocrmypdf_metadata_on_scanned_pages(self):
        from lore_extract.main import _is_scanned_ocr_pdf

        class Rect:
            width = 600.0
            height = 840.0

        class FakePage:
            rect = Rect()

            def get_images(self, full=True):
                return [(1, 0, 2500, 3500)]

            def get_image_rects(self, _xref):
                return [Rect()]

            def get_fonts(self):
                return [(1, "ttf", "Type0", "NotoSans", "F1", "Identity-H")]

            def get_text(self, _mode):
                return "Clean digital-looking OCR layer. " * 20

        class FakeDoc(list):
            metadata = {"creator": "OCRmyPDF 17.15 / RapidOCR"}

        is_scanned, noisy = _is_scanned_ocr_pdf(FakeDoc([FakePage()]), 1, 1)
        self.assertTrue(is_scanned)
        self.assertTrue(noisy)

    def test_dedupe_repeated_heading_and_same_column_y_order(self):
        from lore_extract.main import (
            _dedupe_repeated_heading,
            _fix_column_y_order,
            _is_layout_fragmented,
        )

        self.assertEqual(
            _dedupe_repeated_heading(
                "Leben wie die US-Amerikaner? Leben wie die US-Amerikaner?"
            ),
            "Leben wie die US-Amerikaner?",
        )
        self.assertEqual(
            _dedupe_repeated_heading("Die Mauer bleibt"), "Die Mauer bleibt"
        )

        blocks = [
            {
                "type": "paragraph",
                "text": "1989 49 Milliarden",
                "bbox": [78.0, 722.0, 165.0, 735.0],
            },
            {
                "type": "paragraph",
                "text": "1976 5 Milliarden",
                "bbox": [78.0, 700.0, 165.0, 713.0],
            },
            {
                "type": "paragraph",
                "text": "1980 30 Milliarden",
                "bbox": [78.0, 711.0, 165.0, 724.0],
            },
            {
                "type": "paragraph",
                "text": "Col2 top",
                "bbox": [220.0, 100.0, 420.0, 200.0],
            },
        ]
        ordered = _fix_column_y_order(blocks, 612.0)
        self.assertEqual(
            [b["text"] for b in ordered],
            [
                "1976 5 Milliarden",
                "1980 30 Milliarden",
                "1989 49 Milliarden",
                "Col2 top",
            ],
        )

        sliced = [
            {
                "type": "paragraph",
                "text": "fragmented line-" if i % 2 == 0 else "continued text",
                "bbox": [40.0, float(i * 15), 200.0, float(i * 15 + 12)],
            }
            for i in range(40)
        ]
        self.assertTrue(_is_layout_fragmented(sliced))
        self.assertTrue(_is_layout_fragmented(sliced, is_toc=True) is False)
        # Worksheets naturally contain many short task blocks; the relaxed
        # short-block threshold avoids flagging clean born-digital pages.
        self.assertFalse(_is_layout_fragmented(sliced, material_type="worksheet"))
        self.assertFalse(_is_layout_fragmented(sliced, material_type="answer-key"))
        # Truly extreme slicing is still caught on worksheets.
        extreme = [
            {
                "type": "paragraph",
                "text": "a-" if i % 2 == 0 else "b",
                "bbox": [40.0, float(i * 8), 120.0, float(i * 8 + 6)],
            }
            for i in range(90)
        ]
        self.assertTrue(_is_layout_fragmented(extreme, material_type="worksheet"))
        self.assertTrue(_is_layout_fragmented(extreme, material_type="book"))

    def test_toc_handles_standalone_number_separator_and_sequence_interpolation(self):
        from lore_extract.main import _build_chapter_openers

        lines = [
            "Inhaltsverzeichnis",
            "1. The Wall -",
            "A Symbol of Division",
            "6",
            "2. Europe on the Move",
            "V",
            "Longing for Europe",
            "66",
            "3. USA and Europe 108",
            "8.",
            "Truth or",
            "Manipulation?",
            "212",
        ]
        entries = _parse_numbered_toc_lines(lines)
        self.assertEqual(
            [(e["number"], e["title"], e["printed_page"]) for e in entries],
            [
                (1, "1. The Wall - A Symbol of Division", 6),
                (2, "2. Europe on the Move", None),
                (3, "3. USA and Europe", 108),
                (8, "8. Truth or Manipulation?", 212),
            ],
        )

        class FakeDoc:
            def __getitem__(self, idx):
                text = "\n".join(lines) if idx == 5 else ""
                return SimpleNamespace(get_text=lambda _mode: text)

        pages = [
            {
                "page": 6,
                "width": 600.0,
                "height": 842.0,
                "printed_page": "4",
                "blocks": [
                    {"type": "heading", "text": "Inhaltsverzeichnis\n1. The Wall 6"}
                ],
            },
            {
                "page": 8,
                "width": 600.0,
                "height": 842.0,
                "printed_page": "6",
                "blocks": [
                    {
                        "type": "heading",
                        "text": "1. The Wall",
                        "bbox": [40, 50, 400, 100],
                    }
                ],
            },
            {
                "page": 66,
                "width": 600.0,
                "height": 842.0,
                "printed_page": "64",
                "blocks": [
                    {
                        "type": "heading",
                        "text": "Ia Alifpruch",
                        "bbox": [210, 60, 390, 105],
                    }
                ],
            },
            {
                "page": 110,
                "width": 600.0,
                "height": 842.0,
                "printed_page": "108",
                "blocks": [
                    {
                        "type": "heading",
                        "text": "3. USA and Europe",
                        "bbox": [80, 65, 420, 135],
                    }
                ],
            },
            {
                "page": 214,
                "width": 600.0,
                "height": 842.0,
                "printed_page": "212",
                "blocks": [
                    {
                        "type": "heading",
                        "text": "8. Truth or Manipulazion?",
                        "bbox": [25, 60, 460, 105],
                    }
                ],
            },
        ]
        openers = _build_chapter_openers(FakeDoc(), pages)
        self.assertEqual(
            [(o["page"], o["title"]) for o in openers],
            [
                (8, "1. The Wall - A Symbol of Division"),
                (66, "2. Europe on the Move"),
                (110, "3. USA and Europe"),
                (214, "8. Truth or Manipulation?"),
            ],
        )

    def test_ocr_runtime_uses_registered_ep_devices_when_available(self):
        # ORT 1.32's get_ep_devices() may list only CPU even though CUDA is
        # available through get_available_providers(); the provider list must
        # win so metadata matches the provider RapidOCR actually uses.
        fake_ort = SimpleNamespace(
            get_available_providers=lambda: [
                "CUDAExecutionProvider",
                "CPUExecutionProvider",
            ],
            get_ep_devices=lambda: [SimpleNamespace(ep_name="CPUExecutionProvider")],
        )
        with mock.patch.dict(sys.modules, {"onnxruntime": fake_ort}):
            self.assertEqual(
                docling_worker.ocr_runtime(
                    SimpleNamespace(
                        ocr_engine="rapidocr", device="cuda", force_ocr=True
                    )
                ),
                "onnxruntime-cuda",
            )
        fake_ort_cpu = SimpleNamespace(
            get_available_providers=lambda: ["CPUExecutionProvider"],
            get_ep_devices=lambda: [SimpleNamespace(ep_name="CPUExecutionProvider")],
        )
        with mock.patch.dict(sys.modules, {"onnxruntime": fake_ort_cpu}):
            self.assertEqual(
                docling_worker.ocr_runtime(
                    SimpleNamespace(
                        ocr_engine="rapidocr", device="cuda", force_ocr=True
                    )
                ),
                "onnxruntime-cpu",
            )
        # onnxruntime-gpu without a usable GPU reports CPU as its device.
        fake_ort_no_gpu = SimpleNamespace(
            get_available_providers=lambda: [
                "CUDAExecutionProvider",
                "CPUExecutionProvider",
            ],
            get_ep_devices=lambda: [],
            get_device=lambda: "CPU",
        )
        with mock.patch.dict(sys.modules, {"onnxruntime": fake_ort_no_gpu}):
            self.assertEqual(
                docling_worker.ocr_runtime(
                    SimpleNamespace(
                        ocr_engine="rapidocr", device="cuda", force_ocr=True
                    )
                ),
                "onnxruntime-cpu",
            )
        fake_ort_gpu = SimpleNamespace(
            get_available_providers=lambda: [
                "CUDAExecutionProvider",
                "CPUExecutionProvider",
            ],
            get_ep_devices=lambda: [SimpleNamespace(ep_name="CUDAExecutionProvider")],
        )
        with mock.patch.dict(sys.modules, {"onnxruntime": fake_ort_gpu}):
            self.assertEqual(
                docling_worker.ocr_runtime(
                    SimpleNamespace(
                        ocr_engine="rapidocr", device="cuda", force_ocr=True
                    )
                ),
                "onnxruntime-cuda",
            )
            # PDF-aware OCR on digital pages deliberately stays on CPU.
            self.assertEqual(
                docling_worker.ocr_runtime(
                    SimpleNamespace(
                        ocr_engine="rapidocr", device="cuda", force_ocr=False
                    )
                ),
                "onnxruntime-cpu",
            )
            with mock.patch.dict(os.environ, {"LORE_DOCLING_OCR_CPU": "1"}):
                self.assertEqual(
                    docling_worker.ocr_runtime(
                        SimpleNamespace(
                            ocr_engine="rapidocr", device="cuda", force_ocr=True
                        )
                    ),
                    "onnxruntime-cpu",
                )

    def test_macos_accelerator_threads_use_performance_cores(self):
        def env_without_thread_overrides():
            return {
                key: value
                for key, value in os.environ.items()
                if key not in {"DOCLING_NUM_THREADS", "OMP_NUM_THREADS"}
            }

        completed = SimpleNamespace(stdout="8\n")
        with (
            mock.patch.object(sys, "platform", "darwin"),
            mock.patch.dict(os.environ, env_without_thread_overrides(), clear=True),
            mock.patch.object(
                docling_worker.subprocess, "run", return_value=completed
            ) as run,
        ):
            self.assertEqual(docling_worker.default_accelerator_threads(), 8)
            run.assert_called_once()
        with (
            mock.patch.object(sys, "platform", "darwin"),
            mock.patch.dict(os.environ, {"DOCLING_NUM_THREADS": "4"}),
            mock.patch.object(docling_worker.subprocess, "run") as run,
        ):
            self.assertIsNone(docling_worker.default_accelerator_threads())
            run.assert_not_called()
        with (
            mock.patch.object(sys, "platform", "linux"),
            mock.patch.object(docling_worker.subprocess, "run") as run,
        ):
            self.assertIsNone(docling_worker.default_accelerator_threads())
            run.assert_not_called()
        bad = SimpleNamespace(stdout="not-a-number\n")
        with (
            mock.patch.object(sys, "platform", "darwin"),
            mock.patch.dict(os.environ, env_without_thread_overrides(), clear=True),
            mock.patch.object(docling_worker.subprocess, "run", return_value=bad),
        ):
            self.assertIsNone(docling_worker.default_accelerator_threads())

    def test_windows_accelerator_threads_use_physical_cores(self):
        def env_without_thread_overrides():
            return {
                key: value
                for key, value in os.environ.items()
                if key not in {"DOCLING_NUM_THREADS", "OMP_NUM_THREADS"}
            }

        with (
            mock.patch.object(sys, "platform", "win32"),
            mock.patch.dict(os.environ, env_without_thread_overrides(), clear=True),
            mock.patch.object(
                docling_worker, "_windows_physical_cores", return_value=8
            ) as physical,
            mock.patch.object(docling_worker.subprocess, "run") as run,
        ):
            self.assertEqual(docling_worker.default_accelerator_threads(), 8)
            physical.assert_called_once_with()
            run.assert_not_called()
        for name in ("DOCLING_NUM_THREADS", "OMP_NUM_THREADS"):
            with (
                mock.patch.object(sys, "platform", "win32"),
                mock.patch.dict(os.environ, {name: "4"}),
                mock.patch.object(
                    docling_worker, "_windows_physical_cores", return_value=8
                ) as physical,
            ):
                self.assertIsNone(docling_worker.default_accelerator_threads())
                physical.assert_not_called()
        with (
            mock.patch.object(sys, "platform", "win32"),
            mock.patch.dict(os.environ, env_without_thread_overrides(), clear=True),
            mock.patch.object(
                docling_worker, "_windows_physical_cores", return_value=None
            ),
        ):
            self.assertIsNone(docling_worker.default_accelerator_threads())
        for invalid in (0, 65):
            with (
                mock.patch.object(sys, "platform", "win32"),
                mock.patch.dict(os.environ, env_without_thread_overrides(), clear=True),
                mock.patch.object(
                    docling_worker, "_windows_physical_cores", return_value=invalid
                ),
            ):
                self.assertIsNone(docling_worker.default_accelerator_threads())

    @unittest.skipUnless(sys.platform == "win32", "Windows API only")
    def test_windows_physical_cores_probe_reports_a_valid_count(self):
        cores = docling_worker._windows_physical_cores()
        self.assertIsNotNone(cores)
        self.assertGreaterEqual(cores, 1)
        self.assertLessEqual(cores, os.cpu_count() or 1)

    def test_docling_picture_rendering_keeps_order_and_filters_after_parallel_pass(
        self,
    ):
        from lore_extract import main as sidecar_main

        class FakeRect:
            def __init__(self, x0, y0, x1, y1):
                self.x0, self.y0, self.x1, self.y1 = map(float, (x0, y0, x1, y1))

            @property
            def width(self):
                return self.x1 - self.x0

            @property
            def height(self):
                return self.y1 - self.y0

            def __and__(self, other):
                return self

        class FakePage:
            def __init__(self, width=600.0, height=800.0):
                self.rect = FakeRect(0, 0, width, height)

            def get_images(self, full=True):
                return []

        class FakeDoc:
            page_count = 1

            def __getitem__(self, index):
                return FakePage()

        pictures = [
            {"page": 1, "bbox": [50, 50, 250, 200], "caption": "first"},
            {"page": 1, "bbox": [300, 50, 500, 200], "caption": "tiny"},
            {"page": 1, "bbox": [50, 300, 250, 500], "caption": "broken"},
            {"page": 1, "bbox": [50, 50, 250, 200], "caption": "duplicate"},
        ]
        args = SimpleNamespace(max_figures=10, figure_dpi=170)
        with (
            tempfile.TemporaryDirectory() as folder,
            mock.patch.object(
                sidecar_main,
                "load_pymupdf",
                return_value=SimpleNamespace(Rect=FakeRect),
            ),
            mock.patch.object(
                sidecar_main,
                "_render_figure_crops",
                return_value=[(200, 150, None), (40, 30, None), (0, 0, "boom")],
            ) as render,
        ):
            stderr = StringIO()
            with redirect_stderr(stderr):
                records = sidecar_main._render_docling_pdf_pictures(
                    FakeDoc(), pictures, Path(folder), args, None
                )
        self.assertEqual(len(render.call_args.args[2]), 3)
        self.assertEqual(
            [record["figure_id"] for record in records],
            ["p0001-f01"],
        )
        self.assertEqual(records[0]["caption"], "first")
        self.assertEqual(records[0]["width"], 200)
        self.assertEqual(records[0]["height"], 150)
        self.assertIn("p0001-f03 failed: boom", stderr.getvalue())


class DoclingDaemonTests(unittest.TestCase):
    def _args(self, **overrides):
        base = dict(
            device="auto",
            table_mode="accurate",
            ocr=True,
            force_ocr=False,
            ocr_engine="auto",
            ocr_language="deu+eng",
            tesseract="tesseract",
            tessdata=None,
            docling_batch=32,
        )
        base.update(overrides)
        return SimpleNamespace(**base)

    def _write_info(self, folder: str, interpreter: str, port: int, token="tok"):
        info = {
            "version": docling_daemon.INFO_VERSION,
            "pid": 1234,
            "port": port,
            "token": token,
            "signature": docling_daemon.module_signature(),
        }
        path = Path(folder) / docling_daemon.info_path(interpreter).name
        path.write_text(json.dumps(info), encoding="utf-8")
        return path

    def _serve_once(self, messages, received, out_path=None, payload=None):
        server = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
        server.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        server.bind(("127.0.0.1", 0))
        server.listen(1)
        port = server.getsockname()[1]

        def run():
            try:
                conn, _addr = server.accept()
                with conn:
                    reader = conn.makefile("r", encoding="utf-8", errors="replace")
                    line = reader.readline()
                    received.append(json.loads(line))
                    if out_path is not None and payload is not None:
                        out_path.write_text(json.dumps(payload), encoding="utf-8")
                    for message in messages:
                        conn.sendall((json.dumps(message) + "\n").encode("utf-8"))
            finally:
                server.close()

        thread = threading.Thread(target=run, daemon=True)
        thread.start()
        return port, thread

    def test_relevant_env_only_forwards_docling_settings(self):
        env = {
            "LORE_DOCLING_OCR_CPU": "1",
            "DOCLING_NUM_THREADS": "8",
            "TESSDATA_PREFIX": "/tess",
            "OMP_NUM_THREADS": "4",
            "PATH": "/usr/bin",
            "LORE_PYTHON": "python",
            "PYTHONPATH": "/sidecar",
        }
        self.assertEqual(
            docling_daemon.relevant_env(env),
            {
                "LORE_DOCLING_OCR_CPU": "1",
                "DOCLING_NUM_THREADS": "8",
                "TESSDATA_PREFIX": "/tess",
                "OMP_NUM_THREADS": "4",
            },
        )
        for value in ("0", "false", "NO", "off"):
            with mock.patch.dict(os.environ, {"LORE_DOCLING_DAEMON": value}):
                self.assertFalse(docling_daemon.daemon_enabled())
        with mock.patch.dict(os.environ, {"LORE_DOCLING_DAEMON": "1"}):
            self.assertTrue(docling_daemon.daemon_enabled())

    def test_build_request_matches_oneshot_worker_options(self):
        args = self._args(
            ocr=False,
            force_ocr=True,
            ocr_engine="rapidocr",
            ocr_language="eng",
            tesseract=Path("C:/tess.exe"),
            tessdata=Path("C:/td"),
            docling_batch=12,
        )
        request = docling_daemon.build_request(
            args, Path("dir/book.pdf"), Path("out/blocks.json"), 3, 7
        )
        self.assertEqual(request["first_page"], 3)
        self.assertEqual(request["last_page"], 7)
        self.assertEqual(request["batch_pages"], 12)
        self.assertFalse(request["ocr"])
        self.assertTrue(request["force_ocr"])
        self.assertEqual(request["ocr_engine"], "rapidocr")
        self.assertEqual(request["ocr_language"], "eng")
        self.assertEqual(request["tesseract"], str(Path("C:/tess.exe")))
        self.assertEqual(request["tessdata"], str(Path("C:/td")))
        self.assertFalse(request["render_pages"])
        self.assertFalse(request["include_figures"])
        self.assertIsNone(request["material_out"])
        self.assertEqual(request["max_pages"], 5000)
        self.assertEqual(request["max_figures"], 5000)
        self.assertTrue(Path(request["pdf"]).is_absolute())
        self.assertTrue(Path(request["out"]).is_absolute())

    def test_socket_line_writer_translates_protocol_lines(self):
        sent = []
        writer = docling_daemon._SocketLineWriter(sent.append)
        writer.write("normal log\nlore-heart")
        writer.write("beat\nlore-progress 2 8\nlore-progress bad\npartial")
        self.assertEqual(
            sent,
            [
                {"type": "log", "line": "normal log"},
                {"type": "heartbeat"},
                {"type": "progress", "done": 2, "total": 8},
                {"type": "log", "line": "lore-progress bad"},
            ],
        )
        writer.flush()
        self.assertEqual(sent[-1], {"type": "log", "line": "partial"})
        self.assertEqual(writer.write(""), 0)

    def test_is_cuda_failure_detection(self):
        self.assertTrue(
            docling_daemon._is_cuda_failure("RuntimeError: CUDA failure RapidOCR")
        )
        self.assertTrue(
            docling_daemon._is_cuda_failure("onnxruntimeerror: CUDA error in session")
        )
        self.assertFalse(
            docling_daemon._is_cuda_failure("plain cuDNN failure in torch")
        )
        self.assertFalse(docling_daemon._is_cuda_failure("cuda docs missing"))

    def test_collect_via_daemon_streams_progress_and_returns_payload(self):
        with tempfile.TemporaryDirectory() as folder:
            folder_path = Path(folder)
            out_path = folder_path / "out.json"
            payload = {"tool": "docling x", "pages": [{"page": 1, "blocks": []}]}
            received = []
            port, thread = self._serve_once(
                [
                    {"type": "heartbeat"},
                    {"type": "progress", "done": 4, "total": 8},
                    {"type": "log", "line": "halo"},
                    {"type": "done"},
                ],
                received,
                out_path,
                payload,
            )
            self._write_info(folder, "fake-python", port)
            heartbeats: list[int] = []
            progress: list[tuple[int, int]] = []
            logs: list[str] = []
            with mock.patch.object(
                docling_daemon.tempfile, "gettempdir", return_value=folder
            ):
                result = docling_daemon.collect_via_daemon(
                    interpreter="fake-python",
                    env={"LORE_DOCLING_OCR_CPU": "1", "PATH": "/bin"},
                    args=self._args(),
                    pdf=folder_path / "book.pdf",
                    out_path=out_path,
                    first_page=1,
                    last_page=8,
                    on_progress=lambda done, total: progress.append((done, total)),
                    on_heartbeat=lambda: heartbeats.append(1),
                    log=logs.append,
                )
            thread.join(timeout=3.0)
            self.assertEqual(result, payload)
            self.assertEqual(len(heartbeats), 1)
            self.assertEqual(progress, [(4, 8)])
            self.assertEqual(logs, ["halo"])
            self.assertEqual(received[0]["action"], "convert")
            self.assertEqual(received[0]["token"], "tok")
            self.assertEqual(received[0]["env"], {"LORE_DOCLING_OCR_CPU": "1"})
            self.assertEqual(received[0]["args"]["first_page"], 1)

    def test_collect_via_daemon_raises_typed_errors(self):
        cases = [
            (
                {"type": "error", "detail": "CUDA failure RapidOCR", "cuda": True},
                docling_daemon.DaemonCudaError,
            ),
            (
                {"type": "error", "detail": "corrupt PDF"},
                docling_daemon.DaemonError,
            ),
        ]
        for message, expected in cases:
            with self.subTest(expected=expected.__name__):
                with tempfile.TemporaryDirectory() as folder:
                    folder_path = Path(folder)
                    out_path = folder_path / "out.json"
                    received = []
                    port, thread = self._serve_once([message], received)
                    self._write_info(folder, "fake-python", port)
                    with (
                        mock.patch.object(
                            docling_daemon.tempfile,
                            "gettempdir",
                            return_value=folder,
                        ),
                        self.assertRaises(expected) as raised,
                    ):
                        docling_daemon.collect_via_daemon(
                            interpreter="fake-python",
                            env={},
                            args=self._args(),
                            pdf=folder_path / "book.pdf",
                            out_path=out_path,
                            first_page=None,
                            last_page=None,
                        )
                    thread.join(timeout=3.0)
                    if expected is docling_daemon.DaemonError:
                        self.assertFalse(raised.exception.cuda)
                    else:
                        self.assertTrue(raised.exception.cuda)

    def test_collect_via_daemon_restarts_after_dead_daemon(self):
        with tempfile.TemporaryDirectory() as folder:
            folder_path = Path(folder)
            probe = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
            probe.bind(("127.0.0.1", 0))
            dead_port = probe.getsockname()[1]
            probe.close()
            stale_info = self._write_info(
                folder, "fake-python", dead_port, token="stale"
            )
            out_path = folder_path / "out.json"
            payload = {"pages": []}
            received = []
            port, thread = self._serve_once(
                [{"type": "done"}], received, out_path, payload
            )
            live_info = {
                "version": docling_daemon.INFO_VERSION,
                "pid": 4321,
                "port": port,
                "token": "live",
                "signature": docling_daemon.module_signature(),
            }
            with (
                mock.patch.object(
                    docling_daemon.tempfile, "gettempdir", return_value=folder
                ),
                mock.patch.object(
                    docling_daemon, "_ensure_daemon", return_value=live_info
                ) as ensure,
            ):
                result = docling_daemon.collect_via_daemon(
                    interpreter="fake-python",
                    env={},
                    args=self._args(),
                    pdf=folder_path / "book.pdf",
                    out_path=out_path,
                    first_page=None,
                    last_page=None,
                )
            thread.join(timeout=3.0)
            self.assertEqual(result, payload)
            ensure.assert_called_once()
            self.assertEqual(received[0]["token"], "live")
            self.assertFalse(stale_info.exists())

    def test_ensure_daemon_reuses_valid_info_without_spawning(self):
        with tempfile.TemporaryDirectory() as folder:
            self._write_info(folder, "fake-python", 5555, token="reuse")
            with (
                mock.patch.object(
                    docling_daemon.tempfile, "gettempdir", return_value=folder
                ),
                mock.patch.object(docling_daemon, "_spawn_daemon") as spawn,
            ):
                info = docling_daemon._ensure_daemon("fake-python", {}, None)
            self.assertEqual(info["token"], "reuse")
            self.assertEqual(info["port"], 5555)
            spawn.assert_not_called()

    def test_ensure_daemon_replaces_stale_signature_info(self):
        with tempfile.TemporaryDirectory() as folder:
            folder_path = Path(folder)
            info_file = folder_path / docling_daemon.info_path("fake-python").name
            stale = {
                "version": docling_daemon.INFO_VERSION,
                "pid": 1,
                "port": 1111,
                "token": "old",
                "signature": "outdated-signature",
            }
            info_file.write_text(json.dumps(stale), encoding="utf-8")
            fresh = {
                "version": docling_daemon.INFO_VERSION,
                "pid": 2,
                "port": 2222,
                "token": "new",
                "signature": docling_daemon.module_signature(),
            }

            def spawn(_interpreter, _env, target):
                target.write_text(json.dumps(fresh), encoding="utf-8")

            logs: list[str] = []
            with (
                mock.patch.object(
                    docling_daemon.tempfile, "gettempdir", return_value=folder
                ),
                mock.patch.object(docling_daemon, "_spawn_daemon", side_effect=spawn),
                mock.patch.object(docling_daemon, "_shutdown_stale") as shutdown,
            ):
                info = docling_daemon._ensure_daemon("fake-python", {}, logs.append)
                lock_exists = (
                    Path(folder_path / docling_daemon.info_path("fake-python").name)
                    .with_suffix(".lock")
                    .exists()
                )
            self.assertEqual(info["token"], "new")
            self.assertEqual(info["port"], 2222)
            shutdown.assert_called_once_with(stale)
            self.assertTrue(any("ready on port 2222" in line for line in logs))
            self.assertFalse(lock_exists)

    def test_daemon_loop_serves_authorized_shutdown_and_removes_info(self):
        with tempfile.TemporaryDirectory() as folder:
            info_file = Path(folder) / "daemon.json"
            daemon = docling_daemon.DoclingDaemon(
                info_file, "secret", idle_timeout=30.0, release_timeout=10.0
            )
            errors = []

            def target():
                try:
                    daemon.run()
                except Exception as error:  # pragma: no cover - surfaced below
                    errors.append(error)

            thread = threading.Thread(target=target, daemon=True)
            thread.start()
            info = None
            deadline = time.monotonic() + 5.0
            while time.monotonic() < deadline:
                try:
                    info = json.loads(info_file.read_text(encoding="utf-8"))
                    break
                except (OSError, ValueError):
                    time.sleep(0.02)
            self.assertIsNotNone(info, errors)
            assert info is not None
            self.assertEqual(info["token"], "secret")
            unauthorized = docling_daemon._send_request(
                {"port": info["port"]},
                {"action": "shutdown", "token": "wrong"},
                timeout=2.0,
            )
            self.assertEqual(unauthorized["type"], "error")
            self.assertEqual(unauthorized["message"], "unauthorized")
            response = docling_daemon._send_request(
                {"port": info["port"]},
                {"action": "shutdown", "token": "secret"},
                timeout=2.0,
            )
            self.assertEqual(response, {"type": "done"})
            thread.join(timeout=5.0)
            self.assertFalse(thread.is_alive(), errors)
            self.assertFalse(info_file.exists())
            self.assertEqual(errors, [])

    def test_daemon_releases_idle_converter_after_release_timeout(self):
        with tempfile.TemporaryDirectory() as folder:
            daemon = docling_daemon.DoclingDaemon(
                Path(folder) / "info.json",
                "t",
                idle_timeout=30.0,
                release_timeout=1.0,
            )
            daemon.converter = object()
            daemon.converter_key = "k"
            daemon.last_activity = time.monotonic() - 5.0
            daemon._maybe_release_idle_converter()
            self.assertIsNone(daemon.converter)
            self.assertIsNone(daemon.converter_key)
            daemon.converter = object()
            daemon.converter_key = "k"
            daemon._begin()
            daemon._maybe_release_idle_converter()
            self.assertIsNotNone(daemon.converter)
            daemon._end()


class FormulaTextTests(unittest.TestCase):
    def test_codeformula_token_spacing_is_compacted_for_search(self):
        raw = (
            "\\begin{array} { r l r } { A _ { x } } & { = } & "
            "{ A \\cos \\theta _ { A } = ( 5 3 . 0 \\ m ) ( \\cos 2 0 . 0 ^ { \\circ } ) } "
            "\\\\ & { = } & { ( 5 3 . 0 \\ m ) ( 0 . 9 4 0 ) = 4 9 . 8 \\ m } \\end{array}"
        )
        text = format_formula_text(raw)
        self.assertIn("A_x", text)
        self.assertIn("cos θ_A", text)
        self.assertIn("(53.0 m)", text)
        self.assertIn("49.8 m", text)
        self.assertNotIn("\\begin", text)

    def test_plain_math_and_empty_formulas_are_preserved(self):
        self.assertEqual(format_formula_text(""), "")
        self.assertEqual(format_formula_text("x = (b ± √(b² - 4ac))"), "x = (b ± √(b² - 4ac))")
        self.assertEqual(format_formula_text("R_y = A_y + B_y = 18.1 \\m{m}"), "R_y = A_y + B_y = 18.1 m")


class FormulaPreflightTests(unittest.TestCase):
    @staticmethod
    def _glyph_row(y: float, x0: float = 80.0, count: int = 4, **overrides) -> list[dict]:
        items = []
        for index in range(count):
            drawing = {
                "rect": (x0 + index * 8.0, y, x0 + index * 8.0 + 5.0, y + 7.0),
                "items": [("l", (0, 0), (1, 1))] * 3,
                "type": "f",
                "width": 0.5,
            }
            drawing.update(overrides)
            items.append(drawing)
        return items

    def test_math_font_low_numeric_retention_flags_loss(self):
        raw = (
            "Kapitel 13 Grenzwertsätze lim n→∞ 5 = 5 und 53,0 m plus 34,0 m "
            "mit ∈ und ⇒ Symbolen."
        )
        extracted = "Kapitel 13 Grenzwertsatze limn 5 und 53 m plus m mit Symbolen."
        signals = formula_preflight.analyze_formula_loss(
            raw, extracted, font_names=["ABCDEF+CMMI9"], drawings=[]
        )
        self.assertTrue(signals.source_math)
        self.assertTrue(signals.math_font)
        self.assertTrue(signals.formula_loss)
        self.assertLess(signals.numeric_retention, 0.75)

    def test_math_font_clean_extraction_not_flagged(self):
        raw = "lim n→∞ 5 = 5 mit ∈ und ⇒ Symbolen auf Seite 53,0 m."
        extracted = raw
        signals = formula_preflight.analyze_formula_loss(
            raw, extracted, font_names=["ABCDEF+CMMI9"], drawings=[]
        )
        self.assertTrue(signals.source_math)
        self.assertFalse(signals.formula_loss)

    def test_lexical_coverage_alone_does_not_flag(self):
        raw = (
            "lim n→∞ 5 + 5 = 10 and a long prose explanation that is omitted "
            "from the extracted text layer on this page while every formula "
            "value remains intact and visible to the reader."
        )
        extracted = "lim n→∞ 5 + 5 = 10"
        signals = formula_preflight.analyze_formula_loss(
            raw, extracted, font_names=["ABCDEF+CMMI9"], drawings=[]
        )
        self.assertTrue(signals.source_math)
        self.assertLess(signals.lexical_coverage, 0.85)
        self.assertEqual(signals.numeric_retention, 1.0)
        self.assertFalse(signals.formula_loss)

    def test_empty_formula_item_alone_does_not_flag_without_math_source(self):
        signals = formula_preflight.analyze_formula_loss(
            "Clean history prose on page 42.",
            "Clean history prose on page 42.",
            font_names=["TimesNewRomanPSMT"],
            empty_formula_items=1,
        )
        self.assertFalse(signals.source_math)
        self.assertFalse(signals.formula_loss)
        signals = formula_preflight.analyze_formula_loss(
            "lim x→∞ 5 = 5 auf Seite 42.",
            "lim x→∞ 5 = 5 auf Seite 42.",
            font_names=["ABCDEF+CMMI9"],
            empty_formula_items=1,
        )
        self.assertTrue(signals.formula_loss)

    def test_vector_formula_outlines_flagged_when_no_math_extracted(self):
        raw = "Add the vector to the vector shown in Figure 5.25 using the steps above. " * 3
        extracted = (
            "Add the vector to the vector shown in Figure 5.25 using the steps above. "
            "The components of and along the axes represent walking due east and due "
            "north to get to the same ending point and then add them in the x and y "
            "directions to find the resultant for this worked example. " * 2
        )
        drawings = []
        for row in range(6):
            drawings.extend(self._glyph_row(120.0 + row * 18.0))
        signals = formula_preflight.analyze_formula_loss(
            raw,
            extracted,
            font_names=["IBMPlexSans-Regular"],
            drawings=drawings,
            font_height=10.0,
            empty_formula_items=1,
        )
        self.assertGreaterEqual(signals.vector_glyph_runs, 6)
        self.assertTrue(signals.formula_loss)

    def test_vector_paths_inside_figures_and_bad_geometry_are_ignored(self):
        drawings = []
        for row in range(6):
            drawings.extend(self._glyph_row(120.0 + row * 18.0))
        inside_figure = formula_preflight.vector_glyph_clusters(
            drawings, font_height=10.0, figure_bboxes=[(60.0, 100.0, 400.0, 260.0)]
        )
        self.assertEqual(inside_figure, (0, 0))
        tiny = self._glyph_row(120.0, rect=(80.0, 120.0, 82.0, 122.0))
        huge = self._glyph_row(120.0, rect=(80.0, 120.0, 100.0, 170.0))
        thick = self._glyph_row(120.0, width=6.0)
        self.assertEqual(formula_preflight.vector_glyph_clusters(tiny, font_height=10.0), (0, 0))
        self.assertEqual(formula_preflight.vector_glyph_clusters(huge, font_height=10.0), (0, 0))
        self.assertEqual(formula_preflight.vector_glyph_clusters(thick, font_height=10.0), (0, 0))
        valid = formula_preflight.vector_glyph_clusters(drawings, font_height=10.0)
        self.assertGreaterEqual(valid[0], 6)

    def test_vector_formula_outlines_with_latex_not_flagged(self):
        raw = "Worked example with vector formulas and many prose words explaining it. " * 4
        extracted = (
            "Worked example with vector formulas and many prose words explaining it. "
            r"We compute \(A_x = A\cos\theta_A\) and \(B_x = B\cos\theta_B\) and "
            r"\(A_y = A\sin\theta_A\) and \(B_y = B\sin\theta_B\) and "
            r"\(R_x = A_x + B_x\) and \(R_y = A_y + B_y\) in the solution steps. " * 2
        )
        drawings = []
        for row in range(6):
            drawings.extend(self._glyph_row(120.0 + row * 18.0))
        signals = formula_preflight.analyze_formula_loss(
            raw,
            extracted,
            font_names=["IBMPlexSans-Regular"],
            drawings=drawings,
            font_height=10.0,
        )
        self.assertTrue(signals.source_math)
        self.assertFalse(signals.formula_loss)

    def test_worksheet_borders_and_underscores_not_math_source(self):
        raw = "Fill in the blanks: She ___ (go) to school. He _ _ _ every day. " * 5
        extracted = raw
        drawings = [
            {
                "rect": (48.0, 112.6 + index * 12.0, 48.5, 113.1 + index * 12.0),
                "items": [("re", (0, 0, 1, 1), 1)],
                "type": "f",
            }
            for index in range(80)
        ]
        signals = formula_preflight.analyze_formula_loss(
            raw, extracted, font_names=["TimesNewRomanPSMT"], drawings=drawings
        )
        self.assertFalse(signals.source_math)
        self.assertFalse(signals.formula_loss)

    def test_cluster_ignores_table_lines_and_single_dots(self):
        drawings = [
            {
                "rect": (70.9, 100.0 + index * 18.0, 71.4, 111.5 + index * 18.0),
                "items": [("re", (0, 0, 1, 1), 1)],
                "type": "f",
            }
            for index in range(12)
        ]
        self.assertEqual(formula_preflight.vector_glyph_clusters(drawings), (0, 0))

    def test_non_math_punctuation_is_not_counted_as_math_symbols(self):
        raw = "§ 4 – 5 — 6 im Kapitel; alleinstehend ° und 20°."
        counts = formula_preflight._math_symbol_counts(raw)
        self.assertEqual(sum(counts.values()), 1)
        self.assertEqual(counts.get("°"), 1)

    def test_scanned_stem_ocr_branch_flags_empty_formula_items(self):
        text = "So können wir zeigen, dass die Folge konvergiert und den Grenzwert 4 besitzt."
        signals = formula_preflight.analyze_formula_loss(
            "",
            text,
            font_names=[],
            drawings=[],
            empty_formula_items=5,
            is_ocr_page=True,
            ocr_confidence=0.9646,
        )
        self.assertTrue(signals.scanned_stem_branch)
        self.assertTrue(signals.formula_loss)
        # Clean scanned prose without formula items stays unflagged.
        signals = formula_preflight.analyze_formula_loss(
            "",
            "Name the past progressive forms and complete the exercise sentences carefully.",
            font_names=[],
            drawings=[],
            empty_formula_items=0,
            is_ocr_page=True,
            ocr_confidence=0.98,
        )
        self.assertFalse(signals.scanned_stem_branch)
        self.assertFalse(signals.formula_loss)

    def test_scanned_stem_ocr_branch_uses_equation_cues_and_low_confidence(self):
        text = (
            "Die Gleichung x = 5 ist gegeben und y = x + 2 folgt daraus. "
            "Weitere Prosa beschreibt den Rechenweg ausführlich auf dieser Seite."
        )
        signals = formula_preflight.analyze_formula_loss(
            "",
            text,
            font_names=[],
            drawings=[],
            is_ocr_page=True,
            ocr_confidence_p10=0.55,
            ocr_low_conf_char_ratio=0.12,
        )
        self.assertTrue(signals.scanned_stem_branch)
        self.assertTrue(signals.formula_loss)

    def test_scanned_short_formula_items_require_confidence_signal(self):
        high = formula_preflight.analyze_formula_loss(
            "", "Clean prose page with a short extracted relation.", is_ocr_page=True,
            ocr_confidence=0.98, short_formula_items=1,
        )
        self.assertFalse(high.scanned_stem_branch)
        self.assertFalse(high.formula_loss)
        low = formula_preflight.analyze_formula_loss(
            "", "Clean prose page with a short extracted relation.", is_ocr_page=True,
            ocr_confidence=0.70, short_formula_items=1,
        )
        self.assertTrue(low.scanned_stem_branch)
        self.assertTrue(low.formula_loss)

    def test_low_confidence_prose_with_sin_log_gloss_not_flagged(self):
        text = "Some words appear. sin and tan are ordinary words here; keep a log book. word = meaning on this glossary page with enough prose to pass the length guard."
        signals = formula_preflight.analyze_formula_loss(
            "", text, is_ocr_page=True, ocr_confidence=0.9, ocr_confidence_p10=0.55,
            ocr_low_conf_char_ratio=0.2,
        )
        self.assertLess(signals.equation_cues, 2)
        self.assertFalse(signals.scanned_stem_branch)
        self.assertFalse(signals.formula_loss)

    def test_inline_vector_outlines_without_empty_formula_items_flag_loss(self):
        raw = "Worked example with vector values and many prose words explaining it. " * 4
        extracted = raw
        drawings = []
        for row in range(6):
            drawings.extend(self._glyph_row(120.0 + row * 18.0))
        signals = formula_preflight.analyze_formula_loss(
            raw, extracted, font_names=["IBMPlexSans-Regular"], drawings=drawings,
            font_height=10.0,
        )
        self.assertTrue(signals.source_math)
        self.assertEqual(signals.empty_formula_items, 0)
        self.assertTrue(signals.formula_loss)

    def test_page_signals_skip_vector_scan_when_math_font_found(self):
        class FakePage:
            rect = SimpleNamespace(width=612.0, height=792.0)

            def get_text(self, kind):
                return "lim n→∞ 5 = 5 mit ∈ und ⇒ Symbolen auf 53,0 m."

            def get_fonts(self):
                return [(1, 0, "ttf", "ABCDEF+CMMI9")]

            def get_cdrawings(self):
                raise AssertionError("vector scan should be skipped for math fonts")

            def get_image_info(self):
                return []

        signals = formula_preflight.page_formula_signals(
            FakePage(), "limn 5 und Symbolen auf m."
        )
        self.assertTrue(signals.source_math)
        self.assertTrue(signals.formula_loss)

    def test_page_signals_fall_back_cleanly_when_pdf_methods_fail(self):
        class BrokenPage:
            rect = SimpleNamespace(width=612.0, height=792.0)

            def get_text(self, kind):
                raise RuntimeError("bad text layer")

            def get_fonts(self):
                raise RuntimeError("bad fonts")

            def get_cdrawings(self):
                raise RuntimeError("bad drawings")

            def get_image_info(self):
                raise RuntimeError("bad images")

        signals = formula_preflight.page_formula_signals(BrokenPage(), "clean prose")
        self.assertFalse(signals.source_math)
        self.assertFalse(signals.formula_loss)

    def test_malformed_drawings_are_ignored(self):
        drawings = [
            {},
            {"rect": None, "items": [], "type": "f"},
            {"rect": (0, 0, 1), "items": [], "type": "f"},
            {"rect": ("a", 0, 1, 1), "items": [], "type": "f"},
            {"rect": (10, 10, 15, 17), "items": [], "type": "f"},
        ]
        self.assertEqual(formula_preflight.vector_glyph_clusters(drawings), (0, 0))

    def test_normalize_counts_empty_and_short_docling_formula_items(self):
        class Bbox:
            def to_top_left_origin(self, _h):
                return SimpleNamespace(l=10.0, t=20.0, r=100.0, b=40.0)

        def item(label, text):
            return SimpleNamespace(
                label=label,
                text=text,
                self_ref="#/x",
                prov=[SimpleNamespace(page_no=1, bbox=Bbox())],
            )

        items = [
            (item("text", "Clean page prose about limits."), 0),
            (item("formula", ""), 0),
            (item("formula", "x=1"), 0),
            (item("formula", "a very long formula"), 0),
        ]
        document = SimpleNamespace(
            pages={1: SimpleNamespace(size=SimpleNamespace(width=600.0, height=800.0))},
            iterate_items=lambda: iter(items),
        )
        pages = docling_worker.normalize(document)
        self.assertEqual(pages[0]["docling_formula_items"], 3)
        self.assertEqual(pages[0]["docling_empty_formula_items"], 1)
        self.assertEqual(pages[0]["docling_short_formula_items"], 1)


    def test_normalize_keeps_empty_formula_only_page(self):
        class Bbox:
            def to_top_left_origin(self, _h):
                return SimpleNamespace(l=10.0, t=20.0, r=100.0, b=40.0)

        item = SimpleNamespace(
            label="formula",
            text="",
            self_ref="#/x",
            prov=[SimpleNamespace(page_no=2, bbox=Bbox())],
        )
        document = SimpleNamespace(
            pages={
                1: SimpleNamespace(size=SimpleNamespace(width=600.0, height=800.0)),
                2: SimpleNamespace(size=SimpleNamespace(width=600.0, height=800.0)),
            },
            iterate_items=lambda: iter([(item, 0)]),
        )
        pages = docling_worker.normalize(document)
        self.assertEqual([page["page"] for page in pages], [2])
        self.assertEqual(pages[0]["docling_formula_items"], 1)
        self.assertEqual(pages[0]["docling_empty_formula_items"], 1)


class DoclingFallbackOcrFlagTests(unittest.TestCase):
    def test_tesseract_fallback_on_text_layer_page_counts_as_ocr(self):
        args = SimpleNamespace(ocr=True)
        self.assertTrue(
            _docling_page_ocr_used(
                args, docling_forced_ocr=False, used_tesseract_fallback=True, text_layer=True
            )
        )
        self.assertTrue(
            _docling_page_ocr_used(
                args, docling_forced_ocr=True, used_tesseract_fallback=False, text_layer=True
            )
        )
        self.assertTrue(
            _docling_page_ocr_used(
                args, docling_forced_ocr=False, used_tesseract_fallback=False, text_layer=False
            )
        )
        self.assertFalse(
            _docling_page_ocr_used(
                args, docling_forced_ocr=False, used_tesseract_fallback=False, text_layer=True
            )
        )


class OcrConfidenceStatsTests(unittest.TestCase):
    def test_docling_ocr_confidence_stats_are_character_weighted(self):
        cells = [
            SimpleNamespace(from_ocr=True, text="abcd", confidence=0.9),
            SimpleNamespace(from_ocr=True, text="ef", confidence=0.5),
            SimpleNamespace(from_ocr=False, text="ignored digital text", confidence=0.1),
        ]
        result = SimpleNamespace(
            pages=[
                SimpleNamespace(
                    page_no=1,
                    parsed_page=SimpleNamespace(textline_cells=cells),
                ),
                SimpleNamespace(
                    page_no=2,
                    parsed_page=SimpleNamespace(
                        textline_cells=[
                            SimpleNamespace(from_ocr=False, text="digital", confidence=1.0)
                        ]
                    ),
                ),
            ]
        )
        stats = docling_worker._ocr_confidence_stats(result)
        self.assertIn(1, stats)
        self.assertNotIn(2, stats)
        self.assertAlmostEqual(stats[1]["ocr_confidence_mean"], 0.7667, places=3)
        self.assertAlmostEqual(stats[1]["ocr_confidence_p10"], 0.5, places=3)
        self.assertAlmostEqual(stats[1]["ocr_low_conf_char_ratio"], 0.3333, places=3)

    def test_attach_ocr_confidence_adds_fields_to_matching_pages(self):
        result = SimpleNamespace(
            pages=[
                SimpleNamespace(
                    page_no=1,
                    parsed_page=SimpleNamespace(
                        textline_cells=[
                            SimpleNamespace(from_ocr=True, text="hello", confidence=0.85)
                        ]
                    ),
                )
            ]
        )
        pages = [{"page": 1}, {"page": 2}]
        docling_worker._attach_ocr_confidence(pages, result)
        self.assertAlmostEqual(pages[0]["ocr_confidence_mean"], 0.85)
        self.assertNotIn("ocr_confidence_mean", pages[1])


if __name__ == "__main__":
    unittest.main()
