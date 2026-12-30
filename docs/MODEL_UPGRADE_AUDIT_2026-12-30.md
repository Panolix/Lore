# Model & Engine Upgrade Audit — 2026-12-30

**Status:** Audit only — **no production changes**. No catalog pins, lockfiles, bundled Python/requirements, or eval gold files were modified; `/Users/pano/ownCloud/Vaults/LoreVault` was never written. All ingest/rescue/eval work ran serially on `/tmp` copies under `/tmp/lore-upgrade-audit`, which is disposable. This report and the summary entry in [`FINDINGS_AND_EXPERIMENTS.md`](FINDINGS_AND_EXPERIMENTS.md) are the only repository changes.

## 1. Scope, guardrails, and environment

- **Question:** do late-2026 local OCR/layout/runtime candidates materially improve Lore on real German/English schoolbook pages, and should any pin move now?
- **Candidates:** PaddleOCR-VL 1.8 (official BF16 GGUF + community Q8_0 comparison), PP-OCRv6 via `docling-pp-ocrv6`, PP-DocLayoutV4 ONNX, Docling 2.159.2, PyMuPDF 2.3, Granite-Docling V2 (DocLang), MiniCPM-OCR-Jev (OCR judge), RapidOCRLite 5.0.0a18.
- **Hardware:** Apple M1 Pro, 16 GB unified memory, macOS 27.3.1 (arm64); CPU/Metal only, no paid APIs, no CUDA.
- **Memory budgets:** ingest/rescue ≤ 9.5 GB peak RSS, search ≤ 5.5 GB. No retrieval/search code was touched in this audit, so the search budget is unchanged from the preceding gates; every new ingest/rescue run below was measured with `scripts/mem_bench.py`.
- **Serialization:** every heavy server/Docling run was executed one at a time; no two model processes were run concurrently.
- **Pinned baseline:**

| Component | Current pin / artifact | License |
| :--- | :--- | :--- |
| Model runtime | llama.cpp **b13171** (commit `88405c1afe4557e6e90e078650d94d61a3a568aa`); macOS asset `llama-b13171-bin-macos-arm64.tar.gz`, 17,281,988 B, sha256 `2aabc6be47f7287c30c734c6af2118a765b8e1db17bde84af3a34c134561d84b` | MIT |
| PaddleOCR-VL OCR | `minimalifestyle/paddleocr-vl-1.6-q8-gguf` rev `b52152f1c656896c6b750794baac0b085f67cdd3`; `paddleocr-vl-1.6-q8_0.gguf` 498,316,256 B sha256 `2bda93a416339f2d9f06accae505600544a9e72cc159d0cd1af4c0f679866e1c`; mmproj 597,566,400 B sha256 `eb0fe424c6cd159c549e4f97618e606b867446ef4c691de21c8d6d202171bbd5` | Apache-2.0 |
| Helper vision | `Qwen/Qwen3-VL-8B-Instruct-GGUF` rev `f982a07559d4a2f6c8744d840bf6fccab30eea96`, sha256 `67d1659bfe71b89d50b45a4ad1a9e5b997e5bb16ce5da66a6a6167abd569e9e2` | Apache-2.0 |
| Embedding | `Qwen/Qwen3-Embedding-4B-GGUF` rev `f4602530db1d980e16da9d7d3a70294cf5c190be`, sha256 `2b0cf8f17b4c723c27303015383c27ec4bf2d8314bb677d05e920dd70bb0f16b` | Apache-2.0 |
| Reranker 0.6B | `ggml-org/Qwen3-Reranker-0.6B-Q8_0-GGUF` rev `a02f48bb4f057028298c21fa033da2b30d7742d5`, sha256 `22c9979ce4fbcdc5acdc310c6641c32797eff1aa980b8f7a2db8a8ea23429a48` | Apache-2.0 |
| Reranker 4B opt-in | `Voodisss/Qwen3-Reranker-4B-GGUF-llama_cpp` rev `1b452c803342e73ac3644551b727dfd51a09fd5b`, sha256 `2a693b22cc8122353562c2d261a3894301c14c6eecce7304bc29968f8994258b` | Apache-2.0 |
| Docling Python stack | `docling==2.159.1`, `docling-core==2.110.0`, `docling-slim==2.159.1`, `rapidocr==3.10.1`, `onnxruntime==1.23.2` (macOS) / `1.32.0` (Windows), `pymupdf==2.2` in bundles, `torch==2.11.0` (macOS) / `2.16.0` (Windows); `sidecar/requirements.txt` already has `pymupdf==2.3`; `sidecar/pyproject.toml` optional extra has `docling==2.159.2` | MIT / Apache-2.0 / AGPL-3.0-or-commercial |

- **Real benchmark corpus (not a toy sample):**
  - **Docling/PP-OCRv6 extraction suite: 67 pages** in `fixtures/oriented/`: `english-g-access-raster10-content.pdf` (10 clean rasterized content pages, 200 dpi RGB, GT from source text layer), `english-g-access-extra10-200dpi-rgb.pdf` (10 varied real English textbook pages: poems, tables, tasks, grammar; GT from source text layer), `context-sachsen-extra10-200dpi-rgb.pdf` (10 clean scanned pages from a second publisher; no text layer available for GT, used for confidence/FP/latency), `german-history-sample-25p-raster.pdf` (25 real German history pages, 200 dpi RGB rasterized from the vault copy to force OCR; GT = native text layer of the 25-page oriented sample; includes complicated/representative pages **15, 40, 202, 236–243** plus simpler pages 4, 10, 13, 34, 36, 41, 46, 100, 102, 149, 160, 177, 197, 220; avoids the last lifted/smeared pages), and `messy_scans.pdf` (12 scanned STEM pages).
  - **PaddleOCR-VL rescue A/B: 17 pages** on temp vault copies: Physics p4, Serlo p1–p7, messy p9–p12 (with `--formula-loss`), clean grammar p1–p2 forced, and real German book pages p15, p40, p202 (no `--formula-loss`).
  - Orientation preflight was run with deskew off (the production default); only messy p6 had a detected 90° rotation.
