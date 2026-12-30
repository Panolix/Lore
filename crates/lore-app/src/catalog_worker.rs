//! One writer for desktop catalog loads, rebuilds, overrides and topic synthesis.
//! The UI queues work and never waits for files, SQLite, or model inference.
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};

use lore_core::{Catalog, CatalogOverrides, Store, Vault};

#[derive(Clone)]
pub(crate) struct SynthesisRequest {
    pub run: u64,
    pub binary: PathBuf,
    pub model: PathBuf,
    pub options: lore_infer::ServerOptions,
    pub force: bool,
}

#[derive(Clone)]
pub(crate) enum CatalogOperation {
    Load,
    Build,
    Merge { keep: String, other: String },
    Undo { keep: String },
    Synthesize(Box<SynthesisRequest>),
}

impl CatalogOperation {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Load => "Loading catalog",
            Self::Build => "Building catalog",
            Self::Merge { .. } => "Merging topics",
            Self::Undo { .. } => "Undoing topic merge",
            Self::Synthesize(_) => "Synthesizing topics",
        }
    }

    fn run(&self) -> Option<u64> {
        match self {
            Self::Synthesize(request) => Some(request.run),
            _ => None,
        }
    }

    fn mutation(&self) -> bool {
        matches!(
            self,
            Self::Merge { .. } | Self::Undo { .. } | Self::Synthesize(_)
        )
    }
}

#[derive(Debug)]
pub(crate) struct CatalogOutput {
    pub catalog: Option<Catalog>,
    pub overrides: CatalogOverrides,
    pub message: String,
}

pub(crate) enum CatalogEvent {
    Progress {
        id: u64,
        run: Option<u64>,
        progress: f32,
        message: String,
    },
    Finished {
        id: u64,
        run: Option<u64>,
        result: Result<CatalogOutput, String>,
    },
}

/// UI-side state is independent of filesystem/app-config initialization in tests.
#[derive(Default)]
pub(crate) struct CatalogState {
    pub pending: Option<u64>,
    pub pending_since: Option<std::time::Instant>,
    pub loaded: bool,
    pub overrides: CatalogOverrides,
    pub progress: f32,
    pub message: String,
    pub mutation: bool,
    pub dirty: bool,
    pub open_merge_after_load: bool,
}

impl CatalogState {
    pub fn defer_rebuild(&mut self) -> bool {
        if self.pending.is_none() {
            return false;
        }
        self.dirty = true;
        true
    }

    pub fn begin(&mut self, id: u64, operation: &CatalogOperation) {
        self.pending = Some(id);
        self.pending_since = Some(std::time::Instant::now());
        self.progress = 0.0;
        self.message = operation.label().into();
        self.mutation = operation.mutation();
    }

    pub fn is_slow(&self) -> bool {
        self.pending.is_some() && crate::app::is_slow(self.pending_since)
    }

    pub fn progress(&mut self, id: u64, progress: f32, message: String) -> bool {
        if self.pending != Some(id) {
            return false;
        }
        self.progress = progress.clamp(0.0, 1.0);
        self.message = message;
        true
    }

    pub fn finish(&mut self, id: u64) -> bool {
        if self.pending != Some(id) {
            return false;
        }
        self.pending = None;
        self.pending_since = None;
        self.mutation = false;
        self.loaded = true; // Errors must not trigger a per-frame load/retry loop.
        true
    }
}

struct Request {
    id: u64,
    generation: u64,
    vault: Vault,
    operation: CatalogOperation,
}

pub(crate) struct CatalogWorker {
    tx: Sender<Request>,
    rx: Receiver<CatalogEvent>,
    generation: Arc<AtomicU64>,
    next_id: u64,
}

impl CatalogWorker {
    pub fn new(ctx: egui::Context) -> Self {
        Self::with_synthesizer(ctx, LocalSynthesizer)
    }

