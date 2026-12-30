# Selective 0.6B → 4B reranker cascade and hard-negative audit

Date: 2026-12-30 · Base commit: `b7bf926` · Real vault read-only; all work on
temporary vault copies under `/tmp/lore-roadmap/`; **no production code
changed**.

## Question

Earlier English 61-query work showed the verified Qwen3-Reranker 4B
(`Qwen3-Reranker-4B-Q4_K_M.gguf`, SHA-256 `2a693b22…`) improving MRR
`0.9787 → 0.9894` but running several times slower; the remaining leaks were
hard grammar negatives. This audit measures whether a selective cascade — 0.6B
scores the candidate pool, then 4B re-scores the 0.6B top-10 (top-30/10) — fixes
the hard negatives, and what latency/RSS it costs.

## Setup

- **Hard-negative corpus (11 queries × keyword/hybrid = 22 runs):** English
  Core leaks (`past perfect continuous passive worksheet`, `passive voice past
  perfect exercises`), Cold-Smoke grammar/scans leaks (`future perfect passive
  worksheet`, `reported speech indirect questions exercises`, `gerund and
  infinitive verb patterns`, `irregular verbs table go went gone`,
  `vollständige Induktion Beweis`), and Sealed-Holdout leaks (`future perfect
  passive worksheet`, `gerund and infinitive verb patterns`, `passive voice
  present perfect exercises`).
- Candidate pools came from the release CLI (`lore search --limit 30`, with and
  without `--hybrid`, `--no-rerank` for FTS/fused/dense ranks; default 0.6B for
  the CLI ranks). 4B scores were produced directly by the verified 4B
  `llama-server --rerank --pooling rank` on the same `lore_core::rerank::document`
  passages (4000-char cap, section/title/kind prefix) for the top-8 candidates,
  with canary `Paris` 0.99 vs unrelated ~2e-6. Floor is the production
  `MIN_RERANK_SCORE = 0.05`.
- 4B server: `-c 8192 -ngl 99 --cache-type-k f16 --cache-type-v f16 -b 2048 -ub 2048 --cache-ram 0 --rerank --pooling rank`.

## Result summary

**No-Go for a default or always-on cascade; no code change.**

- **4B does not solve the hard negatives.** It leaves the English Core leaks
  high (`past perfect continuous passive` **0.6134**, `passive voice past
  perfect` **0.9636–0.9637**), leaves Cold-Smoke `future perfect passive` high
  (`0.909` grammar, `0.9231` scans), and does not reliably reject Sealed-Holdout
  `passive voice present perfect exercises` in the top-10 cascade (`0.0779` on
  one positive retrieval pool; the 0.6B top-1 candidate in the hybrid leak
  scored `0.0011`, but scaling is query-dependent). It only cleanly rejects the
  Sealed `future perfect passive worksheet` (`0.0424 < 0.05`) and `gerund and
  infinitive` (`0.0013` hybrid; 0.6B itself already rejected keyword).
- **Escalating on an already-rejected query is risky:** when 0.6B returned zero
  candidates, forcing 4B on the fused top-8 produced scores above 0.05 (up to
  `0.1079`), so a cascade must stop when 0.6B abstains rather than pass fused
  hits to 4B.
- **Latency:** on 30 candidates from the sealed vault, warm 0.6B top-30 took
  **1.85–2.86 s** and 4B top-10 added **3.38–5.77 s** (cascade total
  **5.22–7.96 s** per query) on a 72-chunk vault. Full CLI cold search: 0.6B
  **5.26 s** vs 4B **19.1 s** for one query. Across the 22 diagnostic runs, 4B
  top-8 mean **2.78 s**, median **1.93 s**, max **7.26 s**.
- **Memory (`mem_bench.py`):** 0.6B hybrid search peak **4,842.4 MB** (≤5,500
  PASS); 4B hybrid search peak **6,842.2 MB**; simulated warm cascade with
  embedder + 0.6B + 4B resident **8,177.0 MB** (≤8,500 optional budget PASS,
  but above the 5,500 MB normal search budget). Both rerankers resident would
  be optional only.
- **Verdict:** hard-negative leaks remain a model/evidence problem, not a
  threshold or cascade problem. Keep `qwen3-reranker-0.6b-q8` as default; keep
  verified 4B as opt-in only. Do not raise thresholds from this suite alone.

## All 22 diagnostic runs (compact)

