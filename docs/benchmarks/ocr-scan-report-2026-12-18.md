# OCR scan benchmark

Synthetic 200 DPI grayscale scan of pages 1–1.

| Variant | Status | s | WER | CER | Umlaut words | OCR backend | Runtime |
| --- | --- | ---: | ---: | ---: | ---: | --- | --- |
| docling-auto | ok | 9.26 | 0.066 | 0.084 | 38/38 | docling | docling-auto |
| docling-tesseract | ok | 8.06 | 0.124 | 0.110 | 38/38 | docling | tesseract |
| docling-rapidocr | ok | 9.35 | 0.066 | 0.084 | 38/38 | docling | onnxruntime-cpu |
| docling-rapidocr-torch | ok | 16.18 | 0.066 | 0.084 | 38/38 | docling | torch-cpu |
| pymupdf | ok | 2.41 | 0.071 | 0.055 | 38/38 | tesseract | tesseract |
