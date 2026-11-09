# Historical audit verification — 8 November 2026

Archived on 9 November. See `docs/AUDIT_VERIFICATION.md` for current verification
and `docs/PLAN_STATUS.md` for the single active backlog.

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
| B24 OCR dpi | OCR used the 140 dpi page-image setting | Separate `ocr_dpi` setting; the sidecar now caps it at twice the scan's native resolution (150 dpi for the 72 dpi full-page images) |
| OCR encoding | `subprocess.run(text=True)` decoded Tesseract's UTF-8 stdout with the Windows ANSI code page, producing `â€”`, `Ã¤` and lost umlauts | Tesseract is read as UTF-8; regression test for `Übung für Länder` |
| OCR column order | All TSV lines were sorted by y, so left and right columns of a grammar table interleaved | Keep Tesseract's block/paragraph order; split lines at a wide gutter and emit adjacent table paragraphs left column first; regression tests |
| OCR language | The system Tesseract had only `eng`/`osd`; `deu+eng` silently fell back to English | `scripts/fetch-tessdata.ps1`, local tessdata discovery, `lore doctor` language report and a warning on fallback |
| OCR TSV quoting | A quotation mark at the start of a word made CSV swallow following rows; 20 lines in the real book contained raw tabs and confidence numbers | Parse TSV with `csv.QUOTE_NONE`; regression test with a quoted first word |
| OCR photo pages | Tesseract succeeded with no words, then PyMuPDF OCR produced 1,503 characters of noise for a full-page photo of Uluru | A successful empty Tesseract pass stays empty; the page image is authoritative |
| German dictionary forms | FTS split `Verkäufer/in` into two tokens, so searching `Verkäuferin` returned nothing | Expand `/in` and `/innen` before indexing; test for `Verkäuferin und Schülerinnen` |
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

- **B30 UI thread blocking — main paths fixed** — search/model startup/reranking
  run on a persistent worker; catalog loads/builds/merge/undo and synthesis run
  on a separate single-writer queue. Review rebuilds coalesce; stale vault results
  are rejected. Some inspection/model-stat work remains synchronous, and blocking
  model calls are only cooperatively canceled. No cross-process catalog lock.
- **B31 per-frame work** — stats are cached; image failures are cached and the
  cache evicts LRU. The Models screen still stats every model on each frame.
- **B32 review refresh** — approvals no longer re-read every book; content has
  "Approve all" and the Suggestions queue can approve or reject the visible set
  in one action.
- **B41 completeness** — the app router covers interactive search; the ingest
  worker still starts a single-model server for automatic embedding.
- **B42 completeness** — contexts are per model, but the router preset syntax
  must be checked against the installed llama.cpp build before a real run.

## Claims that need a real machine

The audit's model picks, MTP depths and speed numbers come from other hardware.
`docs/MODELS.md` records them as a shortlist, not as measured facts.

The embedding and reranker checks were run on the full book on 8 November 2026:

- Qwen3-Embedding 4B: 460 vectors in 16.7 s, 2560 dimensions, hybrid recall@5
  1.00 / MRR 0.94 on the 16-question set.
- Qwen3-Reranker 0.6B: hybrid + rerank recall@5 0.94 / MRR 0.90, below hybrid
  order. The 4B reranker download returns HTTP 401, so rerank is opt-in.
- Helper/vision JSON compliance and PaddleOCR-VL accuracy have not been run.

## Verification commands

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

After the per-book extractor continuation: 80 core tests, 8 extractor tests,
1 MCP test and 20 sidecar tests (11 OCR, 9 Docling/table) pass.
The additional regression coverage checks old book files and read-only caches,
extractor precedence, metadata-only updates, cache rebuilds and bundle roundtrips.
A synthetic-PDF CLI run also passed new ingest, forced re-extraction against a
conflicting vault default, structure preservation, choice changes/reset and
export/import. Workspace formatting and clippy with `-D warnings` pass.

