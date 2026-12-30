//! Interactive search owns its SQLite connection and model router on one worker.
//! Superseded requests are skipped between blocking operations; an HTTP request
//! already in progress is allowed to finish, never joined by the GUI thread.
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Instant;

use lore_core::{MediaHit, SearchFilters, SearchHit, Store, models};

use crate::app::SEARCH_LIMIT;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SearchInput {
    pub query: String,
    pub kind: Option<String>,
    pub book_id: Option<i64>,
    pub subject: Option<String>,
    pub grade: Option<u8>,
    pub material_type: Option<String>,
    pub curriculum: Option<lore_core::taxonomy::CurriculumSelection>,
    pub hybrid: bool,
    pub rerank: bool,
}

impl SearchInput {
    pub fn has_filters(&self) -> bool {
        self.kind.is_some()
            || self.book_id.is_some()
            || self.subject.is_some()
            || self.grade.is_some()
            || self.material_type.is_some()
            || self.curriculum.is_some()
    }
}

pub(crate) struct SearchRequest {
    pub input: SearchInput,
    pub vault: lore_core::Vault,
    pub db: PathBuf,
    pub models_dir: PathBuf,
    pub embedding_model: String,
    pub reranker_model: String,
    pub router_memory_budget_mb: u64,
}

pub(crate) struct SearchOutput {
    pub hits: Vec<SearchHit>,
    pub media_hits: Vec<MediaHit>,
    pub elapsed_ms: f32,
    pub warnings: Vec<String>,
}

pub(crate) enum SearchEvent {
    Finished {
        id: u64,
        result: Result<SearchOutput, String>,
    },
    ModelDeleted {
        id: String,
        bytes: u64,
        result: Result<(), String>,
    },
    RuntimeDeleted {
        id: String,
        result: Result<(), String>,
    },
}

enum Command {
    Search {
        id: u64,
        generation: u64,
        request: Box<SearchRequest>,
    },
    Reset {
        generation: u64,
    },
    Delete {
        id: String,
        models_dir: PathBuf,
        bytes: u64,
    },
    DeleteRuntime {
        id: String,
    },
    Shutdown,
}

pub(crate) struct SearchWorker {
    tx: Sender<Command>,
    rx: Receiver<SearchEvent>,
    latest: Arc<AtomicU64>,
    generation: u64,
}

impl SearchWorker {
    pub fn new(ctx: egui::Context) -> Self {
        Self::with_backend(ctx, ModelBackend::default())
    }

