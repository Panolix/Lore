# Sealed holdout 2026-12 — corpus, frozen spec and `--formula-loss` gate

Date: 2026-12-30 · Base commit: `99bfb46` · Real vault untouched; all ingest,
rescue and eval work ran on temporary vault copies under `/tmp/lore-roadmap/`.

This is the first truly unseen, multi-subject holdout outside Core-194,
Ext-18 and Dev-Cold. Its queries were authored and frozen in
[`eval/sealed-holdout-2026-12.jsonl`](../eval/sealed-holdout-2026-12.jsonl)
before any retrieval output was inspected. The corpus is rebuilt
reproducibly (without committing copyrighted binaries) by
[`scripts/build_sealed_holdout.py`](../scripts/build_sealed_holdout.py):

```bash
python scripts/build_sealed_holdout.py --out /tmp/lore-roadmap/holdout_pdfs
```

## Composition (24 pages, 5 books)

| Fixture / ingest title | Pages | Source and exact selection | Output SHA-256 |
|---|---:|---|---|
| `sealed-holdout-german-eu.pdf` · **Sealed Holdout German EU Institutions** | 6 | bpb *IzPB 366 Europäische Union* (2/2026) source pages **17, 19, 27, 28, 42, 48** — dense 2–3 column text on EU institutions/policy, subsidy/proportionality, Frontex/Schengen, photo captions (EASA drone, USB-C cable, Kaja Kallas), Charta pull-quote. No historical/Cold-War/DDR pages. | `859a637caad5f26486d98ba9dc065f7697a4eeeabaecc53836014a92bcd1c367` |
| `sealed-holdout-english-grammar.pdf` · **Sealed Holdout English Grammar Worksheets** | 6 | Lehrerfortbildung BW `310_sm_help_modals.pdf` pages **1–2** (modal table + cloze exercise with separate solutions) merged with `grammar_revision.pdf` pages **2–5** (lesson tables, differentiation notes, sentence snakes, worked example). | `c3ba6f9f5695610468c4fc0db503012875b0c713f4541a0c7398ce782f4f8966` |
| `sealed-holdout-english-humanities.pdf` · **Sealed Holdout English Humanities Science** | 6 | OpenStax *World History Vol. 2* pages **40, 41, 121, 200** (Key Terms, Assessments review questions, Vienna 1529 map + caption, Plan of a Slave Ship diagram + caption) merged with OpenStax *Biology 2e* pages **67, 152** (water polarity/Figure 2.13, plasma membrane/Fluid Mosaic Model). | `fae8c02e336da71191e4ed8307be347e87409d9782264a9de0bf189c3f58a0b9` |
| `sealed-holdout-stem-calculus.pdf` · **Sealed Holdout Calculus Formulas** | 3 | OpenStax *Calculus Vol. 1* pages **130, 260, 401** — born-digital limit theorem/Table 2.4–2.5, chain/power/trig derivative examples, applied optimization exercises. | `98cec9041478a39fb09e4517c7987d70a882c420f1cff1a375345afdf157c8ce` |
| `sealed-holdout-stem-scans.pdf` · **Sealed Holdout Scanned Calculus Formulas** | 3 | Deterministic 200 dpi image-only camera/scan degradation of OpenStax *Calculus Vol. 1* pages **131, 261, 400**: tilt `+1.6° / -1.9° / +1.25°`, linear illumination shadow `0.72..1.0`, radial vignette `0.10`, contrast `0.88`, Gaussian noise `σ=4.5` (seed `20261230`), blur `0.35`, JPEG q82. | `0a67c392e3fe7fc14a240fe819258919f0395cf645ea345ab7737bed11de4c25` |

Pinned source PDFs (SHA-256 verified by the builder before slicing):

