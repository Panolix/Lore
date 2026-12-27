//! GPU-backed semantic curriculum candidates, never automatic tag approval.
//! Fresh document embeddings include current metadata; the vault index is not
//! changed. Decisions are reread at commit time and evidence is checked for drift.
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::Path;

use lore_core::{
    Book, Chunk, CoreError, Curriculum, CurriculumNode, Result, Store, TagEvidence, TagFile,
    TagSuggestion, Vault,
};

pub trait TagEmbeddingClient {
    fn embed_documents(&self, texts: &[String]) -> Result<Vec<Vec<f32>>>;
    fn embed_queries(&self, texts: &[String]) -> Result<Vec<Vec<f32>>>;
}

pub struct RouterTagEmbedding<'a> {
    pub router: &'a lore_infer::Router,
    pub spec: &'a lore_core::ModelSpec,
}

impl TagEmbeddingClient for RouterTagEmbedding<'_> {
    fn embed_documents(&self, texts: &[String]) -> Result<Vec<Vec<f32>>> {
        let vectors = self
            .router
            .embed(&self.spec.id, texts, &self.spec.server.document_prefix)
            .map_err(|e| CoreError::msg(e.to_string()))?;
        check_catalog_dimension(self.spec, &vectors)?;
        Ok(vectors)
    }
    fn embed_queries(&self, texts: &[String]) -> Result<Vec<Vec<f32>>> {
        let vectors = self
            .router
            .embed(&self.spec.id, texts, &self.spec.server.query_prefix)
            .map_err(|e| CoreError::msg(e.to_string()))?;
        check_catalog_dimension(self.spec, &vectors)?;
        Ok(vectors)
    }
}

fn check_catalog_dimension(spec: &lore_core::ModelSpec, vectors: &[Vec<f32>]) -> Result<()> {
    if let Some(dim) = spec.dim
        && vectors.iter().any(|vector| vector.len() != dim as usize)
    {
        return Err(CoreError::msg(
            "Embedding dimension does not match the selected model catalog entry",
        ));
    }
    Ok(())
}

pub struct SemanticTagRequest<'a> {
    pub vault: &'a Vault,
    pub store: &'a Store,
    pub book: &'a Book,
    pub curriculum: &'a Curriculum,
    pub curriculum_path: &'a Path,
    pub model_id: &'a str,
    /// A review-candidate floor, not a calibrated confidence probability.
    pub minimum_similarity: f32,
}

fn leaf_queries(curriculum: &Curriculum) -> Result<Vec<(&CurriculumNode, String)>> {
    if curriculum.schema_version != lore_core::curriculum::CURRICULUM_SCHEMA_VERSION
        || curriculum.id.trim().is_empty()
    {
        return Err(CoreError::msg("Unsupported or unnamed curriculum"));
    }
    let mut ids = HashSet::new();
    for (_, node) in lore_core::flatten_curriculum(curriculum) {
        if node.id.trim().is_empty() || node.label.trim().is_empty() || !ids.insert(&node.id) {
            return Err(CoreError::msg(
                "Curriculum nodes need unique, nonempty IDs and labels",
            ));
        }
    }
    fn visit<'a>(
        nodes: &'a [CurriculumNode],
        path: &str,
        curriculum: &Curriculum,
        out: &mut Vec<(&'a CurriculumNode, String)>,
    ) {
        for node in nodes {
            let path = if path.is_empty() {
                node.label.clone()
            } else {
                format!("{path} > {}", node.label)
            };
            if node.children.is_empty() {
                out.push((
                    node,
                    format!(
                        "{} · grade {}. Curriculum topic: {path}. English: {}. Aliases: {}.",
                        curriculum.subject,
                        curriculum.grade,
                        node.label_en.as_deref().unwrap_or(""),
                        node.aliases.join(", ")
                    ),
                ));
            } else {
                visit(&node.children, &path, curriculum, out);
            }
        }
    }
    let mut out = Vec::new();
    visit(&curriculum.nodes, "", curriculum, &mut out);
    if out.is_empty() {
        return Err(CoreError::msg("Curriculum has no leaf topics"));
    }
    Ok(out)
}

fn evidence_snapshot(book: &Book, chunks: &[Chunk]) -> Result<String> {
    Ok(lore_core::content_hash(&serde_json::to_string(&(
        &book.slug,
        &book.title,
        &book.subject,
        book.grade,
        &book.language,
        chunks,
    ))?))
}

fn vectors(
    client: &impl TagEmbeddingClient,
    texts: &[String],
    queries: bool,
    progress: &mut dyn FnMut(f32, &str),
) -> Result<Vec<Vec<f32>>> {
    let mut all = Vec::new();
    let batches = texts.len().div_ceil(8).max(1);
    for (index, batch) in texts.chunks(8).enumerate() {
        let vectors = if queries {
            client.embed_queries(batch)?
        } else {
            client.embed_documents(batch)?
        };
        if vectors.len() != batch.len() {
            return Err(CoreError::msg("Model embedding count mismatch"));
        }
        all.extend(vectors);
        progress(
            (index + 1) as f32 / batches as f32,
            if queries {
                "embedding curriculum concepts"
            } else {
                "embedding current passage evidence"
            },
        );
    }
    Ok(all)
}