    fn with_backend(ctx: egui::Context, mut backend: impl Backend + Send + 'static) -> Self {
        let (tx, commands) = mpsc::channel();
        let (events, rx) = mpsc::channel();
        let latest = Arc::new(AtomicU64::new(0));
        let active = latest.clone();
        std::thread::spawn(move || {
            let mut generation = 0;
            while let Ok(command) = commands.recv() {
                let event = match command {
                    Command::Search {
                        id,
                        generation: requested,
                        request,
                    } => {
                        let current = || active.load(Ordering::Acquire) == id;
                        if !current() {
                            continue;
                        }
                        if generation != requested {
                            backend.reset();
                            generation = requested;
                        }
                        let result = execute_search(&request, &mut backend, &current);
                        if !current() {
                            continue;
                        }
                        SearchEvent::Finished { id, result }
                    }
                    Command::Reset {
                        generation: requested,
                    } => {
                        backend.reset();
                        generation = requested;
                        continue;
                    }
                    Command::Delete {
                        id,
                        models_dir,
                        bytes,
                    } => {
                        // Stop the child before attempting to remove a mapped GGUF.
                        backend.reset();
                        let result = models::by_id(&id)
                            .ok_or_else(|| "model is not in the catalog".to_string())
                            .and_then(|spec| spec.remove(&models_dir).map_err(|e| e.to_string()));
                        SearchEvent::ModelDeleted { id, bytes, result }
                    }
                    Command::DeleteRuntime { id } => {
                        // Stop the router before removing the mapped runtime binary.
                        backend.reset();
                        let result = lore_core::runtime::by_id(&id)
                            .ok_or_else(|| "runtime is not in the catalog".to_string())
                            .and_then(|spec| {
                                lore_core::runtime::remove(spec).map_err(|e| e.to_string())
                            });
                        SearchEvent::RuntimeDeleted { id, result }
                    }
                    Command::Shutdown => break,
                };
                if events.send(event).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
            backend.reset();
        });
        Self {
            tx,
            rx,
            latest,
            generation: 0,
        }
    }

    pub fn submit(&mut self, request: SearchRequest) -> Result<u64, String> {
        let id = self.invalidate();
        self.tx
            .send(Command::Search {
                id,
                generation: self.generation,
                request: Box::new(request),
            })
            .map_err(|_| "Search worker stopped. Restart Lore.".to_string())?;
        Ok(id)
    }

    pub fn invalidate(&self) -> u64 {
        self.latest.fetch_add(1, Ordering::AcqRel) + 1
    }

    pub fn reset(&mut self) {
        self.invalidate();
        self.generation += 1;
        let _ = self.tx.send(Command::Reset {
            generation: self.generation,
        });
    }

    pub fn delete_model(
        &mut self,
        id: String,
        models_dir: PathBuf,
        bytes: u64,
    ) -> Result<(), String> {
        self.reset();
        self.tx
            .send(Command::Delete {
                id,
                models_dir,
                bytes,
            })
            .map_err(|_| "Search worker stopped. Restart Lore.".to_string())
    }

    pub fn delete_runtime(&mut self, id: String) -> Result<(), String> {
        self.reset();
        self.tx
            .send(Command::DeleteRuntime { id })
            .map_err(|_| "Search worker stopped. Restart Lore.".to_string())
    }

    pub fn poll(&self) -> Option<SearchEvent> {
        self.rx.try_recv().ok()
    }
}

impl Drop for SearchWorker {
    fn drop(&mut self) {
        self.invalidate();
        let _ = self.tx.send(Command::Shutdown);
    }
}

trait Backend {
    fn embedding(&mut self, request: &SearchRequest) -> Result<(String, Vec<f32>), String>;
    fn rerank(&mut self, request: &SearchRequest, hits: &mut Vec<SearchHit>) -> Result<(), String>;
    fn vector_cache_mut(&mut self) -> &mut lore_core::VectorCache;
    fn reset(&mut self);
}

#[derive(Default)]
struct ModelBackend {
    router: Option<lore_infer::Router>,
    router_budget_mb: Option<u64>,
    vectors: lore_core::VectorCache,
}

impl ModelBackend {
    fn router(&mut self, request: &SearchRequest) -> Result<&lore_infer::Router, String> {
        let needs_restart = match self.router.as_mut() {
            None => true,
            Some(router) => {
                !router.is_alive() || self.router_budget_mb != Some(request.router_memory_budget_mb)
            }
        };
        if needs_restart {
            self.router = None;
            self.router_budget_mb = None;
            let preset = models::write_presets(&request.models_dir).map_err(|e| e.to_string())?;
            let binary = lore_infer::default_llama_server().ok_or_else(|| {
                "llama-server not found. Install the llama.cpp runtime from Models or set LORE_LLAMA_SERVER."
                    .to_string()
            })?;
            self.router = Some(
                lore_infer::Router::start(
                    &binary,
                    &request.models_dir,
                    &preset,
                    2,
                    request.router_memory_budget_mb,
                )
                .map_err(|e| e.to_string())?,
            );
            self.router_budget_mb = Some(request.router_memory_budget_mb);
        }
        Ok(self.router.as_ref().expect("router was initialized"))
    }
}

impl Backend for ModelBackend {
    fn embedding(&mut self, request: &SearchRequest) -> Result<(String, Vec<f32>), String> {
        let spec = models::by_id(&request.embedding_model).ok_or_else(|| {
            format!(
                "Selected embedding model '{}' is not in the catalog. Open Models.",
                request.embedding_model
            )
        })?;
        if !spec.installed(&request.models_dir) {
            return Err(format!(
                "{} is not downloaded. Open Models to download it.",
                spec.label
            ));
        }
        let intent = lore_core::query_fields::query_intent(
            &request.input.query,
            request.input.kind.as_deref(),
        );
        let prefix = spec.server.query_prefix_for(intent);
        let vectors = self
            .router(request)?
            .embed(&spec.id, std::slice::from_ref(&request.input.query), prefix)
            .map_err(|e| e.to_string())?;
        Ok((
            spec.id.clone(),
            vectors
                .into_iter()
                .next()
                .ok_or_else(|| "model returned no embedding".to_string())?,
        ))
    }