| Source | URL | Source SHA-256 |
|---|---|---|
| bpb IzPB 366 Europäische Union | `https://www.bpb.de/system/files/dokument_pdf/BPB_IzpB_366_Europaeische_Union_gesamt_barr.pdf` | `57fc532ef43a2aa194a0d0fffb86d5f4d6ff42650dc6be8b3481eff62e13930f` |
| BW How to use modals | `https://lehrerfortbildung-bw.de/u_sprachlit/englisch/gym/bp2016/fb3/2_med/3_diff/5_modal/310_sm_help_modals.pdf` | `09b1b1aee48fe25abdf67e748501f51be8b953d403f7da9c5d8095dbe2c6bc3a` |
| BW Grammar revision | `https://lehrerfortbildung-bw.de/u_sprachlit/englisch/bs/6bg/6bg3/grammar/grammar_revision.pdf` | `496289c4be449f0aaf8e972a82e9d0f92acf2738e65e25d2e7f7d7cc4836d1dc` |
| OpenStax World History Vol. 2 | `https://assets.openstax.org/oscms-prodcms/media/documents/World_History_Volume_2-WEB.pdf` | `57be7ba027ed9f66d9e4594493f56e6a9028bd72c166e62dcd07e72a5266f948` |
| OpenStax Biology 2e | `https://assets.openstax.org/oscms-prodcms/media/documents/Biology-2e_-_WEB.pdf` | `4d1f413fd779f114838cdaeab7859dcb2922ca7529230d3bfd7d36a77b4e27b6` |
| OpenStax Calculus Vol. 1 | `https://assets.openstax.org/oscms-prodcms/media/documents/calculus-volume-1_-_WEB.pdf` | `7303513c1927b9b6d04d150502e769cc1821638a24c774e2f6bba82bf9875990` |

Licences: bpb and Lehrerfortbildung BW are free educational publications
(attribution recorded); OpenStax books are CC BY 4.0 (OpenStax, Rice
University). The full source PDFs are not committed; only selections and
SHA-256 values are pinned.

## Frozen query spec

`eval/sealed-holdout-2026-12.jsonl`: **48 queries (33 positive, 15 negative)**.

- German EU institutions 7 positive + 2 hard negatives (`Marshallplan`,
  `Europäische Bürgerinitiative`).
- Grammar/worksheets 8 positive (tables, cloze, separate solutions, worked
  example) + 7 hard grammar near-misses (`future perfect passive worksheet`,
  `reported speech`, `gerund/infinitive`, conditionals, relative clauses,
  `passive voice present perfect`, irregular verbs table).
- English humanities/science 8 positive (key terms, review questions, map
  caption, diagram caption, water polarity, fluid mosaic model, receptors) +
  3 hard negatives (photosynthesis, Treaty of Westphalia, DNA replication).
