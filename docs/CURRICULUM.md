# Curriculum tags

Lore does not invent a topic structure. You import the curriculum, review its
tree, and approve book-level candidates backed by representative passages.

## Import

In the app: **Settings → Index → Curriculum → Import curriculum…**.

Or with the CLI:

```bash
lore curriculum import "Curriculum Englisch.yaml"
lore curriculum list
lore curriculum show GY-EN-9-10-2019
```

Files live in `vault/curriculum/`. They are editable and versioned with the
vault.

## File format

```yaml
schema_version: 1
id: GY-EN-9-10-2019
subject: English
school_type: Gymnasium
grade: 9
version: "2019"
nodes:
  - id: GY-EN-9-10-LB2
    label: Linguistische Grundlagen
    label_en: Linguistic foundations
    aliases: [grammar, Grammatik, vocabulary]
    children:
      - id: GY-EN-9-10-LB2-2
        label: Passiv
        label_en: Passive voice
        aliases: [passive, passive voice, by-agent]
```

- `id` is stable and must never change after tags reference it.
- `label` is the German label; `label_en` and `aliases` add matching terms.
- `grade` is the first grade of the band. A grade 9/10 book uses `grade: 9`.
- Children can be nested. IDs are global within the curriculum.

## Heading-only suggestions

1. Group units by `chapter || section`.
2. Match the heading against node labels and aliases using whole words only.
   Common textbook words (`part`, `unit`, `practice`, `task`) are ignored.
3. If the heading is generic, a weaker match uses the first 1,200 characters of
   the section text.
4. Keep the top three nodes per section, then collapse to one row per book/node.
5. **Review → Suggestions** or `lore tags approve|reject`.

Approval adds the label to the material's `book.json` tags. Rejected/approved
decisions are remembered across regeneration; a model does not override them.

## GPU semantic candidates

For quality-focused discovery: **material menu → Find semantic tags (model)**,
choose the curriculum, then **Generate candidates**. The background job uses the
selected embedding model's configured backend (CUDA when a supported GPU runtime is configured).
Review → **All matches** shows the model, raw similarity and cited candidate text.

```bash
lore tags suggest --book biology --curriculum biology-6 --semantic
# Optional, only after validating score behavior on your own material:
lore tags suggest --book biology --curriculum biology-6 --semantic --minimum-similarity 0.4
```

Fresh document embeddings include current title/context/full passage text;
concept queries include bilingual labels, aliases and parent context. Only leaf
concepts compete, with up to three matches per passage and three strongest cited
excerpts per node. Exact heading matches are retained alongside model evidence.
Fresh temporary vectors do **not** replace the search index. No smaller model or
reranker is silently substituted for speed.

Cosine is **not a probability**. The default keeps ranked candidates (floor 0);
a native test's correct paraphrases scored below 0.55, so that arbitrary cutoff
was removed. This is recall-oriented discovery for review, not automatic tagging
or calibrated precision. A five-reference synthetic GPU check found the correct
strongest passages where rules found none; broader real/negative tests are needed.

Material/curriculum drift and invalid model output abort before commit. Review
decisions are reread under short writer locks; future schemas/different curricula
are not overwritten. This format currently stores one active curriculum per
material. Text/page evidence that changed cannot be approved until regenerated.
Locks coordinate cooperating Lore writers; manual external file edits are not
made transactional with the database/book JSON.

An explicit installed-model smoke test is available (normally ignored by CI):

```powershell
$env:LORE_TAG_TEST_MODEL = 'qwen3-embedding-4b-q4'
cargo test -p lore-extract --locked installed_model_paraphrase_quality_smoke -- --ignored --nocapture --test-threads=1
```

It uses synthetic text/temporary model links, requests the configured GPU layers,
performs no download and requires each test topic's strongest passage to be correct.

## Current local curricula

The vault has Gymnasium English curricula for grades 5/6, 7/8 and 9/10, built
from the official Saxony `Curriculum Englisch` PDF:

- `GY-EN-5-6-2019.yaml`
- `GY-EN-7-8-2019.yaml`
- `GY-EN-9-10-2019.yaml`

The source PDF is kept at `vault/curriculum/source/Curriculum Englisch.pdf`.
They are local material, not part of the source repository.

## What is not automatic

- Semantic similarity is implemented, but model re-ranking/automatic approval
  are not enabled without quality evidence. The installed 0.6B reranker previously
  worsened retrieval, which is not a reason to switch it on for tags blindly.
- Map and figure tag suggestions from legends and captions are later work.
- Search now offers curriculum/node filters in the GUI. CLI search accepts
  `--curriculum <id> --curriculum-node <node>`; MCP accepts the same optional
  IDs. Descendants are included; only explicitly approved stable-ID membership
  qualifies. This selects whole materials, not proof every passage covers the node.
- CLI `topics --curriculum <id> --node <node> --json` and MCP `list_topics`
  can return a taxonomy/subtree; omitted curriculum retains catalog behavior.
