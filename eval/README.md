# Regression eval sets

These JSONL files are portable retrieval-regression sets (queries, book slugs
and expected scan pages/sections only — no book text). Copy them into
`<vault>/eval/` or pass them explicitly:

```bash
python3 scripts/eval_gate.py --vault /path/to/vault \
  --file eval/english-materials.jsonl \
  --modes keyword,keyword-rerank,hybrid,hybrid-rerank \
  --min-recall 0.95 --min-mrr 0.90 --min-negative-accuracy 0.9
```

| File | Vault | Queries | Pos / Neg | What it covers |
|---|---|---:|---:|---|
| `german-entdecken-40.jsonl` | German history textbook (`entdecken-und-verstehen-9-10`) | 40 | 37 / 3 | Natural-language history questions, task pages, front-matter negatives |
| `german-history-extra-80.jsonl` | German history textbook | 80 | 70 / 10 | Additional real chapter queries (Cold War, EU, USA, youth, migration, Nazi era, Middle East) + 10 hard near-miss negatives |
| `english-materials.jsonl` | English materials vault (textbook excerpt, worksheets, answer keys, slides, handout) | 61 | 47 / 14 | Slides, worksheet/key tasks, handout, excerpt poetry/opinion writing, 14 negatives (4 cross-subject + 10 hard near-miss) |
| `worksheet-passive-voice-3.jsonl` | `vault4` (`the_passive_voice_3` worksheet + key) | 9 | 7 / 2 | Per-task worksheet and answer-key queries |
| `speaker-notes.jsonl` | Slides deck copy with injected speaker notes (`the-will-future-slides-notes`) | 4 | 3 / 1 | PPTX speaker notes indexed with their slide |
| `multi-book-competition.jsonl` (extended) | English materials vault (`vault2`) | 18 | 18 / 0 | Optional `"unscoped": true` queries: searches all books while keeping expected book/pages as gold; measures cross-material competition |

Total core gate: **194 queries** (164 positive, 30 negative) across the five core
suites; the extended multi-book competition suite adds **18** query-API cases
(not counted in the 150–200 core target). The 20 hard near-miss negatives were
added from the deep-research recommendation to stress same-subject/wrong-era
and wrong-grammar-topic cases.

## Measured baseline (2026-12-29)

German textbook (37 pos / 3 neg):

| Mode | Recall@5 | MRR | Negatives |
|---|---:|---:|---:|
| keyword | 0.9730 | 0.9459 | 1/3 |
| hybrid | 1.0000 | 0.9595 | 1/3 |
| keyword-rerank | 1.0000 | 0.9730 | 3/3 |
| hybrid-rerank | 1.0000 | 0.9865 | 3/3 |

### German history extra 80 (`eval/german-history-extra-80.jsonl`, 70 pos / 10 hard neg)

| Mode | Recall@5 | MRR | Negatives |
|---|---:|---:|---:|
| keyword | 1.0000 | 0.9088 | 2/10 |
| keyword + rerank | 1.0000 | 0.9536 | 10/10 |
| hybrid | 0.9857 | 0.9595 | 2/10 |
| hybrid + rerank | 1.0000 | 0.9536 | 10/10 |

### English materials (47 pos / 14 neg: 4 cross-subject + 10 hard near-miss)

| Mode | Recall@5 | MRR | Negatives |
|---|---:|---:|---:|
| keyword | 1.0000 | 0.9379 | 9/14 |
| hybrid | 1.0000 | 0.9787 | 9/14 |
| keyword-rerank | 1.0000 | 0.9787 | 12/14 (4/4 + 8/10 hard) |
| hybrid-rerank | 1.0000 | 0.9787 | 12/14 (4/4 + 8/10 hard) |

Hard-negative observations (2026-12-29, updated): the 10 English hard
near-misses are rejected 8/10 after rerank; remaining failures are wrong-tense
passive queries (`past perfect continuous passive worksheet`, `passive voice
past perfect exercises`). The German hard-negative set initially rejected
5/10; five of those “failures” were **mislabeled** — the book’s timeline
appendix (scan pp. 228–233) has sections literally titled “Der Erste
Weltkrieg”, “Weimarer Republik”, “Französische Revolution/Napoleon” and a
Luther entry, and page 184 discusses the Dreißigjährige Krieg. Those five were
replaced with genuinely absent near-miss topics (Peloponnesian War, Crimean
War, Paris Commune, Johannes Calvin, Boxer Rebellion). German hard negatives
are now rejected **10/10 after rerank** (2/10 keyword/hybrid without rerank).
Do not tune thresholds on the 40-query set alone.

