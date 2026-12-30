# Lore findings and experiments log

Running chronological log for research and verification work. Newest entries
are at the top. Detailed reports remain in their own docs; this file records
what was tried, the measured outcome, and what it implies. All experiments run
on temporary vault copies; the real vault at
`/Users/pano/ownCloud/Vaults/LoreVault` is never modified.

## 2026-12-30 — Step 5: Final verification and roadmap close-out

**Status:** All roadmap steps executed; local commits only, **no push**; real vault read-only and untouched; `/tmp/lore-roadmap/` cleaned after saving numbers.

- **Commits:** `b7bf926` formula-loss rescue promotion + sealed holdout report/spec/builder; `7f6b369` selective 4B cascade hard-negative audit (log-only, No-Go); `c978035` figure grounding prompts + budgets (Go); `218f353` release bundle pin-sync audit (log-only, No-Go for unverified local lockfile edit); this close-out entry.
- **Verification:** `cargo fmt --all --check`, `git diff --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo build --release --locked`, `cargo test --workspace --locked` pass (**lore-app 91 passed +1 ignored, lore-cli 23, lore-core 384, lore-extract 56 +3 ignored, lore-infer 15; 569 passed, 0 failed**). Sidecar `python3 -B -m unittest discover -s sidecar/lore_extract -p 'test_*.py'`: **180 OK (4 skipped)**. `scripts/test_eval_gate.py` (3 tests), `scripts/test_mem_bench.py` (3 tests), `scripts/smoke_media.py` (2 materials / 3 images / 1 table / 1 unit with context), `scripts/check_release_consistency.py`: `release metadata consistent: v1.3.3`. `lore --version`: `lore 1.3.3`.
- **Eval gates (release binary):** Core-194 + Ext-18 zero regression — German 120 recall@5 1.0000, MRR 0.9603/0.9650, neg 1.0000, deltas 0.0000; English 61 recall@5 1.0000, MRR 0.9787 both, neg 0.8571, deltas 0.0000; worksheet 9 MRR 1.0000/neg 1.0000; speaker notes 4 MRR 1.0000/neg 1.0000; multi-book Ext-18 MRR 0.9167, ΔRecall@5 0.0000, ΔMRR +0.0833 [0, +0.1667]. Sealed holdout 48 queries baseline vs formula-loss rescue identical (0.0000 all deltas). All memory budgets passed: ingest 3,519.2 MB ≤9,500; rescue 2,340.7 MB ≤9,500; hybrid search 4,842.4 MB ≤5,500; optional 4B search 6,842.2 MB / cascade 8,177.0 MB ≤8,500.
- **Review:** read-only `reviewer` audit passed Step 1 (test gaps closed) and Step 3 (doc numeric wording and prompt-budget test gap closed); Step 2/4 were log-only with no code changes.
- **Cleanup:** all temp copies, model symlinks/downloads, PDFs, figures, vault copies, logs and experiment scripts under `/tmp/lore-roadmap/` removed after preserving measurements in docs. No evaluation fixtures, model weights, publisher PDFs, or real vault files committed.

## 2026-12-30 — Step 4: Release packaging pin-sync audit (log-only, no code change)

**Status:** Audit recorded; **no code/lockfile change** in this environment. Real vault untouched; no push.

- **Observed pin drift (read-only):** `sidecar/requirements.txt` and `sidecar/pyproject.toml` require `pymupdf==2.3` and optional `docling==2.159.2`; both `sidecar/requirements-bundle-macos-arm64.txt` and `sidecar/requirements-bundle-win-x64.txt` still pin `docling==2.159.1`, `docling-slim==2.159.1`, `pymupdf==2.2`, `pymupdf-layout==2.2`, `pymupdf4llm==2.2`; `crates/lore-extract/src/setup.rs` `DOCLING_VERSION = "2.159.1"`. License/prose files (`licenses/PyMuPDF-AGPL-NOTICE.txt`, `BINARY-LICENSING.md`, `docs/LICENSING.md`, `docs/THIRD_PARTY_NOTICES.md`) still describe PyMuPDF 2.2; `docs/DEPENDENCIES.md` already records the drift.
- **Why no lockfile edit here:** the two bundle lockfiles are platform-specific pip resolution outputs installed by `scripts/package-macos.sh` (`pip install -r requirements-bundle-macos-arm64.txt`) and `scripts/package-windows.ps1` (`pip install -r requirements-bundle-win-x64.txt`). Regenerating/verifying the `win-x64` lockfile (CPython 3.12 `x86_64-pc-windows-msvc` wheel availability and hashes/transitives) cannot be done natively on this macOS arm64 host; hand-editing pins would leave an unverified installer. The only observed code-facing mention, `replace_broken_text_layer`, is a Docling option, not a PyMuPDF 2.3 Python API dependency; no production code calls it and no PyMuPDF 2.3 feature is required.
- **Exact release-checklist steps to resync (run on release builders, not this audit):**
  1. On native **Windows x64** (CPython 3.12, Linux/WSL does not substitute) and **macOS arm64**, run `pip-compile`/`uv pip compile` from `sidecar/pyproject.toml` + `sidecar/requirements.txt` with the verified `docling==2.159.2` extra (and `pymupdf==2.3`, `pymupdf-layout`, `pymupdf4llm`), regenerating each `requirements-bundle-*.txt`; verify platform wheels install with `pip install --dry-run --require-hashes` or an isolated venv and record resolved hashes/sizes.
  2. Verify `pymupdf.__version__ == "2.3"` and `docling.__version__ == "2.159.2"` in both isolated bundles; run the sidecar extraction fixtures and `scripts/check_release_consistency.py --tag <release>`.
  3. Bump `DOCLING_VERSION` (`crates/lore-extract/src/setup.rs`) and the bundle header comments in the same release change; update `licenses/PyMuPDF-AGPL-NOTICE.txt`, `BINARY-LICENSING.md`, `docs/LICENSING.md`, `docs/THIRD_PARTY_NOTICES.md` (and `docs/RELEASE.md`/`docs/DEPENDENCIES.md` prose) from 2.2/2.159.1 to 2.3/2.159.2 after confirming AGPL-3.0/commercial terms are unchanged.
  4. Build both installers with `scripts/package-macos.sh` and `scripts/package-windows.ps1` / `build-installer.ps1`, inspect staged Python/PyMuPDF/Docling metadata and `licenses/python-stack/` notices, run `scripts/collect_python_licenses.py`, verify `lore --version` / installer metadata and update only release artifacts that pass checks.
- **Verdict:** No-Go for unverified local lockfile edits; keep current bundles unchanged until native release-builder regeneration above. No production code changed.

## 2026-12-30 — Step 3: Figure grounding prompt A/B (Qwen3-VL 8B) + `media_fts` recall

**Status:** Go; grounded prompts + completion budgets implemented in `lore-extract/src/enrich.rs`; no change to media index/retrieval. Real vault untouched; all work in `/tmp/lore-roadmap/figures`. Detailed report: [`FIGURE_GROUNDING_2026-12-30.md`](FIGURE_GROUNDING_2026-12-30.md).

- **A/B:** 8 real textbook figures (3 historical maps, 2 political cartoons, 2 diagrams, 1 historical diagram) through both `caption_prompt` and `media_description_prompt` (source caption included) for old vs new prompts on Qwen3-VL 8B Instruct Q4_K_M + F16 mmproj, deterministic temp `0.1`, serialized. 32 old/new generations; fig02 rerun at production caps.
- **Prompt change:** old free-form prompts (old production max tokens 180/220) replaced by three labelled lines **Inventory / Visible text / Search use** with exact transcription, explicit `unreadable`/never-guess rule for blurry/tiny (including 6 pt) labels, no invented identities/background/consequences/symbolism, and concise search-use wording; production max tokens raised to **512/600**. The first new-prompt exploratory A/B used 240/280 caps, where fig02 hit `finish_reason=length`; at 512/600 fig02 completed `stop`. Other old/new variants stopped naturally; no empties/loops.
- **Grounding outcome:** new prompt avoids/reduces the planted hallucination traps on **7/8** figures — fig01 invented `Vogel`/`St. Peter` labels and "15th century" guess removed (residual: caption calls map "Political cartoon"); fig02 1860–2010 timeline misread as border dates and guessed zone colors removed, exact title/legend/axis/scale transcribed; fig03 invented expressions/Third Reich/Nazi ideology and Mount Rushmore/Allied negotiations removed; fig04 medieval-knight framing removed and exact Siegerdenkmal caption used (both variants still misread partly legible signature); fig08 invented "im Jahr 1945" removed and exact zone legend/scale transcribed (residual "early Cold War" phrasing); fig05–07 exact labels/captions improved with no lost labels. Old missed/violated traps on fig01, fig02, fig03, fig04, fig08.
- **Cost:** caption 3,424 → 4,755 chars (+38.9%) and 70.5 → 91.2 s total (+20.7 s); media 4,366 → 5,348 chars (+22.5%) and 83.4 → 97.9 s (+14.6 s) across 8 figures (optional `media-describe`, not search latency).
- **`media_fts` recall check (temp vaults, read-only):** 8/8 expected figures returned as `media_hit` rank 1 with matching body/media descriptor; 4 figure_caption + 4 figure_label matches (water polarity, fluid mosaic, slave ship, Saxony zones). `scripts/smoke_media.py`: 2 materials / 3 images / 1 table / 1 unit with context / master files unchanged.
- **Tests:** updated media prompt test, new caption prompt test, and prompt-budget constant test; `cargo test -p lore-extract --locked` (56 passed, 3 ignored network tests); `cargo fmt --all`.

## 2026-12-30 — Step 2: Selective 0.6B→4B reranker cascade / hard-negative audit

**Status:** No-Go for default/always-on cascade; **no code change**. Real vault untouched; all measurements on temp vaults. Detailed tables: [`RERANKER_CASCADE_2026-12-30.md`](RERANKER_CASCADE_2026-12-30.md).

- **Diagnostic corpus:** 11 hard-negative leak queries × keyword/hybrid = 22 runs (English Core past-perfect leaks, Cold-Smoke grammar/scans leaks, Sealed-Holdout grammar leaks). Candidate pools from release CLI top-30; FTS/fused/dense ranks from `--no-rerank`; 0.6B scores from CLI; 4B scores from verified `Qwen3-Reranker-4B-Q4_K_M.gguf` (`2a693b22…`) `llama-server --rerank` on the same 4000-char rerank passages for top-8 with floor 0.05; canary 0.99 vs ~2e-6.
- **Outcome:** 4B still leaks English Core `past perfect continuous passive worksheet` (**0.6134**), `passive voice past perfect exercises` (**0.9636–0.9637**), Cold grammar/scans `future perfect passive worksheet` (**0.9090 / 0.9231**), and Sealed-Holdout `passive voice present perfect exercises` can stay above floor on a positive pool (**0.0779**). It rejects Sealed `future perfect passive worksheet` (**0.0424**) and `gerund and infinitive` (**0.0013** hybrid), but 0.6B already rejects the other cases; forcing 4B on 0.6B-empty fused candidates would introduce leaks up to **0.1079**. A cascade must stop on 0.6B abstention, and 4B is not a reliable hard-negative fix.
- **Latency / RSS:** sealed-vault 30-candidate warm rerank: 0.6B top-30 **1.85–2.86 s**, 4B top-10 adds **3.38–5.77 s** (total **5.22–7.96 s**/query); 4B top-8 across 22 diagnostic runs mean **2.78 s**, median **1.93 s**, max **7.26 s**. CLI cold hybrid search on holdout: 0.6B **5.26 s / 4,842.4 MB** vs 4B **19.1 s / 6,842.2 MB**; warm embedder+0.6B+4B resident peak **8,177.0 MB** (≤8,500 optional PASS, above 5,500 normal search budget). `mem_bench.py` all runs exit 0.
- **Verdict:** keep `qwen3-reranker-0.6b-q8` default and verified 4B opt-in; hard-negative leaks remain a model/evidence problem, not a threshold/cascade problem.

## 2026-12-30 — Step 1: Sealed holdout + `--formula-loss` promotion gate

**Status:** Go; `formula_loss` rescue candidates are now included by default (`--no-formula-loss` opts out). Real vault untouched; all work on temp copies; no push. Detailed report: [`SEALED_HOLDOUT_2026-12-30.md`](SEALED_HOLDOUT_2026-12-30.md).