    fn with_synthesizer(
        ctx: egui::Context,
        mut synthesizer: impl Synthesizer + Send + 'static,
    ) -> Self {
        let (tx, requests) = mpsc::channel::<Request>();
        let (events, rx) = mpsc::channel();
        let generation = Arc::new(AtomicU64::new(0));
        let active = generation.clone();
        std::thread::spawn(move || {
            while let Ok(request) = requests.recv() {
                let current = || active.load(Ordering::Acquire) == request.generation;
                if !current() {
                    continue;
                }
                let run = request.operation.run();
                let mut progress = |progress, message: &str| {
                    if current() {
                        let _ = events.send(CatalogEvent::Progress {
                            id: request.id,
                            run,
                            progress,
                            message: message.to_string(),
                        });
                        ctx.request_repaint();
                    }
                };
                let result = execute(
                    &request.vault,
                    &request.operation,
                    &mut synthesizer,
                    &current,
                    &mut progress,
                );
                if !current() {
                    continue;
                }
                if events
                    .send(CatalogEvent::Finished {
                        id: request.id,
                        run,
                        result,
                    })
                    .is_err()
                {
                    break;
                }
                ctx.request_repaint();
            }
        });
        Self {
            tx,
            rx,
            generation,
            next_id: 1,
        }
    }

    pub fn submit(&mut self, vault: Vault, operation: CatalogOperation) -> Result<u64, String> {
        let id = self.next_id;
        self.next_id += 1;
        self.tx
            .send(Request {
                id,
                generation: self.generation.load(Ordering::Acquire),
                vault,
                operation,
            })
            .map_err(|_| "Catalog worker stopped. Restart Lore.".to_string())?;
        Ok(id)
    }

    pub fn reset(&self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
    }

    pub fn poll(&self) -> Option<CatalogEvent> {
        self.rx.try_recv().ok()
    }
}

impl Drop for CatalogWorker {
    fn drop(&mut self) {
        self.reset();
    } // Dropping the sender wakes recv; never join inference.
}

trait Synthesizer {
    fn synthesize(
        &mut self,
        request: &SynthesisRequest,
        catalog: &mut Catalog,
        current: &dyn Fn() -> bool,
        progress: &mut dyn FnMut(f32, &str),
    ) -> Result<usize, String>;
}

struct LocalSynthesizer;

impl Synthesizer for LocalSynthesizer {
    fn synthesize(
        &mut self,
        request: &SynthesisRequest,
        catalog: &mut Catalog,
        current: &dyn Fn() -> bool,
        progress: &mut dyn FnMut(f32, &str),
    ) -> Result<usize, String> {
        let server = lore_infer::LlamaServer::start_with_options(
            &request.binary,
            &request.model,
            &request.options,
        )
        .map_err(|error| error.to_string())?;
        let client = CancelableClient {
            server: &server,
            current,
        };
        lore_extract::enrich::synthesize_topics(&client, catalog, request.force, progress)
            .map_err(|error| error.to_string())
    }
}

struct CancelableClient<'a> {
    server: &'a lore_infer::LlamaServer,
    current: &'a dyn Fn() -> bool,
}

impl lore_extract::enrich::ModelClient for CancelableClient<'_> {
    fn describe_image(&self, _: &[u8], _: &str, _: &str, _: u32) -> lore_core::Result<String> {
        Err(lore_core::CoreError::msg(
            "catalog synthesis does not use images",
        ))
    }
    fn chat(&self, prompt: &str, tokens: u32) -> lore_core::Result<String> {
        if !(self.current)() {
            return Err(lore_core::CoreError::msg("Catalog work canceled"));
        }
        self.server
            .chat(prompt, tokens)
            .map_err(|error| lore_core::CoreError::msg(error.to_string()))
    }
}

fn check_current(current: &dyn Fn() -> bool) -> Result<(), String> {
    if current() {
        Ok(())
    } else {
        Err("Catalog work canceled".into())
    }
}

