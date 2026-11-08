# Curriculum tags

Lore does not invent a topic structure. You import the curriculum once, review
the parsed tree, and then approve tag suggestions per section.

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

## How suggestions work

1. Group units by `chapter || section`.
2. Match the heading against node labels and aliases using whole words only.
   Common textbook words (`part`, `unit`, `practice`, `task`) are ignored.
3. If the heading is generic, a weaker match uses the first 1,200 characters of
   the section text.
4. Keep the top four nodes per section.
5. **Review → Suggestions** or `lore tags approve|reject`.

Approving a section applies the decision to every unit in that section and adds
the label to `book.json` tags. Rejected suggestions are remembered.

## Current local curricula

The vault has Gymnasium English curricula for grades 5/6, 7/8 and 9/10, built
from the official Saxony `Curriculum Englisch` PDF:

- `GY-EN-5-6-2019.yaml`
- `GY-EN-7-8-2019.yaml`
- `GY-EN-9-10-2019.yaml`

The source PDF is kept at `vault/curriculum/source/Curriculum Englisch.pdf`.
They are local material, not part of the source repository.

## What is not automatic

- Embedding similarity and a local-model re-rank are not wired into suggestions
  yet; the rule matcher is deterministic.
- Map and figure tag suggestions from legends and captions are later work.
- A curriculum node filter in Search is later work.
