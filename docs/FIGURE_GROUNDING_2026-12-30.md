# Figure grounding prompt A/B (Qwen3-VL 8B) and `media_fts` recall check

Date: 2026-12-30 · Base commit: `7f6b369` · Real vault untouched; all figures
were copied to `/tmp/lore-roadmap/figures/`.

## Prompt audit

Old `caption_prompt` and `media_description_prompt` (`enrich.rs`):

- free-form 2–4 sentence output; mixed "what to describe" with "what a teacher
  could use it for" and had no explicit `Visible text` transcription field;
- caption prompt said "describe only what is visible" but did not tell the
  model to leave blurry/tiny/ambiguous map and legend labels unreadable, and
  had no rule against identifying people/events not visibly labelled;
- media prompt had a no-invent-picture/artwork/person rule but still allowed
  broad interpretive prose ("what the images show", background uses);
- max tokens were `180` (caption) and `220` (media).

New prompts (implemented in `crates/lore-extract/src/enrich.rs`) require three
short labelled lines — **Inventory / Visible text / Search use** — with exact
legible text transcription, an explicit "never guess or complete it" rule for
blurry/tiny (including 6 pt map/legend) text, a no-invented-background /
identities / consequences / symbolism rule, and concise search-use wording.
Completion budgets are raised from the old production `180` (caption) and
`220` (media) to `512` and `600` because dense map legends legitimately
transcribe into hundreds of tokens. During exploration the first new-prompt
run used exploratory caps of `240`/`280`, where `fig02` hit
`finish_reason=length` (which production `parse_completion` rejects); the
verified production budgets are `512`/`600`.

## A/B setup

- **Model:** Qwen3-VL 8B Instruct Q4_K_M + F16 mmproj (verified catalog
  artifact), llama.cpp b13171, `-c 16384 -ngl 99 --cache-type-k q8_0
  --cache-type-v q8_0 --flash-attn on --jinja --reasoning off`, temperature
  `0.1`, `enable_thinking=false`.
- **Figures (8 real textbook figures):** Vienna 1529 map; Germany partition
  map (1937/1945 zones); *The Rock* cartoon; *Entwurf für ein Siegerdenkmal*
  cartoon; water polarity diagram; fluid mosaic membrane diagram; Plan of a
  Slave Ship diagram; Saxony occupation map.
- **Protocol:** identical figure bytes and metadata for old vs new prompt;
  each figure run through both `caption_prompt` (no source caption) and
  `media_description_prompt` (source caption included). Deterministic seed=0,
  single request per variant, serialized.
- **Scoring:** manifest of visible labels/captions and explicit
  hallucination traps (invented names, dates, labels, speech, identities,
  numerical facts) authored from the source images/captions before the A/B.

## Results

| Figure | Type | Caption old → new chars (time) | Media old → new chars (time) | Grounding change |
|---|---|---|---|---|
| fig01 Vienna 1529 | historical map | 368 → 609 (11.3 → 13.8 s) | 631 → 744 (14.0 → 16.1 s) | Old media invented map labels `Vogel` / `St. Peter`; old caption guessed "15th century" and small German labels. New avoids invented labels/dates and prints caption in media. **Residual:** new caption calls the map "Political cartoon". |
| fig02 Germany partition | historical map | 460 → 1354 (12.3 → 26.8 s) | 526 → 1163 (14.7 → 24.1 s) | Old caption misread the 1860–2010 timeline as border dates; old media guessed zone colors. New transcribes title/legend/axis and scale exactly. Needs 512/600 production tokens; the exploratory new-prompt 240/280 caps truncated (`length`). |
| fig03 *The Rock* | political cartoon | 485 → 379 (8.0 → 6.2 s) | 671 → 445 (8.6 → 6.6 s) | Old invented glasses/moustache/angry expressions, "Third Reich" and "Nazi ideology" caption, and media "Mount Rushmore"/"Allied powers post-war negotiations". New keeps only visible three men, `COMPLETE AGREEMENT`, swastika, birds. |
| fig04 *Siegerdenkmal* | political cartoon | 351 → 368 (6.3 → 5.1 s) | 504 → 540 (9.1 → 8.5 s) | Old caption framed it as "medieval knight culture"; new identifies a political cartoon and uses exact caption in media. Both still misread the partly legible signature (`R. Rilin`/`R. Rill`). |
| fig05 water polarity | diagram | 447 → 490 (6.0 → 7.7 s) | 546 → 756 (7.5 → 9.7 s) | Parity/higher exactness: new lists `Hydrogen Bond`, `Polar Covalent Bonds`, δ+/δ− and uses caption; no invented values. |
| fig06 fluid mosaic | diagram | 426 → 556 (8.8 → 11.4 s) | 522 → 626 (10.0 → 11.9 s) | New lists all visible labels and caption; removes old "interspersed for stability" functional inference. |
| fig07 slave ship plan | historical diagram | 502 → 436 (8.8 → 8.8 s) | 507 → 636 (8.8 → 11.3 s) | New transcribes `FIG. IV`, `FIG. V`, `Store Room`, letters A–I and caption; old media stopped at A–H. |
| fig08 Saxony zones | historical map | 385 → 563 (9.1 → 11.4 s) | 459 → 438 (10.8 → 9.8 s) | Old media invented "im Jahr 1945"; new avoids the year and transcribes exact zone legend + scale. New caption's Search use still says "early Cold War" (minor interpretive phrasing, no invented date). |

