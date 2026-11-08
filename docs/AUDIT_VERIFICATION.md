# Audit verification

The audit snapshot (`ba45730` on `main`) matches the local repository at the
start of this change. I verified findings by reading the code and, where
possible, by adding regression tests. I did not run the app against a real book
or download the models; model and speed claims remain untested on this machine.

## Confirmed and fixed

| Finding | Evidence in the old code | Fix |
|---|---|---|
| B1 figure ids collide | `figures.figure_id TEXT NOT NULL UNIQUE`; sidecar `p{page:04d}-f{counter:02d}` with a document-global counter | Per-page ids, slug-scoped in the pipeline and rescan; two-book test |
| B2 uppercase umlauts | `to_ascii_lowercase()` left `Ä Ö Ü`; `slugify("Übungen")` became `bungen` | Unicode lowercase; tests for `Übungen`, `Ärger`, `Öl` |
| B3 non-atomic writes | `remove_file` before `rename` in six writers | One `fsutil::write_atomic` with unique temp names, rename only |
| B6 truncated source | `source.pdf` reused if present, never hashed | Copy to `.part`, verify SHA-256, rename |
| B8 positional chunk ids | `{slug}-p{start:04}-{index:03}`; vectors keyed only by chunk id | Content-addressed ids, `text_hash` on chunks and embeddings, orphan vector delete |
| B19 substring classification | `lösung` matched `Lösungsmenge`; `exam` matched `Examen` | Whole-word tokens with explicit plurals; tests for the named false positives |
| B20 bold labels split sections | any short bold block became level 3 | Sidecar lookahead requires 120 characters of body text; classification test |
| B21 embedding ubatch | `--embedding --pooling last` with no `-b/-ub` | Catalog sets batch/ubatch 2048; server passes them |
| B22 prefixes and pooling | Qwen prefix applied to every model; pooling forced | Per-model `query_prefix`, `document_prefix`, `pooling` |
| B23 page marker drift | preview looked for `folio:page`, sidecar wrote `lore:page` | One Rust constant, used by the preview |
| B24 OCR dpi | OCR used the 140 dpi page-image setting | Separate `ocr_dpi = 300`; sidecar flag |
| B25 enrichment saves | `figures.json` written once at the end; summaries held in memory | Save after each caption, save sections before chapters, keep reviewed rows |
| B26 positional summary ids | `section-01`, `chapter-01`; parent matched by title | Content-derived ids; reviewed rows survive regeneration |
| B27 fuzzy topic merge | Levenshtein ≤ 2 for 4-character words, so `Satz`/`Salz` merged | Short names need exact or token overlap; synthesis has an AI flag |
| B28 eval page leakage | `expect_pages` matched any book without `book` | Parse and evaluation reject it |
| B29 silent memory DB | `Store::open` failure fell back to in-memory silently | Error screen; no silent fallback |
| B37 hardware tiers | `hardware.rs` and a tier ladder | Deleted; `machine.toml` fixed profile |
| B41 per-model servers | one `llama-server` per model, fixed flags | Router mode with presets and `--models-max 2`; interactive app and CLI batch jobs |
| B42 fixed 8192 context | `-c 8192` for every job | Context per model in the catalog (helper 32K) |

## Confirmed and improved

- **B4 downloads** — byte count only. Added pinned-revision URLs, optional
  SHA-256 verification, unique `.part` handling and `lore models verify`.
- **B5 malformed model output** — `filter_map` dropped non-numbers and empty
  completions were accepted. Parsing now errors; empty completions are rejected.
- **B7 correction report** — the `ApplyReport` was dropped. It is now emitted as
  a warning with conflict and unknown-block counts.
- **B9 no sidecar timeout** — stdout now arrives over a channel with a 180 s
  idle timeout; a stalled child is killed.
- **B10 post-extraction errors** — several `?` calls left the job running. The
  stage and job paths now route through `fail()`.
- **B11 re-extraction** — figure captions were restored but drafts, revisions
  and review state were not. The whole record is restored by page-local suffix.
- **B12 FTS metadata** — metadata edits did not refresh `chunks_fts`. They now
  delete and reinsert the book's rows; FTS creation errors are logged.
- **B13 margin removal** — threshold raised, only first/last blocks considered,
  removals logged.
- **B14 sidecar discovery** — release builds no longer search the current
  directory; development builds still find the repository sidecar.
- **B15 llama-server security** — random API key, unique log file, log removed
  on drop, readiness timeout scales with model size.
- **B16 limits and prompt injection** — page/figure/DPI caps; MCP states that
  results are data, never instructions.
- **B17 MCP read-only** — `Store::open_read_only`, response caps, figure path
  validation, crate version.
- **B18 metadata only in SQLite** — `vault.json`, `book.json`, `lore rescan`.
- **B33 page images** — Settings copy updated; images are kept for `get_page`.
- **B34 sync advice** — README explicitly excludes `.lore/`.
- **B35/B36/B38/B39/B40** — 8B embedding removed, catalog is data, 4B reranker
  default, BGE-M3 kept as fallback, fetch script reads release assets.

## Not fully addressed

- **B30 UI thread blocking** — the interactive search still loads a model on the
  UI thread on the first request. The catalog build and background jobs already
  run off-thread. Moving model warm-up to a worker is the next UI fix.
- **B31 per-frame work** — stats are cached; image failures are cached and the
  cache evicts LRU. The Models screen still stats every model on each frame.
- **B32 review refresh** — approvals no longer re-read every book, but there is
  no bulk-approve control yet.
- **B41 completeness** — the app router covers interactive search; the ingest
  worker still starts a single-model server for automatic embedding.
- **B42 completeness** — contexts are per model, but the router preset syntax
  must be checked against the installed llama.cpp build before a real run.

## Claims that need a real machine

The audit's model picks, MTP depths and speed numbers come from other hardware.
`docs/MODELS.md` records them as a shortlist, not as measured facts. The model
check (embedding recall/MRR, reranker lift, JSON compliance, OCR accuracy) has
not been run here.

## Verification commands

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

At the time of writing: 70 core tests, 5 extractor tests and 1 MCP test pass.
An end-to-end `lore rescan`, `lore list --json`, `lore export` and `lore import`
roundtrip was run against the local fixture vault. A real 24-page scanned
English textbook was imported with OCR: 41 units, printed-page offset detection,
a health report and 10 gold questions (keyword recall@5 1.00, MRR 1.00). The
complete 252-page scan was then processed into 483 units; 250 pages carry a
printed number and the full-book keyword set scores recall@5 0.90 / MRR 0.72.
The GUI, model downloads and model-quality checks were not run.