After the background-search continuation: **105 Rust tests** (80 core, 8
extractor, 1 MCP, 16 app) and **22 current sidecar tests** (11 OCR, 11
Docling/table) pass. App tests cover real read-only SQLite search and citations,
missing index/model/database, keyword fallback with both model-error warnings,
stale inputs and IDs, repeated backend use, simulated blocking inference,
reset/deletion ordering and non-joining shutdown. Two headless `egui_kittest`
tests exercise the actual extractor selector without loading app config or a vault.
No new native-window/model-runtime validation or real-vault modification was done.

After the catalog/native continuation: **124 Rust tests** (81 core, 8 extractor,
1 MCP, 34 app) and **23 current Python tests** pass. New tests cover chapter fallback,
strict error/no-overwrite behavior, merge/undo/AI flags, serial synthesis/rebuilds,
stale/canceled writes, non-joining shutdown, coalesced review and accessible
busy/enabled controls. Native UI Automation also passed catalog Build → Merge →
Undo (3 → 2 → 3 topics) and keyword search on a synthetic vault with separate app
settings and no installed models. Own-window screenshots were reviewed and both
test processes closed normally. This does not verify actual-model warm-up/synthesis.

Native testing found incorrect `WidgetInfo::labeled` enabled arguments in shared
widgets: buttons used `false`, and navigation/tabs/cards used selection state.
They now report `response.enabled()` plus separate selection metadata, covered by
headless and native tests. No layout/style replacement was made.

After the native-model/scaling continuation: **132 Rust tests pass**, **1 explicit
profiling test is ignored by normal CI**, and **26 Python tests pass**. Five core
regressions compare streaming hybrid retrieval against a materialized reference,
including filters/citations, ties, fallback limits and malformed/stale vectors.
Three app regressions cover native query `SetValue` edits that egui 0.33 ignored.

Native actual-model tests verified existing 4B embedding/0.6B reranker warm-up,
router/child reuse, navigation while loading and exit cleanup. Synthetic core
profiling reduced median 10,000-vector debug retrieval from 3640.7 to 905.2 ms and
test-process peak working set from 147.82 to 13.79 MiB. Native 100-book probes also
pass; 1000 distinct topics still cost ~15.6 s to build. These are smoke observations,
not performance thresholds or new model-quality evidence; `docs/PERFORMANCE.md`
records scope, artifacts and reproduction. No real-vault changes or downloads.

Catalog/GPU-tag continuation: **152 Rust pass**, **2 explicit profiling/installed-
model probes ignored by normal CI but exercised locally**, **26 Python pass**.
Catalog matcher/distance/carry-over equivalence tests preserve canonical groups,
Unicode, references and non-transitive behavior; 1,000-topic build improves
15,638 → 205.6 ms, rebuild 215.2 ms. Controlled grouping can cancel mid-work.

Semantic candidates use fresh GPU model evidence, not automatic labels/index
writes. Tests cover vector validation, history/schema isolation, writer locking,
data drift, stale approval, parent suppression and old CLI compatibility. Actual
GPU/native checks recovered five synthetic topic passages where rules found none,
preserved rejection and displayed provenance/citations in Review. A raw 0.55
cosine cutoff incorrectly discarded valid matches and was removed as a default.
These are small discovery checks, not certified production precision/best-model
comparisons; quality remains the priority over latency/model size.

An end-to-end `lore rescan`, `lore list --json`, `lore export` and `lore import`
roundtrip was run against the local fixture vault. A real 24-page scanned
English textbook was imported with OCR: 41 units, printed-page offset detection,
a health report and 10 gold questions (keyword recall@5 1.00, MRR 1.00). The
complete 252-page scan was then processed again with `deu+eng`, UTF-8 TSV and
preserved column order, including two-column exercise pages: 673,603
characters, 460 units, 250 printed pages, 0 oversized units, 0 mojibake and 0
raw TSV rows. The 16-question full-book
keyword set covers all four units and the grammar file and scores recall@5
1.00, recall@10 1.00 and MRR 0.95. Two full-page photo pages (10/11) correctly
produce no OCR text; their page images remain.
Native keyword/catalog and embedding/reranker runtime are verified in isolation;
helper/vision/synthesis and the complete metadata dialog remain unverified. Earlier
gold-set measurements are unchanged; no download or model-quality comparison ran.
