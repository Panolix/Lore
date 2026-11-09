# Performance checks — 8 November 2026

9 November source-media continuation: hardware was confirmed as Ryzen 7 7800X3D
(8 cores/16 threads), 32 GB RAM and RTX 4090. Native source bytes are transferred
without resizing/recompression; metadata/header/hash work uses the CPU. No new
model-speed or quality benchmark is claimed. The measured runtime-provider gap
(CUDA PyTorch, CPU-only ONNX recognition) and next comparison are in `MODELS.md`.

These are local **runtime/scaling smoke tests**, not model-quality comparisons.
All fixtures are synthetic; no publisher material or real-vault embeddings were
changed. Windows/RTX 4090, debug Lore build, installed llama.cpp build **12189**
(`80d2c0c2c`, CUDA 12). Timings are observations, not CI thresholds or guarantees.

## Native model warm-up and reuse

An isolated two-book/three-passage vault was indexed with the already-installed
Qwen3-Embedding 4B Q4 model: **3 real vectors, 2560 dimensions**. Temporary hard
links kept model presets away from the user's model directory; separate app
settings and temporary logs kept real settings untouched. No model download ran.

Windows UI Automation exercised the real query editor, Semantic/Rerank controls,
search, and navigation:

| Observed action | Wall time |
|---|---:|
| First semantic search, new router/model processes | 2343 ms |
| Library navigation while that model was still loading | 63 ms |
| Warm semantic search | 117 ms |
| First search enabling the installed 0.6B reranker | 987 ms |
| Warm embedding + reranking search | 89 ms |

The same router **and embedding child** survived repeated queries; both model
children were loaded after enabling rerank. All own model processes stopped on
app exit, and no skipped-model/error toast appeared. Original GGUF sizes and
modification times were unchanged. These times include UI frames/automation;
"new processes" is **not** a cold disk-cache claim.

This check found that egui 0.33's text input ignored native `SetValue` requests.
Lore now handles them for the search field, preserves its single-line behavior,
and invalidates old results just as typed edits do. Disabled/invalid requests are
ignored. Other metadata text inputs were not covered by this native test.

Keep the embedding selection unchanged and reranking opt-in: successful runtime
calls do not overturn the earlier 0.6B rerank quality regression. Native topic
synthesis/helper/vision remains unverified: neither catalogued helper's complete
weights/projector set was installed. No replacement was downloaded.

## Streaming hybrid retrieval

`Store::search_hybrid` now borrows one SQLite vector BLOB at a time and retains a
bounded best-candidate heap. It no longer collects every vector and passage before
scoring. Full text/citations are materialized only for retained candidates.

- RRF weights and the 3× candidate budget are unchanged.
- Equal dense/fused scores use deterministic chunk-ID ordering.
- Keyword fallback now honors the requested limit, rather than leaking the larger
  candidate count. Stale hashes/wrong models and malformed vector lengths are skipped.
- A materialized reference regression checks rankings, scores, filters and citations.
- The public full-vector export helper remains available; this optimization is
  specifically the hybrid-query path. CPU scanning is still linear in vector count.

Fixture: **100 books, 10,000 passages, 2560-dimensional synthetic vectors**, roughly
100 MB of vector data, 10 shared topics. Warm local files; three query samples.
Model inference and native rendering are excluded from this table.

| Debug probe | Before | Streaming |
|---|---:|---:|
| Hybrid query, median | 3640.7 ms | 905.2 ms |
| Keyword query, median | 33.5 ms | 35.4 ms |
| Whole test-process peak working set | 147.82 MiB | 13.79 MiB |
| Catalog worker build | 154.9 ms | 155.0 ms |

Observed hybrid speed-up: **4.02×**; test-process peak memory fell about **91%**.
The working-set figure includes fixture setup/test code, is not an allocation
trace, and is **not** the desktop app's or model's memory footprint. The before
report was captured before the optimization; do not reset/discard the working
tree to recreate it. No new gold-set retrieval-quality measurement was run.

