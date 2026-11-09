# Using Lore from an agent (MCP)

MCP is optional. The same read-only data is available from the CLI with
`--json`, which is the simpler route for opencode, scripts and file-based tools:

```bash
lore --vault ./vault search "query" --json
lore --vault ./vault unit <chunk_id> --json
lore --vault ./vault page <book> <page> --printed --json
lore --vault ./vault outline <book> --json
lore --vault ./vault exercise <book> <label> --json
lore --vault ./vault topics --json
```

Use MCP when a client prefers tools and resources. Lore exposes the vault over
the Model Context Protocol, read-only, on stdio. Any MCP client can use it:
opencode, Claude Desktop, or a custom agent.

## Build

```bash
cargo build --release -p lore-cli
```

The binary is `target/release/lore` (`lore.exe` on Windows). Put it on `PATH`
or use the absolute path in the client config.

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
| `list_materials` | Same, with subject/grade/type/language/tag filters |
| `search` | Ranked passages with book, section, pages, kind and `chunk_id` |
| `get_unit` / `get_chunk` | Full text and citation for one unit |
| `get_exercise` | An exercise by label (for example `5.4`) plus its solution unit |
| `get_page` | Page text, scan page, printed label and page-image path |
| `get_outline` | PDF outline when present, otherwise chapters from the chunker |
| `get_related` | Previous/next units in reading order |
| `get_figure` | Figure path, page, dimensions, caption and AI flag |
| `get_summaries` | Chapter and section summaries for one book |
| `list_topics` | Cross-book topics, or curriculum taxonomy/subtree when requested |
| `get_catalog` | Full catalog JSON |

`search` accepts `query`, optional `book`, `kind` (`explanation`, `exercise`,
`solution`, `summary`, `vocabulary`, `assessment`, `table`), `subject`, `grade`,
`material_type`, `language`, `tag`, `curriculum`, `curriculum_node`, and `limit` (1–50). Results include
`printed_pages` and `exercise_label` when the book has them.

Curriculum filters select materials with explicitly approved stable-ID membership
before result limits; selected nodes include descendants. They intersect the
other filters. `curriculum_node` requires `curriculum`; unknown IDs are errors.
`list_topics` optionally accepts `curriculum` and `node` for taxonomy/subtree
lookup. With no curriculum it retains the cross-book catalog output.

Stdio MCP search remains keyword-based; CLI `search --hybrid` and desktop search
can use embeddings. A returned figure/page image path does not by itself ensure
that every MCP client can view it. Testing actual source/media consumption is a
required next workflow check, especially for map/diagram-dependent exercises.

Office/image sources now appear in the same tools. Search/unit/exercise/page
responses include `source_file` and typed `source_location`: `section` for DOCX,
`slide` for PPTX, `image` for image files, and `page` for PDF. Legacy `pages` is
a compatibility position field. Non-PDF unit citations do not assert scan/printed
pages. `get_page` also returns empty-text image positions when an original preview
exists. Use `FORMATS.md` rather than treating every numeric position as a PDF page.

`get_page` accepts `book`, `page`, and `numbering`: `scan` (default) is the
position in the file; `printed` looks up the label printed on the page using
`meta.json` `page_labels`.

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
`"verbatim": true`.

## Safety

- Every tool is read-only. The database is opened with SQLite read-only flags;
  MCP never runs migrations or writes to the vault.
- Response sizes are capped, and `get_figure` rejects paths outside the book
  folder.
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