- **Sealed holdout fixture:** `scripts/build_sealed_holdout.py` rebuilds 24 pages across 5 books from pinned public PDFs (source SHA-256 verified; bpb IzPB 366 pp. 17/19/27/28/42/48; BW grammar `310_sm_help_modals` pp. 1–2 + `grammar_revision` pp. 2–5; OpenStax World History Vol. 2 pp. 40/41/121/200 + Biology 2e pp. 67/152; Calculus Vol. 1 born-digital pp. 130/260/401; deterministic 200 dpi tilted/shadow/noise scans of pp. 131/261/400). `eval/sealed-holdout-2026-12.jsonl` was frozen before retrieval: **48 queries = 33 positives + 15 hard negatives** (7+2 German EU, 8+7 grammar, 8+3 English humanities/science, 5+1 calculus, 5+2 scanned calculus).
- **Ingest memory/speed (`mem_bench.py`, release binary, Docling 2.159.1 external):** 24 pages = **3,519.2 MB** peak, 53.35 s, 72 chunks (≤9,500 MB PASS); embedding 72 chunks 47.8 s.
- **Triage + rescue A/B:** `lore rescue --dry-run --formula-loss` flagged **4 pages** (calculus p2/p3; scanned p1/p2) and 0 clean humanities/grammar/English pages. Clean-page `formula_loss` FP **0/18 = 0.0%** (≤3%); German 260-page `entdecken-und-verstehen-9-10` **0/260 flags** with unchanged 16-candidate rescue set (existing clean FP 7/260 = 2.69%). PaddleOCR-VL 1.8 BF16 rescued **4/4** flagged pages, peak **2,340.7 MB**, 44.76 s (~11 s/page); re-embed 63 chunks 49.2 s. Clean book `chunks.jsonl` byte-identical base vs rescue.
- **STEM probe retention (fixed per-page numeric/formula tokens):** total **52/86 = 0.6047 → 82/86 = 0.9535** (mean/page **0.6104 → 0.9583**); numeric **40/42 → 42/42**, formulas **12/44 → 40/44**. Born-digital p2 0.4667→1.0, p3 0.5→1.0; scanned p1 0.4→1.0, p2 0.5455→1.0; Calculus p1 already 1.0 (unflagged); scanned p3 stays 0.75 (10/10 numeric, 2/6 formulas, unflagged) — documented limitation.
- **Sealed holdout retrieval (`eval_gate.py --compare`, baseline vs rescued):** identical — `keyword-rerank` Recall@5 1.0000, MRR 1.0000, NegAcc 0.9333 (14/15); `hybrid-rerank` Recall@5 1.0000, MRR 0.9848, NegAcc 0.8000 (12/15); all deltas **0.0000**. Remaining grammar leaks: `future perfect passive worksheet` both modes, `gerund and infinitive verb patterns` and `passive voice present perfect exercises` hybrid.
- **Regression gates (Core-194 + Ext-18, zero regression):** German 120 (`107/13`) keyword/hybrid Recall@5 1.0000, MRR 0.9603 / 0.9650, NegAcc 1.0000, all deltas 0.0000; English 61 (`47/14`) Recall@5 1.0000, MRR 0.9787 both, NegAcc 0.8571, all deltas 0.0000; worksheet 9 (`7/2`) MRR 1.0000, NegAcc 1.0000; notes 4 (`3/1`) MRR 1.0000, NegAcc 1.0000; multi-book Ext-18 (`18/0`) MRR 0.9167, ΔRecall@5 0.0000, ΔMRR +0.0833 [0, +0.1667]. Search memory `mem_bench.py` hybrid query on holdout: **4,842.4 MB** ≤5,500 MB PASS (5.26 s).
- **Code:** `rescue_candidate_report` now defaults `include_formula_loss = true` (opt-out via `rescue_candidate_report_with_options(..., false)`); `rescue_book_pages` default includes formula-loss candidates; CLI adds `--no-formula-loss`, keeps `--formula-loss` as compatible no-op, flags conflict. Health hint simplified to `lore rescue --book <slug>`. Tests: formula-loss default/opt-out core test, `lore-extract` default-inclusion/opt-out test, and CLI flag parsing + `include_formula_loss` resolution test (`--formula-loss`, `--no-formula-loss`, both together rejected). `cargo fmt --all --check`, targeted `lore-core`, `lore-extract` and `lore-cli` tests pass; independent read-only reviewer audit PASS (two test gaps it flagged were closed).

## 2026-12-30 — Implement approved model/engine audit changes

**Status:** Steps 1–2 implemented and verified (Go); real vault read-only, all checks on temp copies, no push.

### Step 1 — Small-denominator `formula_loss_rescue_acceptable` gate
- **Rule (`crates/lore-core/src/rescue.rs`):** baselines with `> 10` multi-digit numeric/math tokens keep the strict `>= 0.90` retention threshold. Small denominators (`4 <= baseline_multi_digit <= 10`) may miss at most **1** baseline multi-digit token only when the candidate adds `new_tokens >= 4` distinct net-new numeric/math tokens and the missed token is not a near-identical digit-substitution drift of a new candidate token. The `0`-multi-digit path is unchanged; quality/coverage, `<= 2.5x` length cap, `>15%` repeated lines / 6-gram, running-header/footer dedupe, chatter-prefix and script-drift guards are unchanged.
- **17-page audit replay:** applying the new branch to the saved `vl18-bf16` outputs and baseline vault texts flips only **Physics p4** (`6` baseline multi-digit tokens, `5` kept, missed `36.6`, `18` new distinct). No rejected Serlo or messy page becomes accepted; German p15/p40 were already accepted and only Physics p4 satisfies the small-denominator numeric branch.
- **Tests:** five new unit tests cover all seven required cases: `5/6` + 4 new accepted, `5/6` + 3 new rejected, `4/6` + 6 new rejected (max 1 miss), `9/10` accepted / `8/10` rejected, `17/20` rejected (`>10` strict), zero-multi-digit baseline behavior, and length/repetition guards rejected even with `5/6` + 4 new (plus near-identical drift rejection).
- **Verification:** `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test -p lore-core --locked` (**382 passed**); independent read-only `reviewer` audit PASS.

### Step 2 — Promote official `PaddleOCR-VL 1.8 BF16` as default rescue OCR
- **Catalog/default:** added `paddleocr-vl-1.8-bf16` (`PaddlePaddle/PaddleOCR-VL-1.8-GGUF` rev `160d75aebaf1c56c6bd3b8b195e14d2a2b9b52a2`, weights 935,768,736 B sha256 `01583c92…`, mmproj 881,770,560 B sha256 `7562bdda…`, Apache-2.0, `source=official`, 892 + 841 MiB, `typical_total` 2,600 MB) as the catalog's `recommended` OCR entry and `VaultConfig::default().ocr_model`. `paddleocr-vl-1.6-q8` stays in the catalog as `supported`; legacy `config`/`lore.toml` with `ocr_model = "paddleocr-vl-1.6-q8"` loads, repairs cleanly and remains selectable (unit tests added; unknown OCR ids still repair to 1.8). Health rescue hint and docs/licence notices updated.
- **Router budget:** official BF16 total 1,817,539,296 B at `1.3×` = **2,253 MB**; at the 16 GB unified budget (**8,500 MB**) `2,253 + 7,670 = 9,923 > 8,500` evicts Paddle before Qwen3-VL 8B loads; at 24 GB discrete (**20,000 MB**) `3,095 + 3,095 + 7,670 = 13,860 <= 20,000` keeps Embedder 4B + Reranker 4B + Qwen3-VL 8B resident without eviction. Existing 8,500/20,000 MB eviction tests updated plus exact estimator assertion.
- **Fresh 17-page real rescue A/B (new gate + final release binary, temp vaults, serialised):** gates **1.6: 7 accepted / 8 rejected / 2 forced → 1.8: 9 accepted / 6 rejected / 2 forced**. Physics p4 now **ACCEPTED** for 1.8 (`10/10` probes, Bag CER 0.5962→0.5510, ordered CER 0.9080→0.8067, `36.6` small-denominator miss allowed); German p15 **ACCEPTED** (`6/8→8/8` probes incl. `Internettipp`/`www.isgv.de/saebi`, `gehandelt`, umlaut recall 0.75→0.89), German p40 **ACCEPTED** (`7/9→9/9` probes incl. `Flüchtende Kinder`, `New York Times`, `Verwachsungen`, Bag CER 0.2339→0.0988), grammar p1 `1.00` numeric / `0.000` Bag CER (0.50→1.00, 0.1301→0.0000). Aggregate 17-page means: numeric retention **0.8508→0.9431**, Bag CER **0.4104→0.3905**, ordered CER **0.5480→0.5144**, Word-LCS **0.6062→0.6226**; Serlo 7-page run **72.3→91.9 s** (**10.34→13.14 s/page**), fresh metrics median wall 11.0→13.9 s/page. **0** `<|end_of_sentence|>`, **0** other special tokens, **0** loop triplets, **0** duplicate edge lines in both variants. Serlo/messy gate sets: accepted Serlo p5/p7 (p7 was already accepted by 1.8 in the audit; ordered CER improves 0.7634→0.7303, LCS flat 0.6512→0.6506, Bag 0.4935→0.5096) and messy p9/p10/p12 (p11 rejected); no extra noisy page accepted by the gate fix.
- **Memory (`scripts/mem_bench.py`, release binary, temp copies):** Serlo 7-page Paddle 1.8 rescue peak **2,535.1 MB** (1.6: 1,816.7 MB; ≤9.5 GB PASS); single-page Paddle 1.8 rescue **2,259.6 MB** (≤7,000 MB PASS); hybrid search with real hits **4,830.4 MB** (≤5,500 MB PASS); forced blank-page Qwen3-VL 8B fallback **7,613.0 MB** peak with log `retrying 1 rejected page(s) with Qwen3-VL 8B` (≤9,500 MB PASS, Paddle 1.8 auto-evicted under the 8,500 MB budget).
- **Eval gates (`scripts/eval_gate.py --compare` vs `lore-exp2-baseline`, `keyword-rerank` + `hybrid-rerank`):** German 120 (`107/13`) recall@5 1.0000, MRR 0.9603 / 0.9650, neg 1.0000, ΔRecall@5 0.0000, ΔMRR 0.0000 [0.0000, 0.0000], ΔNegAcc 0.0000; English 61 (`47/14`) recall@5 1.0000, MRR 0.9787 both, neg 0.8571, all Δ 0.0000; worksheet 9 (`7/2`) and speaker notes 4 (`3/1`) recall@5 1.0000, MRR 1.0000, neg 1.0000, all Δ 0.0000; multi-book Ext-18 (`18/0`) recall@5 1.0000, MRR 0.9167, ΔRecall@5 0.0000, ΔMRR +0.0833 [0.0000, +0.1667]. **PASS across Core-194 + Ext-18.**
- **Verification:** `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked` (**384 core, 22 CLI, 91 app +1 ignored, 53 extract +3 ignored, 15 infer**), `cargo build --release --locked` pass; sidecar **180 tests OK (1 skipped)**; `scripts/test_eval_gate.py` + `scripts/test_mem_bench.py` pass; `scripts/check_release_consistency.py`: `release metadata consistent: v1.3.3`; independent read-only `reviewer` audit PASS. **Verdict: Go; official BF16 promoted.**
- **Pin-drift follow-up (not changed here):** release bundles still pin `docling==2.159.1` vs optional `sidecar/pyproject.toml` `2.159.2`, and `pymupdf==2.2` in bundles vs `2.3` in `sidecar/requirements.txt`; sync them in a separate release-packaging rebuild after verifying PyMuPDF 2.3 AGPL-3.0/commercial dual-license.

## 2026-12-30 — Model & engine upgrade audit (`PaddleOCR-VL-1.8`, `PP-OCRv6`, `PP-DocLayoutV4`, pin check)

**Status:** Audit only — no production changes; real vault read-only; all work in `/tmp/lore-upgrade-audit` temp copies. Detailed report: [`MODEL_UPGRADE_AUDIT_2026-12-30.md`](MODEL_UPGRADE_AUDIT_2026-12-30.md). Serialized CPU/Metal runs; all ingest/rescue peaks passed ≤9.5 GB.