- **Metric definitions used below:** *ordered CER* = Levenshtein on normalized lowercased text / reference length; *Bag CER* = the same edit distance after sorting word tokens (reading-order-insensitive); *Word-LCS order ratio* = LCS of word tokens / max(len(ref), len(cand)); *numeric retention* = distinct reference numeric tokens present in candidate (comma/dot normalized); German orthography = fraction of reference words containing `ä/ö/ü/ß` preserved as exact word tokens. Header normalization strips repeated top-2/bottom-2 edge lines and bare page numbers and unifies quotes/dashes. Curated Physics p4 probes are `53.0, 34.0, 49.8, 15.4, 18.1, 30.3, 65.2, 48.4, 20.0, 63.0`.

## 2. Executive summary

| Candidate | Current → Tested | Key Quality Delta | Speed & Peak RSS | Verdict |
| :--- | :--- | :--- | :--- | :--- |
| **PaddleOCR-VL 1.8** | 1.6 Q8 (third-party) → 1.8 official BF16 GGUF; community Q8_0 spot-check | Real German pages materially better: p15 gate now **accepted** (8/8 probes incl. `Internettipp`/`isgv.de` vs 6/8, Bag CER 0.293→0.247, umlaut-word recall 0.75→0.89); p40 probes 7/9→9/9, Bag CER 0.234→0.099, caption/NYT recovered, `Verwachsungen` fixed; grammar p1 numeric 0.50→1.00. STEM near-parity; **Physics p4 gate rejects 1.8** because candidate drops baseline token `36.6` (5/6 multi-digit kept < 0.90), leaving baseline's 0.40 probe retention un-rescued. | Serlo 7-page rescue 81.5→84.7 s (11.64→12.10 s/page); median per-page ~11.6→12.7 s; peak RSS **1,829.9→2,541.1 MB** (+711 MB, ≤9.5 GB PASS). Community Q8 direct probe 8.80 s vs BF16 9.81 s, identical 1,749-char output. | **Conditional Go as upgrade candidate; keep 1.6 default for now.** Material German/caption win, but resolve Physics p4 coverage-gate drop (`36.6`) and complete full community-Q8 A/B before pinning. |
| **PP-OCRv6** (`docling-pp-ocrv6` 0.3.1) | RapidOCR 3.10.1 language models → PP-OCRv6 medium det+rec ONNX via Docling external plugin; default layout-crop mode and `PPOCRV6_WHOLE_PAGE=1` tested | 57 GT pages overall: ordered CER 0.3308→0.3128 default / 0.3111 whole; Bag CER 0.1457→0.1475 default / **0.1399 whole**; Word-LCS 0.7185→0.7335/0.7353; numeric 0.7507→0.7787/0.7769. German 25p gains (ordered CER 0.312→0.260/0.262, LCS 0.701→0.742/0.740, umlaut recall 0.867→0.880/0.881); clean English mixed (raster10 Bag CER **0.0489→0.0257 whole**, but extra10 worse on both: ordered 0.270→0.309/0.285, Bag 0.119→0.128/0.127); messy mixed (default Bag 0.174→0.192 worse; whole 0.183). Confidence calibration weaker (`ppocrv6` German p10 Spearman ≈0.002; default misses baseline's messy-p11 low-conf flag). Clean-scan FP: **0/38 (0%) baseline & default; 1/38 (2.63%) whole ≤3% PASS**. | Default plugin: **2.8–3.1× total wall / 2.9–3.2× median page time**, peak RSS 5,081–7,304 MB (+1.5–2.9 GB). `whole_page`: **1.5–1.8× on English/messy, 2.06× German** (faster than baseline on Context), RSS 3,800–5,537 MB (+242 MB–1.86 GB); all ≤9.5 GB PASS. | **No-Go for default OCR; optional opt-in evaluation only with `whole_page=True`.** Default mode is slower and worse (raster10 Bag CER 0.0502 vs whole 0.0257); whole mode has real but concentrated German/content gains, still mixed English/messy quality, ~1.7–1.9× slower, and uncalibrated confidence. Do not add plugin to bundles/default now. |
| **PP-DocLayoutV4 ONNX** | Docling layout/Heron → Paddle layout module | No Docling integration exists: Docling 2.159.x supports its layout engines; PP-DocLayoutV3 polygon support is still an open request (#3224) and V4 adds quadrilateral boxes + D²RO reading order + deformation head. Drop-in adapter/reading-order rewrite required. | Not benchmarked (not drop-in). Weights 136,832,715 B (`inference.onnx`, sha256 `47e158c8…`). | **No-Go (watch).** Apache-2.0, but architecture/reading-order work is a project, not a pin bump. |
| **Docling 2.159.2** | 2.159.1 (bundles) / 2.159.2 (optional pyproject already) | 28 commits / 65 files; changelog fixes are backend-specific (xlsx/latex/pptx/xbrl/jats/docs); no OCR, RapidOCR, or PDF pipeline quality changes. | No OCR pipeline changes; not separately benchmarked (no quality delta expected); version drift only. | **No-Go as quality upgrade; packaging sync only** (bundle pins vs pyproject drift). |
| **PyMuPDF 2.3** | 2.2 in bundles; `requirements.txt` already 2.3 | Release 2026-12-18: chart-to-table extraction off by default (needs `pymupdf-chart` + GPU torch); fixes include `get_text(sort=True)` visual order #5319, invisible-text handling #5343, MuPDF 1.28.7. No OCR quality change for current Lore paths. | Same dual AGPL-3.0/commercial license; wheel ~67.2 MB (2.3) vs ~67.2 MB (2.2). | **No-Go as quality upgrade; rebuild bundles to sync 2.3**; defer chart extraction. |
| **Granite-Docling V2** (500M / 2B) | catalog has reserved Granite-Docling 258M Q8 | Apache-2.0, produces DocLang XML (needs `docling-core` converter); llama.cpp support is **open PR #33607** (part 1 only; no GGUF conversion, density router unused, MTP not implemented) and pinned b13171 predates it. No GGUF files in HF repo. | 500M safetensors 1,153,217,716 B; 2B 5,367,138,000 B (unquantized). Not runnable on pinned runtime. | **No-Go (watch).** |
| **MiniCPM-OCR-Jev** | none | Apache-2.0 2B **OCR correctness judge** (Qwen3.5-2B with binary classification head; score 0–1; needs region image + candidate text/rendered candidate). It is not an OCR text generator. llama.cpp support merged 2026-10-27 (PR #30980), before b13171. | GGUF Q4_K_M 1,274,405,248 B + mmproj 671,372,416 B (Q8_0 2,012,021,120 B); card example uses `--ctx-size 40960`. No local latency/RSS benchmark run (no judge stage in Lore). | **No-Go (watch).** Potential future rescue-candidate judge; needs new pipeline stage and local benchmark. |
| **RapidOCRLite 5.0.0a18** | RapidOCR 3.10.1 | PP-OCRv6-native engine API-compatible with RapidOCR, but **alpha pre-release** (`5.0.0a18`, uploaded 2026-12-11), distribution `rapidocrlite`, imports as `rapidocr`; wheels are `cp310-cp310` only (incompatible with bundled Python 3.12.16); lite extra pulls new `indra-ocr==0.3.2`. | ~17.7 MB arm64 wheel; Apache-2.0 license_expression (license field blank). | **No-Go.** Packaging/ABI and alpha status block adoption; use the Docling plugin evaluated in section 4 (opt-in, `whole_page=True` only). |

## 3. PaddleOCR-VL 1.8 (official BF16 GGUF + community Q8_0 spot-check)

### 3.1 Pinned artifacts and license

| Artifact | Repository / rev | File | Bytes | SHA-256 | License |
| :--- | :--- | :--- | ---: | :--- | :--- |
| Official BF16 weights | `PaddlePaddle/PaddleOCR-VL-1.8-GGUF` rev `160d75aebaf1c56c6bd3b8b195e14d2a2b9b52a2` | `PaddleOCR-VL-1.8-GGUF.gguf` | 935,768,736 | `01583c92c074f87c87b6b79f40097848fdc79c752eb312dd77dfed4af61414ac` | Apache-2.0 |
| Official BF16 mmproj | same | `PaddleOCR-VL-1.8-GGUF-mmproj.gguf` | 881,770,560 | `7562bdda11508e21e988791409a01b2e65a7e7dd97d8ecd5baec475ec76ab567` | Apache-2.0 |
| Community Q8_0 weights | `onvavite/PaddleOCR-VL-1.8-GGUF-Q8-Q5` rev `08eb4db9d9d422f056f750d089ff0f419c090798` | `PaddleOCR-VL-1.8-Q8_0.gguf` | 498,318,880 | `b1c7f07585c9e168379b17596a07d005435e9d1646943152f7070f657a916108` | Apache-2.0 |
| Community Q8_0 mmproj | same | `mmproj-Q8_0.gguf` | 597,575,680 | `ee1be23f799e53a7fc87e41bfcb34054c2836e93212c359da311abdaa4a78d4a` | Apache-2.0 |

All files were downloaded into `/tmp` and verified against their SHA-256. For the A/B runs they were exposed through a temp `LORE_MODELS_DIR` symlink under the existing `paddleocr-vl-1.6-q8` catalog slot, so Lore used its real Rust rescue pipeline and acceptance gate with the prompt `"OCR:"` and no production file changed.

### 3.2 Tokenizer / stop-marker / chatter check (`llama-server b13171`)

- `/tokenize` encodes `<|end_of_sentence|>` as **one token, id 100272**, for both official BF16 and community Q8_0; `"OCR:\nHello world"` tokenized normally. `/props` reports `modalities: {vision: true, video: true, audio: false}`, `total_slots: 1`.
- Server ready time **1.03 s** (BF16) / **1.02 s** (Q8); exact Lore image-chat payload with `"stop": ["<|end_of_sentence|>"]` on Physics p4 produced **1,749 chars**, `finish_reason: stop`, **0 literal `<|end_of_sentence|>`**, **0 special tokens**, **0 loop triplets**; wall 9.81 s BF16 / 8.80 s Q8_0 (first token 5.37 s / 5.20 s). Identical output text head/tail for both quantizations.
- A no-stop, 3072-token request on the same page also finished via native EOS (`finish_reason: stop`, 1,749 chars, 9.88 s, 0 literal markers/specials/loops). The model EOS works without the literal stop string; the explicit stop is a safe backstop and no chatter/loop guard tripped.
- Across all 17 persisted A/B page outputs for both variants: **0** `<|end_of_sentence|>`, **0** other `<|...|>` special tokens, **0** loop triplets, **0** control chars, **0** duplicate edge/running-header lines.

### 3.3 Real rescue A/B (1.6 Q8 → 1.8 BF16, 17 pages)

Gates use the production `should_accept_page_rescue_with_context`; rejected target pages were then rescued with `--force` only to measure candidate text (logged separately, not persisted as accepted). Gate counts: **1.6 = 7 accepted / 8 rejected** (+2 forced grammar sanity pages); **1.8 = 8 accepted / 7 rejected** (+2 forced grammar).

| Domain (pages) | Variant | Gates | Mean numeric/probe retention | Mean Bag CER | Mean ordered CER | Mean Word-LCS | Median wall | Mem peak |
| :--- | :--- | :--- | ---: | ---: | ---: | ---: | ---: | ---: |
| Physics p4 (1) | 1.6 | accepted | 10/10 probes | 0.596 | 0.908 | 0.518 | 19.7 s* | — |
| Physics p4 (1) | 1.8 | rejected | 10/10 probes | 0.551 | 0.807 | 0.526 | 11.0 s* | — |
| Serlo (7) | 1.6 | 1 accepted / 6 rejected | 0.976 | 0.426 | 0.584 | 0.615 | 12.9 s | — |
| Serlo (7) | 1.8 | 2 accepted / 5 rejected | 0.976 | 0.436 | 0.571 | 0.615 | 12.9 s | — |
| Messy STEM (4) | 1.6 | 3 accepted / 1 rejected | 1.000 | 0.447 | 0.583 | 0.580 | 11.7 s | — |
| Messy STEM (4) | 1.8 | 3 accepted / 1 rejected | 1.000 | 0.423 | 0.533 | 0.604 | 11.9 s | — |
| Clean grammar (2, forced) | 1.6 | forced | 0.750 | 0.069 | 0.316 | 0.855 | 10.2 s | — |
| Clean grammar (2, forced) | 1.8 | forced | 1.000 | 0.000 | 0.233 | 0.893 | 9.7 s | — |
| German real pages (3) | 1.6 | 2 accepted / 1 rejected | 0.647 | 0.509 | 0.469 | 0.470 | 11.2 s | — |
| German real pages (3) | 1.8 | **3 accepted / 0 rejected** | 0.733 | 0.449 | 0.449 | 0.518 | 13.0 s | — |
| **All 17 pages** | **1.6** | **7 acc / 8 rej / 2 forced** | **0.859** | **0.414** | **0.551** | **0.604** | **11.6 s** | **1,829.9 MB** |
| **All 17 pages** | **1.8** | **8 acc / 7 rej / 2 forced** | **0.943** | **0.391** | **0.514** | **0.623** | **12.7 s** | **2,541.1 MB** |

Physics p4 1.6 wall is the accepted gate run; 1.8 wall is the forced capture after gate rejection.
- **Serlo/messy STEM:** near-parity on numeric retention (Serlo 7-page mean 0.976 both; messy 1.000 both), small Bag/ordered CER gains on messy (Bag 0.447→0.423, ordered 0.583→0.533, Word-LCS 0.580→0.604), mixed/neutral on Serlo (Bag 0.426→0.436, ordered 0.584→0.571, LCS 0.615→0.615). Gate flips: Serlo p7 moves rejected→accepted (1.8: 2 accepted vs 1.6: 1), p5 accepted both; messy p9/p10/p12 accepted both, p11 rejected both.
- **Clean grammar sanity:** p1 numeric retention 0.50→1.00, Bag CER 0.130→0.000, Word-LCS 0.731→0.802; p2 Bag CER 0.008→0.000, Word-LCS 0.979→0.984. No special tokens/loops.
- **German p15 (required):** 1.6 was **rejected** (6/8 probes; missing `Internettipp` and `www.isgv.de/saebi`; literal `sofort ge- handelt` hyphen artifact; umlaut-word recall 0.75). 1.8 is **accepted** (8/8 probes incl. `Internettipp` + `www.isgv.de/saebi`, `gehandelt` fixed, 3,360→3,596 chars, Bag CER 0.293→0.247, ordered CER 0.242→0.190, Word-LCS 0.688→0.726, umlaut-word recall 0.75→0.89). Note: the Docling baseline in the section 4 extraction A/B already contains those p15 probes (8/8); 1.8 closes the VLM coverage gap that caused 1.6's rejection rather than exceeding baseline probe recall.
- **German p40 (required):** accepted both. 1.6 missed the photo caption `Flüchtende Kinder…` and `New York Times` and misread `Verwachsungen` as `Venwachsungen` (7/9 probes). 1.8 recovers **9/9** probes, fixes `Verwachsungen`, adds the caption + NYT quote (2,265→2,668 chars), Bag CER 0.234→0.099, ordered CER 0.166→0.156, Word-LCS 0.723→0.829, umlaut-word recall 0.70→0.76. The Docling baseline already has these 9/9 probes, so this again removes a 1.6 VLM deficit rather than beating baseline content coverage.
- **German p202 (required, near-blank chapter divider):** accepted both; output is title-only (`7. Fallbeispiel - Held oder Tyrann?`); 41→46 chars, 2/2 probes both, tiny reference makes CER 1.0 uninformative; 1.8 changed the dangling number line `1827.` to `1870 / 1871`. No fake paragraph was added.
- **Physics p4:** candidate quality is **better** for 1.8 (probes 10/10 both; Bag CER 0.596→0.551, ordered CER 0.908→0.807, 1,821→1,749 chars, 19.7→11.0 s), but the production gate **rejects 1.8** and accepted 1.6. Cause: 1.8 omitted the baseline's figure token `36.6` (`θ = 36.6°`), so baseline multi-digit retention is 5/6 = 0.833 < the strict `formula_loss_rescue_acceptable` 0.90 threshold, while 1.6 kept 6/6. Because Physics p4 is born-digital with formula loss, the 1.6 rescue turns its 0.40 baseline probe retention into 1.00; with 1.8 the gate leaves the baseline (0.40 effective probes). This is a real regression in **effective** output for that page even though raw 1.8 OCR is better, and it is the main blocker before switching the default pin.
- **Speed/RSS:** Serlo 7-page gate run 81.5 s (1.6, 11.64 s/page) vs 84.7 s (1.8, 12.10 s/page); per-page median 11.64→12.66 s; peak RSS 1,829.9→2,541.1 MB (+711.2 MB, ~1.39× due to BF16 weights/projector, still far below 9.5 GB). Single-page runs ranged ~7–20 s; no timeout/hang. The community Q8_0 spot-check produced byte-identical 1,749-char Physics output and was ~10% faster (8.80 s vs 9.81 s) but was not run through the full 17-page gate suite.

### 3.4 PaddleOCR-VL verdict

**Conditional Go / upgrade candidate, do not move the production pin yet.** 1.8 is a material quality step on the required German pages (p15 gate now passes and recovers the missing margin/`Internettipp` block; p40 caption/NYT/umlaut/word fixes) and clean grammar numeric accuracy, while STEM is near-parity and speed/RSS stay inside budget. The pin change should wait for (a) a decision/fix for the Physics p4 `36.6` coverage drop (either a targeted figure-aware gate exception or accepted small STEM regression) and (b) a full 17-page run of the official quantization or community Q8_0 if the smaller Q8 artifact is preferred; catalog hashes and license metadata are already verified above.

## 4. PP-OCRv6 via `docling-pp-ocrv6` 0.3.1 (Docling external plugin)

### 4.1 Pin, plugin contract, and test modes

- **Plugin:** `docling-pp-ocrv6==0.3.1` (MIT, released 2026-11-16, requires Python ≥3.12, `docling>=2.73`, `rapidocr>=3.0`, `huggingface-hub>=1.3.0`) installed only in a fresh temp CPython 3.12.16 venv alongside `docling==2.159.1`, `docling-core==2.110.0`, `rapidocr==3.10.1`, `onnxruntime==1.23.2`, `pymupdf==2.2`, `torch==2.16.0`.
- **Registration requirement:** Docling raises `RuntimeError: No class found with the name 'pp-ocrv6'` unless `pdf_opt.pipeline_options.allow_external_plugins = True` is set; handled in the audit harness only, no production code changed.
- **Models (Apache-2.0, HuggingFace):** `PaddlePaddle/PP-OCRv6_medium_det_onnx` rev `61323801669c338b7891481ec7bac61ce31b576a`, `inference.onnx` 62,032,837 B sha256 `eb13b44b25bb36f89528b68720af8a61d9cf381176107f465db1757b65d086e1`; `PaddlePaddle/PP-OCRv6_medium_rec_onnx` rev `50c7eacafc52fa7bcf4194e8cd08e46f8558504b`, `inference.onnx` 76,554,979 B sha256 `9c09abf0957f7968c7586464b7397b84ad2387a0497a351af40e9acc71b673ba` (total 138,587,816 B ≈ 138.6 MB). The medium recognizer is one multilingual model (German-led European default; `lang` is only a Docling hint, not a model switch).
- **Two plugin modes tested:** default `whole_page=False` crops the page into Docling layout boxes and invokes RapidOCR sequentially on each box; `PPOCRV6_WHOLE_PAGE=1` (`whole_page=True`) reads each page as one image. Both were run on the same 67-page oriented suite, serialized, each wrapped in `scripts/mem_bench.py` with budget 9500 MB; baseline is Lore's current Docling `auto` RapidOCR path (`en` recognizer for pure English, `latin` for mixed German/English). German 25-page fixture was the 200 dpi RGB rasterized copy so OCR is actually forced (the source PDF carries native text layers used as GT).

### 4.2 Extraction results (67-page oriented suite)

| Set (pages) | Engine / mode | Ordered CER | Bag CER | Word-LCS | Numeric retention | Median s/page | Total s | Peak RSS MB | Confidence flags | Clean-scan FP |
| :--- | :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | :--- | ---: |
| access_raster10 (10) | baseline RapidOCR | 0.4241 | 0.0489 | 0.7197 | 0.7798 | 4.14 | 47.1 | 3,558.1 | 0 | 0/10 |
| access_raster10 (10) | PP-OCRv6 default | 0.4333 | 0.0502 | 0.7163 | 0.8314 | 13.07 | 131.5 | 5,081.0 | 0 | 0/10 |
| access_raster10 (10) | PP-OCRv6 whole-page | 0.4280 | **0.0257** | 0.7161 | 0.8398 | 7.06 | 74.1 | 3,799.7 | 0 | 0/10 |
| access_extra10 (10) | baseline RapidOCR | **0.2703** | **0.1192** | **0.7924** | 0.8053 | 4.28 | 45.0 | 2,906.3 | 0 | 0/10 |
| access_extra10 (10) | PP-OCRv6 default | 0.3093 | 0.1280 | 0.7655 | 0.8331 | 13.04 | 125.8 | 5,786.2 | 0 | 0/10 |
| access_extra10 (10) | PP-OCRv6 whole-page | 0.2852 | 0.1273 | 0.7844 | 0.8331 | 7.56 | 79.7 | 3,819.5 | 0 | 0/10 |
| context_extra10 (10, no GT) | baseline RapidOCR | — | — | — | — | 11.32 | 102.0 | 4,749.9 | 0 | 0/10 |
| context_extra10 (10, no GT) | PP-OCRv6 default | — | — | — | — | 36.01 | 317.4 | 7,303.6 | 0 | 0/10 |
| context_extra10 (10, no GT) | PP-OCRv6 whole-page | — | — | — | — | 7.21 | 79.7 | 5,000.3 | 1 (p3) | 1/10 |
| german25 (25) | baseline RapidOCR | 0.3118 | 0.1818 | 0.7008 | 0.8176 | 3.77 | 94.2 | 3,677.8 | 0 | 0/8 clean |
| german25 (25) | PP-OCRv6 default | **0.2602** | 0.1729 | **0.7416** | 0.8327 | 11.01 | 270.5 | 5,739.4 | 0 | 0/8 clean |
| german25 (25) | PP-OCRv6 whole-page | 0.2619 | **0.1700** | 0.7403 | 0.8323 | 7.30 | 194.3 | 5,536.9 | 0 | 0/8 clean |
| messy12 (12) | baseline RapidOCR | 0.3433 | 0.1735 | 0.6929 | 0.5414 | 2.59 | 36.1 | 3,287.7 | 1 (p11) | n/a |
| messy12 (12) | PP-OCRv6 default | **0.3249** | 0.1922 | **0.7044** | 0.5771 | 8.21 | 101.6 | 5,759.9 | 0 | n/a |
| messy12 (12) | PP-OCRv6 whole-page | 0.3377 | 0.1831 | 0.7003 | 0.5625 | 4.45 | 55.0 | 3,646.2 | 1 (p11) | n/a |
| **Combined (57 GT / 38 clean-FP)** | **baseline RapidOCR** | **0.3308** | **0.1457** | **0.7185** | **0.7507** | — | — | — | — | **0/38 = 0.0%** |
| **Combined (57 GT / 38 clean-FP)** | **PP-OCRv6 default** | **0.3128** | **0.1475** | **0.7335** | **0.7787** | — | — | — | — | **0/38 = 0.0%** |
| **Combined (57 GT / 38 clean-FP)** | **PP-OCRv6 whole-page** | **0.3111** | **0.1399** | **0.7353** | **0.7769** | — | — | — | — | **1/38 = 2.63%** |

- **German 25 pages (the important win):** both PP-OCRv6 modes improve ordered CER by ~0.050–0.052 (~16–17% relative), Word-LCS by +0.040–0.041, Bag CER by 0.009–0.012, numeric retention by +0.015, and German umlaut-word recall 0.8674→0.8799 default / 0.8813 whole. Gains concentrate on method pages 236–243 (e.g. p238 ordered CER 0.594→0.450 default, p239 0.285→0.159, p240 0.619→0.434, p241 0.602→0.551, p243 0.400→0.274) and reading order; p15 and p40 are at parity on the curated probes (8/8 and 9/9 already for both baseline Docling OCR and PP-OCRv6; `Internettipp`/`isgv.de`, `Flüchtende Kinder`, `New York Times`, `Verwachsungen` all preserved). p202 near-blank divider: baseline 1/2 title probes, PP-OCRv6 both modes 2/2 (46 chars, full `7. Fallbeispiel - Held oder Tyrann?`).
- **English clean scans mixed:** `access_raster10` Bag CER is nearly halved only in whole-page mode (0.0489→0.0257; ordered CER 0.4280 vs 0.4241, LCS 0.7161 vs 0.7197) and numeric retention gains ~+0.05–0.06; default mode is slightly worse on all content metrics (Bag 0.0502). `access_extra10` is worse in both modes on ordered CER (0.2703→0.3093 default / 0.2852 whole), Bag CER (0.1192→0.1280/0.1273) and Word-LCS (0.7924→0.7655/0.7844), with only numeric retention improving (+0.028). So there is no consistent English quality gain, and per-page regressions exist (e.g. raster10 p3 ordered CER 0.070→0.160; extra10 p3 0.200→0.435, p5 Bag 0.040→0.110).
- **Messy scanned STEM mixed:** PP-OCRv6 improves p8 strongly (ordered CER 0.558→0.246, Word-LCS 0.575→0.758), but default worsens degraded p9/p10/p12 (e.g. p9 ordered 0.256→0.433, Bag 0.217→0.396; p12 Bag 0.353→0.440); whole-page is less severe but still worse on Bag CER overall (0.1735→0.1831). Numeric retention edges up (0.5414→0.5771/0.5625).
- **Speed and RSS:** default plugin mode is **2.8–3.1× slower in total wall** (median per-page ratio 2.92–3.18×) and peak RSS rises +1.52–2.88 GB per set (worst **7,303.6 MB** on Context, still ≤9.5 GB PASS). Whole-page mode is much better: **1.5–1.8× total wall on English/messy sets and 2.06× on German** (median page 1.71–1.94×; faster than baseline on Context: median 7.21 vs 11.32 s/page), with peak RSS 3,799.7–5,536.9 MB (+242 MB–1.86 GB); all runs pass the 9.5 GB budget. Default plugin mode's per-layout-box loop is the dominant avoidable cost; if anyone evaluates the plugin, `whole_page=True` is the only sensible mode.
- **Confidence calibration:** all reported confidences are very high (mean ≈0.986–0.994, p10 min 0.92–0.97) and rank correlation with ordered CER is weak/unstable: Spearman(mean confidence, CER) on German is −0.303 baseline → −0.147 default → −0.209 whole; p10 correlation on German −0.194 baseline → **+0.002 default** → −0.172 whole; raster10 p10 is +0.418/+0.249/+0.382 (wrong direction for all three), access_extra −0.527/−0.455/−0.636, messy −0.294/+0.084/−0.077. PP-OCRv6 default misses baseline's only messy flag (p11: baseline `low_conf_char_ratio` 0.0721 / p10 0.755; default 0.0191 / 0.938; whole 0.0602 / 0.922), and whole-page introduces one clean-context trigger (p3 low-conf ratio 0.0714 on a 63-char sparse page). Thresholds therefore cannot be ported blindly; PP-OCRv6 confidence is overconfident on degraded scans.
- **Clean-scan FP gate (≤3%):** baseline **0/38 = 0.0%**, default PP-OCRv6 **0/38 = 0.0%**, whole-page PP-OCRv6 **1/38 = 2.63%** — all pass, with whole-page borderline (single sparse Context page). Denominator = 10 Access raster + 10 Access extra + 10 Context + 8 clean German method pages 236–243, using the production `health.rs` thresholds (`low_conf_char_ratio ≥ 0.05` or `p10 < 0.65`) on OCR-only pages.
- **Stray tokens/duplication:** 0 `<|...|>` special tokens across all extraction sets/modes; duplicate edge-line count 0 except 1 in messy12 for baseline/default/whole alike (not plugin-specific).

### 4.3 PP-OCRv6 verdict

**No-Go for default extraction; optional opt-in evaluation only with `whole_page=True`.** The default plugin path (`whole_page=False`) is 2.9–3.2× slower for negligible/mixed quality (and worse Bag CER on Access raster/extra); whole-page mode is a much better integration but still trades a ~1.7–1.9× latency increase (and up to +1.86 GB RSS) for gains concentrated in German method-page reading order/content, mixed English quality (one set nearly halves Bag CER, the other regresses), and weaker confidence calibration. Keep RapidOCR baseline as the default; do not add `docling-pp-ocrv6` to bundle pins in this audit. If a German-heavy opt-in profile is desired later, retest `PP-OCRv6_WHOLE_PAGE=1` plus calibrated confidence thresholds on a larger corpus first.

## 5. Step 4 watchlist and pin–drift check

### 5.1 PP-DocLayoutV4 ONNX
- `PaddlePaddle/PP-DocLayoutV4_onnx` rev `beb3488e0d7f3a3610d5dc9c2277de8fbdf40d1c` (last modified 2026-12-15), Apache-2.0: `inference.onnx` 136,832,715 B sha256 `47e158c877ba082674a00463e01a52aa84917f3ba5a2c77731688c85eb4b6e75`, `inference.yml` 1,482 B. Base `PaddlePaddle/PP-DocLayoutV4` rev `d77d29861881a39d6ca2585a586c34d8e0caffb1`, Apache-2.0.
- V4 is RT-DETR/PP-DocLayout with quadrilateral boxes, a deformation head for roll/shear/perspective rectification, and D²RO local+global reading order; it is the layout module shipped with PaddleOCR-VL 1.8. Docling 2.159.1/2.159.2 has no PP-DocLayout engine; issue `docling-project/docling#3224` for PP-DocLayout-V3 polygon support is still open, and V4 adds quad boxes + rectification + new reading order. PaddleOCR's own inference path (`paddleocr layout_detection ... --model_name PP-DocLayoutV4`) would require PaddlePaddle/PaddleOCR as a second stack, not the Docling ONNXRuntime pipeline. **Verdict: No-Go (watch).**

### 5.2 Docling 2.159.2 and PyMuPDF 2.3
- **Docling 2.159.2** (released 2026-12-23): 28 commits / 65 files vs 2.159.1; changelog items are xlsx currency/units, LaTeX `\let`/theorem/`\paragraph`/tables, pptx Symbol chart titles, XBRL facts/malformed URL, JATS figures/nested sections/table footnotes/URI links, and docs/packaging. No OCR/RapidOCR/PDF-pipeline quality changes. `sidecar/pyproject.toml` optional extra already says `docling==2.159.2` while both bundle pins say `2.159.1` — packaging drift, not a quality upgrade.
- **PyMuPDF 2.3** (released 2026-12-18, MuPDF 1.28.7): new off-by-default chart-to-table extraction requiring separate `pymupdf-chart[table]` + CUDA/MPS torch; fixes for annotation rects, grayscale/CMYK JPEG rewrites, invalid UTF-16 GoTo deletion, CMYK soft masks, `get_text("text", sort=True)` visual order (#5319), invisible-text retention (#5343), repeated `insert_pdf` form widgets. No OCR/layout default change relevant to Lore; license remains dual AGPL-3.0 or Artifex commercial. `sidecar/requirements.txt` already has `pymupdf==2.3` while both bundle requirement files still pin `2.2` — **sync bundles when convenient; do not expect OCR quality delta; keep chart extraction deferred**.

### 5.3 Granite-Docling V2
- `ibm-granite/granite-docling-v2-500m` (Apache-2.0, multilingual: en, zh, ja, ko, ar, de, es, fr, it, nl, pl, pt, ...; 500M based on Granite 4.0 350M) emits **DocLang** XML (typed elements + 0–512 bbox location tokens + OTSL tables + LaTeX formulas), requiring `docling-core` to convert losslessly to `DoclingDocument`; `granite-docling-v2-2b` also exists. Weights: 500M `model.safetensors` 1,153,217,716 B; 2B 5,367,138,000 B. No GGUF files in the HF repos (checked tree).
- llama.cpp PR `ggml-org/llama.cpp#33607` “open mtmd: add core support for Granite Docling V2 (part 1)” opened 2026-12-03, still **open** as of 2026-12-29; it explicitly scopes out GGUF conversion, MTP execution, and the density router and needs a second dependent PR. Pinned runtime b13171 was built 2026-12-11 from commit `88405c1af` before this landed. **Verdict: No-Go (watch for GGUF conversion + merged llama.cpp support + a DocLang→plain-text path).**

### 5.4 MiniCPM-OCR-Jev
- `openbmb/MiniCPM-OCR-Jev` (Apache-2.0; 2B, based on `Qwen/Qwen3.5-2B` with `lm_head` replaced by a binary classification head). Given a **region image + candidate OCR text (+ rendered candidate image)** it returns a 0–1 correctness score (not transcribed text); card reports JevOCRBench decision AUROC ×100 = 93.6 and 91.9–93.4 across MiniCPM-OCR 1.0/GLM-OCR/PaddleOCR-VL-1.6/Xiaomi-OCR-0 parses. GGUF repo `openbmb/MiniCPM-OCR-Jev-gguf` rev `6bd2b4b932bbab92de97cea4cc6a754db96fc848` (Apache-2.0): Q4_K_M 1,274,405,248 B, Q8_0 2,012,021,120 B, F16 3,775,717,760 B, mmproj 671,372,416 B; llama-server usage recommends `--ctx-size 40960`.
- Runtime support (`llama.cpp` PR #30980) merged 2026-10-27, before b13171, so it is loadable in principle, but Lore has no region-crop + judge pipeline and this audit did not run it (no new heavy benchmark was added for a non-drop-in judge). **Verdict: No-Go (watch as a possible future rescue-candidate selector/threshold judge; requires a judged-candidate benchmark and latency/RSS budget first).**

### 5.5 RapidOCRLite 5.0.0a18 and PP-OCRv6 packaging
- PyPI `RapidOCRLite` latest `5.0.0a18` (uploaded 2026-12-11) is an **alpha pre-release**; all recent releases are `5.0.0a6..a18`, summary “lightweight, fast PP-OCRv6 native engine, API-compatible with RapidOCR; import name rapidocr”, `license_expression: Apache-2.0` (license field blank), 4 files per release, only `cp310-cp310` wheels (macOS x86_64/arm64, manylinux aarch64/x86_64) — **no wheel for the bundled CPython 3.12.16**. `lite` extra adds `indra-ocr==0.3.2` alongside onnxruntime/opencv-headless. **Verdict: No-Go now** (ABI/alpha/package-name conflict `rapidocrlite`→`rapidocr`); use the Docling plugin evaluated in section 4 for PP-OCRv6 evaluation.
- PP-OCRv6 weights in the official ONNX repos are Apache-2.0: `PaddlePaddle/PP-OCRv6_medium_det_onnx` rev `61323801669c338b7891481ec7bac61ce31b576a` (`inference.onnx` 62,032,837 B sha256 `eb13b44b25bb36f89528b68720af8a61d9cf381176107f465db1757b65d086e1`) and `PaddlePaddle/PP-OCRv6_medium_rec_onnx` rev `50c7eacafc52fa7bcf4194e8cd08e46f8558504b` (`inference.onnx` 76,554,979 B sha256 `9c09abf0957f7968c7586464b7397b84ad2387a0497a351af40e9acc71b673ba`).

## 6. Recommendations (no production changes made)

1. **Keep PaddleOCR-VL 1.6 Q8 as the production default until the 1.8 Physics p4 coverage drop is addressed**; if adopted, pin official BF16 (or fully benchmark community Q8_0) with the verified hashes above. Add regression pages for German p15/p40 and Physics p4 `36.6` before any pin flip.
2. **Do not adopt PP-OCRv6 as the default OCR.** If a German-heavy opt-in profile is pursued, evaluate it only via `docling-pp-ocrv6==0.3.1` (MIT) with `allow_external_plugins=True` **and** `whole_page=True` (`PPOCRV6_WHOLE_PAGE=1`); the plugin's default per-layout-box mode is slower and worse. Require calibrated confidence thresholds and a larger opt-in corpus before shipping; do not change bundle pins in this audit.
3. **Version hygiene only:** align `docling` bundle pins with optional `2.159.2` and `pymupdf` bundles (2.2→2.3) in a separate packaging pass; no OCR quality gain expected from those bumps.
4. **Watch, do not integrate now:** PP-DocLayoutV4 (needs Docling polygon/reading-order adapter), Granite-Docling V2 (needs GGUF + merged llama.cpp + DocLang conversion), MiniCPM-OCR-Jev (needs judge stage + benchmark), RapidOCRLite (needs stable non-alpha CPython 3.12 wheels).

## 7. Artifacts and verification

- Temp audit root: `/tmp/lore-upgrade-audit` (models, cache, venvs, temp vaults, oriented fixtures, harness scripts, results, raw logs). It is outside the repository and may be deleted; production artifacts were never touched.
- Raw result files: `results/paddle/vl16-q8/vl16-q8_result.json`, `results/paddle/vl18-bf16/vl18-bf16_result.json`, `results/paddle_summary.json`, `results/metrics_vl16.json`, `results/metrics_vl18.json`, `results/eos_check.json`, `results/eos_nostop_3072_bf16.json`, `results/docling/*` (per-set baseline/ppocrv6 JSON + `*_ppocrv6_whole*` whole-page runs + `mem_bench` JSON), `results/docling_summary.json`, `results/verify_pins.json`, `results/recheck_pins.json`.
- Repository check after audit: only `docs/MODEL_UPGRADE_AUDIT_2026-12-30.md` and the top summary entry in `docs/FINDINGS_AND_EXPERIMENTS.md` changed; no production code, `models.json`, lockfiles, bundle requirements, or real-vault files changed.


## Appendix A — PaddleOCR-VL per-page A/B metrics (candidate text; rejected pages measured via forced rescue)

| Page | Gate 1.6 / 1.8 | Numeric or probe retention 1.6 → 1.8 | Bag CER 1.6 → 1.8 | Ordered CER 1.6 → 1.8 | Word-LCS 1.6 → 1.8 | Wall s 1.6 → 1.8 |
| :--- | :--- | ---: | ---: | ---: | ---: | ---: |
| physics-p4 | accepted / rejected | 10/10 probes → 10/10 probes | 0.596 → 0.551 | 0.908 → 0.807 | 0.518 → 0.526 | 19.7 → 11.0 |
| serlo-p1 | rejected / rejected | 1.000 → 1.000 | 0.323 → 0.333 | 0.420 → 0.431 | 0.670 → 0.665 | 15.2 → 14.7 |
| serlo-p2 | rejected / rejected | 1.000 → 1.000 | 0.366 → 0.366 | 0.487 → 0.464 | 0.620 → 0.620 | 16.8 → 12.8 |
| serlo-p3 | rejected / rejected | 1.000 → 1.000 | 0.441 → 0.483 | 0.598 → 0.636 | 0.591 → 0.580 | 11.6 → 12.9 |
| serlo-p4 | rejected / rejected | 1.000 → 1.000 | 0.513 → 0.528 | 0.636 → 0.653 | 0.533 → 0.530 | 10.5 → 11.3 |
| serlo-p5 | accepted / accepted | 1.000 → 1.000 | 0.376 → 0.371 | 0.591 → 0.526 | 0.713 → 0.719 | 11.6* → 12.1* |
| serlo-p6 | rejected / rejected | 1.000 → 1.000 | 0.471 → 0.460 | 0.593 → 0.555 | 0.530 → 0.538 | 11.5 → 12.4 |
| serlo-p7 | rejected / accepted | 0.833 → 0.833 | 0.493 → 0.510 | 0.763 → 0.730 | 0.651 → 0.651 | 12.9 → 12.1* |
| messy-p9 | accepted / accepted | 1.000 → 1.000 | 0.323 → 0.324 | 0.427 → 0.422 | 0.670 → 0.667 | 13.0 → 12.7 |
| messy-p10 | accepted / accepted | 1.000 → 1.000 | 0.392 → 0.360 | 0.511 → 0.487 | 0.613 → 0.625 | 11.6 → 12.9 |
| messy-p11 | rejected / rejected | 1.000 → 1.000 | 0.472 → 0.464 | 0.691 → 0.576 | 0.521 → 0.590 | 11.7 → 11.0 |
| messy-p12 | accepted / accepted | 1.000 → 1.000 | 0.601 → 0.543 | 0.703 → 0.648 | 0.514 → 0.533 | 9.5 → 10.2 |
| grammar-p1 | forced / forced | 0.500 → 1.000 | 0.130 → 0.000 | 0.463 → 0.300 | 0.731 → 0.802 | 10.9 → 9.1 |
| grammar-p2 | forced / forced | 1.000 → 1.000 | 0.008 → 0.000 | 0.169 → 0.165 | 0.979 → 0.984 | 9.5 → 10.4 |
| german-p15 | rejected / accepted | 6/8 probes → 8/8 probes | 0.293 → 0.247 | 0.242 → 0.190 | 0.688 → 0.726 | 12.3 → 14.0 |
| german-p40 | accepted / accepted | 7/9 probes → 9/9 probes | 0.234 → 0.099 | 0.166 → 0.156 | 0.723 → 0.829 | 11.2 → 13.0 |
| german-p202 | accepted / accepted | 2/2 probes → 2/2 probes | 1.000 → 1.000 | 1.000 → 1.000 | 0.000 → 0.000 | 7.2 → 7.2 |

`*` Serlo p5/p7 were accepted inside the 7-page book gate run; shown wall is that run's per-page average (81.5 s / 84.7 s total ÷ 7 = 11.64 / 12.10 s per page). All other walls are single-page `--force`/gate invocation wall times including server startup.

