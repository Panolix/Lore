# Historical Lore handoff — 9 November 2026 (reliability checkpoint)

Archived after the native Office/image import continuation. Root `HANDOFF.md`
and `docs/PLAN_STATUS.md` are the current checkpoint and priorities.

## Read first

1. `docs/PRODUCT.md` — intended teacher/agent workflow and what each layer does.
2. `docs/STATUS.md` — current capabilities and verification.
3. `docs/PLAN_STATUS.md` — the single current backlog, including remaining audit work.
4. `docs/ARCHITECTURE.md` — implementation contracts.
5. `docs/EXTRACTION_BAKEOFF.md`, `docs/PERFORMANCE.md` — earlier measurements, not new results.

Historical handoffs and audit verification are in `docs/history/`. Do not treat
their old "uncommitted", "next bottleneck" or "not implemented" statements as current.

## Repository/checkpoint

- Branch: `main`; last published checkpoint at session start: `63daf95`.
- Delivery checkpoint: **Complete lesson filters and harden vault workflows**.
  Use `git log` for its hash; subsequent sessions may add smaller checkpoints.
- The user requests regular commits/pushes for coherent, tested Lore milestones,
  including matching documentation updates. Do not wait for the entire roadmap;
  exclude unrelated changes and private data, and never force-push.
- The session began with 12 modified source files and untracked `taxonomy.rs`.
  Those changes were preserved, completed and tested, not discarded.
- Do not commit publisher materials, the vault, rendered pages, model weights or logs.

## Product constraints and clarification

- GUI first for the teacher; CLI/stdio MCP for agents. No remote MCP or cloud service.
- Docling remains the availability-based default; existing per-book choices survive.
  The earlier section-label retrieval set is insufficient reason to override the
  user's Docling preference. Re-evaluate with passage/page-based lesson questions.
- Quality first; keep the selected Qwen3-Embedding 4B and reranking opt-in.
- Maps, graphics, tables and non-PDF materials are **required content coverage**,
  not optional niceties. The open implementation choice is whether visual
  interpretation happens in Lore or in a vision-capable consuming agent.
- Embeddings retrieve similar source passages; they do not create tags or summaries.
  Basic subject/grade/type metadata is required. Curriculum tags and summaries
  support filtering/navigation, but automatic generation should serve an actual
  agent workflow rather than become a mandatory import stage.
- Keep the compact sidebar/page-reader design. Do not replace it with a chat app.
- Do not rerun the real 252-page book merely to smoke-test code changes.

## Completed in this continuation

- Finished GUI/CLI/MCP approved curriculum/node filtering and taxonomy lookup.
  Filters select whole materials and are applied before top-k; they do not claim
  that every passage in an approved material teaches that node.
- Added GUI subject/grade/material-type filtering for lesson material selection;
  headless dropdown and keyword/hybrid scope tests cover English grade 7 worksheets.
- Finished evaluation negative cases, explicit scan/printed numbering and ranges,
  validated CLI gates, and the missing CLI test dependency.
- Startup preserves missing/failed remembered paths, uses no temporary fallback
  vault, propagates initialization errors instead of panicking, and offers recovery.
- Read-only background worker for material detail, Review and Health with stale
  result rejection. Corrupt inputs are errors/warnings, not empty content.
  Opening Health does not rewrite health.json; ingest/explicit CLI checks persist it.
- Material opening uses saved structure, not an English-only "Unit" heuristic.
  Imported unit-only bundles are readable without manufacturing source files.
- Bulk approvals require confirmation; embedding-only candidates stay individual-review.
- Proposal approvals journal `applying` before mutation and propagate finalization
  errors. Cooperating GUI/CLI writers lock proposals; incomplete applications cannot
  be blindly applied again and appear as recovery warnings in Review.
- Images decode on a bounded worker; textures have a 64 MiB LRU budget and a
  240-entry cap. File size/mtime changes invalidate failed/old previews; reload
  clears pending/cached state. Decode limits cap dimensions and allocations.
- Every catalog weight/projector is pinned to a repository commit and SHA-256.
  Download paths for the 4B reranker, PaddleOCR and Granite were corrected from
  live repository metadata. Each projector has a model-specific local filename.
  Existing ambiguous legacy projector files are never assigned or deleted automatically.
- Missing selected-model vectors explicitly fall back to keywords. Scale saves
  after pointer release; application logs/panic records persist locally; server
  API keys use OS randomness. CI audit publishing gets job-scoped checks permission.
- Import requires complete, safe checksums; copies/validates to staging before
  replacement, preserves nested files, taxonomy definitions and solution links,
  and restores original folders on handled post-swap failure.
- Documentation consolidated; full MIT text replaces the custom LICENSE pointer
  while `MIT OR Apache-2.0` remains the source-code license choice.

## Important limits

- No new model-quality, real-book OCR, classroom or native-window measurements
  were performed here. New download sources/hashes establish file identity, not
  reranker/template/vision quality. The expanded installed-model test remains ignored.
- Multi-folder import is not power-loss atomic. On handled rollback the master
  folders are restored, but the derived SQLite/vector cache may need `lore rescan`
  and re-embedding. Failed filesystem recovery preserves staging/backups for inspection.
- Bundle hashes detect corruption, not malicious re-signing by a bundle author.
  Re-export old unchecked bundles rather than silently accepting them.
- Review writes/bulk actions and Settings rescan still need further off-thread work;
  per-frame model stats/card layout and cross-process catalog locking remain open.
- Interrupted `applying` proposals require explicit inspection/recovery, not
  automatic retry. Full proposal/book/cache crash transactions are not claimed.
- Packaging/licensing and GitHub settings are not silently resolved by code changes.

## Next development slice

Prove the main workflow with a representative private set of English grade 7
books/worksheets: import → find passive-voice exercises → retrieve complete source
exercise and required graphic/table → cite correct material/printed/scan pages.
Include a diagram/map and an absent-topic question. See `docs/PLAN_STATUS.md` for
formats, visual access, exercise boundaries and targeted enrichment work.

## Local data baseline (unchanged)

- `vault/books/english-g-access-5-full`: 252 pages, 673,603 characters, 460 units,
  Tesseract extraction; preserve `structure.json`.
- `vault/eval/questions-full.jsonl`: 16 earlier questions; documented keyword
  r@5/MRR 1.00/0.95, hybrid 1.00/0.94. These numbers were not re-measured here.
- Qwen3-Embedding 4B; installed 0.6B reranker remains selected and opt-in.

## Verify safely

Latest verification: **193 Rust pass, 2 ignored; 26 Python pass**, formatting,
locked all-target clippy with `-D warnings`, and desktop build pass on Rust 1.94.1.
`target/debug/lore-app.exe` is rebuilt. No native GUI/GPU smoke was run for this
continuation; no normal CLI process was stopped or its executable rebuilt.

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build -p lore-app --locked
$env:PYTHONPATH = 'sidecar'
python -B -m unittest discover -s sidecar/lore_extract -p 'test_*.py'
```

Use synthetic/temp vaults for smoke tests and isolated model/config directories.
The normal tests do not require publisher PDFs or model downloads. Final test
results for this continuation are recorded in `docs/STATUS.md` and `docs/AUDIT_VERIFICATION.md`.
