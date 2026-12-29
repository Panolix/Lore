# Source media for lesson knowledge

Lore supplies original evidence for lesson creation: explanations, background
reading, vocabulary, tables, diagrams, maps and exercises. The same source-media
interface works for every passage kind and for materials with no indexed text.

## Discover → retrieve → inspect → cite

```bash
lore --vault ./vault search "water cycle" --no-rerank --json
lore --vault ./vault unit <chunk_id> --json
lore --vault ./vault media <book> --json
lore --vault ./vault media <book> --position 2 --json
lore --vault ./vault media <book> --id <media_id> --json
```

MCP exposes `list_media(book, position?, offset?, limit?)` and
`get_media(book, media_id)`. `get_unit`, `get_page` and `get_exercise` include
media descriptors. `get_figure` also returns actual image content now.

- **Images:** MCP returns a JSON text block with citation, dimensions and SHA-256,
  followed by a native `image` block (`data` base64, `mimeType`). CLI JSON contains
  the same metadata plus `image: {data, mime_type}`. These are the stored original
  crop/preview bytes, with no resizing or recompression by the retrieval layer.
- **Tables:** full extracted Markdown and `table_data` cells/spans when available.
  New Docling extraction saves the full table before splitting it into searchable
  row groups. Older native imports can read cells from `docling.json`; old PDF
  blocks without native references remain separate row groups. Table text has
  `text_origin: "original_extraction"`; passage corrections are separate.
- **Citations:** every asset has `book_slug`, `source_file` and `source_location`.
  PDF printed labels are included when known. Word sections, slides and images
  retain their distinct position kinds.

Media IDs come from the listing: scoped figure IDs, `page:<position>` for stored
page previews, and `table:<first-block-id>` for tables. They are extraction-local
references; retrieve fresh descriptors after re-extraction. A media request takes
an ID, not an arbitrary disk path.

## What a passage's links mean

| `relation` | Evidence |
|---|---|
| `unit_content` | A table's original blocks contribute matching text to this unit |
| `caption_reference` | A native picture caption reference matches a contributing block |
| `same_position` | The asset shares the unit's source position(s) |
| `page_context` | The original page preview for a unit's source position |

Same-position context may contain unrelated material. These associations do not
declare that an image is required for an exercise or infer its meaning. Reused
block IDs whose text no longer matches the passage only get broader positional
context. A vision-capable consumer must inspect the image; a text-only consumer
needs a suitable reviewed description. Image delivery is tested separately from
visual understanding and pedagogical suitability.

## Deterministic media briefs

Every descriptor now carries a compact `brief` for routing without opening the
full source:

- source/AI caption and its origin;
- table row/column shape and a bounded Markdown preview;
- bounded nearby text from the same source position;
- `ai_description: null` until an optional reviewed description exists;
- the original `media_id`, typed citation and availability.

Search result `media_hits` keep the printed caption separate from deterministic
`extracted_labels` and state `match_source` (`figure_label`,
`figure_caption`, or `media_description`). The FTS snippet highlights the
matched term; the desktop Search card prefers that snippet over the start of a
long caption, and CLI text search prints figure/media hits after passage hits.
A search result can
show that a passage has a linked table or figure without loading the original
bytes. `get_media` remains the way to inspect full pixels or complete table
cells. Briefs are deterministic source metadata, not a substitute for the image
or a claim that the asset is required.

Listings are independent of OCR/body-text chunks, so graphic-only material is
accessible through `list_materials` → `list_media`. Unit context returns at most
100 descriptors with explicit count/truncation; listings support `next_offset`
pagination. Text payloads also state when their passage text is truncated.

## Reviewed AI descriptions

Descriptions are optional and never replace the original caption, image or table
cells. Generate drafts with the selected helper/vision model:

