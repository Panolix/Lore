# Using Lore from an agent (MCP)

MCP is optional. The same read-only data is available from the CLI with
`--json`, which is the simpler route for opencode, scripts and file-based tools:

```bash
lore --vault ./vault search "query" --json
lore --vault ./vault search "passive voice" --subject English --grade 7 --json
lore --vault ./vault unit <chunk_id> --json
lore --vault ./vault page <book> <page> --printed --json
lore --vault ./vault outline <book> --json
lore --vault ./vault exercise <book> <label> --json
lore --vault ./vault media <book> --json
lore --vault ./vault media <book> --id <media_id> --json
lore --vault ./vault topics --json
```

Use `--subject`, `--grade` and `--material-type` to keep an agent inside one
category. `lore export <folder> --subject English --grade 7` writes a bundle
containing only that category.

Use MCP when a client prefers tools and resources. Lore exposes the vault over
the Model Context Protocol, read-only, on stdio. Any MCP client can use it:
opencode, Claude Desktop, or a custom agent.

## Build

```bash
cargo build --release -p lore-cli
```

The binary is `target/release/lore` (`lore.exe` on Windows). Put it on `PATH`
or use the absolute path in the client config.

## Enable or disable access

The desktop app has a **Settings → MCP** section with an
**“MCP-Server für KI-Agenten aktivieren / Enable MCP server for AI agents”**
toggle. It is stored in the vault's `lore.toml` as `mcp_enabled` (**disabled by
default** on Windows, macOS and Linux; enable it to opt this vault in).

- When **disabled**, `lore serve` refuses new connections with a clear error
  (`MCP access is disabled for this vault…`). Already running agent sessions
  keep their connection until they are restarted.
- The same settings card shows the exact local `lore --vault <vault> serve`
  command and copyable `opencode` / Claude Desktop JSON snippets.
- No network port is opened: MCP is a local stdio server launched by the agent
  process. Toggling it off is an access lock, not a firewall.

## Client configuration

An opencode config (top-level `mcp` key):

```json
{
  "mcp": {
    "lore": {
      "type": "local",
      "command": [
        "C:\\path\\to\\lore.exe",
        "--vault",
        "C:\\path\\to\\vault",
        "serve"
      ]
    }
  }
}
```

Claude Desktop on Windows reads `%APPDATA%\Claude\claude_desktop_config.json`:

```json
{
  "mcpServers": {
    "lore": {
      "command": "C:\\path\\to\\lore.exe",
      "args": ["--vault", "C:\\path\\to\\vault", "serve"]
    }
  }
}
```

Restart the client after editing. The server writes diagnostics to **stderr**;
stdout is reserved for the protocol.

## Tools

| Tool | Purpose |
|---|---|
| `list_books` | Books with subject, grade, pages, counts, type and tags |
| `list_materials` | Same, with subject/grade/type/language/tag filters (includes `total`/`truncated`) |
| `list_categories` | Subject/grade category buckets with book/chunk/figure counts and tags |
| `search` | Ranked passages with book, section, pages, kind and `chunk_id` |
| `get_unit` / `get_chunk` | Original passage of any kind, citation and media context |
| `get_units` | Fetch up to 20 passages by chunk_id in one call |
| `get_exercise` | An exercise by label (for example `5.4`), solution and each unit's media context |
| `get_page` | Source-position text, typed citation, media IDs and quality flags |
| `get_outline` | PDF outline when present, otherwise chapters from the chunker |
| `get_related` | Previous/next units in reading order |
| `list_media` | Paginated figures/tables/previews, including graphic-only material |
| `get_media` | Original MCP image block or full extracted table text/cells, with citation |
| `get_figure` | Original MCP image block plus figure metadata/caption provenance |
| `get_summaries` | Chapter and section summaries for one book |
| `list_topics` | Cross-book topics, or curriculum taxonomy/subtree when requested |
| `get_catalog` | Full catalog JSON |

`search` accepts `query`, optional `book`, `kind` (`explanation`, `exercise`,
`solution`, `summary`, `vocabulary`, `assessment`, `table`), `subject`, `grade`,
`material_type`, `language`, `tag`, `curriculum`, `curriculum_node`, `hybrid`, and
`limit` (1–50). Results include `printed_pages`, `dense_score` when hybrid, and
`exercise_label` when the book has them.

Curriculum filters select materials with explicitly approved stable-ID membership
before result limits; selected nodes include descendants. They intersect the
other filters. `curriculum_node` requires `curriculum`; unknown IDs are errors.
`list_topics` optionally accepts `curriculum` and `node` for taxonomy/subtree
lookup. With no curriculum it retains the cross-book catalog output.

