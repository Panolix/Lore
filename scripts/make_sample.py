"""Generate small synthetic textbooks for smoke-testing the pipeline.

    python scripts/make_sample.py testdata

Everything is raster + real text, so extraction, chunking and figure cropping
all get exercised. Not a benchmark — a fixture.
"""

from __future__ import annotations

import sys
from pathlib import Path

import pymupdf


def gradient(width: int, height: int, tint: tuple[int, int, int]) -> pymupdf.Pixmap:
    samples = bytearray()
    for y in range(height):
        for x in range(width):
            samples += bytes(
                (
                    (tint[0] + x * 120 // width) % 256,
                    (tint[1] + y * 120 // height) % 256,
                    tint[2],
                )
            )
    return pymupdf.Pixmap(pymupdf.csRGB, width, height, bytes(samples), False)


def heading(page, text: str, y: float, size: float = 22) -> None:
    page.insert_text((64, y), text, fontsize=size, fontname="hebo")


def body(page, text: str, y: float, width: float = 460, size: float = 11) -> None:
    page.insert_textbox(
        pymupdf.Rect(64, y, 64 + width, y + 220),
        text,
        fontsize=size,
        fontname="helv",
        align=0,
    )


def math_book(path: Path) -> None:
    doc = pymupdf.open()

    page = doc.new_page()
    heading(page, "Mathematik 6", 90, 26)
    body(
        page,
        "Arbeitsbuch für die sechste Klasse.\n\n"
        "Dieses Buch behandelt Brüche, Dezimalzahlen und einfache Gleichungen. "
        "Jedes Kapitel enthält Erklärungen, Beispiele, Übungen und Lösungen.",
        140,
    )

    page = doc.new_page()
    heading(page, "Kapitel 3: Brüche", 90)
    body(
        page,
        "Ein Bruch beschreibt einen Teil eines Ganzen. Der Zähler steht über dem "
        "Bruchstrich, der Nenner darunter.\n\n"
        "Beispiel: Drei von vier Teilen eines Kuchens sind 3/4.\n\n"
        "Brüche mit demselben Nenner heißen gleichnamig. Gleichnamige Brüche "
        "lassen sich einfach addieren, indem man die Zähler addiert.",
        130,
    )

    page = doc.new_page()
    heading(page, "3.1 Brüche erweitern und kürzen", 90, 16)
    body(
        page,
        "Erweitern bedeutet, Zähler und Nenner mit derselben Zahl zu "
        "multiplizieren. Der Wert des Bruches ändert sich dabei nicht.\n\n"
        "1/2 = 2/4 = 4/8\n\n"
        "Kürzen ist die Umkehrung: Zähler und Nenner werden durch denselben "
        "Teiler geteilt.",
        125,
    )

    page = doc.new_page()
    heading(page, "3.2 Übungen", 90, 16)
    body(
        page,
        "Aufgabe 1: Erweitere 2/3 mit 4.\n\n"
        "Aufgabe 2: Kürze 12/18 vollständig.\n\n"
        "Aufgabe 3: Addiere 1/4 und 2/4.\n\n"
        "Aufgabe 4: Addiere 1/2 und 1/3. Bringe die Brüche zuerst auf einen "
        "gemeinsamen Nenner.\n\n"
        "Aufgabe 5: Vergleiche 3/5 und 5/8.",
        125,
    )

    page = doc.new_page()
    heading(page, "3.3 Lösungen", 90, 16)
    body(
        page,
        "Lösung 1: 8/12.\n\nLösung 2: 2/3.\n\nLösung 3: 3/4.\n\n"
        "Lösung 4: 1/2 = 3/6 und 1/3 = 2/6, also 5/6.\n\n"
        "Lösung 5: 3/5 = 24/40 und 5/8 = 25/40, also ist 5/8 größer.",
        125,
    )

    page = doc.new_page()
    heading(page, "3.4 Brüche am Zahlenstrahl", 90, 16)
    body(
        page,
        "Der Zahlenstrahl macht Größenverhältnisse sichtbar. Zwischen 0 und 1 "
        "liegen unendlich viele Brüche.",
        125,
        width=460,
    )
    box = pymupdf.Rect(120, 300, 480, 440)
    page.insert_image(box, pixmap=gradient(360, 140, (60, 120, 200)))
    page.insert_text((120, 465), "Abbildung 3.1: Brüche auf dem Zahlenstrahl", fontsize=10)

    page = doc.new_page()
    heading(page, "Kapitel 4: Dezimalzahlen", 90)
    body(
        page,
        "Dezimalzahlen sind eine andere Schreibweise für Brüche mit den Nennern "
        "10, 100 oder 1000.\n\n0,5 = 5/10 = 1/2\n\n0,25 = 25/100 = 1/4",
        130,
    )

    page = doc.new_page()
    heading(page, "4.2 Übungen", 90, 16)
    body(
        page,
        "Aufgabe 1: Schreibe 3/10 als Dezimalzahl.\n\n"
        "Aufgabe 2: Schreibe 0,75 als gekürzten Bruch.\n\n"
        "Aufgabe 3: Ordne 0,6 · 2/3 · 0,65 der Größe nach.",
        125,
    )

    doc.set_metadata({"title": "Mathematik 6 – Brüche und Dezimalzahlen", "author": "Testverlag"})
    doc.save(path)
    doc.close()


def bio_book(path: Path) -> None:
    doc = pymupdf.open()

    page = doc.new_page()
    heading(page, "Biologie 6", 90, 26)
    body(
        page,
        "Pflanzen, Tiere und Lebensräume.\n\n"
        "Dieses Kapitel erklärt, wie Pflanzen Licht in Energie umwandeln.",
        140,
    )

    page = doc.new_page()
    heading(page, "Kapitel 2: Photosynthese", 90)
    body(
        page,
        "Pflanzen produzieren mit Hilfe von Licht, Wasser und Kohlendioxid "
        "Traubenzucker und Sauerstoff.\n\n"
        "Die Photosynthese findet in den Chloroplasten statt. Der grüne "
        "Farbstoff Chlorophyll nimmt das Licht auf.\n\n"
        "Gleichung: 6 CO2 + 6 H2O -> C6H12O6 + 6 O2",
        130,
    )
    box = pymupdf.Rect(150, 380, 470, 540)
    page.insert_image(box, pixmap=gradient(320, 160, (40, 140, 70)))
    page.insert_text((150, 565), "Abbildung 2.1: Aufbau eines Chloroplasten", fontsize=10)

    page = doc.new_page()
    heading(page, "2.1 Übungen", 90, 16)
    body(
        page,
        "Aufgabe 1: Nenne die drei Zutaten der Photosynthese.\n\n"
        "Aufgabe 2: In welchem Zellorganell findet die Photosynthese statt?\n\n"
        "Aufgabe 3: Warum ist die Photosynthese für Tiere wichtig?",
        125,
    )

    page = doc.new_page()
    heading(page, "2.2 Lösungen", 90, 16)
    body(
        page,
        "Lösung 1: Licht, Wasser und Kohlendioxid.\n\n"
        "Lösung 2: In den Chloroplasten.\n\n"
        "Lösung 3: Tiere atmen den entstehenden Sauerstoff und ernähren sich "
        "von Pflanzen.",
        125,
    )

    doc.set_metadata({"title": "Biologie 6 – Pflanzen und Photosynthese", "author": "Testverlag"})
    doc.save(path)
    doc.close()


def main() -> int:
    target = Path(sys.argv[1] if len(sys.argv) > 1 else "testdata")
    target.mkdir(parents=True, exist_ok=True)
    math_book(target / "Mathematik_6_Brueche.pdf")
    bio_book(target / "Biologie_6_Pflanzen.pdf")
    print(f"wrote fixtures to {target.resolve()}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