- **PaddleOCR-VL 1.8 (official BF16 GGUF, rev `160d75ae…`, Apache-2.0; hashes verified):** 17-page real rescue A/B vs 1.6 Q8 (Physics p4, Serlo 7p, messy scanned 4p, clean grammar 2p, German p15/40/202). Gates: 1.6 `7 accepted / 8 rejected` → 1.8 `8 accepted / 7 rejected` (plus 2 forced grammar sanity pages each); mixed numeric/probe retention `0.859 → 0.943`, mean Bag CER `0.414 → 0.391`, ordered CER `0.551 → 0.514`, Word-LCS `0.604 → 0.623` (17 pages). **German wins:** p15 moves rejected→accepted (6/8→8/8 probes incl. `Internettipp`/`www.isgv.de/saebi`, `ge- handelt`→`gehandelt`, Bag CER 0.293→0.247, umlaut-word recall 0.75→0.89); p40 7/9→9/9 probes (caption `Flüchtende Kinder`, `New York Times`, `Verwachsungen` fixed), Bag CER 0.234→0.099, LCS 0.723→0.829; grammar p1 numeric 0.50→1.00. **Blocker:** Physics p4 candidate is better (Bag CER 0.596→0.551, ordered 0.908→0.807, 10/10 probes) but the production gate rejects 1.8 because it drops baseline token `36.6` (5/6 multi-digit kept < 0.90), leaving baseline 0.40 probe retention un-rescued; 1.6 was accepted there. Speed: Serlo 7-page 81.5→84.7 s (11.64→12.10 s/page), median page 11.6→12.7 s; peak RSS **1,829.9→2,541.1 MB** (+711 MB, PASS); community Q8_0 spot-check 8.80 s vs BF16 9.81 s with identical 1,749-char output (not full-suite gated). `<|end_of_sentence|>` tokenizes as single token id 100272; exact stop payload 1,749 chars `finish_reason=stop`, 0 literal markers/specials/loops; no-stop 3072 request also stops cleanly via EOS (9.88 s). **Verdict: Conditional Go as upgrade candidate; keep 1.6 default until Physics p4 coverage-gate drop is resolved.**
- **PP-OCRv6 via `docling-pp-ocrv6==0.3.1` (MIT; PP-OCRv6 medium det+rec ONNX Apache-2.0, verified SHA-256; needs `allow_external_plugins=True`), 67-page oriented suite:** baseline RapidOCR vs PP-OCRv6 default layout-crop mode vs `PPOCRV6_WHOLE_PAGE=1` (whole-page). 57 GT pages combined: ordered CER `0.3308 → 0.3128 / 0.3111` (default/whole), Bag CER `0.1457 → 0.1475 / 0.1399`, Word-LCS `0.7185 → 0.7335 / 0.7353`, numeric `0.7507 → 0.7787 / 0.7769`. German 25p gains (ordered 0.312→0.260/0.262, LCS 0.701→0.742/0.740, umlaut recall 0.867→0.880/0.881; p15 8/8 & p40 9/9 probes parity; p202 title 1/2→2/2); clean English mixed (raster10 Bag CER 0.0489→0.0257 whole, but extra10 ordered 0.270→0.309/0.285 and Bag 0.119→0.128/0.127; messy Bag 0.174→0.192 default/0.183 whole). Speed/RSS: default **2.8–3.1× total wall** (median page 2.9–3.2×), RSS 5,081–7,304 MB; whole `1.5–1.8×` English/messy and `2.06×` German (faster on Context 7.21 vs 11.32 s/page), RSS 3,800–5,537 MB; all ≤9.5 GB PASS. Confidence poorly calibrated (German p10 Spearman −0.194 baseline → +0.002 default → −0.172 whole; default misses messy p11 low-conf flag); clean-scan FP `0/38` baseline & default, `1/38 = 2.63%` whole (≤3% PASS). **Verdict: No-Go for default OCR; optional opt-in evaluation only with `whole_page=True`.**
- **Watchlist / pin drift:** PP-DocLayoutV4 ONNX (Apache-2.0, 136.8 MB) not supported by Docling 2.159.x (needs quad-box/D²RO/rectification adapter; Docling #3224 V3 request still open) → No-Go/watch. Docling 2.159.2 (28 commits/65 files, backend fixes only) and PyMuPDF 2.3 (chart-to-table off by default, MuPDF 1.28.7, same AGPL/commercial license) → packaging sync only; bundle/requirements drift remains (`docling` 2.159.1 vs optional 2.159.2; `pymupdf` 2.2 bundles vs 2.3 requirements). Granite-Docling V2 (Apache-2.0, 500M/2B DocLang) has no GGUF and llama.cpp PR #33607 is open (part 1, no conversion) → No-Go/watch. MiniCPM-OCR-Jev (Apache-2.0 2B judge, Q4_K_M 1.274 GB + mmproj 0.671 GB; not a text generator) → No-Go/watch. RapidOCRLite 5.0.0a18 is alpha with `cp310`-only wheels and package conflict (`rapidocrlite` imports `rapidocr`) → No-Go.
- **Guardrails:** `crates/lore-core/assets/models.json`, `Cargo.lock`, `sidecar/requirements*.txt`, `sidecar/pyproject.toml`, eval gold files, real vault untouched; only this summary and `docs/MODEL_UPGRADE_AUDIT_2026-12-30.md` changed.

## 2026-12-30 — Step 4: FTS5 trigram fallback audit (already implemented; typo tolerance deferred)

**Status:** No code change; the conditional trigram fallback is already present. Audited behavior, storage, and latency on the temp German vault (`vault_rs`, 1,247 chunks) and documented the remaining limitation.

- **Existing implementation:** `chunks_trigram_fts` (`TRIGRAM_FTS_SCHEMA`, `crates/lore-core/src/db.rs`) is populated on import/reindex and queried from `search_fts` (`crates/lore-core/src/db/search.rs:1030`) only when the strict `unicode61` passes (`AND`, orthographic, alias expansion, OR when empty, stemmed) leave fewer than `limit` hits. It skips trigram when a query term is a single-digit label unless no hits exist, joins terms with `AND` when prefix hits already exist and `OR` only when all prior passes are empty, and excludes terms shorter than 3 chars.
- **Storage / latency (read-only measurements):** DB size **29.41 MB**; `chunks_trigram_fts_data` **7,995,392 B** + `chunks_trigram_fts_content` **1,200,128 B** ≈ **9.2 MB** (~31% of DB, ~7.4 KB/chunk). 50-run medians on this vault: unicode exact 0.02 ms, unicode prefix `Mauer*` 0.03 ms; trigram substring `"Mauer"` 0.21 ms, `"Wirtschaft"` 0.14 ms (max 1.82 ms) — small at this vault size.
- **Behavior checks:** `Mauer` returns 342 hits in both indexes; `Wirtschaft` returns 162 trigram hits vs 142 unicode prefix hits (adds mid-compound matches such as `Landwirtschaft`); fragment `tschaft` returns 430 trigram hits vs 0 unicode. **One-char OCR typo limitation:** `Koreakrleg` returns 0 hits because the trigram phrase query requires a contiguous matching substring (`Koreakrieg` does not contain `Koreakrleg`); FTS5 trigram is substring matching, not edit-distance/fuzzy matching. The `Passiv` → `Passivbildung` test passes via the unicode prefix pass as well as trigram coverage.
- **Verdict:** requirement satisfied by existing code; no new fallback added. True 1-char typo tolerance would need edit-distance/query-variant generation or a separate index, with a recall/noise evaluation budget; deferred rather than adding an unmeasured pass.

## 2026-12-30 — Step 3: tree-guided section hints in `get_outline`

**Status:** Go; additive deterministic metadata with zero LLM cost. Real vault untouched; no push.

- `lore_core::outline_payload` (`crates/lore-core/src/lookup.rs`) now enriches each meta-outline section and each fallback chapter with:
  - `page_range: {first, last}` — meta outline sections span from their heading page through the page before the next heading at the same or higher level (bounded by book/page chunk end); fallback chapters use min/max chunk pages.
  - `kinds` — distinct chunk kinds present in the section, ordered by count desc then name (e.g. `["explanation", "exercise"]`).
  - `exercise_count` — emitted only when greater than zero.
  - `topics` — up to 4 distinct normalized `chunk.section` heading hints in reading order, each truncated to 80 characters, excluding a hint identical to the outline title.
- Existing payload fields are unchanged (`level/title/page` for meta outlines; `level/title/pages/printed_pages` for fallback chapters), along with `book_slug`, `book`, `source_file`, `position_kind`, `count`, `position_range`, and `related_materials`.
- Tests: three `lore-core` tests cover meta-outline metadata/nesting, fallback chapter metadata, and a synthetic 300-page textbook (60 sections, 300 chunks) asserting capped/truncated hints and a compact payload (<45 KB); `lore-cli` MCP `get_outline` test asserts the new fields on fallback chapters.
- Verification: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked` (377 core, 91 app +1 ignored, 21 CLI, 53 extract +3 ignored, 15 infer), sidecar 180 tests OK (2 skipped), `scripts/test_eval_gate.py` + `test_mem_bench.py`, `check_release_consistency.py` (`v1.3.3`). Search/retrieval code untouched; Step 1 eval gates remain valid.

## 2026-12-30 — Step 2: born-digital table cross-check A/B (No-Go, deferred)

**Status:** No-Go for a global `table_mode="fast"` switch and for a targeted PyMuPDF `find_tables()` fallback; no code change.

- Ran Docling 2.159.1 `accurate` vs `fast` side by side on direct source PDFs (no OCR-contaminated combined PDFs) for clean grammar p1 plus five German/English textbook/worksheet table pages. PyMuPDF 2.3 `page.find_tables()` was also dumped on each page.
- **Grammar p1 (clean worksheet):** `accurate` emitted 1 table / 10 rows with one empty-cell continuation row (`going-to-future | him. |  |`), splitting the wrapped cell; `fast` emitted the same 1 table / 10 rows with the wrapped cell aligned correctly. PyMuPDF detected 2 tables and duplicated merged header/row spans with raw `<br>`/bold markup artifacts.
- **German textbook (`entdecken-und-verstehen-9-10`):** p35 (1 table / 11 rows) and p97 (4 tables, 4/4/5/3 rows) were byte-identical between `accurate` and `fast`; PyMuPDF missed one p97 table (3 vs 4). On p2, `accurate` emitted 1 table / 4 rows / 4 duplicate-filled columns while `fast` collapsed it to 1 column (4 rows).
- **English worksheets:** on `passive-voice-mixed-tenses-tasks` p3, `accurate` preserved 3 columns / 7 rows (correct reading order), while `fast` produced 2 columns / 9 rows and corrupted cell text order (e.g. `· The art gestures || course had already painted…`). On `passive-voice-mixed-tenses-solutions` p2, `accurate` collapsed 8 answer rows into one 2-column row (3 lines total); `fast` restored 3 columns / 9 rows but repeated the header and split wrapped sentences.
- **Verdict:** global `fast` fixes one grammar table but degrades/corrupts other clean pages; PyMuPDF's merged-cell output is worse than Docling on grammar p1 and misses p97 tables. A targeted fast re-extraction only when an empty-cell continuation row appears would need per-page worker plumbing plus a text-integrity guard against the `fast` corruptions seen on en_tasks_p3, which is not justified for a single failure mode. Upstream Docling table alignment remains deferred.

## 2026-12-30 — Step 1: hardware-adaptive router memory budget, Settings override & test-flake isolation
**Status:** Go; verification gates pass. Real vault untouched; no push.
### Hardware-adaptive router memory budget (keeps 1.3× GGUF + mmproj estimator)
- `crates/lore-core/src/machine.rs`: `MachineProfile::router_memory_budget_mb()` + `AcceleratorKind`:
| Detected hardware | Formula | Auto budget (tiers) |
| :--- | :--- | :--- |
| Unified RAM (Apple Silicon / iGPU) | `min(total - 7500 MB, total * 0.70)`, round down 500 MB below 10 GB / 1 GB at or above 10 GB, floor 4096 MB | 8 GB → **4096**, 16 GB → **8500**, 24 GB → **16000**, 32 GB → **22000**, 64 GB → **44000** MB |
| Discrete GPU (CUDA/Vulkan) | ~85% of detected nominal VRAM (`vram_gb * 1000 * 0.85`), round down 500 MB | 8 GB → **6500**, 12 GB → **10000**, 16 GB → **13500**, 24 GB → **20000** MB |
| CPU-only fallback | `min(total - 7500 MB, total * 0.65)`, floor 3072 MB | 8 GB → **3072**, 16 GB → **8500**, 32 GB → **20500** MB |
- Strict precedence: `LORE_ROUTER_MEMORY_BUDGET_MB` env (highest; `0` = unlimited) → `VaultConfig.router_memory_budget_mb` (`None` = Auto, `Some(0)` = Unlimited, `Some(mb)` = custom; serde-default/omitted when None, backward compatible) → auto-detected default. Shared resolver `lore_core::active_router_memory_budget_mb` is used by both CLI `start_router(&vault)` and all desktop-app router starts.
- Settings → Models card (`crates/lore-app/src/views/settings.rs`, `i18n.rs`, EN/DE labels): **Auto** chip displays the live value (e.g. `Auto (8.5 GB) · Recommended`), **Custom** MB field with GB preview, **Unlimited**, effective budget readout, and an env-override note; saving resets/restarts the warm search router so no manual `config.toml` edit is needed.
- Router (`crates/lore-infer/src/server.rs`): `Router::start` now takes the resolved budget; `prepare_model` returns a `MutexGuard` held through the inference call so concurrent load/eviction checks and `unload` are serialized and cannot race past `memory_budget_mb`. Tests cover realistic estimates (embed/rerank 4B fit at 8500 MB; Paddle evicted for Qwen3-VL 8B; all three fit at 20000 MB).
- Unified rescue path: removed the unconditional CLI `router.unload(&spec.id)` before the Qwen3-VL 8B fallback; at 16 GB (`8500 MB`) PaddleOCR-VL + Qwen3-VL 8B (~1.43 + 7.67 GB estimates) auto-evicts Paddle, while larger VRAM/RAM keeps warm models.
### Test flake isolation
- Audited `crates/lore-extract`: no process-wide env-var mutation exists in Rust tests. Isolated Python interpreter probing in a `#[cfg(test)]` `Sidecar::test_interpreter()` `OnceLock` cache shared by the runner probe tests and fake-sidecar pipeline test (production interpreter discovery unchanged); `cargo test -p lore-extract --locked` passed **3×** in a row.
### Verification
- `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked`: **all pass** (374 core, 91 app +1 ignored, 53 extract +3 ignored, 21 CLI, 15 infer).
- Sidecar `python -m unittest discover -s sidecar/lore_extract -p "test_*.py"`: **180 tests OK (2 skipped)**. `scripts/test_eval_gate.py` + `scripts/test_mem_bench.py` pass; `scripts/check_release_consistency.py`: `release metadata consistent: v1.3.3`.
- **Core-194 / Ext-18 eval gates (`eval_gate.py --compare` vs `lore-exp2-baseline`):**
| Suite | Pos/Neg | Mode | Recall@5 | MRR | NegAcc | ΔRecall@5 | ΔMRR (95% CI) | ΔNegAcc |
| :--- | :---: | :--- | :---: | :---: | :---: | :---: | :--- | :---: |
| German 120 | 107/13 | keyword-rerank | 1.0000 | 0.9603 | 1.0000 | 0.0000 | 0.0000 [0.0000, 0.0000] | 0.0000 |
| German 120 | 107/13 | hybrid-rerank | 1.0000 | 0.9650 | 1.0000 | 0.0000 | 0.0000 [0.0000, 0.0000] | 0.0000 |
| English materials | 47/14 | keyword-rerank | 1.0000 | 0.9787 | 0.8571 | 0.0000 | 0.0000 [0.0000, 0.0000] | 0.0000 |
| English materials | 47/14 | hybrid-rerank | 1.0000 | 0.9787 | 0.8571 | 0.0000 | 0.0000 [0.0000, 0.0000] | 0.0000 |
| Worksheet passive voice | 7/2 | keyword-rerank | 1.0000 | 1.0000 | 1.0000 | 0.0000 | 0.0000 [0.0000, 0.0000] | 0.0000 |
| Worksheet passive voice | 7/2 | hybrid-rerank | 1.0000 | 1.0000 | 1.0000 | 0.0000 | 0.0000 [0.0000, 0.0000] | 0.0000 |
| Speaker notes | 3/1 | keyword-rerank | 1.0000 | 1.0000 | 1.0000 | 0.0000 | 0.0000 [0.0000, 0.0000] | 0.0000 |
| Speaker notes | 3/1 | hybrid-rerank | 1.0000 | 1.0000 | 1.0000 | 0.0000 | 0.0000 [0.0000, 0.0000] | 0.0000 |
| Multi-book competition (Ext-18) | 18/0 | keyword-rerank | 1.0000 | 0.9167 | n/a | 0.0000 | +0.0833 [0.0000, +0.1667] | n/a |
| Multi-book competition (Ext-18) | 18/0 | hybrid-rerank | 1.0000 | 0.9167 | n/a | 0.0000 | +0.0833 [0.0000, +0.1667] | n/a |
- **Live memory (`scripts/mem_bench.py`, release binary, temp copies):** hybrid search **4,717.3 MB** (≤5.5 GB PASS); forced blank-page Qwen3-VL 8B fallback rescue **7,847.1 MB** peak (≤9.5 GB PASS), PaddleOCR-VL auto-evicted at 8500 MB without the old CLI unload.
- **Reviewer audit:** independent read-only audit of the Step 1 diff — PASS after verifying findings against actual code.

## 2026-12-30 — Pre-push audit cleanup: Dev-Cold bisect, Step 2 revert, OCR triage audit

**Status:** Go; all audit cleanup fixes and verification gates pass. Real vault untouched; no eval gold files edited; no push performed.

### Step 1 — Dev-Cold analysis p6/p7 regression fixed (bisected to `96dd385`)
- The 2 missed positive queries in `vault_cold_nodeskew` vs `lore-exp2-baseline/cold.json` were `Ableitung der Quadratfunktion x^2 ist 2x` and `Betragsfunktion nicht differenzierbar im Nullpunkt` (both baseline rank 1; fresh extraction did not return them at top 5; their frozen gold `expect_pages` is `["6"]`, while the text sits on PDF page 7).
- Temp extraction bisect on `serlo_analysis_sample.pdf` with the sidecar at each commit (same binary/chunker):
  - `1666c6b`: 11 chunks (current binary still had Step 2's merge; pages 6–7 one chunk `6-7`, all blocks tier 0).
  - `fe1db77`: same (pages 6–7 merged).
  - `96dd385`: 13 chunks; pages 6 and 7 split; blocks on pages 1/3/4/6/7 tier 1.
  - `7cae60d`: same as `96dd385`.
- Root cause: `96dd385` added `_docling_page_ocr_used`, which counts a Tesseract fallback on a born-digital text-layer page as OCR; `main.py` then writes `tier: 1` for its blocks and `read_blocks` marks the whole page `ocr`, so `chunk_book` flushes at every page boundary. The old baseline only matched the two page-6 golds through an accidental cross-page chunk.
- Fix: `main.py` writes `has_text_layer` per block; `chunk.rs::read_blocks` sets `PageDoc.ocr` only when `tier == 1 && has_text_layer != Some(true)`. OCR-only scanned pages still flush at page boundaries, while born-digital pages with Tesseract fallback keep cross-page flow. Gold files untouched.
- Fresh 4-fixture Dev-Cold vault (`vault_cold` re-extracted with current Docling 2.159.1 + embedded): **Recall@5 `1.0000` in both modes**; `keyword-rerank` `1.0000 / 1.0000 / 0.9918 / 0.8095` (Recall@5/10, MRR, NegAcc); `hybrid-rerank` `1.0000 / 1.0000 / 0.9787 / 0.7143`; `ΔRecall@5 0.0000` both modes. Against the stale old-extraction baseline, hybrid MRR is `-0.0008` (CI lower `-0.0393`, driven by the old extraction text, not the fix); the Dev-Cold stop condition (Recall@5 = 1.0000) passes.

### Step 2 — Step 2 (`1587b0a`) reverted; grammar mid-sentence units audited
- Reverted `1587b0a`: `merge_tiny_chunks` returns to `prev.tokens < 15`; the duplicate-heading reranker guard and its tests are removed; `rerank.rs` returns to the pre-Step-2 behavior.
- Inspected all 16 `units_end_mid_sentence` grammar units (12 `exercise`, 3 `solution`, 1 `explanation`):
  - 4 `exercise` units (`6.2`–`6.5`) end in valid fill-in-the-blank underscore lines (`________`) — cloze false positives, not split sentences.
  - 5 units end in a Markdown table row (`solution` `5.2`–`5.4`, `exercise` `1.3`, `6.6`) — table-ending false positives.
  - Remaining 7 are complete worksheet lists/headings/credits, not Docling block continuations: `explanation` `5bb5…` (German example translation), `exercise` `1.4` (`lie → lying` list), `1.5` (`I. Gebrauch` heading), `2.4` (`Bildung des past progressive` heading), `3.2` (`l) you / steal` prompt list), `4.5` (`Create your own at Storyboard That` credit), `9.6` (`Lösungen` heading).
  - No clean block-continuation bug; `chunk.rs` was not changed for this (beyond the revert + Step 1 fix).
- Minimal general `health.rs` false-positive fix: `unit_ends_mid_sentence` ignores 3+ trailing fill-blank characters (`_`, `.`, `…`) and trailing Markdown table rows. On the cold-smoke grammar book this reduces `units_end_mid_sentence` from **16 → 7**; the remaining 7 are the list/heading/credit exceptions above.

### Step 3 — OCR triage tightened and clean-scan FP audit
- `health.rs`:
  - Removed `1500 < chars < 2500` from `overlapping_blocks` (geometric coverage/pair count only).
  - `ocr_low_conf_char_ratio` threshold raised `0.005 → 0.05`; added `ocr_confidence_p10 < 0.65` as an independent low-confidence trigger; added `ocr_confidence_p10` to `PageLabel`.
  - `ocr_page_only_signals` runs only on pages explicitly marked `has_text_layer == Some(false)`; legacy metadata without the field is left to the base/geometric checks (this is what keeps un-re-extracted German history clean).
  - `unrecognized_ink` now counts only dark outside pixels with an orthogonally adjacent light outside pixel (stroke-like ink), so uniform dark shaded boxes/sidebars contribute perimeter only.
- **Clean-scan audit (temp vault, current Docling 2.159.1):** re-extracted `english-g-access` pages 12–23 + a 10-page clean rasterized copy (excerpt pages 13–22; 200 dpi RGB image-only PDF):
  - 10 rasterized content pages: `ocr_low_conf_char_ratio` 0.0–0.0021, `p10` 0.9485–0.9764, **0/10 candidates (0% FP ≤ 3%)**.
  - Born-digital `english-g-access` excerpt: only existing page 12 `needs_ocr, sparse_text`; **0 new OCR-only signals**.
- **Clean grammar:** cold-smoke grammar **0/14**.
- **German 260p history:** **16 candidates** identical set — retains `15, 236–243`; clean FP `7/260 = 2.69%` (≤ 3%); zero new Step-3 OCR-only candidates.
- **Dev-Cold messy (`messy_scanned_worksheets`):** 3 candidates — page 2 `layout_fragmented`, page 4 `overlapping_blocks`, page 11 `ocr_low_confidence_chars`; degraded-page **recall `3/8 = 0.375`**, **precision `3/3 = 1.000`** (page 6's uniform dark region no longer false-triggers; pages 8/12 are below the 5% ratio threshold).

### Step 4 — Step 1 (`7cae60d`) and Step 4 (`8f86b67`) polish
- `crates/lore-infer/src/server.rs`: router GGUF + mmproj estimator now applies a `1.3×` runtime/KV overhead (`router_file_bytes_to_estimated_mb`, `div_ceil`); Qwen3-VL 8B estimates ~7.7 GB from ~5.9 GB on disk and exceeds the 6500 MB budget by itself, so `lore-app` also evicts PaddleOCR-VL before loading Qwen3-VL 8B. Unit test added.
- `scripts/check_release_consistency.py`: checks `crates/lore-cli/src/mcp.rs` `MCP_VERSION` against `Cargo.toml` (alongside pyproject/Inno/README/notes).
- `sidecar/lore_extract/main.py`: `_CAPTION_FALLBACK_CUE` now matches `(?:m|q)\s*\d+\b` (`M2–M9`, `Q2–Q9`, optional space) and `_has_photo_credit_tail` mirrors `chunk.rs::is_photo_caption` for trailing German credits (`Foto, 1961.`, `Karikatur, …`, `Gemälde` etc.). Unit tests added for numbered cues, trailing credits, and a non-caption prose negative.

### Verification gates
- **Workspace & sidecar:** `cargo fmt --all --check` pass; `cargo clippy --workspace --all-targets --locked -- -D warnings` pass; `cargo test --workspace --locked` all pass (including 369 `lore-core` lib tests; two order-dependent `lore-extract` test flakes passed individually and on full rerun); sidecar suite 180 tests pass (1 skipped); `scripts/test_eval_gate.py` and `scripts/test_mem_bench.py` pass; `scripts/check_release_consistency.py` reports `release metadata consistent: v1.3.3`.
- **Core-194 / Ext-18 eval gates (`scripts/eval_gate.py --compare` against `lore-exp2-baseline`):**

| Suite | Pos/Neg | Mode | Recall@5 | Recall@10 | MRR | NegAcc | ΔRecall@5 | ΔMRR (95% CI) | ΔNegAcc |
| :--- | :---: | :--- | :---: | :---: | :---: | :---: | :---: | :--- | :---: |
| German 120 (Entdecken 40 + History 80) | 107/13 | keyword-rerank | 1.0000 | 1.0000 | 0.9603 | 1.0000 | 0.0000 | 0.0000 [0.0000, 0.0000] | 0.0000 |
| German 120 | 107/13 | hybrid-rerank | 1.0000 | 1.0000 | 0.9650 | 1.0000 | 0.0000 | 0.0000 [0.0000, 0.0000] | 0.0000 |
| English materials | 47/14 | keyword/hybrid-rerank | 1.0000 | 1.0000 | 0.9787 | 0.8571 | 0.0000 | 0.0000 [0.0000, 0.0000] | 0.0000 |
| Worksheet passive voice | 7/2 | keyword/hybrid-rerank | 1.0000 | 1.0000 | 1.0000 | 1.0000 | 0.0000 | 0.0000 [0.0000, 0.0000] | 0.0000 |
| Speaker notes | 3/1 | keyword/hybrid-rerank | 1.0000 | 1.0000 | 1.0000 | 1.0000 | 0.0000 | 0.0000 [0.0000, 0.0000] | 0.0000 |
| Multi-book competition (Ext-18) | 18/0 | keyword/hybrid-rerank | 1.0000 | 1.0000 | 0.9167 | n/a | 0.0000 | +0.0833 [0.0000, +0.1667] | n/a |

- **Dev-Cold (fresh extraction, 61 pos / 21 neg):** Recall@5 = **1.0000** both modes; keyword-rerank MRR 0.9918 / NegAcc 0.8095 (`ΔMRR +0.0123 [0.0000, +0.0369]`); hybrid-rerank MRR 0.9787 / NegAcc 0.7143 (`ΔMRR -0.0008 [-0.0393, +0.0369]`). The hybrid MRR CI lower is against the stale old-extraction baseline; the Dev-Cold recall stop condition passes.
- **RAM (`scripts/mem_bench.py`, release binary, temp vaults):** hybrid search **4,809.9 MB** (≤5.5 GB PASS); single-page rescue blank-page Qwen3-VL 8B fallback **7,906.1 MB** peak (≤9.5 GB PASS).
- **Reviewer audit:** independent read-only audit of the final diff returned PASS (no blocking findings); the test JSONL parsing nit was fixed before final sidecar run.

## 2026-12-29 — Universal schoolbook sprint Step 4: figure-caption fallback + table fidelity diagnosis

**Status:** Partial — **4A Go** (safe additive caption fallback), **4B No-Go / deferred upstream** (Docling TableFormer cell assignment is the root cause; needs upstream pin bump). Real vault untouched.

### 4A Figure-caption fallback (Go)
- `sidecar/lore_extract/docling_worker.py::_collect_pdf_pictures` returns `caption: None` when Docling's `picture.caption_text(document)` is empty; blocks and final figure records are available in `main.py::_finalize`, so the fallback is applied there to both Docling and PyMuPDF figure manifests.
- `sidecar/lore_extract/main.py`: added `_attach_nearby_caption_fallbacks(figure_records, pages)` and call it after decorative filtering and before writing `figures.json`. Only figures with an empty/None `caption` are considered. It searches non-table text blocks on the same page whose trimmed text starts with a caption cue (`Abb`, `Abbildung`, `Fig`, `Figure`, `M1`, `Q1`, `Foto`, `Karikatur`, `Karte`, `Grafik`, `Source:`, `Quelle:`; case-insensitive), requires horizontal overlap `>= 30%` of the narrower box and vertical gap `-2…45 pt` immediately above/below the figure bbox, and picks the nearest cue block. Existing captions are never replaced, `caption_refs` are left untouched, and text blocks/chunks are never modified or stripped (additive only).
- Verification:
  - Applied to the temp cold-smoke `messy-scanned-worksheets` manifest: p5 bbox `[125.9, 99.4, 430.4, 298.2]` gains `caption = "FIGURE 1.25 A bank stack contains one hundred $100 bills, and is worth $10,000. How many bank stacks make up a tillion dollars? (Andrew Magill)"` from the cue block below (`bbox [69.3, 304.3, 499.5, 325.9]`, 6.1 pt gap, 100% horizontal overlap). p4 and p8 captions remain unchanged; the cue paragraph stays present in `blocks.jsonl`.
  - Sidecar suite: **178 tests passed, 1 skipped** (5 new tests cover attach/no-mutate, existing-caption preservation, cue/table/gap/overlap guards, nearest candidate, whitespace captions, invalid boxes and case-insensitive cues).

### 4B Table merged-cell alignment (No-Go / deferred)
- Inspected clean grammar p1 table block (`source_ref #/tables/0`, Docling 2.159.1): `table_data` has 9 rows × 3 columns and 26 cells. TableFormer assigned the wrapped active cell text to row 0 (`r0 c1 "You will help him. You are going to help"`) and put the continuation `"him."` in row 1 column 1, leaving row 1 column 2 empty although row 0 column 2 contains both passive future forms. The exported Markdown mirrors the raw cell grid (`| going-to-future | him. |  |`); `compact_table` is a no-op on this block (`compact_table(text) == text`) and `collapse_repeated_table_cells` only handles repeated cells. Messy p1 has no table block at all (column pairs flattened into sentence lists by Docling).
- Root cause is upstream Docling 2.159.1 table structure / cell-offset assignment, not `compact_table` or `collapse_repeated_table_cells`. A surgical product fix would require reconstructing rows from raw cell bboxes or upgrading Docling (pin-bump to 2.159.2 requires regenerating lockfiles and is already deferred). No code change in 4B; documented here per roadmap.

## 2026-12-29 — Universal schoolbook sprint Step 3: OCR-page-only rescue triage signals

**Status:** Go; committed after Dev-Cold recall/precision, clean-grammar FP, German history FP and timing gates passed. Real vault untouched.

### Changes
- `crates/lore-core/src/health.rs`: added optional `ocr_low_conf_char_ratio` to `PageLabel` and an `ocr_page_only_signals` pass that runs only on pages with `ocr: true` and `has_text_layer != Some(true)` (legacy metadata without `has_text_layer` is treated as OCR-only when `ocr` is true); chapter openers are skipped.
  - `ocr_low_confidence_chars`: flagged when `ocr_low_conf_char_ratio >= 0.005`.
  - `ocr_garbage`: flags pages where `>= 20` tokens of length `>= 4` contain at least 2 garbage tokens and garbage ratio `>= 0.05`. Garbage tokens are impossible mixed alphanumerics (letter-digit-letter, except uppercase codes like `B2B`), mid-word `.`/`,` between letters, or a 5+ consonant run that remains 5+ consonants after collapsing recognized German clusters (`sch`, `ch`, `ck`, `ph`, `th`, `qu`, `st`, `sp`, `pf`, `tz`, `dt`, `ng`, `nk`, `nd`, `nt`, `lt`, `rt`, `ft`, etc.). URLs/domains/paths, Roman numerals and pure number/date tokens are excluded.
  - `overlapping_blocks`: OCR page with `<= 20` blocks, `1500 < chars < 2500`, text-bbox coverage `> 0.35` and `<= 1.0` of the page, and at least 3 block pairs overlapping by `> 25%` of the smaller box.
  - `unrecognized_ink`: decodes `pages/page-XXXX.png`, counts pixels with luminance `< 120` outside the union of text-block and figure bboxes, and flags when `outside_dark_fraction / text_bbox_coverage > 0.10` for pages with text-bbox coverage `>= 0.16`. Image decoding runs in a `std::thread::scope` pool (up to 8 threads); skipped when coverage is below the threshold.
- Tests added for garbage-token exclusions (`Deutschland`, `Dolchstoßlegende`, `B2B`, URLs, Roman numerals, decimals), and synthetic OCR/born-digital pages covering each new reason and chapter-opener/text-layer exclusion.

### Gate results (temp vaults; real vault untouched)
- Dev-Cold (`messy-scanned-worksheets`, degraded pages `1, 2, 4, 6, 8, 9, 11, 12`): candidates `2, 4, 6, 8, 11, 12` (`2` existing `layout_fragmented` + low-conf chars; `4` overlapping blocks; `6` unrecognized ink; `8/11/12` low-conf chars). **Recall `6/8 = 0.75` (≥0.75 PASS), Precision `6/6 = 1.0` (≥0.80 PASS).** Pages `1` and `9` remain missed because their OCR text looks clean under these deterministic signals.
- Clean bed: cold `cold-smoke-english-grammar-worksheets` **0/14 FP**; `analysis-eins-sample` and `college-physics-sample` **0 candidates** (born-digital/text-layer pages excluded by the OCR-only gate).
- German 260-page history (`entdecken-und-verstehen-9-10`): **16 candidates, identical set to the pre-Step-3 dry-run** — real garbled pages `15, 236–243` retained, existing clean FP `7/260 = 2.69%` (≤3% PASS), **zero new candidates** from Step 3 signals. The new garbage-ratio signal alone flagged no clean German page (max ratio `0.0426` on page 2, below the `0.05` threshold); it also did not add Dev-Cold recall, but remains as a conservative signal for future OCR pages.
- Timing (release binary, `lore rescue --dry-run`): German 260 pages **1.18 s wall** vs HEAD **0.40 s** → incremental **0.78 s = 3.0 ms/page wall**; total user CPU `4.81 s` (~18.5 ms/page, under the ≤20 ms/page target); overall preflight overhead `<< 0.5 s/page` PASS. Cold 40-page dry-run: **0.02 s**.
- `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`: clean. `cargo test --workspace --locked`: **370 core, 90 app (+1 ignored), 53 extract (+3 ignored), 21 CLI, 13 infer** passed; 0 failed.

## 2026-12-29 — Universal schoolbook sprint Step 2: tiny-chunk hygiene + reranker heading guard

**Status:** Partial / Go for the safe rule only. The implementation is committed because Core-194, Ext-18, worksheet and notes gates have zero regression, but the numeric grammar `<30`-token (`24 → ≤12`) and mid-sentence-end (`16 → ≤9`) targets are **not met** and are structurally unreachable without violating the explicit never-merge `exercise` / `solution` / `table` / `assessment` constraint (see below). No eval gold files were edited.

### Changes
- `crates/lore-core/src/chunk.rs`: raised the tiny merge threshold to `<30` tokens **only** for `explanation` / `vocabulary`, required equal `chapter` and `section` and no `exercise_label`, and excluded `exercise` / `solution` / `table` / `assessment` kinds (both sides must have the same kind). The single forward/backward pass merges either a tiny previous fragment forward or a trailing tiny fragment back into its sibling; shared `merge_chunk_into` helper rebuilds tokens, hash, page spans and printed page spans.
- `crates/lore-core/src/rerank.rs`: tiny (`≤90` chars) `explanation` / `vocabulary` hits that start with their own section label no longer feed the duplicated section heading into the reranker document. Without this guard the tiny-merge changed one German keyword-rerank ranking (`Was war die Berliner Mauer?`, page 65 timeline fragment moved ahead of page 58), producing `ΔMRR = -0.0047` with 95% CI lower bound `-0.0140` (gate failed). With the guard the German delta is zero.
- Tests added/updated in `chunk_tests.rs` and `rerank.rs` for forward/backward merges, same-section only, excluded kinds, chapter/label/target-size boundaries, and duplicated-heading suppression.

### Gate results (temp vault copies)
| Suite | Result | Delta verdict |
| :--- | :--- | :--- |
| German core (`107 pos / 13 neg`) | keyword-rerank `1.0000 / 0.9603 / 1.0000`; hybrid-rerank `1.0000 / 0.9650 / 1.0000` | `ΔRecall@5 0.0000`, `ΔMRR 0.0000`, `ΔNegAcc 0.0000`, CIs `[0, 0]`; PASS |
| English core (`47 pos / 14 neg`) | both `1.0000 / 0.9787 / 0.8571` | all deltas `0.0000`; PASS |
| Multi-book (`18`) | both `Recall@5 1.0000`, `MRR 0.9167` | `ΔMRR +0.0833` CI `[+0.0000, +0.1667]`; PASS |
| Worksheet (`7 pos / 2 neg`) | both `1.0000 / 1.0000 / 1.0000` | identical; PASS (including `worksheet-passive-voice-3`) |
| Speaker notes (`3 pos / 1 neg`) | both `1.0000 / 1.0000 / 1.0000` | identical; PASS |
| Dev-Cold (`61 pos / 21 neg`) | keyword `0.9672 / 0.9508 / 0.8095`; hybrid `0.9672 / 0.9377 / 0.7143` | HEAD vs Step 2 on the same fresh `vault_cold_nodeskew` extraction: all deltas `0.0000` both modes; PASS. The older `lore-exp2-baseline/cold.json` was extracted before the preceding extraction commits (`vault_cold` analysis p6/p7 split); comparing Step 2 against it shows `-0.0328` Recall@5 from that stale extraction, and HEAD reproduces it identically. |
- `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`: clean (at commit time).
- `cargo test --workspace --locked`: **369 core, 90 app (+1 ignored), 53 extract (+3 ignored), 21 CLI, 13 infer** passed; 0 failed.

### Why the grammar chunk-count target is unreachable under the stated rule
- Temporary grammar vault (`65` chunks) unchanged: `<30`-token chunks **24 → 24**, `units_end_mid_sentence` **16 → 16**.
- Of the 24 tiny chunks, **23 are `exercise`** and only 1 is `explanation` (`23` tokens); that single explanation has no same-section explanation sibling to absorb it. Of the 16 mid-sentence ends, **12 are `exercise`**, **3 are `solution`**, and only **1 is `explanation`** (44 tokens, not tiny).
- Therefore reaching `≤12` tiny / `≤9` mid-sentence ends requires merging `exercise` / `solution` / `table` units, which the roadmap explicitly forbids. No further safe work was done on this target.
- Adjacent counts on other temp vaults: German history `1250 → 1244` chunks (`<30`: `295 → 293`); English `68 → 68`; worksheet `19 → 19`; cold-smoke `166 → 165` (analysis `14 → 13`); speaker notes `19 → 20` because the stricter same-section rule leaves a 12-token page-1 explanation fragment separate where the old cross-section rule merged it.

## 2026-12-29 — Universal schoolbook sprint Step 1: release hygiene + RAM-weighted router eviction

**Status:** Go; committed after full workspace, sidecar, eval-script, and memory gates passed. Real vault untouched.

### Changes
- `crates/lore-cli/src/mcp.rs`: `MCP_VERSION` updated `1.3.1 → 1.3.2`; `mcp::tests::mcp_version_matches_the_crate` passes again.
- `crates/lore-infer/src/server.rs`: router now enforces a RAM-weighted active-model budget (`DEFAULT_ROUTER_MEMORY_BUDGET_MB = 6500`, override `LORE_ROUTER_MEMORY_BUDGET_MB`, `0` disables) in addition to llama-server's count-based `--models-max 2`. Before requesting an unloaded model it reads `/v1/models` status/args, estimates each loaded model from its GGUF weights + mmproj file sizes, and explicitly POSTs `/models/unload` for LRU models until the requested model fits. Added `Router::unload(model)` (waits for router to report unloaded) and unit test `router_model_status_estimates_memory_and_plans_lru_eviction`.
- `crates/lore-cli/src/main.rs`: before retrying rejected rescue pages with the 8B failure fallback, explicitly unloads the primary OCR VLM (`router.unload(&spec.id)`) so PaddleOCR-VL and Qwen3-VL 8B never co-reside.

### Verification
- `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`: clean.
- `cargo test --workspace --locked`: **365 core, 90 app (+1 ignored), 53 extract (+3 ignored), 21 CLI, 13 infer** passed; 0 failed.
- Sidecar: `173 tests` passed, 1 skipped. Scripts: `test_eval_gate.py`, `test_mem_bench.py` pass.
- Temp-vault memory (`scripts/mem_bench.py`, process-tree RSS):
  - Hybrid search (`vault2` copy, embedding + reranker co-resident): **4,649.3 MB** (≤5.5 GB PASS).
  - PaddleOCR-VL single-page rescue: **1,574.3 MB** (≤7.0 GB target PASS).
  - Forced Qwen3-VL 8B fallback rescue (blank page so Paddle loads then rejects, then fallback runs, temp vault copy): **7,681.4 MB** peak, only the Qwen3-VL child loaded after the primary was explicitly unloaded (previously 8,622.9 MB with Paddle co-loaded); hard cap ≤9.5 GB PASS, co-residency eliminated. A second forced-fallback run with a broken Paddle GGUF (fails load immediately) peaked at 8,026.3 MB.
- No retrieval/extraction defaults changed, so Core-194/Ext-18 are unchanged by construction; full gate still executed in later steps.

## 2026-12-29 — Experiment 4b: 3-way PaddleOCR-VL A/B, cropped-region rejection, RSS gate

**Status:** Go for full-page opt-in `--formula-loss` rescue; No-Go for two-tier cropped-region patching (stop condition: it lost inline values vs full-page rescue). Default extraction/retrieval paths unchanged; real vault untouched.

### Changes
- `crates/lore-infer/src/server.rs`: image chat payload now sends `"stop": ["<|end_of_sentence|>"]` so llama-server stops on both the model EOS token and PaddleOCR-VL's literal end marker; payload unit test updated.
- `crates/lore-extract/src/rescue.rs`: `clean_rescue` strips stray `<|end_of_sentence|>` markers; unit test added.
- `crates/lore-extract/src/runner.rs` + CLI rescue + app page rescue: added `Sidecar::shutdown_docling_daemon()` and call it before starting the VLM server, so a warm Docling daemon (measured 2.4–2.9 GB RSS) does not co-reside with Paddle/Qwen3-VL during rescue. Verified: daemon gone after rescue starts; rescue with warm daemon present peaked at 1,581.5 MB.

### A/B setup (temp vault copies; `--formula-loss` opt-in)
- Target pages (11): OpenStax Physics p4 (born-digital), Serlo clean p1/p3/p4/p5/p6/p7 (born-digital), messy scanned STEM p9–p12 (scanned Serlo-derived).
- Paths: **default Docling** (from fresh temp vault `vault_cold_nodeskew`), **full-page PaddleOCR-VL rescue** (`lore rescue --formula-loss`: physics p4 from normal run; Serlo + messy forced on temp vault to persist all target pages), **two-tier cropped-region patch** (45 empty/short formula bbox crops with `Formula Recognition:` + `format_formula_text`; 2 inline-vector paragraph crops with `OCR:`; experiment harness kept outside the repo).
- Metrics: Physics p4 uses the 10 curated numeric/unit probes (`53.0, 34.0, 49.8, 15.4, 18.1, 30.3, 65.2, 48.4, 20.0, 63.0`); other pages use numeric-token retention against clean PDF text layers. Reading order is word-LCS ratio. Duplicate running headers count repeated edge (first/last two) lines.

| Page | Numeric baseline | Numeric full | Numeric cropped | Order baseline | Order full | Order cropped |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: |
| physics-p4 | 0.400 | 1.000 | 1.000 | 0.936 | 0.919 | 0.930 |
| serlo-p1 | 0.875 | 1.000 | 0.875 | 0.644 | 0.746 | 0.702 |
| serlo-p3 | 0.857 | 1.000 | 0.857 | 0.524 | 0.550 | 0.550 |
| serlo-p4 | 0.667 | 1.000 | 0.667 | 0.533 | 0.500 | 0.554 |
| serlo-p5 | 0.333 | 1.000 | 0.333 | 0.518 | 0.471 | 0.518 |
| serlo-p6 | 0.833 | 1.000 | 0.833 | 0.481 | 0.523 | 0.551 |
| serlo-p7 | 0.833 | 0.833 | 0.833 | 0.519 | 0.491 | 0.525 |
| messy-p9 | 0.125 | 1.000 | 0.750 | 0.603 | 0.746 | 0.718 |
| messy-p10 | 0.857 | 1.000 | 0.857 | 0.768 | 0.687 | 0.777 |
| messy-p11 | 0.143 | 1.000 | 0.714 | 0.260 | 0.476 | 0.446 |
| messy-p12 | 0.667 | 1.000 | 0.667 | 0.386 | 0.484 | 0.505 |

### Gate results
- **Numeric/unit probe retention:** Full-page rescue born-digital mean **0.976** (min 0.833; physics p4 1.000) **≥ 0.95 PASS**; scanned mean **1.000 ≥ 0.85 PASS**. Cropped patching born-digital mean **0.771**, scanned **0.747** → fails both gates and recovers fewer inline values than full-page rescue. Stop condition triggered: keep full-page opt-in rescue with persisted header-dedupe; do **not** add crop-orchestration complexity to the product.
- **Duplicated running headers in persisted output:** **0** across all 11 full-page and cropped page texts; `<|end_of_sentence|>` literal **0** in persisted rescue JSON.
- **Reading-order ratio:** aggregate mean baseline `0.561 → 0.599` full-page / `0.616` cropped; aggregate gate ≥ baseline met. Per-page regressions exist in full-page rescue on 5/11 pages (physics p4 `0.936→0.919`, serlo p4/p5/p7, messy p10) and 1/11 for cropped (physics p4).
- **Wall time:** full-page forced Paddle rescue `80.3 s / 7 = 11.5 s/page` (Serlo), `88.1 s / 8 = 11.0 s/page` (messy); single-page physics p4 rescue `11.4–12.7 s`; **median ≤ 15 s/page PASS**. One normal book-wide physics run took 302.7 s for 6 candidates (4 rescued, 2 skipped) because 3 rejected pages triggered Qwen3-VL 8B fallback retries with timeouts; this is the opt-in fallback behavior, not the Paddle per-page median. Cropped patching median per-page query total **8.209 s** (max 11.841 s; 47 crops, median 0.91 s/crop) — within ≤10 s target, but rejected on numeric loss.
- **Process-tree peak RSS (`mem_bench.py`):** add Physics **2,941.1 MB**; embed **3,150.1 MB**; rescue full Physics normal **8,622.9 MB** (Qwen3-VL 8B fallback + Paddle co-loaded) and Serlo/messy forced **1,833.3 / 1,958.7 MB** — all **≤ 9.5 GB PASS**; rescue with warm daemon after shutdown wiring **1,581.5 MB** (daemon terminated); search default rerank **1,690.1 MB**, search hybrid **4,712.2 MB** — **≤ 5.5 GB PASS**.
- No default extraction or retrieval paths changed; Core-194/Ext-18/worksheet/notes/multi-book gates remain identical to the preceding commit-1 run.

## 2026-12-29 — External-review surgical fixes + Exp3 verification pass

**Status:** correctness fixes landed and retrieval/eval gates pass. Exp3 triage recall and deskew gates did **not** pass on fresh measurement; small-angle deskew was moved to opt-in (`LORE_ENABLE_DESKEW=1`) so default extraction keeps the higher-quality non-deskewed output. Exp2 (`1666c6b`) was kept per external-review ruling (no revert).

### Fixes
- `crates/lore-core/src/rescue.rs` / `crates/lore-extract/src/rescue.rs`:
  - added `should_accept_page_rescue_with_context` and persisted real `docling_empty_formula_items` / baseline-OCR context from `meta.json` (previously hardcoded `0`);
  - degraded OCR baselines (`ocr` pages or `needs_ocr`/`sparse_text`/`low_confidence`) use the regular readability/improvement gate plus hallucination/loop caps instead of strict born-digital token/number preservation;
  - `strip_running_header_footer_duplicates` is applied to rescue text before persistence and unit-tested;
  - `formula_loss_rescue_acceptable` requires at least one new numeric token when the baseline has no numbers;
  - `label_signature` now includes `has_text_layer`, `ocr_confidence_mean`, `ocr_confidence_p10`, `ocr_low_conf_char_ratio`, and `formula_loss`.
- `sidecar/lore_extract/main.py` / `docling_worker.py`: Tesseract fallback pages now count as OCR (`_docling_page_ocr_used`), formula item counts are written to `page_labels`, and empty-formula-only Docling pages keep their formula stats; regression tests added.
- `sidecar/lore_extract/formula_preflight.py`: `_EQUATION_CUE_RE` only matches math-context cues (no bare `sin`/`log` words or `word = meaning`), short formula items require a confidence signal, and inline vector-only loss is detected conservatively.
- `crates/lore-core/src/ranking.rs`: `SectionRole::Solutions` hits no longer receive both `REFERENCE_PENALTY` in `rank_priors_for_intent` and the solution penalty; unit test added.
- `crates/lore-core/src/chunk.rs`: Unicode char-count guard fix (`probe.chars().count()`) and duplicate fill-blank check removed.
- `sidecar/lore_extract/orientation.py`: deskew default flipped to opt-in `LORE_ENABLE_DESKEW=1` after the verification A/B below; rotation preflight remains default on and tests updated.

### Verification (fresh temp vaults; real vault untouched)
- Fresh 40-page cold-smoke re-ingest into two temp vaults with current code: `vault_cold_nodeskew` (deskew off, final default) and `vault_cold_exp3fix` (deskew on).
- **Rescue triage (`rescue --dry-run`) on fresh cold vault:**
  - Deskew off (default): default mode **1 candidate** (messy p2 `layout_fragmented`); `--formula-loss` messy 8 (p2, 5, 7, 8, 9, 10, 11, 12), Serlo 7, Physics 6, clean grammar **0/14**.
  - Deskew on: default mode **0 candidates**; `--formula-loss` messy 7 (p5, 7, 8, 9, 10, 11, 12), Serlo 7, Physics 6, clean grammar **0/14**.
  - Legacy degraded-messy 8-page recall: **1/8 default and 5/8 formula-loss** with deskew off; **0/8 and 4/8** with deskew on. Gate `recall ≥ 0.75` **not met**; clean born-digital grammar FP `0/14` met.
- **Tilted-scan bag CER A/B** (`messy_scans.pdf` p1/2/8/9/12; deskew off → on, same code): p1 `0.055→0.100`, p2 `0.171→0.168`, p8 `0.171→0.172`, p9 `0.268→0.254`, p12 `0.415→0.582` (mean `0.216→0.255`, 18% worse). Deskew also lost p12 prose (`konvergente Reihe` probe) and worsened p2 reading order (`0.833→0.761`); **gate ≥15% bag-CER drop not met**, so deskew is opt-in. Preflight timing measured **165.3 ms/page** (≤0.5 s/page gate met).
- **German 260-page dry-run** (temp vault): 16 candidates, retaining real garbled pages `15, 236–243`; clean grammar FP `0/14`.
- **Formula-preflight FP audit after tightening:** German 260-page history **0/260 (0.0%)**, clean grammar **0/14 (0.0%)**, messy scanned STEM pages 9–12 **4/4 flagged**.
- **Retrieval eval gate after fixes** (`eval_gate.py --compare` against `lore-exp2-baseline`): German core 107/13 zero delta both modes (`1.0000 / 0.9603 / 1.0000` keyword-rerank, `1.0000 / 0.9650 / 1.0000` hybrid-rerank); English core 47/14 zero delta (`1.0000 / 0.9787 / 0.8571` both); worksheet 7/2 and notes 3/1 zero delta; multi-book 18 `Recall@5 1.0000`, `MRR 0.9167` (`ΔMRR +0.0833`, 95% CI `[+0.0000, +0.1667]`), both modes.
- Checks: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked` clean (**365 core, 90 app +1 ignored, 53 extract +3 ignored, 21 CLI, 12 infer**); sidecar suite **173 passed, 1 skipped**.

## 2026-12-29 — Experiment 4a: Formula-loss triage hardening and opt-in formula rescue

**Status:** implemented and gated on triage FP audit; 3-way PaddleOCR-VL cropped-region bake-off remains a separate follow-up.

### Changes
- Added `sidecar/lore_extract/formula_preflight.py` with tightened two-sided signals:
  - vector outline clusters exclude figure/raster bboxes, require font-relative glyph heights (`0.35×–2.2×` median font height), width/stroke-width limits, at least four horizontally baseline-aligned glyphs, and thin strokes;
  - bare `lexical_coverage < 0.85` no longer triggers; loss requires empty/short Docling formula items, numeric retention `<0.75`, or math-symbol retention `<0.60` outside figures;
  - non-math punctuation `–`, `—`, `§` and standalone `°` are excluded from math-symbol counts (degree marks only count when attached to a digit);
  - added scanned-STEM OCR branch using empty/short Docling formula items or `>=2` equation cues with low OCR confidence / garbled-symbol ratio.
- `docling_worker.py` now records per-page `docling_formula_items`, `docling_empty_formula_items`, and `docling_short_formula_items` (including empty formula items previously skipped before normalization); `main.py` passes these plus OCR confidence fields, figure bboxes, and `is_ocr_page` into formula preflight and writes `formula_loss` into `meta.json`.
- `health.rs` reports `formula_loss` issues and adds opt-in `rescue_candidate_report_with_options(..., include_formula_loss)`; CLI/`lore-extract` expose `lore rescue --formula-loss` plumbing while keeping the default candidate set unchanged.
- Hardened `should_accept_page_rescue` formula branch:
  - strips duplicated top/bottom running headers/footers before length/numeric scoring;
  - requires `+>=3` distinct new numeric/math tokens and `>=90%` preservation of baseline multi-digit numbers;
  - caps rescued length at `<=2.5×` baseline unless baseline `<200` chars or `>=3` empty formulas;
  - rejects candidates with `>15%` repeated lines or repeated 6-grams and drops the old non-decreasing length requirement (clean shorter rescues accepted).

### Gate results
- **260-page German history FP audit (temp/read-only source + temp vault blocks): 0/260 flagged (0.0% FP; gate ≤3%).** No page even crossed `source_math`.
- **14 clean grammar worksheet pages: 0/14 flagged (0.0% FP).**
- Actual Docling extraction smoke tests:
  - OpenStax Physics sample page 4: `formula_loss=true` (born-digital vector formula loss detected).
  - Messy scanned STEM pages 9–12: `formula_loss=true` on all four pages (empty Docling formula items + scanned branch); page 9/10/11/12 OCR confidence fields populated.
  - Clean grammar/worksheet pages remained unflagged.
- Unit/workspace checks: sidecar suite **168 passed, 1 skipped**; `cargo test --workspace --locked`: **361 core, 90 app (+1 ignored), 53 extract (+3 ignored), 21 CLI, 12 infer**; clippy/fmt clean.
- Not done in this commit: 3-way PaddleOCR-VL two-tier cropped-region vs full-page A/B on Physics p4 + Serlo + scanned STEM (requires the vision model runner and crop-orchestration experiment); formula rescue remains opt-in (`--formula-loss`) and no default OCR path changed.
- Real vault `/Users/pano/ownCloud/Vaults/LoreVault` was read only for the source PDF audit; it was not modified.

## 2026-12-29 — Experiment 2: Answer-key / solution ranking separation

**Status:** Go; committed after Core-194, Ext-18, Dev-Cold grammar, and worksheet gates passed.

### Changes
- Added deterministic solution-key detection in `ranking.rs`/`rerank.rs` and propagated `QueryIntent` through keyword, hybrid, rerank, CLI, MCP, and app search callers.
- Non-solution queries get a soft `0.85` keyword/hybrid score multiplier and `-0.05` rerank penalty for `kind=solution` / `role=solutions` hits, clamped so surviving non-solution hits are not dropped below the rerank floor when alternatives exist.
- `QueryIntent::Solution` queries waive the reference/solution penalty and receive a `+0.05` positive tie-break.
- Added focused unit tests in `lore-core` for ranking, rerank, and search fusion behavior.

### Gate results (temporary vault copies)
| Suite | Baseline | With Exp2 | Delta verdict |
| :--- | :--- | :--- | :--- |
| German core (`107 pos / 13 neg`) | keyword-rerank `1.0000 / 0.9603 / 1.0000`; hybrid-rerank `1.0000 / 0.9650 / 1.0000` | identical | ΔRecall@5 `0.0000`, ΔMRR `0.0000`, ΔNegAcc `0.0000` both modes (bootstrap CIs `[0,0]`); PASS |
| English core (`47 pos / 14 neg`) | both `1.0000 / 0.9787 / 0.8571` | identical | all deltas `0.0000`; PASS |
| Multi-book (`18`) | MRR `0.8333` | MRR `0.9167` | ΔMRR `+0.0833` CI `[+0.0000, +0.1667]`, Recall@5 `1.0000` both modes; PASS |
| Worksheet (`7 pos / 2 neg`) | `1.0000 / 1.0000 / 1.0000` | identical | PASS (including `worksheet-passive-voice-3`) |
| Speaker notes (`3 pos / 1 neg`) | `1.0000 / 1.0000 / 1.0000` | identical | PASS |
| Dev-Cold grammar | MRR `0.9405` | MRR `0.9762` | ΔMRR `+0.0357` both modes (target `≥ +0.015`); PASS |
| Dev-Cold aggregate (`61 pos / 21 neg`) | keyword MRR `0.9795`; hybrid MRR `0.9795` | keyword MRR `0.9918`; hybrid MRR `0.9787` | Recall@5 `1.0000`; NegAcc unchanged (`17/21`, `15/21`); hybrid scans query `Grenzwertsätze Konvergenz der Folgen Beweis` moved page 9 solution from rank 1 to 5 (one dev-cold tradeoff; Core-194 and worksheet gates unaffected) |

### Verification
- `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked` clean (357 core, 90 app +1 ignored, 53 extract +3 ignored, 20 CLI, 12 infer).
- Sidecar suite previously verified in Exp3; no sidecar changes in Exp2.
- Reviewer subagent audit was skipped per active cost/subscription constraint; diff self-audited and workspace tests pass.
- Real vault `/Users/pano/ownCloud/Vaults/LoreVault` was not modified.

## 2026-12-29 — Experiment 3: Rescue triage overhaul + small-angle deskew

**Status:** completed; extraction/health/orientation changes only, no retrieval or ranking changes.

### Changes
- **RapidOCR confidence propagation:** `docling_worker.py` enables `generate_parsed_pages` per bounded batch and computes character-weighted `ocr_confidence_mean`, `ocr_confidence_p10`, and `ocr_low_conf_char_ratio` (`<0.70`) from Docling OCR text cells. `main.py` writes those fields plus `has_text_layer` into `meta.json` `page_labels` (additive, backward-compatible). `lore-extract` passes the book's `material_type` to the sidecar.
- **Born-digital `layout_fragmented` gate (`health.rs`):** pages with a healthy text layer and no OCR pass (`has_text_layer && !ocr`, with legacy `!ocr && ocr_confidence.is_none()` fallback) are not flagged as `layout_fragmented` when they have zero encoding corruption (no `U+FFFD`, no PUA/CID markers, glued-token rate within normal bounds) and no column-interleaving `reading_order` suspect flag.
- **Worksheet density relaxation:** short-block fragmentation thresholds relaxed for `worksheet`, `workbook`, `answer-key`, `handout` from `>=35 blocks / median <55 / >=10 fragments` to `>=80 blocks / median <35 / >=20 fragments` in both sidecar extraction and `health.rs` (overlap heuristic unchanged).
- **Small-angle deskew (`orientation.py`):** added projection-profile variance deskew for tilted scanned pages (`1.5° <= |θ| <= 12°`), coarse-to-fine search, minimum peak-vs-upright variance ratio `1.25` to avoid false-deskewing tables/graphics, skips rotated/born-digital pages, writes an oriented PDF for Docling and replaces skewed pages in the in-memory document for native OCR/rendering. Opt-out: `LORE_DISABLE_DESKEW=1`.

### Verification and measurements
- Sidecar test suite (bundled Python): **152 passed, 1 skipped**; orientation tests **13 passed**.
- Workspace: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings` clean; `cargo test --workspace --locked`: **357 core, 90 app (+1 ignored), 53 extract (+3 ignored), 20 CLI, 12 infer** passed.
- Cold-smoke temp vault `lore rescue --dry-run`: clean grammar worksheets changed from **2 candidates (pages 2, 8, `layout_fragmented`)** to **0 candidates**; messy degraded scans still flag **2 candidates (pages 2, 6)**. Cold-suite candidate precision improved from 2/4 (0.50) to 2/2 (1.00) on this check.
- `messy_scans.pdf` deskew detection found pages **1, 2, 8, 9, 12** at corrections **-1.75°, 2.0°, -1.5°, 2.5°, -2.25°** in ~**164 ms/page** at 150 dpi including render (within the 0.5 s/page preflight budget).
- Sample extractions: native page 1 deskewed `-1.75°` with OCR confidence **96.4**; Docling page 1 propagated `ocr_confidence_mean=0.9874`, `ocr_confidence_p10=0.9754`, `ocr_low_conf_char_ratio=0.0`; page 2 propagated mean `0.9815`, p10 `0.9602`.
- `vault2`, `vault4`, `vault_notes` rescue dry-runs: no clean born-digital worksheet false positives added; only expected `english-g-access` page 12 (`needs_ocr`, `sparse_text`) remains.
- Real vault `/Users/pano/ownCloud/Vaults/LoreVault` was not modified.

## 2026-12-29 — Step 0 audit + Experiment 1 controls, memory bench, and pin audit

**Status:** completed; controls added, pins audited and deferred, no retrieval/rescue behavior changed.

### Step 0 — Cold-smoke failure taxonomy multi-counting
- `docs/cold-smoke-2026-12-29/cold_smoke_failures.jsonl` has 81 records across four retrieval modes, but only **28 unique `(query, book)` failures**.
- `F8_RRK = 52` records collapse to **22 unique `(query, book)`** pairs; the per-mode counts are 18 keyword, 6 keyword-rerank, 20 hybrid, 8 hybrid-rerank. It is not 52 independent failures.

### Experiment 1a — Paired bootstrap CI in `scripts/eval_gate.py`
- Added `--compare <baseline-report.json>` with 10,000-resample paired bootstrap 95% CIs for `ΔMRR`, `ΔRecall@5`, and `ΔNegAcc`.
- Added gate flags `--max-recall-drop` (default 0.0), `--max-negative-accuracy-drop` (default 0.0), `--max-mrr-ci-drop` (default 0.005), `--bootstrap-samples`, `--bootstrap-seed`.
- Reports per-mode point deltas, CIs, and writes comparison data into the JSON report.
- Tests added in `scripts/test_eval_gate.py` cover identical reports, paired deltas, gate failures, and CLI exit behavior.

### Experiment 1b — Process-tree memory harness
- Added `scripts/mem_bench.py` (`--out`, `--budget-mb`, interval sampling via `ps`) tracking observed descendants of the command and peak combined RSS; smoke-tested on a short local command (~0.9 MiB, 0.54 s).
- Added `scripts/test_mem_bench.py` covering `ps` parsing, descendant tracking/peak selection, and a real short child-process run.
- Inspected sequencing: `crates/lore-extract/src/pipeline.rs` waits for the one-shot extraction sidecar to exit before committing the import. However, the optional warm Docling daemon is enabled by default (`LORE_DOCLING_DAEMON`), keeps a 600 s idle timeout and a 120 s converter release timeout, and `shutdown_daemon` is not wired to the VLM rescue path. VLM rescue uses a separate model server; RAM-weighted eviction is not yet implemented in `lore-infer` (`models_max=2` remains count-based). This is documented as a 16 GB Mac co-residency risk; run `mem_bench.py` with the 9.5 GB ingest+embed / 5.5 GB search budgets before changing defaults.

### Experiment 1c — Pin parity audit (deferred)
- `sidecar/requirements.txt` pins `pymupdf==2.3`, while both bundle manifests (`requirements-bundle-macos-arm64.txt`, `requirements-bundle-win-x64.txt`) pin `pymupdf==2.2` and `docling==2.159.1`.
- Bundled app Python currently reports `pymupdf 2.2`, `docling 2.159.1`, `docling-core 2.110.0`.
- Bumping to `pymupdf==2.3` / `docling==2.159.2` was **not** performed: it requires regenerating all platform lockfiles/wheels, checking AGPL-3.0 policy for PyMuPDF 2.3, and running the Docling `replace_broken_text_layer=True` A/B against zero Core-194 regression. Deferred as a separate controlled change.

### Verification
- `python3 -m unittest scripts/test_eval_gate.py scripts/test_mem_bench.py` passes.
- `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked`: clean (351 core, 90 app +1 ignored, 53 extract +3 ignored, 20 CLI, 12 infer).
- Sidecar tests: 147 passed (2 skipped).

## 2026-12-29 — Formula rescue experiment: PaddleOCR-VL vs CodeFormulaV2 (experiment only)

**Status:** experiment on a temporary vault copy; no product code changed.

### Result
- Ran existing streaming `lore rescue --book college-physics-sample --page 4
  --force` (PaddleOCR-VL 1.6, 3-attempt ladder) on the clean OpenStax Physics
  page 4 whose default Docling text drops formulas.
- Rescue: **12.7 s**, 1,945 chars. Default clean blocks on that page: 926 chars.
- Paddle output recovered all 10 checked key values (`53.0`, `34.0`, `49.8`,
  `15.4`, `18.1`, `30.3`, `65.2`, `48.4`, `20.0`, `63.0`) and inline prose
  equations (`... walks 53.0 m in a direction 20.0° north of east ...`).
- Default Docling clean blocks contained **none** of the 8 display values;
  opt-in CodeFormulaV2 recovered display formulas but took 118.9 s warm and
  still left inline prose formulas missing.
- Caveats: Paddle rescue duplicated the running header (`5.2 • Vector Addition
  and Subtraction: Analytical Methods 167` twice) and split figure labels into
  loose lines; it is raw text needing cleanup/coverage comparison before being
  promoted as an automatic replacement.

**Implication:** PaddleOCR-VL page rescue is ~9× faster than CPU CodeFormulaV2
on this formula page and recovers inline formulas/values too. The next useful
step is formula-loss detection/triage for clean STEM pages (or an opt-in
page-scoped rescue) using this existing fast rescue path rather than enabling
slow CodeFormula by default.

## 2026-12-29 — Priority C: opt-in CodeFormulaV2 formula enrichment hardening

**Status:** implemented and verified; opt-in only because CPU cost is high.

### Experiment
- Ran Docling 2.159.1 `CodeFormulaV2` on clean OpenStax Physics page 4
  (6 display formula items; default extraction leaves them empty).
- Cold single-page conversion took **133.2 s** including first model download;
  warm conversion through the sidecar took **118.9 s** on Apple M1 CPU.
- It recovered the missing display formulas, including the previously lost
  `53.0 m`, `34.0 m`, `49.8 m`, `15.4 m`, `18.1 m`, `30.3 m`, `65.2 m`,
  `48.4 m` values and trigonometric equations. Raw output was token-spaced
  (`( 5 3 . 0 \ m )`), which would not match search tokens directly.

### Changes
- `sidecar/lore_extract/docling_worker.py`: when
  `LORE_DOCLING_FORMULA_ENRICHMENT=1` is set, use
  `CodeFormulaVlmOptions.from_preset("codeformulav2", expansion_factor=0.08,
  stop_on_repetition=True)` to tighten the crop margin and stop repetition
  loops. Default remains off.
- `sidecar/lore_extract/textclean.py`: `format_formula_text` compacts
  token-spaced LaTeX into searchable math text, e.g.
  `A_x = A cos θ_A = (53.0 m)(cos 20.0^°); = ... = 49.8 m`.
- `docling_worker.text_of` applies the formatter to `formula` items.
- `main._is_ocr_noise_block`: preserves formula blocks containing sub/superscript,
  degree, or math symbols; before this fix an end-to-end run lost three of the
  six enriched formula blocks to the photo-noise symbol-soup filter.

### Verification
- Sidecar tests: 147 pass (2 skipped); new tests cover formula token
  compaction, plain formula preservation, and noise-filter retention of
  subscripted formulas.
- All six formatted formulas from the Physics page now pass the noise filter;
  the earlier end-to-end run confirmed the formatter path and exposed the
  filter issue that is now covered by regression tests.

**Implication:** CodeFormulaV2 recovers high-value STEM display formulas and
values, but ~2 minutes per page on CPU is too expensive to enable by default.
Keep it opt-in until page-scoped preflight/model scoping or a faster local
formula recognizer is selected; inline formulas embedded in prose remain a
known gap.

## 2026-12-29 — Orientation preflight for 90° scanned pages

**Status:** implemented and verified.

### Changes
- `sidecar/lore_extract/orientation.py` (new): detects sideways scanned PDF
  pages with Tesseract OSD (`-l osd --psm 0`) on 200 dpi grayscale PyMuPDF
  renders. Only low-text image pages (<40 native chars) are probed; rotations
  are accepted only for 90/180/270 with confidence >=3.0. The preflight can be
  disabled with `LORE_DISABLE_ORIENTATION_PREFLIGHT=1`.
- `sidecar/lore_extract/main.py`: runs preflight before both the Docling and
  PyMuPDF extractors, rotates the in-memory `doc`, writes one temporary rotated
  PDF used by both Docling and the multiprocessing page/figure renderers, emits
  `page_orientation_rotated` warnings, and removes the temp file on exit.
- `sidecar/lore_extract/docling_backend.py`: passes the rotated PDF to the
  Docling worker/daemon; original source metadata remains unchanged.
- `orientation.py::reorder_two_column_blocks`: on rotated pages only, when
  blocks form two clean non-overlapping x clusters with a gutter and no block
  spans it, orders the left column top-down then the right column. Ambiguous
  or spanning layouts keep Docling's order.

### Verification
- Sidecar tests: 145 tests pass (2 skipped without PyMuPDF on system Python);
  bundled-Python orientation tests 10/10 pass. Includes tests for OSD failure
  logging, `pdf=None` no-op behavior, and `Rotate:` direction documentation.
- Real `messy_scans.pdf`: preflight detected only page 6 (`Rotate: 90`,
  confidence 5.78 at 200 dpi), leaving the other 11 pages unchanged (~6.8 s
  for all 12 pages). Real `lore add` (Docling 2.159.1) rotated page 6 upright:
  12 pages, 15,069 chars, 47 chunks, 3 figures; 47 vectors in 15.1 s.
- Page 6 vs clean OpenStax PDF page 2:
  | Variant | Blocks | Chars | Ordered CER | Order ratio (LCS) |
  |---|---:|---:|---:|---:|
  | baseline Docling scan | 60 | 2,218 | 0.6835 | 0.3548 |
  | orientation only | 30 | 2,392 | 0.5887 | 0.5854 |
  | + two-column reorder | 30 | 2,392 | **0.5277** | **0.6364** |
  - Final CER bag-of-chars is 0.0808. Reading order is now the left column
    top-to-bottom (continuation `d.`, section heading, `29, 1–4, 30, Problems,
    34, a–d, 35`) followed by the right column (`31, 32, 33, a–d, 36, a–d,
    37`).
  - The coin exercise is now a complete 80-token chunk in the correct section
    instead of the 11-token fragment `34. A commemorative coin that sells for
    $40 is`.
- Re-ingested `messy-scans` temp vault on cold-smoke scan queries (20 pos /
  7 hard neg): keyword recall@5 1.0000 MRR 0.9750 neg 2/7; keyword-rerank
  1.0000 / 1.0000 / 5/7; hybrid 1.0000 / 0.9750 / 2/7; hybrid-rerank
  1.0000 / 1.0000 / 5/7. This matches the post-fragment-guard baseline
  exactly (no retrieval regression; rerank scans MRR stays 1.0000).

**Implication:** PDF orientation preflight + rotated-page column reorder
substantially improves the worst cold-smoke page (ordered CER 0.6835 → 0.5277,
order ratio 0.3548 → 0.6364). Tilted ±3.5° pages and difficult non-rotated
multi-column layouts remain outside this scope.

## 2026-12-29 — Cold-smoke follow-up: truncated-fragment rerank guard + rescue de-hyphenation

**Status:** implemented and verified (core 194+18 gate exact, cold smoke improved).

### Changes
- `crates/lore-core/src/rerank.rs`: `document()` drops chapter/section context
  for tiny numbered fragments that end mid-clause (<=90 chars, starts with
  `N.`/`N)`, ends with a function word). Page-wide chapter metadata can be
  wrong on scans and previously let a 46-char fragment
  `34. A commemorative coin that sells for $40 is` score 0.997 for an
  unrelated Globe query. Book title, kind and exercise label stay in the
  passage. Complete short tasks and non-numbered short items keep context.
- `crates/lore-core/src/textfix.rs`: conservative rescue line-wrap
  de-hyphenation. Soft hyphens are removed; hyphenated wraps join when the
  joined word is in the clean book vocabulary (or an absent stem with a
  lowercase right part and non-common prefix), while uppercase/numeric/
  coordination/known mid-line compounds keep their hyphen.
- `crates/lore-extract/src/rescue.rs`: builds the vocabulary from the book's
  existing clean OCR blocks and applies de-hyphenation before the rescue
  quality gate.

### Verification
- `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked
  -- -D warnings`: clean.
- `cargo test --workspace --locked`: 351 core, 90 app (1 ignored), 53 extract
  (3 ignored), 20 CLI, 12 infer — all pass.
- Core 194 + extended 18 gate (rerank modes; non-rerank code paths unchanged):
  - German 107 pos / 13 neg: keyword-rerank 1.0000 recall / 0.9603 MRR /
    1.0000 neg; hybrid-rerank 1.0000 / 0.9650 / 1.0000 (exact baseline).
  - English 47 pos / 14 neg: both rerank modes 1.0000 / 0.9787 / 0.8571
    (hard negatives 8/10; exact baseline).
  - Multi-book 18: both 1.0000 / 0.8333 (exact baseline).
  - Worksheet 7/2 and speaker notes 3/1: both 1.0000 / 1.0000 / 1.0000.
- Cold smoke 82 (61 pos / 21 neg):
  - keyword-rerank MRR 0.9713 -> 0.9795, recall@5 1.0000, negatives 17/21
    unchanged; scans MRR 0.975 -> 1.0000.
  - hybrid-rerank MRR 0.9713 -> 0.9795, recall@5 1.0000, negatives 15/21
    unchanged.
  - The Globe query now returns the p4 Globe chunk at rank 1 (score 0.9964)
    instead of the truncated p6 coin fragment.

**Implication:** the truncated-fragment false positive is fixed without any
core-suite regression; de-hyphenation is conservative and only changes rescued
pages at write time.

## 2026-12-29 — Priority D: streaming rescue loop-abort + retry ladder

**Status:** committed and pushed as `3ed7891`.

### Changes
- `crates/lore-infer/src/server.rs`:
  - Added `ImageSampling` (temperature, top_p, repeat penalty, DRY sampler
    fields, timeout).
  - Added `describe_image_streaming` to `LlamaServer` and `Router`, sending
    `stream: true` and parsing OpenAI-style SSE deltas.
  - Online abort rules: 12–120-char tail block repeated ≥4 times, 5+
    consecutive repeated non-separator lines, and LZ77 compression ratio
    < 0.18 on the trailing 400 chars once output exceeds 600 chars (checked
    every 64 new chars to bound per-delta work).
  - `finish_reason == "length"` is rejected immediately while streaming.
- `crates/lore-extract/src/enrich.rs`: `ModelClient::describe_image_sampling`
  abstraction; real servers use streaming, test doubles fall back to existing
  deterministic calls.
- `crates/lore-extract/src/rescue.rs`:
  - Per-page retry ladder with 90 s total budget and 3 attempts (cumulative:
    attempt 1 capped at 45 s, attempt 2 at 30 s, attempt 3 splits the remaining
    budget across two halves; glare-patch time counts toward the page budget):
    1. deterministic `temperature=0.0`, max 3072 tokens;
    2. `temperature=0.15`, `top_p=0.90`, hardened DRY (`dry_multiplier=0.8`,
       `dry_base=1.75`, `dry_allowed_length=4`, `dry_penalty_last_n=512`,
       `dry_sequence_breakers=["␞"]`);
    3. two overlapping horizontal page halves (0–55% / 45–100%) at
       `temperature=0.25`, `top_p=0.95`, max 1024 tokens per crop.
  - Failed/looped pages remain skipped/rejected instead of aborting the book.
  - Added chatter-prefix rejection ("Here is", "The image", "Auf dieser
    Seite", ...) and >2% CJK/Cyrillic script drift guard for de/en books.

### Verification
- `cargo test --workspace --locked`: 347 core, 90 app (1 ignored), 52 extract
  (3 ignored), 20 CLI, 12 infer — all pass (includes SSE local-server framing
  test, budget cap tests, and dense-formula quality-gate test).
- `cargo clippy --workspace --all-targets --locked -- -D warnings`: clean.
- Real llama-server (`llama.cpp b13171`) check: attempt-2 payload with
  `top_p`, `repeat_penalty`, `dry_*`, sentinel breaker and `stream:true`
  returned HTTP 200 `text/event-stream`.
- Real rescue on cold vault copy (`cold-smoke-english-grammar-worksheets`,
  page 3): 1 rescued in 8.8 s with PaddleOCR-VL 1.6 (deterministic streaming
  attempt 1).
- Real rescue on the 90° rotated cold-smoke page (`messy-scanned-worksheets`,
  page 6): 1 rescued in 14.6 s, 3199 chars (old Docling OCR: 2218 chars).
  CER vs clean PDF improved 0.6835 → 0.5518 and WER 0.8581 → 0.6674, but still
  well above target; a rescue improves content/order but did not by itself
  solve rotated-page reading order. Total real-run RSS: 130–142 MB for lore
  CLI (sidecar separate).
- No retrieval/code paths were changed; 194+18 gate unchanged by construction.

**Implication:** keep the streaming/retry hardening as default rescue behavior,
but do not treat rescue as a full fix for 90° rotations — orientation-aware
layout or crop-level OCR is still needed. Next cold-smoke follow-ups remain:
tiny/truncated-chunk rerank guard, conservative de-hyphenation, two-stage
cropped OCR/formula enrichment.

## 2026-12-29 — Priority A: cold generalization smoke suite (`fbfd6eb`)

**Artifacts:** `eval/cold-smoke-*.jsonl`,
`docs/COLD_SMOKE_2026-12-29.md`, `docs/cold-smoke-2026-12-29/`.

### Retrieval baseline (82 queries: 61 positive, 21 hard negative)
| Mode | Recall@5 | MRR | Hard negatives rejected |
|---|---:|---:|---:|
| keyword | 0.9836 | 0.9699 | 4/21 |
| keyword + rerank | 1.0000 | 0.9713 | 17/21 |
| hybrid | 1.0000 | 0.9617 | 3/21 |
| hybrid + rerank | 1.0000 | 0.9713 | 15/21 |

- **STEM:** perfect positives in all modes; 7/7 hard negatives rejected by
  rerank. Formula/OCR quality, not retrieval, is the STEM problem.
- **Grammar:** rerank reaches recall@5 1.0 but leaks hard negatives
  (`future perfect passive` 0.975, `gerund/infinitive` 0.237, `reported speech`
  0.967, `irregular verbs` 0.310 across modes). Answer-key chunks outrank task
  pages; `past progressive Bildung was were ing` ranked 4 after rerank behind
  three p10 solution chunks.
- **Scans:** 1.0 recall@5, MRR 0.975; leaks `future perfect passive` (0.930)
  and `vollständige Induktion` (0.0525). A 46-char truncated chunk
  `34. A commemorative coin that sells for $40 is` on messy p6 scored 0.9971
  for an unrelated Globe query and pushed relevant chunks to rank 2.

### Extraction / telemetry
- Ingest (40 pages, `lore add --no-embed`): 50.3 s total, 1.258 s/page mean,
  1.233 s p50, 1.744 s p95; `state.sqlite` 1.37 MB; embedding 160 chunks
  54.0 s.
- Messy pages vs PDF: CER grammar 0.243, physics 0.287, serlo 0.344 (clean
  references separate; messy vs clean Lore CER 0.198/0.254/0.282).
- 90° rotated messy p6: ordered CER 0.6835, WER 0.8581, reading-order ratio
  0.355, exercise sequence scrambled (`31,26,29,30,33,36,27,34,37`).
- Serlo formula loss: messy p11 CER 0.518 / p12 0.320; clean Serlo bag CER
  0.12–0.25 on pages 1,3,4,5,6,7 — born-digital formula extraction is already
  corrupt, not just OCR.
- Clean physics p4 drops inline numeric values (`53.0 m`, `34.0 m`) that the
  messy OCR recovers.
- Grammar p1 table markdown has merged-cell row misalignment; messy p1 loses
  table structure entirely.
- Rescue dry-run triage: candidates were clean grammar p2/p8 and messy p2/p6;
  recall on 8 degraded messy pages (CER vs clean Lore >15%) was 0.25, candidate
  precision ≈0.50. Layout-only health flags miss formula/character-loss pages
  and flag coherent born-digital worksheets.
- Failure taxonomy counts (81 records): F8_RRK 52, F2_SEG 9, F4_FRM 9,
  F3_OCR 4, F9_CIT 3, F5_TBL 2, F1_EXT 1, F6_FIG 1, F7_RET 0.

**Implication:** retrieval is solid on unseen material except grammar
near-miss negatives and answer-key competition; the highest-value extraction
work is rotated-page handling, formula preservation, value/table fidelity,
quality-aware rescue triage, and tiny-chunk hygiene.

## 2026-12-29 — Rescue guard + verified opt-in 4B reranker (`b9535b8`)

- `parse_completion` rejects `finish_reason == "length"`, 5+ repeated lines,
  and 12–120-char blocks repeated 4+ times; failed rescue pages are skipped and
  queued for fallback rather than aborting a book.
- Downloaded verified `Voodisss/Qwen3-Reranker-4B-GGUF-llama_cpp`
  Q4_K_M (revision `1b452c80`, SHA-256 `2a693b22…`, contains
  `cls.output.weight`), canary 0.9902 relevant vs 2.4e-6 unrelated. Earlier
  DevQuasar 4B quant collapsed to ~1e-21 and was rejected.
- 4B English 61-query suite: MRR 0.9787 → 0.9894, recall@5 1.0, negatives
  unchanged 12/14 (hard 8/10); several times slower than 0.6B, so 0.6B stays
  default. German 4B run was too slow and stopped; cascade still open.

## 2026-12-29 — B1 memory right-sizing (`822f346`)

- `Qwen3-Embedding-4B` context 32768 → 4096 (~3.94 GiB FP16 KV saved);
  reranker `cache_ram: 0` in catalog presets and standalone server.
- Full 194+18 gate matched baseline bit-for-bit (0.0000 delta across modes).
- Router/standalone verified with real llama-server (`--cache-ram 0`, ctx 4096).

## 2026-12-29 — Priority 1 fixes (`20676fe`)

- Desktop rerank floor parity (`retain_relevant(MIN_RERANK_SCORE)`), `media_fts`
  orthography/stemming, bilingual OCR default `deu+eng`, reranker batch/ubatch +
  startup canary, UTF-8 char guards.
- Verified: fmt, clippy, full tests, 194+18 eval gate, standalone/router
  llama-server checks.

## Earlier work (archived in docs)

- `docs/WORK_SUMMARY_2026-12-29.md` — full Dec 28–29 implementation and
  rejected-experiment log.
- `docs/ROADMAP_VERIFICATION_2026-12-29.md` — experiment narrative and
  rejected trials (DBSF, query-adaptive fusion, XY-cut, thresholds).
- `docs/SESSION_HANDOFF_2026-12-29.md` — handoff state and earlier baseline.
- `docs/COLD_SMOKE_2026-12-29.md` — full Priority A report.
