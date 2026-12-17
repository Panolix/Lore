import os
import sys
import tempfile
import unittest
from contextlib import redirect_stderr
from io import StringIO
from pathlib import Path
from types import SimpleNamespace
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))

from lore_extract import docling_backend, docling_worker
from lore_extract.main import (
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
    def test_rapidocr_languages_use_a_multilingual_model_for_mixed_latin_text(self):
        self.assertEqual(docling_worker.rapidocr_languages("deu+eng", "onnxruntime"), ["latin"])
        self.assertEqual(docling_worker.rapidocr_languages("eng", "onnxruntime"), ["en"])
        self.assertEqual(docling_worker.rapidocr_languages("deu+eng", "torch"), ["de"])
        self.assertEqual(docling_worker.rapidocr_languages("eng", "torch"), ["en"])
        self.assertEqual(docling_worker.rapidocr_languages("", "onnxruntime"), ["ch"])
        self.assertEqual(docling_worker.rapidocr_languages("osd", "onnxruntime"), ["ch"])
        self.assertEqual(docling_worker.rapidocr_languages("latin", "onnxruntime"), ["latin"])

    def test_rapidocr_language_mapping_keeps_cyrillic_as_a_script_model(self):
        self.assertEqual(docling_worker.rapidocr_languages("rus+eng", "onnxruntime"), ["cyrillic"])
        self.assertEqual(docling_worker.rapidocr_languages("rus+eng", "torch"), ["cyrillic"])

    def test_ocr_engine_choices_include_torch_but_not_unknown_aliases(self):
        from lore_extract.main import build_parser
        for engine in ["auto", "rapidocr", "rapidocr-torch", "tesseract"]:
            args = build_parser().parse_args(["extract", "--source", "book.pdf", "--out", "out", "--ocr-engine", engine])
            self.assertEqual(args.ocr_engine, engine)
        with self.assertRaises(SystemExit):
            with redirect_stderr(StringIO()):
                build_parser().parse_args(["extract", "--source", "book.pdf", "--out", "out", "--ocr-engine", "onnxruntime"])

    def test_ocr_runtime_reports_explicit_choices_without_loading_models(self):
        self.assertEqual(docling_worker.ocr_runtime(SimpleNamespace(ocr_engine="auto", device="auto")), "docling-auto")
        self.assertEqual(docling_worker.ocr_runtime(SimpleNamespace(ocr_engine="tesseract", device="cpu")), "tesseract")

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
        with mock.patch.object(
            docling_worker, "build_converter", return_value=converter
        ), mock.patch.object(docling_worker, "normalize", return_value=normalized):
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
        with mock.patch.object(
            docling_worker, "build_converter", return_value=converter
        ), mock.patch.object(docling_worker, "normalize", return_value=normalized):
            result = docling_worker.convert(args)
        converter.convert.assert_called_once_with(Path("source.pdf"))
        self.assertEqual(result["pages"][0]["page"], 1)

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
        self.assertFalse(
            needs_tesseract_fallback(
                [{"text": "x" * 200, "table": True}], native_chars=1000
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
            needs_tesseract_fallback([{"text": "Übungen mit Brüchen und Lösungen: 1/2 + 1/4 = 3/4. " * 3}])
        )

    def test_malformed_lore_progress_line_does_not_abort_collect(self):
        fake_process = mock.Mock()
        fake_process.stderr = iter(["lore-progress\n", "lore-progress bad int\n", "normal log\n"])
        fake_process.poll.return_value = 0
        fake_process.wait.return_value = 0
        with tempfile.TemporaryDirectory() as folder:
            out_json = Path(folder) / "blocks.json"
            out_json.write_text('{"tool":"docling","pages":[]}', encoding="utf-8")
            with mock.patch("subprocess.Popen", return_value=fake_process), mock.patch(
                "tempfile.TemporaryDirectory"
            ) as tmp_dir:
                tmp_dir.return_value.__enter__.return_value = folder
                args = SimpleNamespace(device="auto", table_mode="accurate", ocr_engine="auto", ocr_language="eng")
                payload = docling_backend.collect(args, Path("book.pdf"), None, None, on_progress=lambda d, t: None)
            self.assertEqual(payload["pages"], [])

    def test_collect_terminates_worker_if_callback_raises(self):
        fake_process = mock.Mock()
        fake_process.stderr = iter(["lore-progress 1 2\n"])
        fake_process.poll.return_value = None
        fake_process.wait.return_value = 0
        with tempfile.TemporaryDirectory() as folder:
            with mock.patch("subprocess.Popen", return_value=fake_process), mock.patch(
                "tempfile.TemporaryDirectory"
            ) as tmp_dir:
                tmp_dir.return_value.__enter__.return_value = folder
                args = SimpleNamespace(device="auto", table_mode="accurate", ocr_engine="auto", ocr_language="eng")

                def boom(_done, _total):
                    raise RuntimeError("abort callback")

                with self.assertRaisesRegex(RuntimeError, "abort callback"):
                    docling_backend.collect(args, Path("book.pdf"), None, None, on_progress=boom)
        fake_process.terminate.assert_called_once()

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
            environment = {key: value for key, value in os.environ.items() if key != "LORE_DOCLING_PYTHON"}
            with mock.patch.dict(os.environ, environment, clear=True), mock.patch.object(
                docling_backend, "default_python_candidates", return_value=[python]
            ):
                self.assertEqual(docling_backend.external_python(), str(python))
                self.assertEqual(docling_backend.interpreter(), str(python))

    def test_external_interpreter_wins_over_the_sidecar_python(self):
        with mock.patch.dict(
            os.environ, {"LORE_DOCLING_PYTHON": sys.executable}
        ):
            self.assertEqual(docling_backend.external_python(), sys.executable)
            self.assertEqual(docling_backend.interpreter(), sys.executable)

    def test_invalid_configured_docling_python_disables_available_and_fails_collect(self):
        with mock.patch.dict(
            os.environ, {"LORE_DOCLING_PYTHON": "C:/does/not/exist/python.exe"}
        ), mock.patch("importlib.util.find_spec", return_value=object()):
            self.assertFalse(docling_backend.available())
            with self.assertRaisesRegex(RuntimeError, "LORE_DOCLING_PYTHON"):
                docling_backend.collect(SimpleNamespace(), Path("book.pdf"), 1, 1)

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
        self.assertGreaterEqual(int(env["DOCLINGCORE_MAX_IMAGE_DECODED_SIZE"]), 256 * 1024 * 1024)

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
                return SimpleNamespace(l=self.l, t=height - self.t, r=self.r, b=height - self.b)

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

    def test_docling_heading_validation_preserves_sections_and_skips_toc_and_quotes(self):
        from lore_extract.main import (
            _is_ocr_noise_block,
            _is_toc_like_page,
            _is_valid_docling_heading,
        )

        self.assertTrue(_is_toc_like_page([{"text": "Inhaltsverzeichnis\n1. Die Mauer 6"}]))
        self.assertTrue(_is_toc_like_page([{"text": "Contents\n1. Introduction 3"}]))
        self.assertFalse(_is_valid_docling_heading("1. Die Mauer", is_toc=True))
        self.assertTrue(_is_valid_docling_heading("Pläne der Alliierten", is_toc=False))
        self.assertTrue(_is_valid_docling_heading("Beispiel: Die Kubakrise 1962", is_toc=False))
        self.assertFalse(_is_valid_docling_heading("-dn", is_toc=False))
        self.assertFalse(_is_valid_docling_heading("E \\ A", is_toc=False))
        self.assertFalse(_is_valid_docling_heading("„Einverstanden, Herr Präsident.\"", is_toc=False))
        self.assertTrue(_is_ocr_noise_block("N) \\ Ä\\ N | E 5"))
        self.assertTrue(_is_ocr_noise_block("er nannnnnnnE TILL BEnnERnneT pAnnnRARDeIT"))
        self.assertTrue(_is_ocr_noise_block("nAnERnERBerF HIAdE;"))
        self.assertFalse(_is_ocr_noise_block("Use LaTeX and BibTeX for citations."))
        self.assertFalse(_is_ocr_noise_block("Calculate $x + y = 2$ for $\\frac{1}{2}$."))
        self.assertEqual(docling_worker._dehyphenate("Abschluss des Pots-\ndamer Abkommens."), "Abschluss des Potsdamer Abkommens.")
        self.assertEqual(docling_worker._dehyphenate("Landespolitik in Baden-\nWürttemberg."), "Landespolitik in Baden-Württemberg.")


if __name__ == "__main__":
    unittest.main()