- Calculus formulas 5 positive + 1 hard negative (integration by parts).
- Scanned calculus formulas 5 positive + 2 hard negatives (Taylor series,
  Kepler's laws).

All queries were written before any holdout retrieval output was observed.

## Deterministic extraction/triage probes

Fixed token probes were taken from the visible source pages (normalised:
lowercase, NFKD minus/prime unification, whitespace/LaTeX delimiters stripped).
Per page `numeric` probes cover printed values/table numbers; `formula`
probes cover equations, derivatives, limit notation, expressions and diagram
captions.

| Book / page | Scalars (num) base → rescue | Formulas base → rescue | Total base → rescue | `formula_loss` flag |
|---|---:|---:|---:|---|
| Calculus p1 (limits, Table 2.4/2.5) | 5/5 → 5/5 | 7/7 → 7/7 | 1.0000 → 1.0000 | false (already retained) |
| Calculus p2 (chain/power/trig examples) | 6/7 → 7/7 | 1/8 → 8/8 | 0.4667 → 1.0000 | **true → rescued** |
| Calculus p3 (applied optimization) | 11/12 → 12/12 | 0/10 → 10/10 | 0.5000 → 1.0000 | **true → rescued** |
| Scanned Calculus p1 (oscillation/one-sided limits) | 4/4 → 4/4 | 0/6 → 6/6 | 0.4000 → 1.0000 | **true → rescued** |
| Scanned Calculus p2 (trig chain rule) | 4/4 → 4/4 | 2/7 → 7/7 | 0.5455 → 1.0000 | **true → rescued** |
| Scanned Calculus p3 (pulse/truck optimization) | 10/10 → 10/10 | 2/6 → 2/6 | 0.7500 → 0.7500 | false (unflagged limitation) |
| **All six pages** | **40/42 → 42/42** | **12/44 → 40/44** | **52/86 (0.6047) → 82/86 (0.9535)** (mean/page 0.6104 → 0.9583) | detection 4/6 = 66.7% |

- PaddleOCR-VL 1.8 BF16 via `lore rescue --formula-loss` rescued **4/4**
  flagged pages (2/2 born-digital, 2/2 scanned); peak RSS **2,340.7 MB**,
  44.8 s total (23.5 s scanned book + 20.6 s born-digital book, ~11 s/page).
- Unflagged pages: Calculus p1 already had full probe retention (100%), so it
  is a benign non-candidate; Scanned p3 remains a real recall limitation
  (formula probes 2/6, scalar probes 10/10) and is documented rather than
  hidden.
- Clean-page formula-loss false positives: **0/18 pages = 0.0%** on German EU
  (6), English grammar (6) and English humanities/science (6) — within the
  ≤3% gate. `lore rescue --dry-run --formula-loss` listed 0 clean candidates,
  and clean book `chunks.jsonl` files are byte-identical before/after rescue.
- German 260-page history (`entdecken-und-verstehen-9-10` in temp `vault_rs`):
  `formula_loss` flags **0/260 = 0.0%**; rescue candidate set unchanged at
  16 pages (existing clean-page FP 7/260 = 2.69% ≤3%).

## Retrieval on the sealed holdout (temp vault copies)

`eval_gate.py --file eval/sealed-holdout-2026-12.jsonl --modes keyword-rerank,hybrid-rerank`
run on baseline vs `lore rescue --formula-loss` (then re-embedded):

| Mode | Pos / Neg | Recall@5 | Recall@10 | MRR | NegAcc | vs baseline |
|---|---:|---:|---:|---:|---:|---|
| keyword-rerank baseline | 33 / 15 | 1.0000 | 1.0000 | 1.0000 | 0.9333 (14/15) | — |
| keyword-rerank rescued | 33 / 15 | 1.0000 | 1.0000 | 1.0000 | 0.9333 (14/15) | ΔRecall@5 0.0000, ΔMRR 0.0000 [0, 0], ΔNegAcc 0.0000 |
| hybrid-rerank baseline | 33 / 15 | 1.0000 | 1.0000 | 0.9848 | 0.8000 (12/15) | — |
| hybrid-rerank rescued | 33 / 15 | 1.0000 | 1.0000 | 0.9848 | 0.8000 (12/15) | ΔRecall@5 0.0000, ΔMRR 0.0000 [0, 0], ΔNegAcc 0.0000 |

Remaining sealed-holdout negative leaks (unchanged by rescue, all grammar):
`future perfect passive worksheet` leaks in both modes (top 0.4498, 8 hits
returned); hybrid also leaks `gerund and infinitive verb patterns` (0.0668)
and `passive voice present perfect exercises` (0.0514).

## Memory (16 GB M1 Pro, `scripts/mem_bench.py`)

| Phase | Command | Peak tree RSS | Budget | Result |
|---|---|---:|---:|---|
| Holdout ingest, 24 pages / 5 books (Docling 2.159.1 external) | `mem_bench.py -- bash /tmp/lore-roadmap/ingest_holdout.sh` | **3,519.2 MB** | 9,500 MB | PASS (53.4 s) |
| Formula-loss rescue, 4 pages (PaddleOCR-VL 1.8 BF16) | `lore rescue --formula-loss` | **2,340.7 MB** | 9,500 MB | PASS (44.8 s) |
| Hybrid rerank search (temp holdout vault) | `lore search "Vienna 1529 Ottoman siege map" --hybrid --json --limit 5` | **4,842.4 MB** | 5,500 MB | PASS (5.3 s) |

## Go/No-Go — `--formula-loss` promotion

**Go.** All gates passed:

1. Clean human/English/grammar holdout FP **0/18 = 0.0% ≤ 3%**.
2. Unseen STEM formula probe retention improved materially: total
   **0.6047 → 0.9535** (+0.3488), formulas **12/44 → 40/44**
   (+0.6364), scalars **40/42 → 42/42**; all 4 flagged pages rescued with
   PaddleOCR-VL 1.8 BF16, zero clean-page content changes.
3. German 260-page FP **0/260 formula-loss flags** and unchanged 16-page
   rescue set (existing clean FP 7/260 = 2.69% ≤ 3%).
4. Sealed holdout retrieval zero regression (all deltas 0.0000); Core-194 +
   Ext-18 gates zero regression (see `docs/FINDINGS_AND_EXPERIMENTS.md`).
5. Memory within budgets.

Promotion implemented: `lore rescue` now includes `formula_loss` candidates
by default (`--no-formula-loss` opts out; `--formula-loss` remains accepted for
compatibility). CLI/health/app rescue wrappers inherit the default. The
unflagged scanned-formula page (Scanned Calculus p3) is recorded as the known
triage recall limitation; no speculative detector was added.