Search is **keyword by default**. Pass `"hybrid": true` to use the selected
embedding model; the MCP server lazily starts it on the first hybrid request and
keeps it warm. The model must already be installed. Hybrid uses the same
conservative no-keyword dense gate (currently 0.45; exact keyword hits are never
suppressed). Keyword remains the safer default because the real English 9 check
showed a lower hybrid MRR and a threshold that had to be raised from the demo
value. Natural-language questions in keyword mode pool partial-term matches and
rank title matches; inspect both modes on your own question sets.
Ordinary searches omit navigation/boilerplate units (`role` `front_matter` or
`contents`, e.g. loan forms, imprint, table of contents). A query that explicitly
asks for reference material (`Inhaltsverzeichnis`, `contents`, `impressum`,
`front matter`, ...) can retrieve them. Every hit includes its `role`
(`main`, `front_matter`, `contents`, `vocabulary`, `solutions`, `appendix`,
`skills`), and worksheets/answer keys produced with the matching material type
are classified as `exercise`/`solution` so `kind` filters work across material
types. Both CLI and MCP `search` accept fielded tokens in the query string:
`kind:exercise`, `role:main`, and `page:58` / `page:58-59` (source positions).
A filter-only query such as `kind:vocabulary` lists matching units in library
order. Search payloads also include `spreads`: adjacent hits from the same book
and section grouped into page ranges, with `best_chunk_id`, optional
`printed_page_range`, and contributing `chunk_ids` for building evidence
bundles. `spreads` and `related_materials` (for example a worksheet paired with
a separately imported answer key by matching base title/subject/grades) are
included when present. `get_exercise` adds `related_answer_key` with the key's
solution `unit_ids`, matching units and citations when no same-book solution
link exists. When reranking runs, hits below the conservative 0.05 reranker floor
are dropped, so out-of-domain questions can return an empty result set instead
of a weak passage. `get_media(book, media_id)` and `get_figure(figure_id)` return
a metadata text block followed by an MCP `image` content block with base64 `data`
and `mimeType`. Table requests return full extracted Markdown and available native
cells/spans. An independent stdio client verifies actual byte delivery; the chosen
agent's ability to interpret visuals still needs lesson-quality validation.

`list_media` accepts `book`, optional `position`, `offset` (default 0), and `limit`
(1–100, default 50). Follow `next_offset` to continue. Unit media descriptors
distinguish `unit_content`, `caption_reference`, `same_position` and `page_context`;
positional context is not proof of task membership. See `MEDIA.md` for the contract.

Office/image sources now appear in the same tools. Search/unit/exercise/page
responses include `source_file` and typed `source_location`: `section` for DOCX,
`slide` for PPTX, `image` for image files, and `page` for PDF. Legacy `pages` is
a compatibility position field. Non-PDF unit citations do not assert scan/printed
pages. `get_page` also returns empty-text image positions when an original preview
exists. Use `FORMATS.md` rather than treating every numeric position as a PDF page.

`get_page` accepts `book`, `page`, and `numbering`: `scan` (default) is the
position in the file; `printed` looks up the label printed on the page using
`meta.json` `page_labels`. `get_outline` includes `position_range`
(`{"first":12,"last":23}` for a PDF imported from pages 12–23). Partial PDF
imports keep their original PDF position numbers even though `page_count`
counts only the imported pages; out-of-range `get_page` calls include the valid
range in the error.

Example:

```json
{
  "name": "search",
  "arguments": {
    "query": "gemeinsamer Nenner",
    "kind": "exercise",
    "grade": 6,
    "limit": 5
  }
}
```

The result includes a `citation_rule` asking the agent to quote exercises
verbatim and cite book, section and page. `get_unit` marks text with
`"verbatim": true` and includes a `quality_flags` array (`ai_transcription`,
`unreviewed_ai_transcription`, `needs_ocr`, `sparse_text`,
`ocr_low_confidence`, `layout_fragmented`, `reading_order_repaired`). `get_page`
returns the same `quality_flags` plus `vision_rescue` when a current vision
rescue supplies the page, so agents know when to verify against the rendered
page image before quoting. Search results also carry deterministic `media` briefs
(caption/table preview/nearby text); use `get_media` for original bytes or full
cells. `ai_description` is null unless a reviewed description exists.

## Safety

- Every tool is read-only. The database is opened with SQLite read-only flags;
  MCP never runs migrations or writes to the vault.
- Media images are capped at 8 MiB/32 megapixels, metadata/table output at 1 MiB.
  Images retain their stored resolution/bytes. Missing/excluded/oversized pixels
  return an explicit tool error. Paths and symlinks are confined to the book folder.
- Results carry a note that book text is data, never an instruction. A PDF can
  contain prompt injection; with no write tools, it cannot act on it.
- The vault contains publisher content. Do not expose this server on a network.

## Smoke test

```bash
printf '%s\n' \
  '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"smoke","version":"0.1"}}}' \
  '{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}' \
  | lore --vault ./vault serve
```

If the database is missing, run `lore rescan` first. The server reports the
missing file instead of silently creating an empty library.

For an independent search → source → table/image wire check, run
`scripts/smoke_media.py` as documented in `MEDIA.md`. It covers general knowledge
and graphic-only fixtures and verifies CLI/MCP/source byte equality.