fn execute(
    vault: &Vault,
    operation: &CatalogOperation,
    synthesizer: &mut impl Synthesizer,
    current: &dyn Fn() -> bool,
    progress: &mut dyn FnMut(f32, &str),
) -> Result<CatalogOutput, String> {
    check_current(current)?;
    let _catalog_guard =
        lore_core::catalog_write_guard(vault).map_err(|error| error.to_string())?;
    let dir = vault.root().join("catalog");
    let mut overrides = lore_core::read_overrides(&dir).map_err(|error| error.to_string())?;
    let previous =
        lore_core::read_catalog(&dir.join("catalog.json")).map_err(|error| error.to_string())?;
    if matches!(operation, CatalogOperation::Load) {
        return Ok(CatalogOutput {
            catalog: previous,
            overrides,
            message: String::new(),
        });
    }
    // Synthesis rebuilds its input first: never overwrite current materials with
    // an old UI snapshot. A later review-triggered rebuild is queued behind it.
    let (mut catalog, missing) = build_from_vault(vault, current, progress)?;
    match operation {
        CatalogOperation::Merge { keep, other } => {
            let mut visible = catalog.clone();
            lore_core::apply_overrides(&mut visible, &overrides);
            if keep == other
                || ![keep, other]
                    .iter()
                    .all(|name| visible.topics.iter().any(|t| t.name == **name))
            {
                return Err(
                    "Topics changed. Reopen the merge dialog and choose current topics.".into(),
                );
            }
            overrides.add_merge(keep, other);
        }
        CatalogOperation::Undo { keep } => overrides.remove_group(keep),
        _ => {}
    }
    lore_core::apply_overrides(&mut catalog, &overrides);
    if let Some(previous) = previous {
        lore_core::carry_over_synthesis(&mut catalog, &previous);
    }
    let message = if let CatalogOperation::Synthesize(request) = operation {
        check_current(current)?;
        progress(0.0, "starting summarizer");
        let written = synthesizer.synthesize(request, &mut catalog, current, progress)?;
        format!("{written} topic overview(s) written")
    } else {
        let mut message = format!(
            "Catalog built · {} materials · {} topics",
            catalog.books.len(),
            catalog.topics.len()
        );
        if missing > 0 {
            message.push_str(&format!(
                " · {missing} material(s) without chapter summaries"
            ));
        }
        message
    };

    check_current(current)?;
    if matches!(
        operation,
        CatalogOperation::Merge { .. } | CatalogOperation::Undo { .. }
    ) {
        lore_core::write_overrides(&dir, &overrides).map_err(|error| error.to_string())?;
    }
    // Files are individually atomic; the set is not a multi-file transaction.
    lore_core::write_catalog(&dir, &catalog).map_err(|error| error.to_string())?;
    Ok(CatalogOutput {
        catalog: Some(catalog),
        overrides,
        message,
    })
}

fn build_from_vault(
    vault: &Vault,
    current: &dyn Fn() -> bool,
    progress: &mut dyn FnMut(f32, &str),
) -> Result<(Catalog, usize), String> {
    let store = Store::open_read_only(vault.db_path()).map_err(|error| error.to_string())?;
    let books = store.list_books().map_err(|error| error.to_string())?;
    let total = books.len().max(1);
    let mut catalog_books = Vec::new();
    let mut missing = 0;
    for (index, book) in books.into_iter().enumerate() {
        check_current(current)?;
        progress(
            0.45 * index as f32 / total as f32,
            &format!("material {}/{} · {}", index + 1, total, book.title),
        );
        let path = vault.book_dir(&book.slug).join("summaries.json");
        let summaries = lore_core::read_summaries(&path)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        let mut chapters = summaries
            .iter()
            .filter(|row| row.level == "chapter")
            .map(|row| lore_core::CatalogChapter {
                id: row.id.clone(),
                title: row.title.clone(),
                pages: row.pages.clone(),
                summary: Some(row.text.clone()),
                ai_generated: row.ai_generated,
            })
            .collect::<Vec<_>>();
        if chapters.is_empty() {
            missing += 1;
            chapters = lore_core::chapters_from_chunks(
                &store.chunks(book.id).map_err(|error| error.to_string())?,
            );
        }
        let grades = book.effective_grades();
        catalog_books.push(lore_core::CatalogBook {
            slug: book.slug,
            title: book.title,
            subject: book.subject,
            grade: book.grade,
            grades,
            language: book.language,
            chapters,
        });
    }
    check_current(current)?;
    let catalog =
        lore_core::build_catalog_with_control(catalog_books, current, &mut |fraction, message| {
            progress(0.45 + fraction * 0.5, message);
        })
        .map_err(|error| error.to_string())?;
    Ok((catalog, missing))
}

#[cfg(test)]
mod tests {
    use super::*;
    use lore_core::{Book, Chunk, SummaryRow};
    use std::sync::atomic::AtomicBool;
    use std::time::Duration;

    const TIMEOUT: Duration = Duration::from_secs(10);