    fn rerank(&mut self, request: &SearchRequest, hits: &mut Vec<SearchHit>) -> Result<(), String> {
        let Some(spec) = models::by_id(&request.reranker_model)
            .filter(|spec| spec.installed(&request.models_dir))
        else {
            return Ok(());
        };
        let documents = hits
            .iter()
            .map(lore_core::rerank::document)
            .collect::<Vec<_>>();
        let scores = self
            .router(request)?
            .rerank(&spec.id, &request.input.query, &documents)
            .map_err(|e| e.to_string())?;
        apply_rerank_scores(
            &request.input.query,
            request.input.kind.as_deref(),
            hits,
            &scores,
        );
        Ok(())
    }

    fn vector_cache_mut(&mut self) -> &mut lore_core::VectorCache {
        &mut self.vectors
    }

    fn reset(&mut self) {
        self.router = None;
        self.router_budget_mb = None;
        self.vectors.clear();
    }
}

/// Apply reranker scores with the same abstention floor as CLI, MCP and eval.
/// The old desktop path omitted the floor, so out-of-domain questions could
/// show low-confidence hits that the other surfaces correctly suppressed.
fn apply_rerank_scores(query: &str, kind: Option<&str>, hits: &mut Vec<SearchHit>, scores: &[f32]) {
    let intent = lore_core::query_fields::query_intent(query, kind);
    lore_core::rerank::reorder_with_query_intent(query, hits, scores, intent);
    lore_core::rerank::retain_relevant(hits, lore_core::rerank::MIN_RERANK_SCORE);
}

fn execute_search(
    request: &SearchRequest,
    backend: &mut impl Backend,
    current: &impl Fn() -> bool,
) -> Result<SearchOutput, String> {
    let started = Instant::now();
    let store = Store::open_read_only(&request.db).map_err(|e| e.to_string())?;
    let mut filters = SearchFilters {
        book_id: request.input.book_id,
        kind: request.input.kind.clone(),
        include_non_content: false,
        book_ids: request
            .input
            .curriculum
            .as_ref()
            .map(|selection| {
                lore_core::taxonomy::approved_book_ids(&request.vault, &store, selection)
            })
            .transpose()
            .map_err(|error| error.to_string())?,
    };
    if request.input.subject.is_some()
        || request.input.grade.is_some()
        || request.input.material_type.is_some()
    {
        let matched = store
            .matching_book_ids(
                request.input.subject.as_deref(),
                request.input.grade,
                request.input.material_type.as_deref(),
            )
            .map_err(|error| error.to_string())?;
        let ids = match filters.book_ids.take() {
            Some(existing) => matched
                .into_iter()
                .filter(|id| existing.contains(id))
                .collect(),
            None => matched,
        };
        filters.book_ids = Some(ids);
    }
    let limit = if request.input.rerank {
        lore_core::rerank::CANDIDATES
    } else {
        SEARCH_LIMIT
    };
    let mut warnings = Vec::new();
    if filters.book_ids.as_ref().is_some_and(Vec::is_empty) {
        return Ok(SearchOutput {
            hits: Vec::new(),
            media_hits: Vec::new(),
            elapsed_ms: started.elapsed().as_secs_f32() * 1000.0,
            warnings: vec!["No materials match the selected filters and approved curriculum membership. Check material details or Review suggestions.".into()],
        });
    }
    let query = request.input.query.trim();
    if query.is_empty() {
        // Filter-only browsing: no prompt to embed, no reranker, no keyword
        // index needed. Filter chips work before a query is typed.
        let hits = store
            .browse_chunks(&filters, SEARCH_LIMIT)
            .map_err(|e| e.to_string())?;
        return Ok(SearchOutput {
            hits,
            media_hits: Vec::new(),
            elapsed_ms: started.elapsed().as_secs_f32() * 1000.0,
            warnings,
        });
    }
    let mut embedding = None;
    if request.input.hybrid {
        if store
            .scoped_model_embedding_exists(&request.embedding_model, &filters)
            .map_err(|e| e.to_string())?
        {
            match backend.embedding(request) {
                Ok(vector) => embedding = Some(vector),
                Err(error) => warnings.push(format!("Semantic search skipped: {error}")),
            }
        } else {
            warnings.push("No current vectors for the selected embedding model. Generate embeddings for your materials; keyword results are shown.".into());
        }
    }
    if !current() {
        return Err("Search superseded".into());
    }
    let mut hits = match embedding {
        Some((model, vector)) => store.search_hybrid_with_cache(
            &request.db,
            query,
            &filters,
            limit,
            &model,
            Some(&vector),
            backend.vector_cache_mut(),
        ),
        None => store.search(query, &filters, limit),
    }
    .map_err(|e| e.to_string())?;
    if !current() {
        return Err("Search superseded".into());
    }
    if request.input.rerank
        && !hits.is_empty()
        && let Err(error) = backend.rerank(request, &mut hits)
    {
        warnings.push(format!("Reranking skipped: {error}"));
    }
    lore_core::rerank::diversify_by_book(&mut hits);
    hits.truncate(SEARCH_LIMIT);
    let media_hits = store
        .search_media(query, &filters, 5)
        .map_err(|e| e.to_string())?;
    Ok(SearchOutput {
        hits,
        media_hits,
        elapsed_ms: started.elapsed().as_secs_f32() * 1000.0,
        warnings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use lore_core::{Book, Chunk};
    use std::sync::Mutex;
    use std::time::Duration;

    const TIMEOUT: Duration = Duration::from_secs(10);

    fn fixture(indexed: bool) -> (tempfile::TempDir, SearchRequest, i64) {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("state.sqlite");
        let store = Store::open(&db).unwrap();
        let mut first_id = 0;
        for slug in ["first", "second"] {
            let id = store
                .upsert_book(&Book::new(slug, slug, None, "math", Some(6), "de", slug))
                .unwrap();
            if first_id == 0 {
                first_id = id;
            }
            let chunks = ["explanation", "exercise"].map(|kind| {
                let text = format!("Brüche addieren. {slug} {kind}");
                Chunk {
                    chunk_id: format!("{slug}-{kind}"),
                    text_hash: lore_core::chunk::content_hash(&text),
                    text,
                    chapter: Some("Fractions".into()),
                    section: None,
                    pages: "5".into(),
                    printed_pages: Some("3".into()),
                    kind: kind.into(),
                    tokens: 10,
                    exercise_label: (kind == "exercise").then(|| "4".into()),
                    solution_unit_id: None,
                    pipeline_version: String::new(),
                    block_ids: Vec::new(),
                }
            });
            store.replace_chunks(id, &chunks).unwrap();
            if indexed {
                let vectors = chunks
                    .iter()
                    .map(|c| (c.chunk_id.clone(), c.text_hash.clone(), vec![1.0, 0.0]))
                    .collect::<Vec<_>>();
                store
                    .replace_embeddings(id, "test-embedding", 2, &vectors)
                    .unwrap();
            }
        }
        drop(store);
        let request = SearchRequest {
            db,
            vault: lore_core::Vault::open(dir.path()).unwrap(),
            models_dir: dir.path().join("models"),
            input: SearchInput {
                query: "Brüche".into(),
                ..Default::default()
            },
            embedding_model: "test-embedding".into(),
            reranker_model: "test-reranker".into(),
            router_memory_budget_mb: 8500,
        };
        (dir, request, first_id)
    }

    struct FakeBackend {
        calls: Arc<Mutex<Vec<String>>>,
        gate: Option<Receiver<()>>,
        entered: Option<Sender<()>>,
        fail: bool,
        vectors: lore_core::VectorCache,
    }

    impl FakeBackend {
        fn new(fail: bool) -> Self {
            Self {
                calls: Arc::default(),
                gate: None,
                entered: None,
                fail,
                vectors: lore_core::VectorCache::default(),
            }
        }
    }

    impl Backend for FakeBackend {
        fn embedding(&mut self, request: &SearchRequest) -> Result<(String, Vec<f32>), String> {
            self.calls
                .lock()
                .unwrap()
                .push(format!("embed:{}", request.input.query));
            if let Some(entered) = self.entered.take() {
                entered.send(()).unwrap();
            }
            if let Some(gate) = self.gate.take() {
                gate.recv_timeout(TIMEOUT).unwrap();
            }
            if self.fail {
                Err("synthetic embedding failure".into())
            } else {
                Ok(("test-embedding".into(), vec![1.0, 0.0]))
            }
        }
        fn rerank(&mut self, _: &SearchRequest, hits: &mut Vec<SearchHit>) -> Result<(), String> {
            self.calls.lock().unwrap().push("rerank".into());
            if self.fail {
                Err("synthetic reranker failure".into())
            } else {
                hits.reverse();
                Ok(())
            }
        }
        fn vector_cache_mut(&mut self) -> &mut lore_core::VectorCache {
            &mut self.vectors
        }
        fn reset(&mut self) {
            self.calls.lock().unwrap().push("reset".into());
            self.vectors.clear();
        }
    }

    #[test]
    fn keyword_search_uses_read_only_connection_and_preserves_citations_and_filters() {
        let (_dir, mut request, id) = fixture(false);
        let before = std::fs::read(&request.db).unwrap();
        request.input.book_id = Some(id);
        request.input.kind = Some("exercise".into());
        let mut backend = FakeBackend::new(false);
        let output = execute_search(&request, &mut backend, &|| true).unwrap();
        assert_eq!(output.hits.len(), 1);
        let hit = &output.hits[0];
        assert_eq!(hit.book_slug, "first");
        assert_eq!(hit.chapter.as_deref(), Some("Fractions"));
        assert_eq!(hit.pages, "5");
        assert_eq!(hit.printed_pages.as_deref(), Some("3"));
        assert_eq!(hit.exercise_label.as_deref(), Some("4"));
        assert!(backend.calls.lock().unwrap().is_empty());
        assert_eq!(before, std::fs::read(&request.db).unwrap());
    }

    #[test]
    fn missing_index_falls_back_without_loading_a_model() {
        let (_dir, mut request, _) = fixture(false);
        request.input.hybrid = true;
        let mut backend = FakeBackend::new(false);
        let output = execute_search(&request, &mut backend, &|| true).unwrap();
        assert_eq!(output.hits.len(), 4);
        assert_eq!(output.warnings.len(), 1);
        assert!(backend.calls.lock().unwrap().is_empty());
    }

    #[test]
    fn desktop_rerank_applies_the_same_abstention_floor_as_cli_and_mcp() {
        let (_dir, request, _) = fixture(false);
        let mut hits = execute_search(&request, &mut FakeBackend::new(false), &|| true)
            .unwrap()
            .hits;
        assert_eq!(hits.len(), 4);
        apply_rerank_scores("zzz", None, &mut hits, &[0.9, 0.01, 0.02, 0.5]);
        assert_eq!(hits.len(), 2);
        assert!(
            hits.iter()
                .all(|hit| hit.score >= lore_core::rerank::MIN_RERANK_SCORE as f64)
        );
        assert!((hits[0].score - 0.9).abs() < 1e-5);
        assert!((hits[1].score - 0.5).abs() < 1e-5);
    }

    #[test]
    fn embedding_and_reranking_errors_keep_keyword_hits_and_both_warnings() {
        let (_dir, mut request, _) = fixture(true);
        request.input.hybrid = true;
        request.input.rerank = true;
        let output = execute_search(&request, &mut FakeBackend::new(true), &|| true).unwrap();
        assert_eq!(output.hits.len(), 4);
        assert_eq!(output.warnings.len(), 2);
        assert!(output.warnings[0].contains("embedding failure"));
        assert!(output.warnings[1].contains("reranker failure"));
    }

    #[test]
    fn unavailable_production_model_keeps_keyword_search_without_starting_router() {
        let (_dir, mut request, _) = fixture(true);
        request.input.hybrid = true;
        request.embedding_model = models::catalog()
            .iter()
            .find(|m| m.role == models::ModelRole::Embedding)
            .unwrap()
            .id
            .clone();
        let store = Store::open(&request.db).unwrap();
        for book in store.list_books().unwrap() {
            let vectors = store
                .chunks(book.id)
                .unwrap()
                .into_iter()
                .map(|chunk| (chunk.chunk_id, chunk.text_hash, vec![1.0, 0.0]))
                .collect::<Vec<_>>();
            store
                .replace_embeddings(book.id, &request.embedding_model, 2, &vectors)
                .unwrap();
        }
        drop(store);
        let mut backend = ModelBackend::default();
        let output = execute_search(&request, &mut backend, &|| true).unwrap();
        assert_eq!(output.hits.len(), 4);
        assert!(output.warnings[0].contains("not downloaded"));
        assert!(backend.router.is_none());
        assert!(!request.models_dir.exists());
    }

    #[test]
    fn missing_database_reports_error_without_creating_it() {
        let (_dir, mut request, _) = fixture(false);
        request.db = request.db.with_file_name("missing.sqlite");
        assert!(execute_search(&request, &mut FakeBackend::new(false), &|| true).is_err());
        assert!(!request.db.exists());
    }

    #[test]
    fn lesson_material_filters_apply_to_keyword_and_hybrid_before_top_k() {
        let (_dir, mut request, id) = fixture(true);
        let store = Store::open(&request.db).unwrap();
        store
            .update_book_meta(
                id,
                "English worksheet",
                "English",
                Some(7),
                "en",
                "worksheet",
                &[],
            )
            .unwrap();
        drop(store);
        request.input.subject = Some("english".into());
        request.input.grade = Some(7);
        request.input.material_type = Some("worksheet".into());
        for hybrid in [false, true] {
            request.input.hybrid = hybrid;
            let output = execute_search(&request, &mut FakeBackend::new(false), &|| true).unwrap();
            assert_eq!(output.hits.len(), 2);
            assert!(output.hits.iter().all(|hit| hit.book_id == id));
        }
        request.input.grade = Some(8);
        assert!(
            execute_search(&request, &mut FakeBackend::new(false), &|| true)
                .unwrap()
                .hits
                .is_empty()
        );
    }

    #[test]
    fn filter_only_search_lists_units_and_never_loads_models() {
        let (_dir, mut request, id) = fixture(true);
        request.input.query.clear();
        request.input.book_id = Some(id);
        request.input.kind = Some("exercise".into());
        request.input.hybrid = true;
        request.input.rerank = true;
        let mut backend = FakeBackend::new(false);
        let output = execute_search(&request, &mut backend, &|| true).unwrap();
        assert_eq!(output.hits.len(), 1);
        assert_eq!(output.hits[0].kind, "exercise");
        assert!(output.hits[0].text.contains("Brüche addieren"));
        assert!(output.warnings.is_empty());
        assert!(
            backend.calls.lock().unwrap().is_empty(),
            "filter-only browsing must not embed or rerank"
        );

        // Material metadata filters also work with an empty query.
        let store = Store::open(&request.db).unwrap();
        store
            .update_book_meta(id, "First", "English", Some(7), "en", "worksheet", &[])
            .unwrap();
        drop(store);
        request.input.book_id = None;
        request.input.kind = None;
        request.input.subject = Some("english".into());
        request.input.grade = Some(7);
        request.input.material_type = Some("worksheet".into());
        let filtered = execute_search(&request, &mut backend, &|| true).unwrap();
        assert_eq!(filtered.hits.len(), 2);
        assert!(filtered.hits.iter().all(|hit| hit.book_id == id));
    }

    #[test]
    fn other_models_vectors_do_not_silently_enable_semantic_search() {
        let (_dir, mut request, _) = fixture(true);
        request.input.hybrid = true;
        request.embedding_model = "different-model".into();
        let mut backend = FakeBackend::new(false);
        let output = execute_search(&request, &mut backend, &|| true).unwrap();
        assert_eq!(output.hits.len(), 4);
        assert!(output.warnings[0].contains("selected embedding model"));
        assert!(backend.calls.lock().unwrap().is_empty());
    }

    type BlockedWorker = (
        SearchWorker,
        Sender<()>,
        Receiver<()>,
        Arc<Mutex<Vec<String>>>,
    );

    fn blocked_worker() -> BlockedWorker {
        let (release, gate) = mpsc::channel();
        let (entered, ready) = mpsc::channel();
        let mut backend = FakeBackend::new(false);
        backend.gate = Some(gate);
        backend.entered = Some(entered);
        let calls = backend.calls.clone();
        (
            SearchWorker::with_backend(egui::Context::default(), backend),
            release,
            ready,
            calls,
        )
    }

    #[test]
    fn blocked_model_does_not_block_submit_and_only_latest_query_is_executed() {
        let (_dir, mut request, _) = fixture(true);
        request.input.hybrid = true;
        request.input.rerank = true;
        let (mut worker, release, ready, calls) = blocked_worker();
        worker.submit(request).unwrap();
        ready.recv_timeout(TIMEOUT).unwrap();
        let (_middle_dir, mut middle, _) = fixture(true);
        middle.input.hybrid = true;
        middle.input.query = "superseded".into();
        worker.submit(middle).unwrap();
        let (_latest_dir, mut latest, _) = fixture(true);
        latest.input.hybrid = true;
        latest.input.query = "addieren".into();
        let id = worker.submit(latest).unwrap();
        release.send(()).unwrap();
        let SearchEvent::Finished {
            id: completed,
            result,
        } = worker.rx.recv_timeout(TIMEOUT).unwrap()
        else {
            panic!("expected search");
        };
        assert_eq!(completed, id);
        assert_eq!(result.unwrap().hits.len(), 4);
        assert_eq!(*calls.lock().unwrap(), ["embed:Brüche", "embed:addieren"]);
        assert!(worker.poll().is_none());
    }

    #[test]
    fn reset_during_blocked_search_discards_old_vault_result_and_resets_before_next() {
        let (_old_dir, mut old, _) = fixture(true);
        old.input.hybrid = true;
        let (mut worker, release, ready, calls) = blocked_worker();
        worker.submit(old).unwrap();
        ready.recv_timeout(TIMEOUT).unwrap();
        worker.reset();
        let (_new_dir, mut new, id) = fixture(true);
        new.input.hybrid = true;
        new.input.query = "addieren".into();
        new.input.book_id = Some(id);
        let latest = worker.submit(new).unwrap();
        release.send(()).unwrap();
        let SearchEvent::Finished { id, result } = worker.rx.recv_timeout(TIMEOUT).unwrap() else {
            panic!("expected search");
        };
        assert_eq!(id, latest);
        assert_eq!(result.unwrap().hits.len(), 2);
        let calls = calls.lock().unwrap();
        assert_eq!(calls.first().unwrap(), "embed:Brüche");
        assert!(calls[1..calls.len() - 1].iter().all(|call| call == "reset"));
        assert!(calls.len() >= 3);
        assert_eq!(calls.last().unwrap(), "embed:addieren");
    }

    #[test]
    fn repeated_searches_reuse_backend_until_reset() {
        let (_dir, mut request, _) = fixture(true);
        request.input.hybrid = true;
        let backend = FakeBackend::new(false);
        let calls = backend.calls.clone();
        let mut worker = SearchWorker::with_backend(egui::Context::default(), backend);
        worker.submit(request).unwrap();
        worker.rx.recv_timeout(TIMEOUT).unwrap();
        let (_dir2, mut request2, _) = fixture(true);
        request2.input.hybrid = true;
        worker.submit(request2).unwrap();
        worker.rx.recv_timeout(TIMEOUT).unwrap();
        assert_eq!(*calls.lock().unwrap(), ["embed:Brüche", "embed:Brüche"]);
    }

    #[test]
    fn model_deletion_waits_for_inflight_search_and_resets_backend_first() {
        let (_dir, mut request, _) = fixture(true);
        request.input.hybrid = true;
        let models_dir = tempfile::tempdir().unwrap();
        let spec = &models::catalog()[0];
        std::fs::write(spec.path(models_dir.path()), b"synthetic model, not a GGUF").unwrap();
        let (mut worker, release, ready, calls) = blocked_worker();
        worker.submit(request).unwrap();
        ready.recv_timeout(TIMEOUT).unwrap();
        worker
            .delete_model(spec.id.clone(), models_dir.path().into(), 27)
            .unwrap();
        assert!(spec.path(models_dir.path()).exists());
        release.send(()).unwrap();
        let SearchEvent::ModelDeleted { id, result, bytes } =
            worker.rx.recv_timeout(TIMEOUT).unwrap()
        else {
            panic!("expected deletion");
        };
        assert_eq!(id, spec.id);
        assert_eq!(bytes, 27);
        result.unwrap();
        assert!(!spec.path(models_dir.path()).exists());
        assert_eq!(*calls.lock().unwrap(), ["embed:Brüche", "reset", "reset"]);
    }

    #[test]
    fn dropping_worker_does_not_join_blocking_model_work() {
        let (_dir, mut request, _) = fixture(true);
        request.input.hybrid = true;
        let (mut worker, release, ready, _) = blocked_worker();
        worker.submit(request).unwrap();
        ready.recv_timeout(TIMEOUT).unwrap();
        drop(worker);
        // A synchronous join in Drop would time out before reaching this send.
        release.send(()).unwrap();
    }
}
