# What Lore needs to do

## The intended workflow

A teacher has books, worksheets, maps, graphics and tables in PDF, Office and
image formats. An AI agent planning an English grade 7 lesson asks Lore for
passive-voice exercises, compares suitable source material, retrieves the chosen
exercise with its necessary table/image/context, and cites the material and page.

**Lore supplies inspectable source evidence; the agent plans the lesson.** Lore
is not another autonomous lesson-planning agent or a chat app.

## Minimal architecture, complete material coverage

```
PDF / DOCX / PPTX / images
    → Docling extraction + preserved source media
    → source-aware units (exercise / explanation / table / graphic)
    → keyword + optional embedding search with material filters
    → original passage/media and citation through CLI or local MCP
    → consuming AI agent chooses what fits the lesson
```

The knowledge base is a folder of Markdown/JSON/JSONL, sources and images, plus
a rebuildable SQLite search index. It is not one special file type. Docling's
structured JSON preserves document relationships/provenance; Markdown is its
human-readable view. Lore should use that information rather than recreate
Docling's layout engine with more custom heuristics.

## What each layer contributes

| Layer | Purpose | Needed? |
|---|---|---|
| Text/table extraction and original media | Preserve what the teacher owns | Required |
| Book/worksheet title, subject, grade, type | Restrict to the intended material set | Required |
| Complete exercises and source provenance | Return usable originals and correct citations | Required |
| Search and source-unit/page access | Avoid loading ten entire books into every prompt | Required |
| Embeddings | Find semantically related wording/paraphrases | Useful retrieval capability, not tags or summaries |
| Curriculum/topic tags | Explicit topic filtering/organization and agent navigation | Useful; manual/imported tags are valid, AI generation need not be mandatory |
| Summaries | Overview of a material/chapter before drilling into originals | Useful for routing; not a substitute for the original exercise |
| Visual interpretation | Understand maps/diagrams when text is insufficient | Required when the task depends on the visual; provider choice is open |
| Reranking | Improve candidate order after retrieval | Only enable after it demonstrably improves relevant questions |
| Cross-book topic synthesis | Extra thematic overviews | Later convenience, not a prerequisite for retrieving exercises |

Embeddings encode text as vectors for similarity search. They do **not** label
an exercise "passive voice", infer its grade, write a summary, or understand a
map when no visual content is supplied. Use tags for explicit membership and
summaries for overviews. Always quote/cite the underlying source unit.

Docling recognizes layout, tables and image locations and extracts available
text. That does not automatically mean a downstream text-only agent understands
a map or a complex diagram. Preserve the original image/table, page and crop.
A vision-capable consuming agent can inspect that media; a text-only agent
needs a reviewed description or another multimodal retrieval/interpretation path
provided by Lore. Local captions are one implementation, not the only one.

## How to judge progress

Test actual lesson requests across representative private materials: positive
questions, paraphrases, mixed subjects/grades, complete numbered exercises,
table/diagram-dependent exercises and absent topics. Check the source and
printed/scan citations, not exact extractor-specific heading spellings.

Optimize or add enrichment only when a concrete failure in this workflow calls
for it. Robust startup, safe import and visible extraction errors remain useful
even in the smallest implementation; they protect the teacher's library.