    fn fixture() -> (tempfile::TempDir, Vault) {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        let store = Store::open(vault.db_path()).unwrap();
        for (slug, title, chapters) in [
            ("math", "Math 6", vec!["Fractions", "Decimals"]),
            ("biology", "Biology 6", vec!["Plants"]),
        ] {
            let id = store
                .upsert_book(&Book::new(slug, title, None, slug, Some(6), "en", slug))
                .unwrap();
            let chunks = chapters
                .iter()
                .enumerate()
                .map(|(i, title)| Chunk {
                    chunk_id: format!("{slug}-{i}"),
                    chapter: Some((*title).into()),
                    section: None,
                    pages: format!("{}", 5 + i),
                    kind: "explanation".into(),
                    tokens: 20,
                    text: "source text".into(),
                    text_hash: lore_core::content_hash("source text"),
                    printed_pages: None,
                    exercise_label: None,
                    solution_unit_id: None,
                    pipeline_version: String::new(),
                    block_ids: Vec::new(),
                })
                .collect::<Vec<_>>();
            store.replace_chunks(id, &chunks).unwrap();
            if slug == "math" {
                let summaries = chapters
                    .iter()
                    .enumerate()
                    .map(|(i, title)| SummaryRow {
                        id: format!("{slug}-summary-{i}"),
                        level: "chapter".into(),
                        title: (*title).into(),
                        pages: format!("{}", 5 + i),
                        text: format!("summary of {title}"),
                        ai_generated: true,
                        ..Default::default()
                    })
                    .collect::<Vec<_>>();
                lore_core::write_summaries(
                    &vault.book_dir(slug).join("summaries.json"),
                    &summaries,
                )
                .unwrap();
            }
        }
        (dir, vault)
    }

    #[derive(Default)]
    struct FakeSynthesizer {
        entered: Option<Sender<()>>,
        gate: Option<Receiver<()>>,
        dropped: Option<Sender<()>>,
        fail: bool,
    }

    impl Synthesizer for FakeSynthesizer {
        fn synthesize(
            &mut self,
            request: &SynthesisRequest,
            catalog: &mut Catalog,
            _: &dyn Fn() -> bool,
            progress: &mut dyn FnMut(f32, &str),
        ) -> Result<usize, String> {
            if let Some(entered) = self.entered.take() {
                entered.send(()).unwrap();
            }
            if let Some(gate) = self.gate.take() {
                gate.recv_timeout(TIMEOUT).unwrap();
            }
            if self.fail {
                return Err("synthetic model failure".into());
            }
            let mut count = 0;
            for topic in &mut catalog.topics {
                if (!request.force && topic.synthesis.is_some())
                    || !topic.books.iter().any(|r| r.summary.is_some())
                {
                    continue;
                }
                topic.synthesis = Some(format!("overview of {}", topic.name));
                topic.synthesis_ai_generated = true;
                count += 1;
                progress(0.5, "synthetic topic progress");
            }
            Ok(count)
        }
    }

    impl Drop for FakeSynthesizer {
        fn drop(&mut self) {
            if let Some(dropped) = self.dropped.take() {
                let _ = dropped.send(());
            }
        }
    }

    fn run(vault: &Vault, operation: &CatalogOperation) -> CatalogOutput {
        execute(
            vault,
            operation,
            &mut FakeSynthesizer::default(),
            &|| true,
            &mut |_, _| {},
        )
        .unwrap()
    }

    fn synthesize(force: bool) -> CatalogOperation {
        CatalogOperation::Synthesize(Box::new(SynthesisRequest {
            run: 42,
            binary: "unused server".into(),
            model: "unused model".into(),
            options: lore_infer::ServerOptions::new(lore_infer::Mode::Chat),
            force,
        }))
    }

