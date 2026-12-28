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
| `english-materials.jsonl` | English materials vault (textbook excerpt, worksheets, answer keys, slides, handout) | 51 | 47 / 4 | Slides, worksheet/key tasks, handout, excerpt poetry/opinion writing, cross-subject negatives |
| `worksheet-passive-voice-3.jsonl` | `vault4` (`the_passive_voice_3` worksheet + key) | 9 | 7 / 2 | Per-task worksheet and answer-key queries |
| `speaker-notes.jsonl` | Slides deck copy with injected speaker notes (`the-will-future-slides-notes`) | 4 | 3 / 1 | PPTX speaker notes indexed with their slide |

## Measured baseline (2026-12-29)

German textbook (37 pos / 3 neg):

| Mode | Recall@5 | MRR | Negatives |
|---|---:|---:|---:|
| keyword | 0.9730 | 0.9459 | 1/3 |
| hybrid | 1.0000 | 0.9595 | 1/3 |
| keyword-rerank | 1.0000 | 0.9640 | 3/3 |
| hybrid-rerank | 1.0000 | 0.9820 | 3/3 |

English materials (47 pos / 4 neg):

| Mode | Recall@5 | MRR | Negatives |
|---|---:|---:|---:|
| keyword | 1.0000 | 0.9379 | 4/4 |
| hybrid | 1.0000 | 0.9787 | 4/4 |
| keyword-rerank | 0.9574 | 0.9362 | 4/4 |
| hybrid-rerank | 1.0000 | 0.9787 | 4/4 |

Note: the two `keyword-rerank` misses on the English set are the worksheet
queries `photography club will clothe and primp guests` and `social studies
students news programme text`; both return zero hits after the 0.05 reranker
abstention floor, while hybrid-rerank retrieves them at rank 1. This is the
kind of case the expanded corpus is meant to expose.

Worksheet pair (7 pos / 2 neg): recall@5 1.0 and MRR 1.0 in all four modes.
Speaker-notes set (3 pos / 1 neg): recall@5 1.0, MRR 1.0, negative 1/1
(keyword mode).