| Suite | Query | Mode | 0.6B returned | 0.6B top | 4B best top-8 | 4B pages | 4B top-8 s |
|---|---|---|---:|---:|---:|---|---:|
| english-core | past perfect continuous passive worksheet | keyword | 2 | 0.7283 | 0.6134 | 3 | 1.919 |
| english-core | past perfect continuous passive worksheet | hybrid | 2 | 0.7288 | 0.6134 | 3 | 1.947 |
| english-core | passive voice past perfect exercises | keyword | 5 | 0.9963 | 0.9636 | 1-2 | 4.452 |
| english-core | passive voice past perfect exercises | hybrid | 5 | 0.9963 | 0.9637 | 1-2 | 4.482 |
| cold-grammar | future perfect passive worksheet | keyword | 1 | 0.9753 | 0.9090 | 1 | 0.846 |
| cold-grammar | future perfect passive worksheet | hybrid | 1 | 0.9753 | 0.9090 | 1 | 0.876 |
| cold-grammar | reported speech indirect questions exercises | keyword | 0 | — | 0.0047 | 4 | 0.422 |
| cold-grammar | reported speech indirect questions exercises | hybrid | 0 | — | 0.0047 | 4 | 0.441 |
| cold-grammar | gerund and infinitive verb patterns | keyword | 1 | 0.1878 | 0.0000 | 10 | 0.636 |
| cold-grammar | gerund and infinitive verb patterns | hybrid | 1 | 0.1878 | 0.0000 | 10 | 0.646 |
| cold-grammar | irregular verbs table go went gone | keyword | 0 | — | 0.0139 | 4 | 7.256 |
| cold-grammar | irregular verbs table go went gone | hybrid | 0 | — | 0.0139 | 4 | 7.216 |
| cold-scans | future perfect passive worksheet | keyword | 1 | 0.9301 | 0.9231 | 1 | 0.777 |
| cold-scans | future perfect passive worksheet | hybrid | 1 | 0.9301 | 0.9231 | 1 | 0.795 |
| cold-scans | vollständige Induktion Beweis | keyword | 0 | — | 0.0107 | 11 | 6.172 |
| cold-scans | vollständige Induktion Beweis | hybrid | 0 | — | 0.0106 | 11 | 6.187 |
| sealed-holdout | future perfect passive worksheet | keyword | 8 | 0.4498 | 0.0424 | 2 | 2.728 |
| sealed-holdout | future perfect passive worksheet | hybrid | 8 | 0.4498 | 0.0424 | 2 | 2.742 |
| sealed-holdout | gerund and infinitive verb patterns | keyword | 0 | — | 0.0008 | 5-6 | 4.849 |
| sealed-holdout | gerund and infinitive verb patterns | hybrid | 1 | 0.0666 | 0.0013 | 1 | 1.013 |
| sealed-holdout | passive voice present perfect exercises | keyword | 0 | — | 0.1079 | 6 | 4.414 |
| sealed-holdout | passive voice present perfect exercises | hybrid | 1 | 0.0514 | 0.0011 | 2 | 0.304 |

## Detailed top-5 diagnostic tables (leaked queries)

Ranks are from the 0.6B-returned order; `Fused` is the no-rerank (keyword/FTS
or hybrid RRF) rank and `Dense` is the dense-score rank (`—` when keyword-only).
For rows where 0.6B returned 0, the table is omitted and the fused 4B score is
reported in prose only.

#### english-core — `past perfect continuous passive worksheet`

**keyword** (0.6B returned 2; 4B best on top-8 = **0.6134** page 3; 4B top-8 1.919 s)

| 0.6B rank | Chunk pages | Section | FTS rank | Fused rank | Dense rank | 0.6B | 4B | Snippet |
|---:|---|---|---:|---:|---:|---:|---:|---|
| 1 | 1-2 | From active to passive: | 2 | 2 | None | 0.7283 | 0.4532 | From active to «passive»:  Tense of the verb? → form of to |
| 2 | 3 | From active to passive: | 4 | 4 | None | 0.171 | 0.6134 | / · / The art course had already painted teachers with the |

**hybrid** (0.6B returned 2; 4B best on top-8 = **0.6134** page 3; 4B top-8 1.947 s)