fn norms(vectors: &[Vec<f32>], dimension: usize) -> Result<Vec<f64>> {
    vectors
        .iter()
        .map(|vector| {
            if dimension == 0 || vector.len() != dimension || vector.iter().any(|v| !v.is_finite())
            {
                return Err(CoreError::msg(
                    "Invalid model embedding dimensions or values",
                ));
            }
            let norm = vector
                .iter()
                .map(|v| (*v as f64).powi(2))
                .sum::<f64>()
                .sqrt();
            if norm <= 0.0 || !norm.is_finite() {
                return Err(CoreError::msg("Model returned a zero/invalid embedding"));
            }
            Ok(norm)
        })
        .collect()
}

pub fn suggest_semantic_tags(
    client: &impl TagEmbeddingClient,
    request: &SemanticTagRequest<'_>,
    progress: &mut dyn FnMut(f32, &str),
) -> Result<TagFile> {
    let r = request;
    if !r.minimum_similarity.is_finite() || !(0.0..=1.0).contains(&r.minimum_similarity) {
        return Err(CoreError::msg("Similarity floor must be between 0 and 1"));
    }
    let previous = lore_core::curriculum::read_tags(r.vault, &r.book.slug)?;
    if previous.schema_version > lore_core::curriculum::CURRICULUM_SCHEMA_VERSION {
        return Err(CoreError::msg(
            "Unsupported tag-file schema; preserve review data",
        ));
    }
    if !previous.curriculum_id.is_empty() && previous.curriculum_id != r.curriculum.id {
        return Err(CoreError::msg(
            "Material uses another curriculum; preserve its review history",
        ));
    }
    let leaves = leaf_queries(r.curriculum)?;
    if !r.vault.book_dir(&r.book.slug).is_dir() {
        return Err(CoreError::msg(
            "Material folder is missing; do not recreate it from a stale cache",
        ));
    }
    if serde_json::to_string(r.curriculum)?
        != serde_json::to_string(&lore_core::load_curriculum(r.curriculum_path)?)?
    {
        return Err(CoreError::msg(
            "Curriculum changed before model work; retry",
        ));
    }
    let all_chunks = r.store.chunks(r.book.id)?;
    let chunks = all_chunks
        .iter()
        .filter(|chunk| !chunk.text.trim().is_empty())
        .cloned()
        .collect::<Vec<_>>();
    if chunks.is_empty() {
        return Err(CoreError::msg("Material has no passages to tag"));
    }
    let snapshot = evidence_snapshot(r.book, &all_chunks)?;
    let curriculum_snapshot = serde_json::to_string(r.curriculum)?;
    let stored = r.store.book_embeddings_map(r.book.id, r.model_id)?;
    let mut document_slots: Vec<Option<Vec<f32>>> = Vec::with_capacity(chunks.len());
    let mut missing_indices = Vec::new();
    for (index, chunk) in chunks.iter().enumerate() {
        let context =
            lore_core::embedding_context(chunk.chapter.as_deref(), chunk.section.as_deref());
        let input_hash = lore_core::embedding_input_hash(&r.book.title, &context, &chunk.text);
        let reusable = stored.get(&chunk.chunk_id).filter(|entry| {
            !entry.vector.is_empty()
                && entry.input_hash == input_hash
                && (chunk.text_hash.is_empty() || entry.text_hash == chunk.text_hash)
        });
        if let Some(entry) = reusable {
            document_slots.push(Some(entry.vector.clone()));
        } else {
            document_slots.push(None);
            missing_indices.push(index);
        }
    }
    // If cached rows disagree on dimension, fall back to re-embedding all
    // passages rather than silently producing invalid similarities.
    let mut cached_dimension: Option<usize> = None;
    let mixed_dimensions = document_slots
        .iter()
        .flatten()
        .any(|vector| match cached_dimension {
            None => {
                cached_dimension = Some(vector.len());
                false
            }
            Some(dimension) => dimension != vector.len(),
        });
    if mixed_dimensions {
        document_slots.fill(None);
        missing_indices = (0..chunks.len()).collect();
        cached_dimension = None;
    }
    if missing_indices.is_empty() {
        progress(0.55, "reusing current passage embeddings");
    } else {
        let texts = missing_indices
            .iter()
            .map(|&index| {
                let chunk = &chunks[index];
                let context = lore_core::embedding_context(
                    chunk.chapter.as_deref(),
                    chunk.section.as_deref(),
                );
                lore_core::embedding_input(&r.book.title, &context, &chunk.text)
            })
            .collect::<Vec<_>>();
        let embedded = vectors(client, &texts, false, &mut |p, m| progress(p * 0.55, m))?;
        if embedded.len() != missing_indices.len() {
            return Err(CoreError::msg("Model embedding count mismatch"));
        }
        if let Some(dimension) = cached_dimension
            && embedded.iter().any(|vector| vector.len() != dimension)
        {
            return Err(CoreError::msg(
                "Embedding dimension does not match the cached model vectors",
            ));
        }
        for (index, vector) in missing_indices.into_iter().zip(embedded) {
            document_slots[index] = Some(vector);
        }
    }
    let documents = document_slots
        .into_iter()
        .map(|vector| vector.expect("every passage embedding is cached or embedded"))
        .collect::<Vec<_>>();
    let queries = vectors(
        client,
        &leaves
            .iter()
            .map(|(_, text)| text.clone())
            .collect::<Vec<_>>(),
        true,
        &mut |p, m| progress(0.55 + p * 0.2, m),
    )?;
    let dimension = documents.first().map_or(0, Vec::len);
    let document_norms = norms(&documents, dimension)?;
    let query_norms = norms(&queries, dimension)?;
    let mut by_node: BTreeMap<String, (TagSuggestion, BTreeSet<String>)> = BTreeMap::new();
    for (index, chunk) in chunks.iter().enumerate() {
        let mut matches = queries
            .iter()
            .enumerate()
            .map(|(node, query)| {
                let dot = documents[index]
                    .iter()
                    .zip(query)
                    .map(|(a, b)| *a as f64 * *b as f64)
                    .sum::<f64>();
                (
                    node,
                    (dot / (document_norms[index] * query_norms[node])).clamp(-1.0, 1.0) as f32,
                )
            })
            .filter(|(_, score)| *score >= r.minimum_similarity)
            .collect::<Vec<_>>();
        matches.sort_by(|a, b| {
            b.1.total_cmp(&a.1)
                .then_with(|| leaves[a.0].0.id.cmp(&leaves[b.0].0.id))
        });
        matches.truncate(3);
        let section = format!(
            "{}\u{1f}{}",
            chunk.chapter.as_deref().unwrap_or(""),
            chunk.section.as_deref().unwrap_or("")
        );
        for (node, score) in matches {
            let node = leaves[node].0;
            let (suggestion, sections) = by_node.entry(node.id.clone()).or_insert_with(|| {
                (
                    TagSuggestion {
                        node_id: node.id.clone(),
                        label: node.label.clone(),
                        source: "embedding".into(),
                        model: Some(r.model_id.into()),
                        book_level: true,
                        status: "suggested".into(),
                        ..Default::default()
                    },
                    BTreeSet::new(),
                )
            });
            suggestion.unit_count += 1;
            sections.insert(section.clone());
            suggestion.section_count = sections.len();
            if suggestion.semantic_score.is_none_or(|old| {
                score > old || (score == old && chunk.chunk_id < suggestion.unit_id)
            }) {
                suggestion.semantic_score = Some(score);
                suggestion.score = score;
                suggestion.unit_id = chunk.chunk_id.clone();
                suggestion.section_key = section.clone();
            }
            suggestion.evidence.push(TagEvidence {
                unit_id: chunk.chunk_id.clone(),
                pages: chunk.pages.clone(),
                text_hash: lore_core::content_hash(&chunk.text),
                similarity: score,
                excerpt: chunk.text.chars().take(600).collect(),
            });
            suggestion.evidence.sort_by(|a, b| {
                b.similarity
                    .total_cmp(&a.similarity)
                    .then_with(|| a.unit_id.cmp(&b.unit_id))
            });
            suggestion.evidence.truncate(3);
        }
        if index % 32 == 0 {
            progress(
                0.75 + index as f32 / chunks.len() as f32 * 0.2,
                "matching curriculum concepts to cited passages",
            );
        }
    }
    let current = r
        .store
        .get_book(r.book.id)?
        .ok_or_else(|| CoreError::msg("Material was deleted during model work"))?;
    if !r.vault.book_dir(&r.book.slug).is_dir()
        || snapshot != evidence_snapshot(&current, &r.store.chunks(r.book.id)?)?
        || curriculum_snapshot
            != serde_json::to_string(&lore_core::load_curriculum(r.curriculum_path)?)?
    {
        return Err(CoreError::msg(
            "Material/curriculum changed during model work; regenerate suggestions",
        ));
    }
    let mut suggestions =
        lore_core::curriculum::rule_suggestions(r.store, r.curriculum, &r.book.slug)?;
    for (semantic, _) in by_node.into_values() {
        if let Some(rule) = suggestions
            .iter_mut()
            .find(|s| s.node_id == semantic.node_id)
        {
            if rule.source == "rule" {
                rule.source = "rule+embedding".into();
                rule.model = semantic.model;
                rule.semantic_score = semantic.semantic_score;
                rule.evidence = semantic.evidence;
            } else {
                *rule = semantic;
            }
        } else {
            suggestions.push(semantic);
        }
    }
    suggestions.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| a.node_id.cmp(&b.node_id))
    });
    let file = lore_core::curriculum::save_suggestions(
        r.vault,
        &r.book.slug,
        &r.curriculum.id,
        suggestions,
    )?;
    progress(1.0, "semantic candidates saved for human review");
    Ok(file)
}

#[cfg(test)]
#[path = "semantic_tags_tests.rs"]
mod tests;
