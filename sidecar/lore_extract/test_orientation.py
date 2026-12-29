import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))

from types import SimpleNamespace

from lore_extract import main, orientation


class OrientationTests(unittest.TestCase):
    def test_parse_osd_result_reads_rotate_and_confidence(self):
        self.assertEqual(
            orientation.parse_osd_result(
                "Orientation in degrees: 90\n"
                "Rotate: 90\n"
                "Orientation confidence: 5.78\n"
                "Script: Latin\n"
            ),
            (90, 5.78),
        )
        self.assertEqual(orientation.parse_osd_result(""), (0, 0.0))
        self.assertEqual(
            orientation.parse_osd_result("Rotate: 45\nOrientation confidence: 9.0\n"),
            (0, 0.0),
        )

    def test_rotation_specs_round_trip_and_ignore_invalid_entries(self):
        rotations = {6: 90, 10: 270}
        encoded = orientation.format_rotations(rotations)
        self.assertEqual(encoded, "6:90,10:270")
        self.assertEqual(orientation.parse_rotations(encoded), rotations)
        self.assertEqual(
            orientation.parse_rotations("6:90, bad, 0:90, 7:0, 8:180"),
            {6: 90, 8: 180},
        )

    def test_rotate_doc_pages_adds_clockwise_rotation(self):
        class Page:
            def __init__(self, rotation=0):
                self.rotation = rotation
                self.calls = []

            def set_rotation(self, value):
                self.calls.append(value)
                self.rotation = value

        pages = [Page(0), Page(180), Page(90)]
        doc = type("Doc", (), {"page_count": 3, "__getitem__": lambda self, i: pages[i]})()
        orientation.rotate_doc_pages(doc, {1: 90, 2: 180, 3: 270, 9: 90})
        self.assertEqual([page.rotation for page in pages], [90, 0, 0])
        self.assertEqual(pages[0].calls, [90])

    def test_detect_skips_text_pages_and_low_confidence_rotations(self):
        class Page:
            def __init__(self, text, images=True):
                self.text = text
                self.images = [("img",)] if images else []

            def get_text(self, mode):
                return self.text

            def get_images(self, full=True):
                return self.images

            def get_pixmap(self, dpi, colorspace=None):
                return type("Pix", (), {"save": lambda self, path: None})()

        doc = type("Doc", (), {"page_count": 3, "__getitem__": lambda self, i: pages[i]})()
        pages = [Page("clean born digital text " * 4), Page(""), Page("short")]
        with tempfile.TemporaryDirectory() as folder:
            tessdata = Path(folder)
            (tessdata / "osd.traineddata").write_bytes(b"")
            outputs = iter(
                [
                    "Rotate: 90\nOrientation confidence: 5.0\n",
                    "Rotate: 180\nOrientation confidence: 0.5\n",
                ]
            )
            with mock.patch.object(
                orientation.subprocess,
                "run",
                side_effect=lambda *a, **k: type(
                    "Done",
                    (),
                    {"returncode": 0, "stdout": next(outputs), "stderr": ""},
                )(),
            ) as run:
                rotations = orientation.detect_page_rotations(
                    doc, 1, 3, "tesseract", tessdata
                )
            self.assertEqual(rotations, {2: 90})
            self.assertEqual(run.call_count, 2)

    def test_write_rotated_pdf_applies_rotation_when_pymupdf_is_available(self):
        try:
            import pymupdf  # type: ignore
        except ImportError:
            try:
                import fitz as pymupdf  # type: ignore
            except ImportError:
                self.skipTest("PyMuPDF not installed")
        with tempfile.TemporaryDirectory() as folder:
            source = Path(folder) / "source.pdf"
            target = Path(folder) / "rotated.pdf"
            with pymupdf.open() as doc:
                doc.new_page(width=200, height=400)
                doc.save(str(source))
            self.assertTrue(
                orientation.write_rotated_pdf(source, {1: 90}, target)
            )
            with pymupdf.open(str(target)) as doc:
                self.assertEqual(doc[0].rotation, 90)
                self.assertEqual(tuple(round(v) for v in doc[0].rect), (0, 0, 400, 200))
            self.assertFalse(orientation.write_rotated_pdf(source, {}, target))

    def test_apply_preflight_sets_rotation_spec_and_rotates_doc(self):
        class Page:
            rotation = 0

            def __init__(self):
                self.set = []

            def set_rotation(self, value):
                self.set.append(value)
                self.rotation = value

        pages = [Page(), Page(), Page()]
        doc = type(
            "Doc",
            (),
            {"page_count": 3, "__getitem__": lambda self, i: pages[i]},
        )()
        args = SimpleNamespace(ocr=True)
        with (
            mock.patch.object(
                main.orientation,
                "detect_page_rotations",
                return_value={2: 90},
            ),
            mock.patch.object(
                main.orientation, "write_rotated_pdf", return_value=True
            ),
            mock.patch.object(main, "emit") as emit,
            mock.patch.object(main, "log"),
        ):
            count = main._apply_orientation_preflight(
                args, doc, 1, 3, "tesseract", Path("."), Path("source.pdf")
            )
        self.assertEqual(count, 1)
        self.assertEqual(args.orientation_rotations, "2:90")
        self.assertTrue(Path(args.orientation_pdf).exists())
        Path(args.orientation_pdf).unlink()
        self.assertEqual(pages[1].rotation, 90)
        self.assertEqual(pages[0].rotation, 0)
        self.assertEqual(emit.call_count, 1)

    def test_apply_preflight_without_pdf_is_a_noop(self):
        args = SimpleNamespace(ocr=True)
        with mock.patch.object(main.orientation, "detect_page_rotations") as detect:
            count = main._apply_orientation_preflight(
                args, None, 1, 3, "tesseract", Path("."), None
            )
        self.assertEqual(count, 0)
        detect.assert_not_called()

    def test_failed_osd_is_logged_once(self):
        class Page:
            def get_text(self, mode):
                return ""

            def get_images(self, full=True):
                return [("img",)]

            def get_pixmap(self, dpi, colorspace=None):
                return type("Pix", (), {"save": lambda self, path: None})()

        pages = [Page()]
        doc = type("Doc", (), {"page_count": 1, "__getitem__": lambda self, i: pages[i]})()
        messages = []
        with tempfile.TemporaryDirectory() as folder:
            tessdata = Path(folder)
            (tessdata / "osd.traineddata").write_bytes(b"")
            with mock.patch.object(
                orientation.subprocess,
                "run",
                return_value=type(
                    "Done", (), {"returncode": 1, "stdout": "", "stderr": "bad osd"}
                )(),
            ):
                rotations = orientation.detect_page_rotations(
                    doc, 1, 1, "tesseract", tessdata, log=messages.append
                )
        self.assertEqual(rotations, {})
        self.assertEqual(len(messages), 1)
        self.assertIn("pages 1", messages[0])

    def test_reorder_two_column_blocks_orders_left_then_right(self):
        blocks = [
            {"text": "right1", "bbox": [430, 60, 590, 80]},
            {"text": "left1", "bbox": [250, 50, 410, 70]},
            {"text": "right2", "bbox": [430, 100, 590, 120]},
            {"text": "left2", "bbox": [250, 100, 410, 120]},
        ]
        ordered = orientation.reorder_two_column_blocks(blocks, 842)
        self.assertEqual([block["text"] for block in ordered], ["left1", "left2", "right1", "right2"])

    def test_reorder_leaves_ambiguous_or_spanning_layouts_unchanged(self):
        spanning = [
            {"text": "title", "bbox": [100, 20, 700, 50]},
            {"text": "right1", "bbox": [430, 60, 590, 80]},
            {"text": "left1", "bbox": [250, 50, 410, 70]},
            {"text": "left2", "bbox": [250, 100, 410, 120]},
        ]
        self.assertEqual(
            orientation.reorder_two_column_blocks(spanning, 842), spanning
        )
        single_column = [
            {"text": "a", "bbox": [200, 50, 500, 70]},
            {"text": "b", "bbox": [210, 80, 510, 100]},
            {"text": "c", "bbox": [220, 110, 520, 130]},
            {"text": "d", "bbox": [230, 140, 530, 160]},
        ]
        self.assertEqual(
            orientation.reorder_two_column_blocks(single_column, 842), single_column
        )


    def test_deskew_is_opt_in_by_environment(self):
        with mock.patch.dict("os.environ", {}, clear=False):
            import os

            os.environ.pop("LORE_ENABLE_DESKEW", None)
            self.assertFalse(orientation.deskew_enabled())
            os.environ["LORE_ENABLE_DESKEW"] = "1"
            self.assertTrue(orientation.deskew_enabled())
            os.environ["LORE_ENABLE_DESKEW"] = "false"
            self.assertFalse(orientation.deskew_enabled())

    def test_estimate_skew_angle_measures_tilted_text(self):
        try:
            import numpy as np
            from PIL import Image, ImageDraw
        except ImportError:
            self.skipTest("numpy/Pillow not installed")
        image = Image.new("L", (900, 1200), 255)
        draw = ImageDraw.Draw(image)
        for row in range(18):
            y = 120 + row * 55
            for col in range(12):
                x = 80 + col * 60
                draw.rectangle([x, y, x + 34, y + 22], fill=20)
        tilted = image.rotate(3.0, resample=Image.Resampling.BICUBIC, fillcolor=255)
        angle = orientation.estimate_skew_angle(np.asarray(tilted))
        self.assertAlmostEqual(angle, -3.0, delta=0.75)
        upright = orientation.estimate_skew_angle(np.asarray(image))
        self.assertEqual(upright, 0.0)

    def test_detect_page_skews_skips_born_digital_and_rotated_pages(self):
        try:
            import numpy  # noqa: F401
        except ImportError:
            self.skipTest("numpy not installed")

        class Pix:
            width = 8
            height = 8
            samples = bytes([255] * 64)

        class Page:
            def __init__(self, text):
                self.text = text

            def get_text(self, mode):
                return self.text

            def get_images(self, full=True):
                return [("img",)]

            def get_pixmap(self, dpi, colorspace=None, alpha=None):
                return Pix()

        pages = [Page("clean born digital text " * 4), Page(""), Page("")]
        doc = type("Doc", (), {"page_count": 3, "__getitem__": lambda self, i: pages[i]})()
        with mock.patch.dict("os.environ", {"LORE_ENABLE_DESKEW": "1"}):
            with mock.patch.object(
                orientation, "estimate_skew_angle", return_value=-2.5
            ) as estimate:
                skews = orientation.detect_page_skews(
                    doc, 1, 3, skip_pages={2}
                )
        self.assertEqual(skews, {3: -2.5})
        self.assertEqual(estimate.call_count, 1)


if __name__ == "__main__":
    unittest.main()