| 0.6B rank | Chunk pages | Section | FTS rank | Fused rank | Dense rank | 0.6B | 4B | Snippet |
|---:|---|---|---:|---:|---:|---:|---:|---|
| 1 | 1-2 | From active to passive: | 2 | 1 | 1 | 0.7288 | 0.4532 | From active to «passive»:  Tense of the verb? → form of to |
| 2 | 3 | From active to passive: | 4 | 3 | 2 | 0.1725 | 0.6134 | / · / The art course had already painted teachers with the |


#### english-core — `passive voice past perfect exercises`

**keyword** (0.6B returned 5; 4B best on top-8 = **0.9636** page 1-2; 4B top-8 4.452 s)

| 0.6B rank | Chunk pages | Section | FTS rank | Fused rank | Dense rank | 0.6B | 4B | Snippet |
|---:|---|---|---:|---:|---:|---:|---:|---|
| 1 | 3 | From active to passive: | 2 | 2 | None | 0.9963 | 0.9521 |  … as a quiz in all the corridors. / / --- / --- / --- / / |
| 2 | 1-2 | From active to passive: | 3 | 3 | None | 0.9952 | 0.9636 | From active to «passive»:  Tense of the verb? → form of to |
| 3 | 5 | From active to passive: | 4 | 4 | None | 0.985 | 0.8564 | · The guests …................................. and ...... |
| 4 | 4-5 | From active to passive: | 5 | 5 | None | 0.9558 | 0.8234 | · The chemistry course welcomes the guests. At the main en |
| 5 | 1 | The passive voice - Mixed tenses | 1 | 1 | None | 0.9374 | 0.7339 | The «passive» «voice» - Mixed tenses - End of school year  |

**hybrid** (0.6B returned 5; 4B best on top-8 = **0.9637** page 1-2; 4B top-8 4.482 s)

| 0.6B rank | Chunk pages | Section | FTS rank | Fused rank | Dense rank | 0.6B | 4B | Snippet |
|---:|---|---|---:|---:|---:|---:|---:|---|
| 1 | 3 | From active to passive: | 2 | 3 | 2 | 0.9963 | 0.9524 |  … as a quiz in all the corridors. / / --- / --- / --- / / |
| 2 | 1-2 | From active to passive: | 3 | 2 | 1 | 0.9952 | 0.9637 | From active to «passive»:  Tense of the verb? → form of to |
| 3 | 5 | From active to passive: | 4 | 4 | 4 | 0.9848 | 0.8561 | · The guests …................................. and ...... |
| 4 | 4-5 | From active to passive: | 5 | 5 | 5 | 0.9558 | 0.8232 | · The chemistry course welcomes the guests. At the main en |
| 5 | 1 | The passive voice - Mixed tenses | 1 | 1 | 3 | 0.9373 | 0.7339 | The «passive» «voice» - Mixed tenses - End of school year  |


#### cold-grammar — `future perfect passive worksheet`

**keyword** (0.6B returned 1; 4B best on top-8 = **0.909** page 1; 4B top-8 0.846 s)

| 0.6B rank | Chunk pages | Section | FTS rank | Fused rank | Dense rank | 0.6B | 4B | Snippet |
|---:|---|---|---:|---:|---:|---:|---:|---|
| 1 | 1 | Das Passiv in allen Zeiten | 1 | 1 | None | 0.9753 | 0.909 |  … Diese Bestandteile sind unten kursiv markiert.  / will- |

**hybrid** (0.6B returned 1; 4B best on top-8 = **0.909** page 1; 4B top-8 0.876 s)

| 0.6B rank | Chunk pages | Section | FTS rank | Fused rank | Dense rank | 0.6B | 4B | Snippet |
|---:|---|---|---:|---:|---:|---:|---:|---|
| 1 | 1 | Das Passiv in allen Zeiten | 1 | 1 | None | 0.9753 | 0.909 |  … Diese Bestandteile sind unten kursiv markiert.  / will- |


#### cold-scans — `future perfect passive worksheet`

**keyword** (0.6B returned 1; 4B best on top-8 = **0.9231** page 1; 4B top-8 0.777 s)

| 0.6B rank | Chunk pages | Section | FTS rank | Fused rank | Dense rank | 0.6B | 4B | Snippet |
|---:|---|---|---:|---:|---:|---:|---:|---|
| 1 | 1 | Das Passiv in allen Zeiten | 1 | 1 | None | 0.9301 | 0.9231 |  … will-«future»  going-to-«future»  Modalverb  simple pre |

**hybrid** (0.6B returned 1; 4B best on top-8 = **0.9231** page 1; 4B top-8 0.795 s)

