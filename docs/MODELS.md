# Models

Lore runs GGUF models through **llama.cpp**. There is no Ollama and no system
service: the app starts `llama-server` only for the stage that needs it and stops
it afterwards. The model manager decides what is worth downloading for this
machine.

## Where things live

| | |
|---|---|
| Models | `%LOCALAPPDATA%\Lore\models` (Windows), `~/Library/Application Support/Lore/models` (macOS), `~/.local/share/lore/models` (Linux) |
| Override | `LORE_MODELS_DIR` |
| llama.cpp | `tools/llama/llama-server.exe`, fetched with `scripts/fetch-llama.ps1` |
| Selection | `lore.toml` in the vault, one id per role |

## Recommendations

The Models screen and `lore models list` pick the highest-tier model whose
minimum memory fits the detected accelerator. On a 24 GB RTX 4090 that is:

| Role | Model | Size |
|---|---|---|
| Embedding | Qwen3-Embedding 4B (Q4_K_M) | 2.4 GB |
| Captioning | Qwen3-VL 8B (Q4_K_M) + projector | 6.2 GB |
| Summaries | Qwen3.5 9B (Q4_K_M) | 5.7 GB |
| Reranking | Qwen3-Reranker 0.6B (Q8_0) | 0.6 GB |

Smaller machines fall back to EmbeddingGemma 2 or Qwen3-Embedding 0.6B,
Qwen3-VL 4B or Gemma 4 12B, Qwen3.5 4B, and the same reranker. CPU-only
machines get EmbeddingGemma 2 / Qwen3-Embedding 0.6B, Qwen3-VL 2B, Qwen3.5 4B
and Qwen3-Reranker 0.6B.

The catalog tracks the current generation per role:

- **Text embeddings** — Qwen3-Embedding (0.6B/4B/8B) is still the current Qwen
  text-embedding line; EmbeddingGemma 2 (2026) is the fast 768-dim option.
  BGE-M3 is kept at tier 0 for existing vaults.
- **Vision** — Qwen3-VL (2B/4B/8B/30B-A3B) and Gemma 4 12B; Qwen2.5-VL 3B and
  Gemma 3 4B are legacy.
- **Text generation** — Qwen3.5 (4B/9B/27B). It thinks by default, so the
  summarizer must send `chat_template_kwargs: {"enable_thinking": false}`.
  Qwen2.5 7B/14B are legacy.
- **Reranking** — Qwen3-Reranker 0.6B replaces BGE-Reranker v2 m3 and returns
  calibrated 0-1 scores. On the fixture it lifts MRR from 0.92 to 1.00 while
  BGE stayed at 0.92.

The captioning role is a ladder, not one model: Qwen3-VL 2B (CPU), 4B (8–12 GB),
Gemma 4 12B QAT (10–14 GB), Qwen3-VL 8B (14 GB+), and Qwen3-VL 30B-A3B
(26 GB+, a 3B-active MoE that needs a 20 GB download). The legacy Gemma 3 4B
and Qwen2.5-VL 3B stay in the catalog so existing vaults keep working, but they
are never recommended. Qwen3-VL is the default for diagram labels and chart
text; Gemma 4 reads more naturally in German.

A new vault selects this set at `lore init`, and the first app start does the
same for a vault without `lore.toml`. On Apple Silicon only two thirds of the
unified memory is treated as accelerator memory, because macOS reserves the
rest.

## Applying a set

```bash
lore models pull --recommended                    # download + activate
lore models pull --recommended --download-only    # download only
```

The Models screen button says **Set up · N GB to download** (or **Use
recommended** when everything is present). Settings → Models does the same from
the summary card. Installed models are selected immediately; missing ones are
selected when their download finishes, so the config never points at a file that
is absent. Selecting a model for a role does not affect the others.

If a selected model is deleted, the Models screen picks the best installed
alternative for that role. At app startup a selected-but-missing model is
replaced the same way; if nothing for the role is installed, the recommendation
stays visible so the user knows what to download.

Downloads are resumable. Cancel in the Models screen keeps the `.part` file; the
next Download, or re-running `lore models pull`, sends a `Range` request and
continues. `lore models remove` deletes partial files as well.

Models are run one at a time; 24 GB is enough for the recommended set. The
catalog also carries 26 GB+ entries (Qwen3-VL 30B-A3B, Qwen3.5 27B,
Qwen3-Embedding 8B) for larger cards.

## Commands

```bash
lore models list
lore models dir
lore models pull qwen3-embedding-4b-q4
lore models pull --recommended
lore models use qwen3-embedding-4b-q4
```

`pull` writes to a `.part` file and only renames after the byte count matches.
`use` stores the id in `lore.toml` for that role.

## Using the captioning model

```bash
lore caption
lore caption --book mathematik-6-brueche
lore caption --force            # replace existing captions
```

`lore caption` starts `llama-server` with the model and its vision projector,
sends each crop as a data URI, and writes the returned description into
`figures.json` with `ai_generated: true`. Figures that already have a caption
are skipped unless `--force` is passed. Re-extracting a book keeps AI captions
by figure id. The model is stopped afterwards, like every other stage. The
Figures tab runs the same job in the app with progress in Jobs.

## Using the summarizer

```bash
lore summarize
lore summarize --book mathematik-6-brueche
lore summarize --force          # replace existing summaries
```

`lore summarize` starts `llama-server` with the selected text model, groups the
chunks by chapter and section, and writes `summaries.json`. Section summaries
are generated first; chapter overviews are generated from those section
summaries, so long chapters are summarized hierarchically instead of being
truncated. Requests set `chat_template_kwargs.enable_thinking = false`, because
Qwen3.5 otherwise emits a reasoning trace before the answer. Books that already
have summaries are skipped unless `--force` is passed. The Summaries tab runs
the same job in the app with progress in Jobs.

## Using the embedding model

```bash
lore embed
lore embed --book mathematik-6-brueche
lore search "Dezimalzahl" --hybrid
lore eval --hybrid
```

`lore embed` starts `llama-server` with the selected model, batches eight chunks
at a time, writes 1024/2560-dim vectors into SQLite with the model id and
dimension, and kills the server on exit. Hybrid search filters vectors by the
selected model, so an old model never contaminates a new query space.

The desktop Search screen uses the same model for query embeddings. The server
starts on the first hybrid query, is owned by the app, and is killed on exit.
On Windows a job object kills it even if Lore is force-killed.

The reranker is used in the query path: `lore search`, `lore eval` and the
desktop Search screen score the top 30 candidates with the selected model before
cutting to the requested number of results.

## UI

The **Models** screen (`Ctrl/⌘ 4`) shows:

- detected OS, backend and accelerator memory;
- the recommended set for this machine;
- every catalog model with licence, size, installed/selected badges;
- actual disk usage per model and in total;
- download progress, a Use button, and Delete with confirmation.

## Adding a model

Add a `ModelSpec` to `crates/lore-core/src/models.rs`. Verify the URL with a
`HEAD` request, record the exact byte size, the memory floor, the licence, and
the role. Embedding models also record their dimension, which the index guard
will use.

## Licences

Each card shows the model licence. They differ: Gemma uses the Gemma Terms,
Qwen3-Embedding and Qwen2.5 are Apache-2.0, BGE models are MIT/Apache-2.0.
Check before sharing generated content.