- **Completion status:** old and new outputs all ended with
  `finish_reason=stop` except fig02 under the exploratory new-prompt 240/280
  caps, which ended `length` and was rerun at the production 512/600 budgets
  with `stop`. The other seven new variants already stopped naturally below
  240/280, so the higher caps leave them unchanged. No empty outputs; no
  generation loop; temperature 0.1.
- **Length/latency cost:** caption 3,424 → 4,755 chars (+38.9%, includes the
  1,354-char fig02 transcription) and 70.5 → 91.2 s total across 8 figures
  (+20.7 s, ~2.6 s/figure); media 4,366 → 5,348 chars (+22.5%) and 83.4 →
  97.9 s (+14.6 s, ~1.8 s/figure). This is optional `media-describe` work, not
  search latency.
- **Hallucination/trap audit:** new prompts avoid or remove the explicitly
  planted traps on 7/8 figures (fig02 timeline misinterpretation, fig03
  identities/Mount Rushmore, fig04 medieval framing, fig08 invented year,
  fig01 invented map labels/dates, fig05–07 exact labels/captions), with minor
  residual misclassification/signature/interpretive wording noted above. Old
  outputs missed or violated traps on fig01, fig02, fig03, fig04 and fig08.
- **Recall / evidence:** no visible caption or label was lost; new outputs
  include more exact visible text (fig02 legend/axis, fig06 labels, fig07 A–I,
  fig08 legend/scale). Figure images/captions themselves are unchanged.

## `media_fts` recall check (temp vaults, read-only)

Queried with each figure's caption/visible-label terms (`--no-rerank`,
`--limit 10`). All **8/8** returned the expected figure as `media_hit` rank 1
and the corresponding body/passage hit with a media descriptor:

| Figure | Expected page | Media hit rank | Match source |
|---|---:|---:|---|
| Vienna 1529 map | 3 | 1 | `figure_caption` |
| Germany partition map | 10 | 1 | `figure_caption` |
| *The Rock* | 33 | 1 | `figure_caption` |
| *Siegerdenkmal* | 33 | 1 | `figure_caption` |
| Water polarity | 5 | 1 | `figure_label` |
| Fluid mosaic | 6 | 1 | `figure_label` |
| Slave ship plan | 4 | 1 | `figure_label` |
| Saxony zones | 14 | 1 | `figure_label` |

`scripts/smoke_media.py --exe target/release/lore --out /tmp/lore-roadmap/media-smoke`:
**2 materials / 3 images / 1 table / 1 unit with context / master files
unchanged** (source-media protocol and byte integrity).

## Go/No-Go

**Go** for the grounded prompts and the raised completion budgets in
`lore-extract/src/enrich.rs` (caption 512, media 600); **no change** to
`media_fts`, retrieval, indexing or default model selection. The new prompts
clearly reduce invented identities/dates/labels and preserve visible-label
recall, at the cost of longer optional description generations. Descriptions
remain unreviewed drafts until approved, so `media_fts` continues to index
only trusted captions/labels and reviewed overlays.
