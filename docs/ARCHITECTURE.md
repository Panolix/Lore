# Folio — architecture and product brief

## What it is

Folio turns a folder of teaching PDFs into a **citable, inspectable knowledge base**
for lesson-planning agents. It is a sibling to TeacherPro: TeacherPro plans lessons,
Folio supplies the source material.

It is *not* a chat app, a PDF reader, or a lesson planner.

## The job to be done

> When I plan a lesson about topic X for grade N, give me the explanations, exercises
> and figures from my own books, with book/chapter/page citations, so I can build a
> plan without inventing exercises.

The consumer of the output is an **agent** (TeacherPro, Claude Desktop, any MCP client),
not the app itself. So the product's real deliverables are:

1. **Retrieval quality** — the right page in the top 5.
2. **Trust** — every chunk traceable to a page and a source hash.
3. **Inspectability** — the user can see and correct what was extracted.

The UI exists to serve (2) and (3). It is a review tool, not a reading tool.

## Non-goals

- Chat window, note taking, lesson planning (TeacherPro does that).
- Cloud, accounts, multi-user, sync conflict resolution.
- Editing source PDFs.

## Principles

1. **The vault is the product.** A plain folder: Markdown, JSON, JSONL, images.
2. **Caches are disposable.** `.folio/` holds SQLite, vectors and the keyword index.
   Delete it and you lose time, never data.
3. **Nothing is auto-trusted.** Figures and summaries carry `ai_generated` and
   `reviewed` flags, and always keep the original crop.
4. **Stages are independent and resumable.** Extract → figures → chunk → summarise →
   embed. Each writes files before the next reads them.
5. **One Python island.** Extraction only. Everything else is Rust.

## Vault layout

```
<vault>/
  folio.toml                  # vault settings, default models
  books/
    <slug>/
      meta.json               # title, subject, grade, language, sha256, tool versions
      source.pdf
      book.md                 # extraction output, page markers
      pages.jsonl             # per-page text stats + needs_ocr flags
      pages/page-0001.png     # rendered page images
      figures/                # crops
      figures.json
      chunks.jsonl
  catalog/
    CATALOG.md
    catalog.json
  .folio/
    state.sqlite              # rebuildable: books, stages, jobs
    index/                    # LanceDB + Tantivy (later)
```

## Pipeline

```
PDF
 └─[extract]── book.md, pages.jsonl, pages/*.png     (Python sidecar, PyMuPDF or PaddleOCR-VL)
   └─[figures]── figures/*.png, figures.json          (Rust + llama.cpp VLM)
     └─[chunk]── chunks.jsonl                          (Rust, structure-aware)
       └─[summarize]── catalog/*.json, *.md            (Rust + local LLM)
         └─[embed]── .folio/index/                     (Rust, LanceDB + Tantivy)
```

## Hardware strategy

| Platform | Extraction | Inference |
|---|---|---|
| Windows + RTX 4090 (24 GB) | CUDA, fast — the build machine | CUDA via llama.cpp |
| macOS Apple Silicon | CPU only, slow — the consume machine | Metal via llama.cpp |
| Fallback | CPU | CPU / remote OpenAI-compatible |

Build on the PC, sync the vault to the Mac. The engine is selected by Cargo feature
(`cuda`, `metal`, `vulkan`, `cpu`) — never one universal binary.

## Sidecar contract

The Python sidecar speaks JSONL on stdout and writes files; it holds no state.

```
{"event":"start","pages":312,"backend":"pymupdf"}
{"event":"progress","page":17,"total":312}
{"event":"warn","page":88,"code":"no_text","message":"page has no text layer"}
{"event":"done","pages":312,"chars":482001,"images":312,"markdown":"book.md"}
{"event":"error","message":"..."}
```

Rust parses lines, updates the job row, and the UI polls. A crash is recoverable
because every stage is keyed by content hash.
