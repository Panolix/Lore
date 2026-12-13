# Audit verification — 10 November 2026

The supplied Sonnet audit reviewed GitHub `63daf95` statically and did not see
the local taxonomy/evaluation continuation. Earlier B-numbered audit history is
preserved in `history/2026-11-08-audit-verification.md`.

## Findings addressed by this continuation

| Audit item | Current result | Regression coverage / limit |
|---|---|---|
| H3 missing/failed vault remembered | Fixed | Missing path not recreated/replaced; broken DB bytes/location preserved; first-launch success |
| H1 unpinned/unhashed weights | Fixed for catalog/downloads | Every weight/projector requires commit SHA + hash; metadata checked against public repository APIs |
| H2 license ambiguity | Metadata improved; distribution decision open | Standard MIT text in LICENSE; Apache alternative retained; PyMuPDF not relicensed |
| M1 inaccessible 4B reranker | Download source corrected/pinned | Public third-party file exists; runtime/template/quality still unvalidated |
| M2 extractor default | Explicitly retained by user preference | Page-based evaluation supported; no blind default flip |
| M3 bulk approval | Fixed | Confirmation, counts; embedding-only candidates excluded |
| M4 Review hides corrupt files | Fixed | Per-file warnings, background loading; corrupt bytes retained |
| M5 Health frame I/O/writes | Fixed | Read-only background inspection; no implicit report write/repaint retry loop |
| M6 material selection I/O/errors/Unit heuristic | Fixed | Worker, error/retry state, structure-based opening, German regression |
| M7 image cache | Fixed main defects | Bounded decode queue/limits, 64 MiB texture budget/LRU, stamp/reload invalidation |
| M8 bundle import | Hardened | Mandatory complete safe hashes, nested files/taxonomy/links, preflight and post-swap rollback tests; not crash-atomic |
| M9 error-path panics/release diagnostics | Improved | Fallible startup, persistent log/panic hook; log-directory failures still possible |
| M10 ignored proposal decision failure | Fixed | Journaled application, shared writer lock; finalization-failure/no-second-apply tests |
| L1 predictable API key | Randomness fixed | OS-generated 256-bit key; command-line visibility/port reservation remain |
| L2 completed .part resume | Handled | HTTP 416 completion requires exact size + trusted hash |
| L3 CI/toolchain | Published checkpoint verified | Rust 1.92 Windows/Linux build/tests/clippy passed; audit checks permission fixed in local workflow |
| L5 poisoned download state | Improved | Error state instead of GUI panic; failed selection intent cleared |
| L16 incomplete Agent context claim | Corrected | Passage JSON adds printed pages/exercise label and data note; no exact-MCP claim |
| L17 model-vector mismatch | Fixed | Selected-model current-vector check and explicit keyword fallback |
| Unverified stuck cards/Detail cloning | Not defects on reviewed code | Downloads reaped; detail moved with take(), not deep-cloned |

Additional finding: multiple models used the same local projector filename.
Projectors now use `<model-id>--<remote-filename>`; deleting one cannot delete
another's or an ambiguous legacy file. Paddle/Granite filenames and Granite's
missing projector were corrected. Unmeasured model-superiority notes were removed.

## Verification and scope

Run the commands in root `HANDOFF.md`. Results are summarized in `STATUS.md`.
The reliability checkpoint recorded **193 Rust pass, 2 ignored; 26 Python pass**.
After native Office/image import: **205 Rust pass, 2 ignored; 32 Python pass**,
formatting, locked all-target clippy with warnings denied, and CLI/desktop builds pass
on Rust 1.94.1. Native synthetic converter/reader and bundle checks are in `FORMATS.md`.
The source-media continuation records **216 Rust pass, 2 ignored; 35 Python pass**
on Windows, with locked clippy and both debug builds passing. Native figure refs
previously lost during Rust rewrites are preserved; contributing block IDs survive
cache migration and bundle roundtrips. New tests cover path/size bounds, missing
pixels, old read-only caches, corrected units and general knowledge context.
Independent CLI/MCP byte-integrity checks are documented in `MEDIA.md`.
Current continuation: **249 Rust pass, 2 ignored; 41 Python pass** on Rust 1.99.1,
with locked clippy and both debug builds passing. Tesseract was updated to 5.5.3
in a user-local install; Docling is permanent/auto-discovered and the local vault
opts into Torch CUDA OCR. Category browsing/export, scoped CLI search, media briefs,
reviewed media descriptions (CLI and desktop Review), the conservative hybrid
no-match gate, MCP opt-in hybrid, off-thread vault writes, interrupted-operation
recovery, catalog locking and model-server startup hardening were added without
changing the source-media contracts. The installed Qwen3-VL 8B was benchmarked on
nine real demo images; descriptions remain review-only drafts. OCR was compared on
five forced-image demo pages; hybrid was calibrated on a 20-question demo set and
the real English 9 book (gate raised to 0.45). A private Windows release-candidate
zip was packaged and smoke-tested. Tests use synthetic/temp material; they do not
certify classroom/model quality. No real vault OCR ran and no new Lore GGUF models
were downloaded; the real vault helper/vision selection is Qwen3-VL 8B.

CI now treats the vulnerability audit as blocking; the latest push run was green on
Windows, Linux and audit. The six remaining unmaintained crates (including the
direct `chrono` timestamp dependency) and distribution-sensitive PyMuPDF decision
are recorded in `DEPENDENCIES.md`; curriculum YAML moved to `serde-saphyr` to remove
`unsafe-libyaml`. Native smoke covered
WGPU/Glow startup, Settings rescan, Search media thumbnails and a real Review
recovery retry.

Open work is tracked only in `PLAN_STATUS.md`; this file records evidence, not
a second independently maintained task list.
