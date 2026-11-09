"""Generate private-test-independent DOCX/PPTX/PNG teaching samples.

Run with the installed Docling interpreter (python-docx, python-pptx, Pillow).
Requires a new/empty output folder; never overwrites existing teaching material.
"""
import argparse
import json
from pathlib import Path


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("out",type=Path)
    args = parser.parse_args()
    if args.out.exists() and any(args.out.iterdir()):
        parser.error("sample output folder must be new or empty")
    args.out.mkdir(parents=True,exist_ok=True)
    from PIL import Image, ImageDraw, ImageFont
    from docx import Document
    from docx.shared import Inches
    from pptx import Presentation
    from pptx.util import Inches as SlideInches

    image = Image.new("RGB",(1400,800),"white")
    draw = ImageDraw.Draw(image)
    try:
        font = ImageFont.truetype("arial.ttf",34)
    except OSError:
        font = ImageFont.load_default()
    for index,line in enumerate([
        "Exercise 3: Passive voice", "Rewrite: Anna writes the letter.",
        "Rewrite: The pupils clean the classroom.", "The letter is written by Anna.",
        "Use the illustration to explain how water is transported.",
    ]): draw.text((60,50+index*65),line,fill="black",font=font)
    draw.rectangle((120,480,480,700),outline="green",width=5)
    draw.rectangle((900,480,1250,700),outline="blue",width=5)
    draw.line((500,590,880,590),fill="black",width=6)
    draw.polygon([(880,590),(850,570),(850,610)],fill="black")
    image_path = args.out/"passive-image.png"
    image.save(image_path)

    document = Document()
    document.add_heading("Passive voice",level=1)
    document.add_heading("Exercise 1: Passive voice",level=2)
    document.add_paragraph("Rewrite the sentences in the passive. Keep the meaning and tense of each original sentence.")
    document.add_paragraph("1. Anna writes the letter.\n2. The pupils clean the classroom.")
    table = document.add_table(rows=3,cols=2)
    for row, values in zip(table.rows,[("Active","Passive"),("Anna writes the letter.","The letter is written by Anna."),("Pupils clean the classroom.","The classroom is cleaned by pupils.")]):
        for cell,text in zip(row.cells,values): cell.text = text
    document.add_picture(str(image_path),width=Inches(5))
    document.add_heading("Solutions",level=1)
    document.add_paragraph("The letter is written by Anna. The classroom is cleaned by the pupils.")
    document.save(args.out/"passive-worksheet.docx")

    presentation = Presentation()
    slide = presentation.slides.add_slide(presentation.slide_layouts[1])
    slide.shapes.title.text = "Passive voice"
    slide.placeholders[1].text = "Exercise 2: Rewrite the original sentences in the passive.\n1. Anna writes the letter.\n2. Pupils clean the classroom."
    slide = presentation.slides.add_slide(presentation.slide_layouts[5])
    slide.shapes.title.text = "Passive voice with an illustration"
    slide.shapes.add_picture(str(image_path),SlideInches(0.5),SlideInches(1.2),width=SlideInches(7))
    presentation.save(args.out/"passive-slides.pptx")
    (args.out/"samples.json").write_text(json.dumps({"scope":"synthetic English grade 7 import/citation samples; not a classroom-quality benchmark",
        "files":["passive-worksheet.docx","passive-slides.pptx","passive-image.png"]},indent=2),encoding="utf-8")
    print(args.out)


if __name__=="__main__": main()