    fn topic<'a>(catalog: &'a Catalog, name: &str) -> &'a lore_core::CatalogTopic {
        catalog.topics.iter().find(|t| t.name == name).unwrap()
    }

    fn finished(worker: &CatalogWorker) -> (u64, Option<u64>, Result<CatalogOutput, String>) {
        loop {
            match worker.rx.recv_timeout(TIMEOUT).unwrap() {
                CatalogEvent::Finished { id, run, result } => return (id, run, result),
                CatalogEvent::Progress { .. } => {}
            }
        }
    }

    type BlockedWorker = (CatalogWorker, Sender<()>, Receiver<()>, Receiver<()>);

    fn blocked_worker() -> BlockedWorker {
        let (release, gate) = mpsc::channel();
        let (entered, ready) = mpsc::channel();
        let (dropped, done) = mpsc::channel();
        let fake = FakeSynthesizer {
            entered: Some(entered),
            gate: Some(gate),
            dropped: Some(dropped),
            fail: false,
        };
        (
            CatalogWorker::with_synthesizer(egui::Context::default(), fake),
            release,
            ready,
            done,
        )
    }

    #[test]
    fn build_prefers_chapter_summaries_and_falls_back_to_chunks_without_changing_database() {
        let (_dir, vault) = fixture();
        let before = std::fs::read(vault.db_path()).unwrap();
        let output = run(&vault, &CatalogOperation::Build);
        let catalog = output.catalog.unwrap();
        assert_eq!(catalog.books.len(), 2);
        assert_eq!(catalog.chapter_count(), 3);
        assert_eq!(catalog.topics.len(), 3);
        assert_eq!(
            topic(&catalog, "Fractions").books[0].summary.as_deref(),
            Some("summary of Fractions")
        );
        assert!(topic(&catalog, "Plants").books[0].summary.is_none());
        assert!(
            output
                .message
                .contains("1 material(s) without chapter summaries")
        );
        assert_eq!(std::fs::read(vault.db_path()).unwrap(), before);
        for file in ["catalog.json", "topics.json", "CATALOG.md"] {
            assert!(vault.root().join("catalog").join(file).is_file());
        }
    }

    #[test]
    fn section_only_summaries_do_not_hide_chapters() {
        let (_dir, vault) = fixture();
        let path = vault.book_dir("math").join("summaries.json");
        let mut rows = lore_core::read_summaries(&path).unwrap();
        for row in &mut rows {
            row.level = "section".into();
        }
        lore_core::write_summaries(&path, &rows).unwrap();
        let catalog = run(&vault, &CatalogOperation::Build).catalog.unwrap();
        assert_eq!(catalog.chapter_count(), 3);
        assert!(topic(&catalog, "Fractions").books[0].summary.is_none());
    }

    #[test]
    fn load_missing_catalog_does_not_build_or_create_a_database() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        let output = run(&vault, &CatalogOperation::Load);
        assert!(output.catalog.is_none());
        assert!(!vault.db_path().exists());
        assert!(!vault.root().join("catalog/catalog.json").exists());
    }

    #[test]
    fn failed_database_open_does_not_create_a_cache_or_overrides() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        let operation = CatalogOperation::Merge {
            keep: "Fractions".into(),
            other: "Decimals".into(),
        };
        assert!(
            execute(
                &vault,
                &operation,
                &mut FakeSynthesizer::default(),
                &|| true,
                &mut |_, _| {}
            )
            .is_err()
        );
        assert!(!vault.db_path().exists());
        assert!(!vault.root().join("catalog/overrides.json").exists());
    }

    #[test]
    fn malformed_inputs_are_reported_without_overwriting_catalog_or_overrides() {
        for relative in [
            "catalog/catalog.json",
            "catalog/overrides.json",
            "books/math/summaries.json",
        ] {
            let (_dir, vault) = fixture();
            run(&vault, &CatalogOperation::Build);
            let path = vault.root().join(relative);
            std::fs::write(&path, b"broken JSON").unwrap();
            let catalog_before = std::fs::read(vault.root().join("catalog/catalog.json")).unwrap();
            assert!(
                execute(
                    &vault,
                    &CatalogOperation::Merge {
                        keep: "Fractions".into(),
                        other: "Decimals".into()
                    },
                    &mut FakeSynthesizer::default(),
                    &|| true,
                    &mut |_, _| {}
                )
                .is_err()
            );
            assert_eq!(std::fs::read(&path).unwrap(), b"broken JSON");
            assert_eq!(
                std::fs::read(vault.root().join("catalog/catalog.json")).unwrap(),
                catalog_before
            );
        }
    }

    #[test]
    fn merge_and_undo_persist_overrides_and_invalidate_only_changed_overviews() {
        let (_dir, vault) = fixture();
        let mut catalog = run(&vault, &CatalogOperation::Build).catalog.unwrap();
        for topic in &mut catalog.topics {
            topic.synthesis = Some("previous overview".into());
            topic.synthesis_ai_generated = true;
        }
        lore_core::write_catalog(&vault.root().join("catalog"), &catalog).unwrap();
        let merged = run(
            &vault,
            &CatalogOperation::Merge {
                keep: "Fractions".into(),
                other: "Decimals".into(),
            },
        );
        assert_eq!(merged.overrides.merges, [vec!["Fractions", "Decimals"]]);
        let catalog = merged.catalog.unwrap();
        assert_eq!(catalog.topics.len(), 2);
        assert_eq!(topic(&catalog, "Fractions").books.len(), 2);
        assert!(topic(&catalog, "Fractions").synthesis.is_none());
        assert!(!topic(&catalog, "Fractions").synthesis_ai_generated);
        assert!(topic(&catalog, "Plants").synthesis_ai_generated);
        assert_eq!(
            topic(&catalog, "Plants").synthesis.as_deref(),
            Some("previous overview")
        );
        let loaded = run(&vault, &CatalogOperation::Load);
        assert_eq!(loaded.overrides.merges, merged.overrides.merges);
        let undone = run(
            &vault,
            &CatalogOperation::Undo {
                keep: "Fractions".into(),
            },
        );
        assert!(undone.overrides.merges.is_empty());
        let catalog = undone.catalog.unwrap();
        assert_eq!(catalog.topics.len(), 3);
        assert!(topic(&catalog, "Fractions").synthesis.is_none());
        assert!(topic(&catalog, "Plants").synthesis_ai_generated);
    }

    #[test]
    fn canceled_build_leaves_existing_files_unchanged() {
        let (_dir, vault) = fixture();
        run(&vault, &CatalogOperation::Build);
        let path = vault.root().join("catalog/catalog.json");
        let before = std::fs::read(&path).unwrap();
        let active = AtomicBool::new(true);
        let result = execute(
            &vault,
            &CatalogOperation::Build,
            &mut FakeSynthesizer::default(),
            &|| active.load(Ordering::Acquire),
            &mut |_, _| {
                active.store(false, Ordering::Release);
            },
        );
        assert!(result.is_err());
        assert_eq!(before, std::fs::read(path).unwrap());
    }

    #[test]
    fn stale_merge_names_do_not_persist_an_override() {
        let (_dir, vault) = fixture();
        run(&vault, &CatalogOperation::Build);
        let path = vault.root().join("catalog/catalog.json");
        let before = std::fs::read(&path).unwrap();
        let operation = CatalogOperation::Merge {
            keep: "missing topic".into(),
            other: "Fractions".into(),
        };
        let result = execute(
            &vault,
            &operation,
            &mut FakeSynthesizer::default(),
            &|| true,
            &mut |_, _| {},
        );
        assert!(result.unwrap_err().contains("Topics changed"));
        assert_eq!(before, std::fs::read(path).unwrap());
        assert!(!vault.root().join("catalog/overrides.json").exists());
    }

    #[test]
    fn synthesis_failure_leaves_previous_catalog_and_overrides_unchanged() {
        let (_dir, vault) = fixture();
        run(&vault, &CatalogOperation::Build);
        let path = vault.root().join("catalog/catalog.json");
        let before = std::fs::read(&path).unwrap();
        let result = execute(
            &vault,
            &synthesize(false),
            &mut FakeSynthesizer {
                fail: true,
                entered: None,
                gate: None,
                dropped: None,
            },
            &|| true,
            &mut |_, _| {},
        );
        assert!(result.unwrap_err().contains("synthetic model failure"));
        assert_eq!(before, std::fs::read(path).unwrap());
    }

    #[test]
    fn queued_rebuild_waits_for_synthesis_then_keeps_only_still_valid_overviews() {
        let (_dir, vault) = fixture();
        run(&vault, &CatalogOperation::Build);
        let path = vault.root().join("catalog/catalog.json");
        let before = std::fs::read(&path).unwrap();
        let (mut worker, release, ready, done) = blocked_worker();
        let first = worker.submit(vault.clone(), synthesize(false)).unwrap();
        ready.recv_timeout(TIMEOUT).unwrap();
        let summary_path = vault.book_dir("math").join("summaries.json");
        let mut rows = lore_core::read_summaries(&summary_path).unwrap();
        rows[0].text = "reviewed Fractions summary".into();
        rows[0].reviewed = true;
        lore_core::write_summaries(&summary_path, &rows).unwrap();
        let second = worker
            .submit(vault.clone(), CatalogOperation::Build)
            .unwrap();
        assert_eq!(before, std::fs::read(&path).unwrap());
        release.send(()).unwrap();
        let (id, run, result) = finished(&worker);
        assert_eq!((id, run), (first, Some(42)));
        assert!(
            topic(&result.unwrap().catalog.unwrap(), "Fractions")
                .synthesis
                .is_some()
        );
        let (id, run, result) = finished(&worker);
        assert_eq!((id, run), (second, None));
        let catalog = result.unwrap().catalog.unwrap();
        assert!(topic(&catalog, "Fractions").synthesis.is_none());
        assert_eq!(
            topic(&catalog, "Fractions").books[0].summary.as_deref(),
            Some("reviewed Fractions summary")
        );
        assert!(topic(&catalog, "Decimals").synthesis_ai_generated);
        drop(worker);
        done.recv_timeout(TIMEOUT).unwrap();
    }

    #[test]
    fn reset_skips_old_vault_work_and_does_not_publish_or_write_its_synthesis() {
        let (_old_dir, old) = fixture();
        let (_new_dir, new) = fixture();
        run(&old, &CatalogOperation::Build);
        let path = old.root().join("catalog/catalog.json");
        let before = std::fs::read(&path).unwrap();
        let (mut worker, release, ready, done) = blocked_worker();
        worker.submit(old.clone(), synthesize(false)).unwrap();
        ready.recv_timeout(TIMEOUT).unwrap();
        worker
            .submit(
                old.clone(),
                CatalogOperation::Merge {
                    keep: "Fractions".into(),
                    other: "Decimals".into(),
                },
            )
            .unwrap();
        worker.reset();
        let latest = worker.submit(new.clone(), CatalogOperation::Load).unwrap();
        release.send(()).unwrap();
        let (id, _, result) = finished(&worker);
        assert_eq!(id, latest);
        assert!(result.unwrap().catalog.is_none());
        assert_eq!(before, std::fs::read(path).unwrap());
        assert!(!old.root().join("catalog/overrides.json").exists());
        assert!(!new.root().join("catalog/catalog.json").exists());
        drop(worker);
        done.recv_timeout(TIMEOUT).unwrap();
    }

    #[test]
    fn worker_drop_does_not_join_synthesis_or_commit_after_cancel() {
        let (_dir, vault) = fixture();
        run(&vault, &CatalogOperation::Build);
        let path = vault.root().join("catalog/catalog.json");
        let before = std::fs::read(&path).unwrap();
        let (mut worker, release, ready, done) = blocked_worker();
        worker.submit(vault, synthesize(false)).unwrap();
        ready.recv_timeout(TIMEOUT).unwrap();
        drop(worker);
        release.send(()).unwrap();
        done.recv_timeout(TIMEOUT).unwrap();
        assert_eq!(before, std::fs::read(path).unwrap());
    }

    #[test]
    fn stale_events_cannot_clear_busy_state_or_reenable_writes() {
        let mut state = CatalogState::default();
        state.begin(
            9,
            &CatalogOperation::Merge {
                keep: "Fractions".into(),
                other: "Decimals".into(),
            },
        );
        assert!(!state.progress(8, 1.0, "old progress".into()));
        assert!(!state.finish(8));
        assert_eq!(state.pending, Some(9));
        assert!(state.mutation);
        assert!(state.progress(9, 0.5, "merging".into()));
        assert!(state.finish(9));
        assert!(!state.mutation);
        assert!(state.loaded);
    }

    #[test]
    fn bulk_review_rebuild_requests_coalesce_to_one_follow_up() {
        let mut state = CatalogState::default();
        assert!(!state.defer_rebuild());
        state.begin(9, &synthesize(false));
        for _ in 0..200 {
            assert!(state.defer_rebuild());
        }
        assert_eq!(state.pending, Some(9));
        assert!(state.dirty);
        state.finish(9);
        assert!(std::mem::take(&mut state.dirty));
        assert!(!state.dirty);
        assert!(!state.defer_rebuild());
    }
}