### Extended multi-book competition (`eval/multi-book-competition.jsonl`, 18 pos, `"unscoped": true`)

| Mode | Recall@5 | MRR | Notes |
|---|---:|---:|---|
| keyword | 0.9444 | 0.8250 | cross-book distractors crowd top 10 |
| hybrid | 0.9444 | 0.8333 | one target missing from top 10 |
| keyword + rerank | 1.0000 | 0.8333 | 0.8194 before book-diversity decay |
| hybrid + rerank | 1.0000 | 0.8333 | 0.8194 before book-diversity decay |

Book-diversity decay (`1.0 / 0.92 / 0.85 / 0.80` after reranking, only when
multiple books are present) improved rerank MRR `0.8194 → 0.8333` with no
effect on book-scoped suites. Remaining misses are real cross-material
competition: answer-key chunks outranking worksheet task chunks for the same
sentence, and ambiguous “will future” queries matching multiple slides/handout
pages.

Threshold diagnostics added 2026-12-29: every `lore eval --json` result now
includes optional `top_score` and `top_dense_score` fields for the first
returned hit (omitted when no hit). Measured data shows rerank floors cannot
safely reject the hard misses: leaked German negatives score 0.128–0.986 while
the lowest positive top score is 0.206 (“Was war die NATO?”, rank 2); English
leaked hard negatives score 0.728/0.996 vs lowest positive 0.763. Dense-floor
A/B on hybrid no-rerank: 0.40 dropped English negatives 9/14 → 8/14, 0.50 was
identical to 0.45, so 0.45 stays. DBSF and query-adaptive fusion also regressed
German metrics and were reverted.

Reranker document window history: at the previous 2000-character cap,
`keyword-rerank` missed two worksheet queries (`photography club will clothe
and primp guests`, `social studies students news programme text`) with zero
hits because the matching task text sat past character 2000 and scored ~0.0005
after truncation while the solution chunk scored ~0.97. Raising
`MAX_DOCUMENT_CHARS` to 4000 fixed both queries and improved rerank MRR on both
the German (keyword-rerank 0.9640→0.9730, hybrid-rerank 0.9820→0.9865) and
English (keyword-rerank 0.9362→0.9787) suites while keeping all negatives
rejected.

Worksheet pair (7 pos / 2 neg): recall@5 1.0 and MRR 1.0 in all four modes.
Speaker-notes set (3 pos / 1 neg): recall@5 1.0, MRR 1.0, negative 1/1
(keyword mode).

### Cold generalization smoke suite (Priority A, 2026-12-29)

Three additional JSONL files cover openly licensed unseen-publisher material.
Unlike the suites above, they are not tied to a private vault; rebuild the
fixtures with `scripts/build_cold_smoke_fixtures.py` and ingest them with the
titles listed in [docs/COLD_SMOKE_2026-12-29.md](../docs/COLD_SMOKE_2026-12-29.md).

| File | Archetype | Pos / Neg | Books |
|---|---|---:|---|
| `cold-smoke-grammar.jsonl` | German-published English grammar worksheets | 21 / 7 | `cold-smoke-english-grammar-worksheets` |
| `cold-smoke-stem.jsonl` | OpenStax Physics + Serlo Analysis Eins | 20 / 7 | `college-physics-sample`, `analysis-eins-sample` |
| `cold-smoke-scans.jsonl` | Degraded/rotated scans of those sources | 20 / 7 | `messy-scanned-worksheets` |

Total: 82 queries (61 positive, 21 hard negative). Baseline at commit
`b9535b8`:

| Mode | Recall@5 | Recall@10 | MRR | Negatives |
|---|---:|---:|---:|---:|
| keyword | 0.9836 | 1.0000 | 0.9699 | 4/21 |
| keyword + rerank | 1.0000 | 1.0000 | 0.9713 | 17/21 |
| hybrid | 1.0000 | 1.0000 | 0.9617 | 3/21 |
| hybrid + rerank | 1.0000 | 1.0000 | 0.9713 | 15/21 |

The study also records ingest telemetry, health/rescue triage, CER/WER,
reading-order and formula probes, and tagged failures in
`docs/cold-smoke-2026-12-29/`. Extraction metrics are reproducible with
`scripts/cold_smoke_extraction_metrics.py`.