| 0.6B rank | Chunk pages | Section | FTS rank | Fused rank | Dense rank | 0.6B | 4B | Snippet |
|---:|---|---|---:|---:|---:|---:|---:|---|
| 1 | 1 | Das Passiv in allen Zeiten | 1 | 1 | None | 0.9301 | 0.9231 |  … will-«future»  going-to-«future»  Modalverb  simple pre |


#### sealed-holdout — `future perfect passive worksheet`

**keyword** (0.6B returned 8; 4B best on top-8 = **0.0424** page 2; 4B top-8 2.728 s)

| 0.6B rank | Chunk pages | Section | FTS rank | Fused rank | Dense rank | 0.6B | 4B | Snippet |
|---:|---|---|---:|---:|---:|---:|---:|---|
| 1 | 2 | Test yourself - modals | 8 | 8 | None | 0.4498 | 0.0085 | 1. had to 2. was able to 3. didn't have to 4. weren't allo |
| 2 | 2 | Test yourself - modals | 1 | 1 | None | 0.209 | 0.016 | 1. Yesterday I __________________ (musste) stay at home. |
| 3 | 2 | Test yourself - modals | 9 | 9 | None | 0.1751 | 0.0099 | Test yourself - modals  Complete the sentences with forms  |
| 4 | 1 | How to use modals: Modalverben | 15 | 15 | None | 0.1192 | 0.0083 | How to use modals: Modalverben  Can, may, must, should sin |
| 5 | 2 | Test yourself - modals | 3 | 3 | None | 0.1106 | 0.0343 | 2. When she was three she _________________________ (konnt |

**hybrid** (0.6B returned 8; 4B best on top-8 = **0.0424** page 2; 4B top-8 2.742 s)

| 0.6B rank | Chunk pages | Section | FTS rank | Fused rank | Dense rank | 0.6B | 4B | Snippet |
|---:|---|---|---:|---:|---:|---:|---:|---|
| 1 | 2 | Test yourself - modals | 8 | 8 | 5 | 0.4498 | 0.0085 | 1. had to 2. was able to 3. didn't have to 4. weren't allo |
| 2 | 2 | Test yourself - modals | 1 | 7 | 13 | 0.2091 | 0.016 | 1. Yesterday I __________________ (musste) stay at home. |
| 3 | 2 | Test yourself - modals | 9 | 5 | 3 | 0.1749 | 0.0098 | Test yourself - modals  Complete the sentences with forms  |
| 4 | 1 | How to use modals: Modalverben | 15 | 15 | 12 | 0.1187 | 0.0083 | How to use modals: Modalverben  Can, may, must, should sin |
| 5 | 2 | Test yourself - modals | 3 | 3 | 8 | 0.1106 | 0.0343 | 2. When she was three she _________________________ (konnt |


#### sealed-holdout — `gerund and infinitive verb patterns`

**keyword**: 0.6B rejected all candidates (0 returned). For diagnostics only, 4B forced on the top-8 fused candidates scored up to 0.0008 (page 5-6, 4.849 s); an actual cascade stops and never escalates this mode.

**hybrid** (0.6B returned 1; 4B best on top-8 = **0.0013** page 1; 4B top-8 1.013 s)

| 0.6B rank | Chunk pages | Section | FTS rank | Fused rank | Dense rank | 0.6B | 4B | Snippet |
|---:|---|---|---:|---:|---:|---:|---:|---|
| 1 | 1 | How to use modals: Modalverben | None | 4 | 1 | 0.0666 | 0.0013 | How to use modals: Modalverben Can, may, must, should sind |


#### sealed-holdout — `passive voice present perfect exercises`

**keyword**: 0.6B rejected all candidates (0 returned). For diagnostics only, 4B forced on the top-8 fused candidates scored up to 0.1079 (page 6, 4.414 s); an actual cascade stops and never escalates this mode.

**hybrid** (0.6B returned 1; 4B best on top-8 = **0.0011** page 2; 4B top-8 0.304 s)

| 0.6B rank | Chunk pages | Section | FTS rank | Fused rank | Dense rank | 0.6B | 4B | Snippet |
|---:|---|---|---:|---:|---:|---:|---:|---|
| 1 | 2 | Test yourself - modals | None | 5 | 2 | 0.0514 | 0.0011 | Test yourself - modals Complete the sentences with forms o |

