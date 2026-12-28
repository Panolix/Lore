"""Native-format contracts with fakes; normal CI needs no Docling/GPU/PDFs."""
import contextlib
import io
import json
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest import mock

from lore_extract import docling_backend, docling_worker
from lore_extract.main import build_parser, cmd_extract


class MaterialTests(unittest.TestCase):
    def test_word_without_page_provenance_retains_text_and_section_refs(self):
        items = [SimpleNamespace(label="title",text="Passive voice",self_ref="#/texts/0",prov=[]),
            SimpleNamespace(label="text",text="Rewrite the sentences in the passive.",self_ref="#/texts/1",prov=[]),
            SimpleNamespace(label="section_header",text="Solutions",self_ref="#/texts/2",prov=[]),
            SimpleNamespace(label="text",text="The letter is written by Anna.",self_ref="#/texts/3",prov=[])]
        document = SimpleNamespace(pages={},iterate_items=lambda:((item,0) for item in items))
        pages = docling_worker.normalize_material(document,"docx")
        self.assertEqual([page["page"] for page in pages],[1,2])
        self.assertEqual(pages[0]["blocks"][1]["text"],items[1].text)
        self.assertIn("#/texts/3",pages[1]["source_refs"])
        self.assertEqual(pages[0]["blocks"][0]["level"],1)

    def test_pptx_speaker_notes_are_extracted_and_appended(self):
        import zipfile

        ns_p = "http://schemas.openxmlformats.org/presentationml/2006/main"
        ns_a = "http://schemas.openxmlformats.org/drawingml/2006/main"
        ns_r = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
        ns_rel = "http://schemas.openxmlformats.org/package/2006/relationships"
        with tempfile.TemporaryDirectory() as folder:
            source = Path(folder) / "notes.pptx"
            with zipfile.ZipFile(source, "w") as zf:
                zf.writestr(
                    "ppt/presentation.xml",
                    f'<p:presentation xmlns:p="{ns_p}" xmlns:r="{ns_r}">'
                    '<p:sldIdLst><p:sldId id="256" r:id="rId1"/></p:sldIdLst>'
                    "</p:presentation>",
                )
                zf.writestr(
                    "ppt/_rels/presentation.xml.rels",
                    f'<Relationships xmlns="{ns_rel}">'
                    f'<Relationship Id="rId1" Type="{ns_r}/slide" Target="slides/slide1.xml"/>'
                    "</Relationships>",
                )
                zf.writestr("ppt/slides/slide1.xml", f'<p:sld xmlns:p="{ns_p}"/>')
                zf.writestr(
                    "ppt/slides/_rels/slide1.xml.rels",
                    f'<Relationships xmlns="{ns_rel}">'
                    f'<Relationship Id="rId2" Type="{ns_r}/notesSlide" Target="../notesSlides/notesSlide1.xml"/>'
                    "</Relationships>",
                )
                zf.writestr(
                    "ppt/notesSlides/notesSlide1.xml",
                    f'<p:notes xmlns:p="{ns_p}" xmlns:a="{ns_a}"><p:cSld><p:spTree>'
                    '<p:sp><p:nvSpPr><p:nvPr><p:ph type="body"/></p:nvPr></p:nvSpPr>'
                    "<p:txBody><a:p><a:r><a:t>Teacher note</a:t></a:r></a:p>"
                    "<a:p><a:r><a:t>Second line</a:t></a:r></a:p></p:txBody></p:sp>"
                    '<p:sp><p:nvSpPr><p:nvPr><p:ph type="sldNum"/></p:nvPr></p:nvSpPr>'
                    "<p:txBody><a:p><a:r><a:t>1</a:t></a:r></a:p></p:txBody></p:sp>"
                    "</p:spTree></p:cSld></p:notes>",
                )
            notes = docling_worker.extract_pptx_speaker_notes(source)
            self.assertEqual(notes, {1: "Teacher note\nSecond line"})
            pages = [{"page": 1, "blocks": [{"text": "Slide body"}]}]
            docling_worker.append_pptx_speaker_notes(pages, notes)
            self.assertEqual(pages[0]["blocks"][-1]["text"], "Teacher note\nSecond line")
            self.assertEqual(
                pages[0]["blocks"][-1]["source_ref"], "speaker-notes:slide-1"
            )

    def test_docx_textboxes_smartart_and_chart_data_are_recovered(self):
        import zipfile

        w = "http://schemas.openxmlformats.org/wordprocessingml/2006/main"
        a = "http://schemas.openxmlformats.org/drawingml/2006/main"
        c = "http://schemas.openxmlformats.org/drawingml/2006/chart"
        with tempfile.TemporaryDirectory() as folder:
            source = Path(folder) / "worksheet.docx"
            with zipfile.ZipFile(source, "w") as zf:
                zf.writestr(
                    "word/document.xml",
                    f'<w:document xmlns:w="{w}"><w:body>'
                    "<w:p><w:r><w:t>Read the timeline.</w:t></w:r></w:p>"
                    "<w:p><w:r><w:t>Fill in: </w:t></w:r><w:r><w:pict><w:txbxContent>"
                    "<w:p><w:r><w:t>Berlin Wall 1989</w:t></w:r></w:p>"
                    "</w:txbxContent></w:pict></w:r></w:p>"
                    "</w:body></w:document>",
                )
                zf.writestr(
                    "word/diagrams/data1.xml",
                    f'<dgm:dataModel xmlns:dgm="http://schemas.openxmlformats.org/drawingml/2006/diagram" xmlns:a="{a}">'
                    "<a:p><a:r><a:t>Timeline step 1</a:t></a:r></a:p>"
                    "<a:p><a:r><a:t>Timeline step 2</a:t></a:r></a:p>"
                    "</dgm:dataModel>",
                )
                zf.writestr(
                    "word/charts/chart1.xml",
                    f'<c:chartSpace xmlns:c="{c}" xmlns:a="{a}"><c:chart>'
                    "<c:title><c:tx><a:rich><a:p><a:r><a:t>Survey scores</a:t></a:r></a:p></a:rich></c:tx></c:title>"
                    "<c:ser><c:tx><c:v>Class A</c:v></c:tx>"
                    "<c:cat><c:strRef><c:strCache>"
                    '<c:pt idx="0"><c:v>Before</c:v></c:pt><c:pt idx="1"><c:v>After</c:v></c:pt>'
                    "</c:strCache></c:strRef></c:cat>"
                    "<c:val><c:numRef><c:numCache>"
                    '<c:pt idx="0"><c:v>3</c:v></c:pt><c:pt idx="1"><c:v>5</c:v></c:pt>'
                    "</c:numCache></c:numRef></c:val></c:ser>"
                    "</c:chart></c:chartSpace>",
                )
            items = docling_worker.extract_docx_supplemental_blocks(source)
            by_ref = {item["source_ref"]: item["text"] for item in items}
            self.assertEqual(by_ref["docx-textbox:1"], "Berlin Wall 1989")
            self.assertEqual(
                by_ref["docx-smartart:data1.xml"],
                "Timeline step 1\nTimeline step 2",
            )
            self.assertIn("Survey scores", by_ref["docx-chart:chart1.xml"])
            self.assertIn("Class A: Before=3; After=5", by_ref["docx-chart:chart1.xml"])
            pages = [
                {"page": 1, "blocks": [{"text": "Cover"}]},
                {"page": 2, "blocks": [{"text": "Read the timeline."}]},
            ]
            docling_worker.append_docx_supplemental_blocks(pages, items)
            self.assertTrue(
                any(b["text"] == "Berlin Wall 1989" for b in pages[1]["blocks"])
            )
            self.assertTrue(
                any(b["text"].startswith("Chart: Survey scores") for b in pages[0]["blocks"])
            )

    def test_presentation_keeps_empty_slides_and_real_slide_numbers(self):
        document = SimpleNamespace(pages={2:SimpleNamespace(size=SimpleNamespace(width=960,height=540)),3:SimpleNamespace(size=SimpleNamespace(width=960,height=540))},iterate_items=lambda:iter([]))
        pages = docling_worker.normalize_material(document,"pptx")
        self.assertEqual([page["page"] for page in pages],[2,3])

    def test_parser_keeps_legacy_pdf_flag_and_new_source_flag(self):
        for flag in ["--pdf","--source"]:
            args = build_parser().parse_args(["extract",flag,"book.pdf","--out","out"])
            self.assertEqual(args.source,"book.pdf")

    def test_missing_docling_fails_without_using_pymupdf_or_creating_output(self):
        with tempfile.TemporaryDirectory() as folder:
            source = Path(folder)/"worksheet.docx"
            source.write_bytes(b"placeholder: must not be parsed")
            out = Path(folder)/"out"
            args = build_parser().parse_args(["extract","--source",str(source),"--out",str(out)])
            with mock.patch.object(docling_backend,"available",return_value=False), mock.patch("lore_extract.main.load_pymupdf") as pdf,contextlib.redirect_stdout(io.StringIO()):
                self.assertEqual(cmd_extract(args),3)
                pdf.assert_not_called()
            self.assertFalse(out.exists())

    def test_common_writer_preserves_native_locations_and_does_not_use_pdf_tools(self):
        for suffix,kind in [("docx","section"),("pptx","slide"),("png","image")]:
            with self.subTest(suffix=suffix),tempfile.TemporaryDirectory() as folder:
                source = Path(folder)/f"source.{suffix}"
                source.write_bytes(b"synthetic source")
                out = Path(folder)/"out"
                args = build_parser().parse_args(["extract","--source",str(source),"--out",str(out),"--no-figures"])
                payload = {"tool":"fake Docling","source_format":suffix if suffix!="png" else "image","location_kind":kind,"figures":[],"rendered":0,
                    "ocr_engine":"rapidocr-torch","ocr_device":"cuda","ocr_runtime":"torch-cuda",
                    "pages":[{"page":1,"width":0.0,"height":0.0,"source_refs":["#/texts/0"],"blocks":[{"text":"Rewrite these original sentences in the passive voice.","bbox":[0,0,0,0],"table":False,"heading":False,"level":0,"source_ref":"#/texts/0"}]}]}
                with mock.patch.object(docling_backend,"available",return_value=True),mock.patch.object(docling_backend,"version",return_value="test"),mock.patch.object(docling_backend,"collect",return_value=payload),mock.patch("lore_extract.main.load_pymupdf") as pdf,contextlib.redirect_stdout(io.StringIO()):
                    self.assertEqual(cmd_extract(args),0)
                    pdf.assert_not_called()
                meta = json.loads((out/"meta.json").read_text(encoding="utf-8"))
                self.assertEqual(meta["location_kind"],kind)
                self.assertEqual(meta["ocr_engine"],"rapidocr-torch")
                self.assertEqual(meta["ocr_device"],"cuda")
                self.assertEqual(meta["ocr_runtime"],"torch-cuda")
                self.assertIsNone(meta["page_labels"][0]["printed_page"])
                record = json.loads((out/"blocks.jsonl").read_text(encoding="utf-8").strip())
                self.assertEqual(record["source_ref"],"#/texts/0")
                self.assertEqual(record["source_location"]["kind"],kind)
                self.assertEqual(json.loads((out/"figures.json").read_text()),[])

    def test_rejects_word_page_ranges_before_loading_models(self):
        args = SimpleNamespace(pdf=Path("word.docx"),first_page=1,last_page=2)
        with mock.patch.object(docling_worker,"build_converter") as converter:
            with self.assertRaisesRegex(ValueError,"stable physical pages"):
                docling_worker.convert_material(args)
            converter.assert_not_called()

    def test_split_native_table_keeps_complete_cells_once_and_all_source_refs(self):
        with tempfile.TemporaryDirectory() as folder:
            source = Path(folder)/"source.docx"
            source.write_bytes(b"synthetic source")
            out = Path(folder)/"out"
            args = build_parser().parse_args(["extract","--source",str(source),"--out",str(out),"--no-figures"])
            markdown = "| Building | Date |\n| --- | --- |\n" + "\n".join(f"| School {index} | {'original text '*8} |" for index in range(80))
            cells = {"num_rows":81,"num_cols":2,"table_cells":[{"text":"School 0","row_span":1,"col_span":1}]}
            payload = {"tool":"fake Docling","source_format":"docx","location_kind":"section","figures":[],"rendered":0,
                "pages":[{"page":1,"width":0,"height":0,"source_refs":["#/tables/0"],"blocks":[
                    {"text":markdown,"bbox":[0,0,0,0],"table":True,"heading":False,"level":0,"source_ref":"#/tables/0","table_data":cells}]}]}
            with mock.patch.object(docling_backend,"available",return_value=True),mock.patch.object(docling_backend,"version",return_value="test"),mock.patch.object(docling_backend,"collect",return_value=payload),contextlib.redirect_stdout(io.StringIO()):
                self.assertEqual(cmd_extract(args),0)
            blocks = [json.loads(line) for line in (out/"blocks.jsonl").read_text(encoding="utf-8").splitlines()]
            self.assertGreater(len(blocks),1)
            self.assertTrue(all(block["source_ref"] == "#/tables/0" for block in blocks))
            self.assertEqual([block["table_data"] for block in blocks if block["table_data"] is not None],[cells])
            self.assertEqual([block["table_markdown"] for block in blocks if block["table_markdown"] is not None],[markdown])

    def test_figure_export_retains_native_caption_and_provenance_links(self):
        with tempfile.TemporaryDirectory() as folder:
            image = mock.Mock(width=12,height=8)
            provenance = mock.Mock()
            provenance.model_dump.return_value = {"page_no":2,"charspan":[0,0]}
            picture = SimpleNamespace(label="picture",self_ref="#/pictures/0",prov=[provenance],
                captions=[SimpleNamespace(cref="#/texts/5")],get_image=lambda document:image,
                caption_text=lambda document:"Original map caption")
            document = SimpleNamespace(pictures=[picture])
            args = SimpleNamespace(material_out=Path(folder),include_figures=True,max_figures=10,render_pages=False)
            figures,_rendered = docling_worker.save_material_media(document,[{"page":2,"source_refs":["#/pictures/0"]}],args)
            self.assertEqual(figures[0]["page"],2)
            self.assertEqual(figures[0]["source_ref"],"#/pictures/0")
            self.assertEqual(figures[0]["caption_refs"],["#/texts/5"])
            self.assertEqual(figures[0]["source_provenance"],[{"page_no":2,"charspan":[0,0]}])
            self.assertFalse(figures[0]["ai_generated"])


if __name__=="__main__": unittest.main()
