# Using Lore from an agent (MCP)

Lore exposes the vault over the Model Context Protocol, read-only, on stdio.
Any MCP client can use it: Claude Desktop, another MCP client, or a custom agent.

## Build

```bash
cargo build --release -p lore-cli
```

The binary is `target/release/lore` (`lore.exe` on Windows). Put it on `PATH`,
or use the absolute path in the client config.

## Client configuration

Claude Desktop on Windows reads `%APPDATA%\Claude\claude_desktop_config.json`:

```json
{
  "mcpServers": {
    "lore": {
      "command": "C:\\Users\\panag\\Documents\\GitHub\\Lore\\target\\release\\lore.exe",
      "args": [
        "--vault",
        "C:\\Users\\panag\\Documents\\GitHub\\Lore\\vault",
        "serve"
      ]
    }
  }
}
```

On macOS the file is `~/Library/Application Support/Claude/claude_desktop_config.json`.
Use the same shape with Unix paths.

Restart the client after editing. The server writes logs to **stderr**; stdout
is reserved for the protocol, so never add `println!` to the server path.

## Tools

| Tool | Purpose |
|---|---|
| `list_books` | Books with subject, grade, pages, chunk and figure counts |
| `search` | Ranked passages with book, section, pages, type and `chunk_id` |
| `get_chunk` | Full text + citation for one chunk |
| `get_related` | Previous/next chunks in reading order |
| `get_figure` | Figure crop path, page, dimensions, caption and whether it is AI-generated |
| `get_summaries` | Chapter and section summaries for one book |
| `get_catalog` | Cross-book catalog: books, chapters and the topic index |

`search` accepts `query`, optional `book` (slug), optional `kind`
(`explanation`, `exercise`, `solution`, `summary`, `vocabulary`, `assessment`,
`table`) and `limit` (1–50).

Example call:

```json
{
  "name": "search",
  "arguments": {
    "query": "gemeinsamer Nenner",
    "kind": "exercise",
    "limit": 5
  }
}
```

The result includes a `citation_rule` asking the agent to quote exercises
verbatim and cite book, section and page. `get_chunk` marks text with
`"verbatim": true`.

## Safety

- Every tool is read-only. Nothing writes to the vault.
- The server holds its own SQLite connection; the desktop app can stay open.
- Paths returned by `get_figure` are local files. Remote clients need a shared
  filesystem or a future resource endpoint.
- The vault contains publisher content. Do not expose this server on a network.

## Smoke test

```bash
printf '%s\n' \
  '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"smoke","version":"0.1"}}}' \
  '{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}' \
  | lore --vault ./vault serve
```