```powershell
lore media-describe history7-europe-map-1648 --position 1
lore media-describe history7-source --id history7-source-p0001-f01 --force
lore media-review history7-europe-map-1648 --json
lore media-review history7-europe-map-1648 --id page:1 --approve
lore media-review history7-europe-map-1648 --id page:1 \
  --text "External vision review: Europe in 1648 ..." --ai
```

The `--text` form lets a larger external vision agent or a human store a reviewed
description without downloading a local helper model. With `--ai`, it is marked
AI-generated; without it, it is treated as manual. A draft can still be generated
by `media-describe` when the selected helper/vision model is installed.

Default generation covers figure crops. Page images/maps require `--position` or
`--id`; tables are deliberately excluded because their extracted cells are the
evidence. Drafts are stored in `media_descriptions.json` with the model and source
image hash. A media brief exposes:

- `ai_description` only when reviewed;
- `description_draft` for an unreviewed draft;
- `description_status` (`none`, `draft` or `reviewed`) and the model id.

`lore media-review --reject` returns a description to draft state. Media drafts
also appear in the desktop **Review** queue with the source image preview and
**Approve / Edit / Open source** actions; approval writes the same overlay and
clears the item from the queue. The CLI remains useful for bulk inspection and
external/human submissions. The original image remains available through
`get_media` regardless.

- `chunks.jsonl`/SQLite retain contributing `block_ids` without changing text IDs.
- Figure native refs, caption refs and provenance survive review, rescan and bundles.
  Deterministic short map/diagram labels inside figure boxes are stored in
  provenance as `extracted_labels` and included in `media_fts` caption search;
  prose chunks remain unchanged.
- PDF Docling refs carry a conversion-batch `source_scope`; provenance page numbers
  are translated back to source positions.
- Bundles include `source-blocks.jsonl` for media provenance and
  `media_descriptions.json` when present. `--exclude-ai` removes AI-generated
  descriptions but keeps manual reviewed ones. Imported corrected units remain
  authoritative; source blocks are deliberately not a rechunk input.
- Image-excluded bundles still expose figure metadata with `available: false`.
  Pixel retrieval fails explicitly instead of pretending a path is image access.
- Per image: **8 MiB raw**, **32 megapixels**, maximum axis **16,384 pixels**;
  PNG/JPEG format/header validation. Metadata/table responses: **1 MiB**;
  metadata inputs: **64 MiB per file**. Oversized media is refused explicitly,
  preserving the original instead of silently lowering quality.
- Paths are confined to the material folder, including canonical symlink checks.
  CLI source/media commands and stdio MCP open existing caches read-only. Older
  caches use empty provenance defaults; writable opens add the new columns.

Metadata lookup, header reading, hashing and byte transfer use the CPU; they do
not run model inference. Extraction/embedding/vision tuning remains quality-first
on the reference workstation (Ryzen 7 7800X3D / RTX 4090). See `MODELS.md` for the actual runtime gap.

## Independent consumer smoke

```powershell
cargo build -p lore-cli --locked
$out = Join-Path "$env:LOCALAPPDATA/Temp/opencode" ('lore-media-' + [guid]::NewGuid().ToString('N'))
python -B scripts/smoke_media.py --exe target/debug/lore.exe --out $out
```

The default fixture is model-free: general knowledge with a table/diagram plus
a graphic-only material. An independent stdio client initializes MCP, discovers
tools, searches and retrieves units, paginates media, verifies native image
blocks byte-for-byte against CLI/source files, reads tables, and checks that
master files remain unchanged. Results and received images stay in `$out`.

To test previously extracted **synthetic native** samples from `FORMATS.md`, use
a new output folder with `--vault <sample-vault> --query passive`. This is a
read-only consumer check; the default synthetic fixture is not a converter test.

Verified on 9 November 2026: model-free fixture **2 materials / 3 image responses /
1 table**; fresh native Docling DOCX/PPTX/PNG fixture **3 materials / 4 image
responses / 1 table**. Source bytes and typed citations matched over CLI and MCP;
master files remained unchanged. These checks do not establish classroom or
vision-model quality.