## Larger native UI and distinct-topic stress

The native app opened the same 100-book/10,000-passage fixture, with an empty
models folder and semantic search explicitly switched off:

| Native observation | 10 shared topics | 1000 distinct topics |
|---|---:|---:|
| App startup → loaded catalog | 1332 ms | 1857 ms |
| Catalog → Library | 165 ms | 268 ms |
| Library → Search | 48 ms | 29 ms |
| Keyword search → 20 results | 165 ms | 113 ms |
| App peak working set | ~332 MiB | ~360 MiB |

These include automation/frame/scheduling overhead; they do not establish 60 fps
or prove native 10,000-vector inference performance. Native models and large
synthetic vector scoring were checked separately.

The distinct-topic baseline took **15,638 ms**; the new cached matcher with exact
frequency bounds/banded edit distance takes **205.6 ms** (~76×), with **215.2 ms**
rebuilds including indexed synthesis carry-over. Output equivalence is checked
against the full original algorithm, including non-transitive aliases and Unicode.
Grouping now supports progress/cancellation during comparisons. The final probe
is `lore-profile-catalog-final-0e9eb361/profile.json`; hybrid median remained ~870 ms.
Catalog rendering still lays out all cards; more UI scaling remains separate.

## Reproduce the synthetic core probe

The ignored test in `crates/lore-app/src/profiling.rs` needs no model, sidecar,
remembered app config, or private vault. It creates ~100 MB of vectors. Regular
workspace tests intentionally skip it; its 180-second limit is an operational
timeout, not a performance threshold.

```powershell
$env:LORE_PROFILE_DIR = Join-Path "$env:LOCALAPPDATA\Temp\opencode" ("lore-profile-" + [guid]::NewGuid().ToString('N'))
Remove-Item Env:LORE_PROFILE_UNIQUE_TOPICS -ErrorAction SilentlyContinue
cargo test -p lore-app --locked profiling::profile_synthetic_scale -- --ignored --nocapture --test-threads=1
```

The output directory must be **new/empty**; `profile.json` and the synthetic vault
remain there when explicitly selected. Without `LORE_PROFILE_DIR` the temporary
fixture is cleaned up. Set `LORE_PROFILE_UNIQUE_TOPICS=1` and use another empty
directory for the distinct-topic case. Keep concurrent benchmarks/model loads
separate when comparing observations.

Local evidence under `%LOCALAPPDATA%\Temp\opencode`:

- `lore-profile-before-0e9eb361/profile.json`
- `lore-profile-after-0e9eb361/profile.json` and `native-profile.json`
- `lore-profile-unique-0e9eb361/profile.json` and `native-profile.json`
- `lore-profile-catalog-final-0e9eb361/profile.json` (optimized build + rebuild)
- `lore-model-native-0e9eb361/native-model-metrics.json` and saved router logs
- Temporary native helpers: `lore-model-native-fixture-0e9eb361.py`,
  `lore-model-native-smoke-0e9eb361.ps1`, `lore-large-native-smoke-0e9eb361.ps1`

Those local helper/evidence files are not versioned. The reusable core probe and
its differential/edge-case regressions are in the repository.

## Quality-first GPU continuation

Performance optimization is not a CPU-only/model-downgrade policy. The 4090 now
also runs semantic curriculum discovery using fresh full passage/context vectors.
Five synthetic paraphrase topics had correct strongest evidence in the actual
GPU check where lexical suggestions found none; native Review displayed the
model/cited candidates, preserved rejection, and never auto-approved or replaced
the search index. `docs/CURRICULUM.md` documents the workflow and explicit model test.

Correct matches scored ~0.43–0.53 with parent context (the independent probe
~0.38–0.49). An uncalibrated 0.55 cutoff hid them all, so default discovery is
rank-based with an optional user floor—not a probability/precision claim. Broader
negative/classroom and stronger-model comparisons are required for best-model or
default-reranking decisions. Local evidence: `lore-semantic-quality-0e9eb361/quality-report.json`.
