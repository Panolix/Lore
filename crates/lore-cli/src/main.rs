use std::path::PathBuf;

use clap::{Parser, Subcommand};
use lore_core::models::{self, ModelRole};
use lore_core::{
    AppConfig, Book, BookStatus, CatalogBook, CatalogChapter, CorrectionOp, FigureRow, Hardware,
    SearchFilters, SearchHit, Stage, StageStatus, Store, SummaryRow, SummarySource, Vault,
    VaultConfig, apply_corrections, attach_parents, build_catalog, chapter_sources,
    chapters_from_chunks, default_vault_root, load_corrections, new_correction, read_blocks,
    read_figures, section_sources, upsert_correction, write_catalog, write_figures,
    write_stage_manifest, write_summaries,
};
use lore_extract::{ExtractEvent, IngestRequest, PipelineEvent, Sidecar, ingest, rechunk};
use lore_infer::{LlamaServer, Mode};

mod mcp;

type CliResult = Result<(), Box<dyn std::error::Error>>;

#[derive(Parser)]
#[command(
    name = "lore",
    version,
    about = "Lore — a local knowledge base for teaching materials"
)]
struct Cli {
    /// Vault folder. Defaults to the last opened vault, then ~/Documents/Lore.
    #[arg(long, global = true)]
    vault: Option<PathBuf>,

    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Create a vault and remember it.
    Init { path: Option<PathBuf> },

    /// Add a PDF to the vault, extract it, chunk and index it.
    Add {
        pdf: PathBuf,
        #[arg(long)]
        title: Option<String>,
        #[arg(long)]
        subject: Option<String>,
        #[arg(long)]
        grade: Option<u8>,
        #[arg(long)]
        language: Option<String>,
    },

    /// List books in the vault.
    List,

    /// Search chunks; keyword by default, reranked unless `--no-rerank`.
    Search {
        query: String,
        /// Restrict to one book (slug).
        #[arg(long)]
        book: Option<String>,
        /// explanation | exercise | solution | summary | vocabulary | assessment | table
        #[arg(long)]
        kind: Option<String>,
        #[arg(long, default_value_t = 8)]
        limit: usize,
        /// Use the selected embedding model for hybrid retrieval.
        #[arg(long)]
        hybrid: bool,
        /// Return the fused order without the reranker.
        #[arg(long)]
        no_rerank: bool,
    },

    /// Rebuild chunks and figures for one book from its extraction output.
    Rechunk { slug: String },

    /// Rebuild chunks and the keyword index for every book.
    Reindex,

    /// List extraction blocks for a book. Use the id with `correct`.
    Blocks {
        slug: String,
        /// Only show one page.
        #[arg(long)]
        page: Option<u32>,
        #[arg(long, default_value_t = 40)]
        limit: usize,
    },

    /// Add, replace or delete a correction for a block, then re-chunk the book.
    Correct {
        slug: String,
        #[arg(long)]
        block: String,
        /// Replacement text.
        #[arg(long, conflicts_with = "delete")]
        text: Option<String>,
        /// Remove the block instead of editing it.
        #[arg(long)]
        delete: bool,
        #[arg(long)]
        note: Option<String>,
    },

    /// List corrections for a book.
    Corrections { slug: String },

    /// Download, list or select local GGUF models.
    Models {
        #[command(subcommand)]
        command: ModelsCommand,
    },

    /// Embed chunks with the selected embedding model.
    Embed {
        /// Only this book slug.
        #[arg(long)]
        book: Option<String>,
    },

    /// Describe figure crops with the selected captioning model.
    Caption {
        /// Only this book slug.
        #[arg(long)]
        book: Option<String>,
        /// Replace captions that already exist.
        #[arg(long)]
        force: bool,
    },

    /// Write chapter and section summaries with the selected summarizer.
    Summarize {
        /// Only this book slug.
        #[arg(long)]
        book: Option<String>,
        /// Replace summaries that already exist.
        #[arg(long)]
        force: bool,
    },

    /// Build the cross-book catalog and topic index.
    Catalog {
        /// Print JSON instead of writing catalog files.
        #[arg(long)]
        json: bool,
    },

    /// Remove a correction, restoring the extracted text.
    Uncorrect {
        slug: String,
        #[arg(long)]
        block: String,
    },

    /// Run the retrieval evaluation set (recall@5, recall@10, MRR).
    Eval {
        /// Path to questions.jsonl. Defaults to <vault>/eval/questions.jsonl.
        #[arg(long)]
        file: Option<PathBuf>,
        /// Print a machine-readable report.
        #[arg(long)]
        json: bool,
        /// Exit with code 2 if recall@5 is below this value.
        #[arg(long)]
        min_recall: Option<f32>,
        /// Use the selected embedding model for hybrid retrieval.
        #[arg(long)]
        hybrid: bool,
        /// Return the fused order without the reranker.
        #[arg(long)]
        no_rerank: bool,
    },

    /// Serve the vault to MCP clients over stdio (read-only).
    Serve,

    /// Show environment, sidecar and vault diagnostics.
    Doctor,
}

#[derive(Subcommand)]
enum ModelsCommand {
    /// Show the catalog, installed models and this machine's recommendations.
    List,
    /// Download a model by id, or the recommended set for this hardware.
    Pull {
        id: Option<String>,
        /// Download every recommended model that is missing and select them.
        #[arg(long)]
        recommended: bool,
        /// With --recommended: download only, do not change the selection.
        #[arg(long)]
        download_only: bool,
    },
    /// Select a downloaded model for its role in this vault.
    Use { id: String },
    /// Delete a model's files from disk.
    Remove { id: String },
    /// Print the models folder.
    Dir,
}

#[tokio::main]
async fn main() -> CliResult {
    let cli = Cli::parse();

    match cli.command {
        Command::Init { path } => {
            let root = path
                .or(cli.vault.clone())
                .unwrap_or_else(default_vault_root);
            let vault = Vault::open(&root)?;
            let hardware = Hardware::detect();

            // A new vault starts from what this machine can actually run, not
            // from a fixed default that may be wrong for the hardware.
            let mut vault_config = VaultConfig::default();
            let chosen = models::apply_recommendations(&mut vault_config, hardware.memory_mb());
            vault_config.save(&vault.config_path())?;

            let mut config = AppConfig::load();
            config.remember_vault(vault.root());
            config.save()?;

            println!("vault created: {}", vault.root().display());
            println!(
                "models for {} · {}",
                hardware.device_name(),
                hardware.backend()
            );
            for spec in chosen {
                println!("  {:<10} {}", spec.role.label().to_lowercase(), spec.id);
            }
            println!("download them with: lore models pull --recommended");
        }

        Command::Add {
            pdf,
            title,
            subject,
            grade,
            language,
        } => {
            let vault = open_vault(&cli.vault)?;
            let store = Store::open(vault.db_path())?;
            let vault_config = VaultConfig::load(&vault.config_path());
            let sidecar = Sidecar::discover();

            if !sidecar.available() {
                eprintln!(
                    "warning: no working Python interpreter found. Set LORE_PYTHON or create sidecar/.venv"
                );
            }

            let mut request = IngestRequest::new(&pdf);
            request.title = title;
            request.subject = subject.unwrap_or_default();
            request.grade = grade;
            request.language = language.unwrap_or(vault_config.language);
            request.dpi = vault_config.dpi;

            println!("vault   {}", vault.root().display());
            println!("adding  {}", pdf.display());

            let id = ingest(&vault, &store, &sidecar, &request, &mut report)?;
            let book = store.get_book(id)?.ok_or("book vanished after ingest")?;
            let chunks = store.chunk_count(id)?;
            let figures = store.figure_count(id)?;

            println!();
            println!("{}", book.title);
            println!("  slug    {}", book.slug);
            println!("  status  {}", book.status);
            println!("  pages   {}", book.page_count);
            println!("  chunks  {chunks}");
            println!("  figures {figures}");
            println!("  folder  {}", vault.book_dir(&book.slug).display());
            println!();
            println!("try: lore search \"your term\"");
        }

        Command::List => {
            let vault = open_vault(&cli.vault)?;
            let store = Store::open(vault.db_path())?;
            let books = store.list_books()?;

            if books.is_empty() {
                println!("No books yet. Try: lore add <file.pdf>");
                return Ok(());
            }

            println!(
                "{:<28} {:>6} {:>7} {:>7}  {:<10} TITLE",
                "SLUG", "PAGES", "CHUNKS", "FIGURES", "STATUS"
            );
            for book in books {
                let slug: String = book.slug.chars().take(28).collect();
                let chunks = store.chunk_count(book.id).unwrap_or(0);
                let figures = store.figure_count(book.id).unwrap_or(0);
                println!(
                    "{:<28} {:>6} {:>7} {:>7}  {:<10} {}",
                    slug,
                    book.page_count,
                    chunks,
                    figures,
                    book.status.as_str(),
                    book.title
                );
            }
        }

        Command::Search {
            query,
            book,
            kind,
            limit,
            hybrid,
            no_rerank,
        } => {
            let vault = open_vault(&cli.vault)?;
            let store = Store::open(vault.db_path())?;

            let book_id = match &book {
                Some(slug) => Some(
                    store
                        .find_by_slug(slug)?
                        .ok_or_else(|| format!("no book with slug '{slug}'"))?
                        .id,
                ),
                None => None,
            };

            let filters = SearchFilters { book_id, kind };
            let config = VaultConfig::load(&vault.config_path());
            let want_rerank = !no_rerank;
            let candidates = if want_rerank {
                limit.max(lore_core::rerank::CANDIDATES)
            } else {
                limit
            };

            let embedding = if hybrid {
                Some(start_embedding(&config)?)
            } else {
                None
            };

            let mut hits = if let Some((server, model)) = &embedding {
                let vectors = server.embed_queries(std::slice::from_ref(&query))?;
                let vector = vectors.first().ok_or("model returned no query embedding")?;
                store.search_hybrid(&query, &filters, candidates, model, Some(vector))?
            } else {
                store.search(&query, &filters, candidates)?
            };

            let mut reranked = false;
            if want_rerank
                && !hits.is_empty()
                && let Some(server) = start_reranker(&config)
            {
                match apply_rerank(&server, &query, &mut hits, limit) {
                    Ok(()) => reranked = true,
                    Err(error) => eprintln!("rerank failed, keeping fused order: {error}"),
                }
            }
            hits.truncate(limit);

            if hits.is_empty() {
                println!("No matches for '{query}'.");
                return Ok(());
            }

            println!(
                "{} hit(s) for '{}' [{}]\n",
                hits.len(),
                query,
                mode_label(hybrid, reranked)
            );
            for (index, hit) in hits.iter().enumerate() {
                let location = hit
                    .section
                    .as_deref()
                    .or(hit.chapter.as_deref())
                    .unwrap_or("(untitled section)");
                println!(
                    "{:>2}. {:.2}  {} · p.{} · {}",
                    index + 1,
                    hit.score,
                    hit.book_title,
                    hit.pages,
                    hit.kind
                );
                println!("    id   {}", hit.chunk_id);
                println!("    {location}");
                println!("    {}", hit.snippet.replace('\n', " "));
                println!();
            }
        }

        Command::Rechunk { slug } => {
            let vault = open_vault(&cli.vault)?;
            let store = Store::open(vault.db_path())?;
            let book = store
                .find_by_slug(&slug)?
                .ok_or_else(|| format!("no book with slug '{slug}'"))?;

            let count = rechunk(&vault, &store, book.id)?;
            println!("{}: {count} chunks", book.title);
        }

        Command::Reindex => {
            let vault = open_vault(&cli.vault)?;
            let store = Store::open(vault.db_path())?;
            let books = store.list_books()?;

            if books.is_empty() {
                println!("No books to index.");
                return Ok(());
            }

            for book in books {
                match rechunk(&vault, &store, book.id) {
                    Ok(count) => println!("{:<28} {:>5} chunks", book.slug, count),
                    Err(error) => println!("{:<28} failed: {error}", book.slug),
                }
            }

            let indexed = store.rebuild_fts()?;
            println!("\nkeyword index: {indexed} chunks");
        }

        Command::Blocks { slug, page, limit } => {
            let vault = open_vault(&cli.vault)?;
            let store = Store::open(vault.db_path())?;
            let book = store
                .find_by_slug(&slug)?
                .ok_or_else(|| format!("no book with slug '{slug}'"))?;
            let book_dir = vault.book_dir(&book.slug);
            let blocks_path = book_dir.join("blocks.jsonl");

            if !blocks_path.is_file() {
                println!(
                    "No blocks.jsonl for {}. Re-add the book to extract blocks.",
                    book.title
                );
                return Ok(());
            }

            let corrections = load_corrections(&book_dir.join("corrections.jsonl"))?;
            let corrected: std::collections::HashSet<String> = corrections
                .iter()
                .map(|correction| correction.block_id.clone())
                .collect();

            let mut pages = read_blocks(&blocks_path)?;
            apply_corrections(&mut pages, &corrections);

            let mut shown = 0usize;
            for page_doc in &pages {
                if page.is_some_and(|only| page_doc.page != only) {
                    continue;
                }

                for block in &page_doc.blocks {
                    if shown >= limit {
                        break;
                    }
                    let Some(id) = &block.block_id else {
                        continue;
                    };
                    let marker = if corrected.contains(id) { "*" } else { " " };
                    let kind = if block.heading { "heading" } else { "text" };
                    println!(
                        "{marker} {:<12} p{:<4} {:<8} {}",
                        id,
                        page_doc.page,
                        kind,
                        ellipsis(&block.text.replace('\n', " "), 86)
                    );
                    shown += 1;
                }
            }

            if shown == 0 {
                println!("No blocks matched.");
            } else {
                println!(
                    "\n{shown} block(s). * = corrected. Use: lore correct <slug> --block <id> --text \"…\""
                );
            }
        }

        Command::Correct {
            slug,
            block,
            text,
            delete,
            note,
        } => {
            let vault = open_vault(&cli.vault)?;
            let store = Store::open(vault.db_path())?;
            let book = store
                .find_by_slug(&slug)?
                .ok_or_else(|| format!("no book with slug '{slug}'"))?;
            let book_dir = vault.book_dir(&book.slug);
            let blocks_path = book_dir.join("blocks.jsonl");

            if !blocks_path.is_file() {
                return Err(format!("no blocks.jsonl for {}", book.title).into());
            }

            let pages = read_blocks(&blocks_path)?;
            let original = pages
                .iter()
                .flat_map(|page| page.blocks.iter())
                .find(|candidate| candidate.block_id.as_deref() == Some(block.as_str()))
                .ok_or_else(|| format!("no block '{block}' in {}", book.title))?;

            let op = if delete {
                CorrectionOp::Delete
            } else {
                let replacement = text
                    .as_deref()
                    .map(str::trim)
                    .filter(|value| !value.is_empty());
                if replacement.is_none() {
                    return Err("provide --text \"…\" or --delete".into());
                }
                CorrectionOp::EditText
            };

            let correction = new_correction(
                block.clone(),
                &original.text,
                op,
                text.map(|value| value.trim().to_string()),
                note,
            );
            upsert_correction(&book_dir.join("corrections.jsonl"), correction)?;

            let mut check = pages;
            let corrections = load_corrections(&book_dir.join("corrections.jsonl"))?;
            let report = apply_corrections(&mut check, &corrections);
            println!(
                "block {block} · applied {} · conflicts {} · unknown {}",
                report.applied,
                report.conflicts.len(),
                report.unknown_blocks.len()
            );
            for conflict in &report.conflicts {
                println!(
                    "  conflict: source text changed (expected {}, actual {})",
                    &conflict.expected[..8.min(conflict.expected.len())],
                    &conflict.actual[..8.min(conflict.actual.len())]
                );
            }

            let count = rechunk(&vault, &store, book.id)?;
            println!("{}: {count} chunks", book.title);
        }

        Command::Corrections { slug } => {
            let vault = open_vault(&cli.vault)?;
            let store = Store::open(vault.db_path())?;
            let book = store
                .find_by_slug(&slug)?
                .ok_or_else(|| format!("no book with slug '{slug}'"))?;
            let corrections =
                load_corrections(&vault.book_dir(&book.slug).join("corrections.jsonl"))?;

            if corrections.is_empty() {
                println!("No corrections for {}.", book.title);
                return Ok(());
            }

            for correction in corrections {
                let detail = correction
                    .text
                    .as_deref()
                    .map(|text| ellipsis(&text.replace('\n', " "), 60))
                    .unwrap_or_else(|| "(deleted)".to_string());
                println!(
                    "{:<12} {:<8} {}  {}",
                    correction.block_id,
                    match correction.op {
                        CorrectionOp::EditText => "edit",
                        CorrectionOp::Delete => "delete",
                    },
                    detail,
                    correction.note.unwrap_or_default()
                );
            }
        }

        Command::Uncorrect { slug, block } => {
            let vault = open_vault(&cli.vault)?;
            let store = Store::open(vault.db_path())?;
            let book = store
                .find_by_slug(&slug)?
                .ok_or_else(|| format!("no book with slug '{slug}'"))?;
            let path = vault.book_dir(&book.slug).join("corrections.jsonl");
            let mut corrections = load_corrections(&path)?;
            let before = corrections.len();
            corrections.retain(|correction| correction.block_id != block);

            if corrections.len() == before {
                println!("No correction for block {block}.");
                return Ok(());
            }

            lore_core::write_corrections(&path, &corrections)?;
            let count = rechunk(&vault, &store, book.id)?;
            println!("restored {block} · {}: {count} chunks", book.title);
        }

        Command::Eval {
            file,
            json,
            min_recall,
            hybrid,
            no_rerank,
        } => {
            let vault = open_vault(&cli.vault)?;
            let store = Store::open(vault.db_path())?;
            let path = file.unwrap_or_else(|| vault.root().join("eval").join("questions.jsonl"));

            if !path.is_file() {
                println!("No evaluation set at {}", path.display());
                println!();
                println!("One JSON object per line:");
                println!(
                    r#"  {{"query":"gemeinsamer Nenner","book":"math6","expect_pages":["4"]}}"#
                );
                println!(r#"  {{"query":"Photosynthese","expect_sections":["Photosynthese"]}}"#);
                println!();
                println!(
                    "Expectations: expect_chunks, expect_pages (\"57\" or \"57-58\"), expect_sections."
                );
                return Ok(());
            }

            let text = std::fs::read_to_string(&path)?;
            let questions = lore_core::eval::parse_questions(&text)?;
            let config = VaultConfig::load(&vault.config_path());

            let embedding = if hybrid {
                Some(start_embedding(&config)?)
            } else {
                None
            };
            let reranker = if no_rerank {
                None
            } else {
                start_reranker(&config)
            };

            let mut vectors = std::collections::HashMap::new();
            if let Some((server, _)) = &embedding {
                let mut unique: Vec<String> = Vec::new();
                for question in &questions {
                    if !unique.contains(&question.query) {
                        unique.push(question.query.clone());
                    }
                }

                for batch in unique.chunks(8) {
                    let embeddings = server.embed_queries(batch)?;
                    for (query, vector) in batch.iter().zip(embeddings) {
                        vectors.insert(query.clone(), vector);
                    }
                }
            }
            let model = embedding.as_ref().map(|(_, model)| model.clone());

            // Reranking judges a wider candidate set, then the metrics look at
            // the first ten the reranker keeps.
            let limit = 10;
            let candidates = if reranker.is_some() {
                limit.max(lore_core::rerank::CANDIDATES)
            } else {
                limit
            };

            let report =
                lore_core::eval::evaluate_with(&store, &questions, limit, |query, filters| {
                    let mut hits = match &model {
                        Some(model) => store.search_hybrid(
                            query,
                            filters,
                            candidates,
                            model,
                            vectors.get(query).map(Vec::as_slice),
                        )?,
                        None => store.search(query, filters, candidates)?,
                    };

                    if let Some(server) = &reranker {
                        let documents: Vec<String> =
                            hits.iter().map(lore_core::rerank::document).collect();
                        let scores = server
                            .rerank(query, &documents)
                            .map_err(|error| lore_core::CoreError::msg(error.to_string()))?;
                        lore_core::rerank::reorder(&mut hits, &scores);
                        hits.truncate(limit);
                    }

                    Ok(hits)
                })?;

            if json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                println!(
                    "Eval ({}) · {} questions · recall@5 {:.2} · recall@10 {:.2} · MRR {:.2}",
                    mode_label(hybrid, reranker.is_some()),
                    report.total,
                    report.recall_at_5,
                    report.recall_at_10,
                    report.mrr
                );
                println!();

                for (index, result) in report.results.iter().enumerate() {
                    let status = match result.rank {
                        Some(1) => "1st".to_string(),
                        Some(rank) => format!("#{rank}"),
                        None => "MISS".to_string(),
                    };
                    let detail = result
                        .error
                        .as_deref()
                        .or(result.top_hit.as_deref())
                        .unwrap_or("");
                    println!(
                        "{:>2}. {:<4}  {:<34}  {}",
                        index + 1,
                        status,
                        ellipsis(&result.query, 34),
                        detail
                    );
                }
            }

            if let Some(minimum) = min_recall
                && report.recall_at_5 < minimum
            {
                eprintln!(
                    "recall@5 {:.2} is below the required {:.2}",
                    report.recall_at_5, minimum
                );
                std::process::exit(2);
            }
        }

        Command::Serve => {
            let vault = open_vault(&cli.vault)?;
            let store = Store::open(vault.db_path())?;
            eprintln!(
                "lore mcp: serving {} over stdio (read-only)",
                vault.root().display()
            );
            mcp::serve(vault, store).await?;
        }

        Command::Embed { book } => {
            let vault = open_vault(&cli.vault)?;
            let store = Store::open(vault.db_path())?;
            let config = VaultConfig::load(&vault.config_path());
            let spec = models::by_id(&config.embedding_model).ok_or_else(|| {
                format!(
                    "selected embedding model '{}' is not in the catalog. Run: lore models list",
                    config.embedding_model
                )
            })?;
            let models_dir = models::default_models_dir();

            if !spec.installed(&models_dir) {
                return Err(format!(
                    "{} is not downloaded. Run: lore models pull {}",
                    spec.id, spec.id
                )
                .into());
            }

            let server_bin = lore_infer::default_llama_server().ok_or(
                "llama-server not found. Run scripts/fetch-llama.ps1 or set LORE_LLAMA_SERVER",
            )?;
            let server =
                LlamaServer::start(&server_bin, &spec.path(&models_dir), None, Mode::Embedding)?;

            let books = if let Some(slug) = book {
                vec![
                    store
                        .find_by_slug(&slug)?
                        .ok_or_else(|| format!("no book with slug '{slug}'"))?,
                ]
            } else {
                store.list_books()?
            };

            let started = std::time::Instant::now();
            let mut total = 0usize;

            for book in books {
                let chunks = store.chunks(book.id)?;
                if chunks.is_empty() {
                    println!("{}: no chunks", book.title);
                    continue;
                }

                let batch_size = 8;
                let mut vectors = Vec::with_capacity(chunks.len());

                for (index, batch) in chunks.chunks(batch_size).enumerate() {
                    let texts: Vec<String> = batch
                        .iter()
                        .map(|chunk| {
                            let context = chunk
                                .section
                                .as_deref()
                                .or(chunk.chapter.as_deref())
                                .unwrap_or("");
                            format!("{}\n{}\n{}", book.title, context, chunk.text)
                        })
                        .collect();

                    let embeddings = server.embed_documents(&texts)?;
                    if embeddings.len() != batch.len() {
                        return Err("embedding count mismatch".into());
                    }

                    for (chunk, vector) in batch.iter().zip(embeddings) {
                        vectors.push((chunk.chunk_id.clone(), vector));
                    }

                    eprint!(
                        "\r{}: {}/{} chunks",
                        book.title,
                        ((index + 1) * batch_size).min(chunks.len()),
                        chunks.len()
                    );
                }
                eprintln!();

                let dim = vectors.first().map(|(_, vector)| vector.len()).unwrap_or(0) as u32;
                if dim == 0 {
                    return Err("model returned empty embeddings".into());
                }

                let count = store.replace_embeddings(book.id, spec.id, dim, &vectors)?;
                store.finish_stage(
                    book.id,
                    Stage::Embed,
                    StageStatus::Done,
                    Some(&format!("{count} vectors · {}", spec.label)),
                    Some(spec.id),
                )?;
                store.set_book_status(book.id, BookStatus::Ready)?;
                write_stage_manifest(&store, book.id, &vault.book_dir(&book.slug));

                println!("{}: {count} vectors · {dim} dims", book.title);
                total += count;
            }

            println!(
                "embedded {total} chunks in {:.1}s with {}",
                started.elapsed().as_secs_f32(),
                spec.label
            );
        }

        Command::Caption { book, force } => {
            let vault = open_vault(&cli.vault)?;
            let store = Store::open(vault.db_path())?;
            let config = VaultConfig::load(&vault.config_path());
            let spec = models::by_id(&config.caption_model).ok_or_else(|| {
                format!(
                    "selected captioning model '{}' is not in the catalog. Run: lore models list",
                    config.caption_model
                )
            })?;
            let models_dir = models::default_models_dir();
            if !spec.installed(&models_dir) {
                return Err(format!(
                    "{} is not downloaded. Run: lore models pull {}",
                    spec.id, spec.id
                )
                .into());
            }
            let Some(mmproj) = spec.mmproj_path(&models_dir) else {
                return Err(format!("{} has no vision projector", spec.id).into());
            };

            let books = if let Some(slug) = book {
                vec![
                    store
                        .find_by_slug(&slug)?
                        .ok_or_else(|| format!("no book with slug '{slug}'"))?,
                ]
            } else {
                store.list_books()?
            };

            // Collect the work first: an empty run must not load the model.
            let mut work = Vec::new();
            for book in books {
                let path = vault.book_dir(&book.slug).join("figures.json");
                let figures = read_figures(&path)?;
                let todo = figures
                    .iter()
                    .filter(|figure| force || figure.caption.is_none())
                    .count();
                if todo > 0 {
                    work.push((book, figures, path));
                }
            }

            if work.is_empty() {
                println!("Every figure already has a caption. Use --force to replace them.");
                return Ok(());
            }

            let server_bin = lore_infer::default_llama_server().ok_or(
                "llama-server not found. Run scripts/fetch-llama.ps1 or set LORE_LLAMA_SERVER",
            )?;
            let server = LlamaServer::start(
                &server_bin,
                &spec.path(&models_dir),
                Some(&mmproj),
                Mode::Chat,
            )?;

            let started = std::time::Instant::now();
            let mut total = 0usize;

            for (book, mut figures, path) in work {
                store.begin_stage(book.id, Stage::Caption)?;
                let todo = figures
                    .iter()
                    .filter(|figure| force || figure.caption.is_none())
                    .count();
                let mut count = 0usize;

                for figure in figures.iter_mut() {
                    if !force && figure.caption.is_some() {
                        continue;
                    }

                    let image = vault.book_dir(&book.slug).join(&figure.path);
                    let bytes = std::fs::read(&image)
                        .map_err(|error| format!("{}: {error}", image.display()))?;
                    let caption = server.describe_image(
                        &bytes,
                        "image/png",
                        &caption_prompt(&book, figure),
                        180,
                    )?;

                    if caption.is_empty() {
                        eprintln!("  ! {} returned an empty caption", figure.figure_id);
                        continue;
                    }

                    figure.caption = Some(caption.clone());
                    figure.ai_generated = true;
                    figure.reviewed = false;
                    store.set_figure_caption(&figure.figure_id, &caption, true)?;
                    count += 1;
                    total += 1;
                    eprintln!("  {count}/{todo}  {} · p.{}", figure.figure_id, figure.page);
                }

                write_figures(&path, &figures)?;
                let message = format!("{count} caption(s) · {}", spec.label);
                store.finish_stage(
                    book.id,
                    Stage::Caption,
                    StageStatus::Done,
                    Some(&message),
                    Some(spec.id),
                )?;
                write_stage_manifest(&store, book.id, &vault.book_dir(&book.slug));
                println!("{}: {count} caption(s)", book.title);
            }

            println!(
                "captioned {total} figure(s) in {:.1}s with {}",
                started.elapsed().as_secs_f32(),
                spec.label
            );
        }

        Command::Summarize { book, force } => {
            let vault = open_vault(&cli.vault)?;
            let store = Store::open(vault.db_path())?;
            let config = VaultConfig::load(&vault.config_path());
            let spec = models::by_id(&config.summarizer_model).ok_or_else(|| {
                format!(
                    "selected summarizer '{}' is not in the catalog. Run: lore models list",
                    config.summarizer_model
                )
            })?;
            let models_dir = models::default_models_dir();
            if !spec.installed(&models_dir) {
                return Err(format!(
                    "{} is not downloaded. Run: lore models pull {}",
                    spec.id, spec.id
                )
                .into());
            }

            let books = if let Some(slug) = book {
                vec![
                    store
                        .find_by_slug(&slug)?
                        .ok_or_else(|| format!("no book with slug '{slug}'"))?,
                ]
            } else {
                store.list_books()?
            };

            let mut work = Vec::new();
            for book in books {
                let chunks = store.chunks(book.id)?;
                if chunks.is_empty() {
                    continue;
                }
                let path = vault.book_dir(&book.slug).join("summaries.json");
                if !force && path.is_file() {
                    continue;
                }
                work.push((book, chunks, path));
            }

            if work.is_empty() {
                println!("Every book already has summaries. Use --force to replace them.");
                return Ok(());
            }

            let server_bin = lore_infer::default_llama_server().ok_or(
                "llama-server not found. Run scripts/fetch-llama.ps1 or set LORE_LLAMA_SERVER",
            )?;
            let server =
                LlamaServer::start(&server_bin, &spec.path(&models_dir), None, Mode::Chat)?;

            let started = std::time::Instant::now();
            let mut total = 0usize;

            for (book, chunks, path) in work {
                store.begin_stage(book.id, Stage::Summarize)?;
                let sources = section_sources(&chunks);
                let mut section_rows = Vec::new();

                for (index, source) in sources.iter().enumerate() {
                    eprintln!(
                        "  section {}/{}  {}",
                        index + 1,
                        sources.len(),
                        ellipsis(&source.title, 52)
                    );
                    let text = summarize_source(&server, &book, source)?;
                    section_rows.push(summary_row(source, text, spec.id));
                }

                let chapter_sources = chapter_sources(&sources, &section_rows);
                let mut chapter_rows = Vec::new();
                for (index, source) in chapter_sources.iter().enumerate() {
                    eprintln!(
                        "  chapter {}/{}  {}",
                        index + 1,
                        chapter_sources.len(),
                        ellipsis(&source.title, 52)
                    );
                    let text = summarize_source(&server, &book, source)?;
                    chapter_rows.push(summary_row(source, text, spec.id));
                }

                attach_parents(&mut section_rows, &chapter_rows, &sources);
                let chapter_count = chapter_rows.len();
                let section_count = section_rows.len();
                let mut rows = chapter_rows;
                rows.extend(section_rows);
                write_summaries(&path, &rows)?;

                let message = format!(
                    "{chapter_count} chapter(s) · {section_count} section(s) · {}",
                    spec.label
                );
                store.finish_stage(
                    book.id,
                    Stage::Summarize,
                    StageStatus::Done,
                    Some(&message),
                    Some(spec.id),
                )?;
                write_stage_manifest(&store, book.id, &vault.book_dir(&book.slug));
                println!("{}: {message}", book.title);
                total += chapter_count + section_count;
            }

            println!(
                "wrote {total} summaries in {:.1}s with {}",
                started.elapsed().as_secs_f32(),
                spec.label
            );
        }

        Command::Catalog { json } => {
            let vault = open_vault(&cli.vault)?;
            let store = Store::open(vault.db_path())?;
            let books = store.list_books()?;

            let mut catalog_books = Vec::new();
            let mut missing = 0usize;

            for book in books {
                let summaries =
                    lore_core::read_summaries(&vault.book_dir(&book.slug).join("summaries.json"))
                        .unwrap_or_default();

                let chapters = if summaries.is_empty() {
                    missing += 1;
                    chapters_from_chunks(&store.chunks(book.id)?)
                } else {
                    summaries
                        .iter()
                        .filter(|summary| summary.level == "chapter")
                        .map(|summary| CatalogChapter {
                            id: summary.id.clone(),
                            title: summary.title.clone(),
                            pages: summary.pages.clone(),
                            summary: Some(summary.text.clone()),
                            ai_generated: summary.ai_generated,
                        })
                        .collect()
                };

                catalog_books.push(CatalogBook {
                    slug: book.slug,
                    title: book.title,
                    subject: book.subject,
                    grade: book.grade,
                    language: book.language,
                    chapters,
                });
            }

            let catalog = build_catalog(catalog_books);

            if json {
                println!("{}", serde_json::to_string_pretty(&catalog)?);
                return Ok(());
            }

            let dir = vault.root().join("catalog");
            write_catalog(&dir, &catalog)?;

            println!(
                "catalog: {} books · {} chapters · {} topics",
                catalog.books.len(),
                catalog.chapter_count(),
                catalog.topics.len()
            );
            if missing > 0 {
                println!(
                    "{missing} book(s) have no summaries yet; run `lore summarize` for richer entries."
                );
            }
            println!("wrote {}", dir.display());
        }

        Command::Models { command } => {
            let vault = open_vault(&cli.vault)?;
            let models_dir = models::default_models_dir();
            let hardware = Hardware::detect();

            match command {
                ModelsCommand::List => {
                    let config = VaultConfig::load(&vault.config_path());
                    let recommended = models::recommended_set(hardware.memory_mb());

                    println!("models       {}", models_dir.display());
                    println!(
                        "disk         {}",
                        models::human_bytes(
                            models::catalog()
                                .iter()
                                .map(|spec| spec.disk_bytes(&models_dir))
                                .sum()
                        )
                    );
                    println!(
                        "hardware     {} · {} · {} MiB · {}",
                        hardware.device_name(),
                        hardware.backend(),
                        hardware.memory_mb(),
                        hardware.os_label()
                    );
                    println!(
                        "recommended  {}",
                        recommended
                            .iter()
                            .map(|spec| spec.id)
                            .collect::<Vec<_>>()
                            .join(", ")
                    );

                    for role in ModelRole::ALL {
                        println!("\n{} — {}", role.label(), role.description());
                        for spec in models::catalog().iter().filter(|spec| spec.role == role) {
                            let mut marks = Vec::new();
                            if spec.installed(&models_dir) {
                                marks.push("installed");
                            }
                            if models::selected(&config, role) == spec.id {
                                marks.push("selected");
                            }
                            if recommended.iter().any(|item| item.id == spec.id) {
                                marks.push("recommended");
                            }
                            if !spec.installed(&models_dir)
                                && models::selected(&config, role) == spec.id
                            {
                                marks.push("not downloaded");
                            }
                            if !spec.installed(&models_dir) && spec.partial_bytes(&models_dir) > 0 {
                                marks.push("partial");
                            }
                            println!(
                                "  {:<26} {:>6} MB  {}",
                                spec.id,
                                spec.total_size_mb(),
                                marks.join(" · ")
                            );
                        }
                    }
                }

                ModelsCommand::Pull {
                    id,
                    recommended,
                    download_only,
                } => {
                    let specs: Vec<&lore_core::ModelSpec> = if recommended {
                        models::recommended_set(hardware.memory_mb())
                    } else if let Some(id) = id {
                        vec![models::by_id(&id).ok_or_else(|| format!("unknown model id '{id}'"))?]
                    } else {
                        return Err("provide a model id or --recommended".into());
                    };

                    std::fs::create_dir_all(&models_dir)?;
                    let mut config = VaultConfig::load(&vault.config_path());
                    let select_models = recommended && !download_only;

                    for spec in specs {
                        if spec.installed(&models_dir) {
                            println!("{} already installed", spec.id);
                        } else {
                            let partial = spec.partial_bytes(&models_dir);
                            if partial > 0 {
                                println!("  resuming from {:.1} MB", partial as f64 / 1e6);
                            }
                            println!("downloading {} ({} MB)", spec.label, spec.total_size_mb());
                            let mut last = 0u64;
                            let path = models::download_model(
                                spec,
                                &models_dir,
                                &mut |received, total| {
                                    if received.saturating_sub(last) >= 32 * 1024 * 1024
                                        || total > 0 && received == total
                                    {
                                        let percent = received
                                            .saturating_mul(100)
                                            .checked_div(total)
                                            .unwrap_or(0);
                                        eprint!(
                                            "\r  {:.1} / {:.1} MB ({percent}%)",
                                            received as f64 / 1e6,
                                            total as f64 / 1e6
                                        );
                                        last = received;
                                    }
                                },
                            )?;
                            eprintln!();
                            println!("  -> {}", path.display());
                        }

                        if select_models {
                            models::select(&mut config, spec.role, spec.id);
                            println!("  selected for {}", spec.role.label().to_lowercase());
                        }
                    }

                    if select_models {
                        config.save(&vault.config_path())?;
                        println!("selection saved to {}", vault.config_path().display());
                    }
                }

                ModelsCommand::Use { id } => {
                    let spec =
                        models::by_id(&id).ok_or_else(|| format!("unknown model id '{id}'"))?;

                    if !spec.installed(&models_dir) {
                        return Err(format!(
                            "{} is not downloaded. Run: lore models pull {}",
                            spec.id, spec.id
                        )
                        .into());
                    }

                    let mut config = VaultConfig::load(&vault.config_path());
                    models::select(&mut config, spec.role, spec.id);
                    config.save(&vault.config_path())?;

                    if hardware.memory_mb() > 0 && spec.min_memory_mb > hardware.memory_mb() {
                        eprintln!(
                            "warning: {} asks for {} MiB of accelerator memory; this machine reports {} MiB",
                            spec.label,
                            spec.min_memory_mb,
                            hardware.memory_mb()
                        );
                    }

                    println!("{} now uses {}", spec.role.label(), spec.label);
                }

                ModelsCommand::Remove { id } => {
                    let spec =
                        models::by_id(&id).ok_or_else(|| format!("unknown model id '{id}'"))?;
                    let bytes = spec.disk_bytes(&models_dir);
                    if bytes == 0 {
                        println!("{} is not on disk", spec.label);
                    } else {
                        spec.remove(&models_dir)?;
                        println!(
                            "removed {} · {} freed",
                            spec.label,
                            models::human_bytes(bytes)
                        );
                    }

                    let config = VaultConfig::load(&vault.config_path());
                    if models::selected(&config, spec.role) == spec.id {
                        println!(
                            "note: still selected for {}. Download it again or select another model.",
                            spec.role.label().to_lowercase()
                        );
                    }
                }

                ModelsCommand::Dir => {
                    println!("{}", models_dir.display());
                }
            }
        }

        Command::Doctor => {
            let vault = open_vault(&cli.vault)?;
            let store = Store::open(vault.db_path())?;
            let sidecar = Sidecar::discover();
            let hardware = Hardware::detect();

            println!("lore {}", env!("CARGO_PKG_VERSION"));
            println!("vault        {}", vault.root().display());
            println!("gpu          {}", hardware.device_name());
            println!("backend      {}", hardware.backend());
            println!("cpu          {} cores", hardware.cpu_cores);
            println!(
                "suggested    {} for figure captioning",
                models::recommended(ModelRole::Caption, hardware.memory_mb()).label
            );
            println!();
            println!("sidecar      {}", sidecar.dir().display());
            println!("python       {}", sidecar.python().display());
            println!("available    {}", sidecar.available());

            match sidecar.probe() {
                Ok(probe) => {
                    println!("python ver   {}", probe.python);
                    println!(
                        "pymupdf      {}",
                        probe.pymupdf.unwrap_or_else(|| "missing".into())
                    );
                }
                Err(error) => println!("probe        {error}"),
            }

            let stats = store.stats()?;
            let models_dir = models::default_models_dir();
            let config = VaultConfig::load(&vault.config_path());

            println!();
            println!("models       {}", models_dir.display());
            for role in ModelRole::ALL {
                let selected = models::selected(&config, role);
                let spec = models::by_id(selected);
                let installed = spec
                    .map(|spec| spec.installed(&models_dir))
                    .unwrap_or(false);
                let recommendation = models::recommended(role, hardware.memory_mb());
                let state = match (spec, installed) {
                    (Some(_), true) => "installed",
                    (Some(_), false) => "not downloaded",
                    (None, _) => "unknown id",
                };
                let hint = if recommendation.id != selected {
                    format!(" · recommended {}", recommendation.id)
                } else if !installed {
                    " · run models pull --recommended".to_string()
                } else {
                    String::new()
                };
                println!(
                    "  {:<10} {} · {}{}",
                    role.label().to_lowercase(),
                    selected,
                    state,
                    hint
                );
            }

            println!();
            println!(
                "books        {} total · {} ready · {} working · {} failed",
                stats.total, stats.ready, stats.working, stats.failed
            );
            println!("chunks       {}", stats.chunks);
            println!("figures      {}", stats.figures);
            println!("embeddings   {}", stats.embeddings);
            println!("fts5         {}", store.fts_enabled());
        }
    }

    Ok(())
}

fn open_vault(explicit: &Option<PathBuf>) -> Result<Vault, Box<dyn std::error::Error>> {
    if let Some(path) = explicit {
        return Ok(Vault::open(path)?);
    }
    let config = AppConfig::load();
    if let Some(path) = config.vault
        && path.exists()
    {
        return Ok(Vault::open(path)?);
    }
    Ok(Vault::open(default_vault_root())?)
}

fn ellipsis(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_string()
    } else {
        let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

/// Start the selected embedding model, or explain why it cannot start.
fn start_embedding(
    config: &VaultConfig,
) -> Result<(LlamaServer, String), Box<dyn std::error::Error>> {
    let spec = models::by_id(&config.embedding_model).ok_or_else(|| {
        format!(
            "selected embedding model '{}' is not in the catalog. Run: lore models list",
            config.embedding_model
        )
    })?;
    let models_dir = models::default_models_dir();
    if !spec.installed(&models_dir) {
        return Err(format!(
            "{} is not downloaded. Run: lore models pull {}",
            spec.id, spec.id
        )
        .into());
    }

    let server_bin = lore_infer::default_llama_server()
        .ok_or("llama-server not found. Run scripts/fetch-llama.ps1 or set LORE_LLAMA_SERVER")?;
    let server = LlamaServer::start(&server_bin, &spec.path(&models_dir), None, Mode::Embedding)?;
    Ok((server, spec.id.to_string()))
}

/// Start the selected reranker when it is installed. A missing reranker is not
/// an error: search still returns the fused order.
fn start_reranker(config: &VaultConfig) -> Option<LlamaServer> {
    let spec = models::by_id(&config.reranker_model)?;
    let models_dir = models::default_models_dir();
    if !spec.installed(&models_dir) {
        return None;
    }

    let server_bin = lore_infer::default_llama_server()?;
    match LlamaServer::start(&server_bin, &spec.path(&models_dir), None, Mode::Rerank) {
        Ok(server) => Some(server),
        Err(error) => {
            eprintln!("reranker unavailable, keeping fused order: {error}");
            None
        }
    }
}

/// Score the candidates, reorder them in place and cut to `limit`.
fn apply_rerank(
    server: &LlamaServer,
    query: &str,
    hits: &mut Vec<SearchHit>,
    limit: usize,
) -> Result<(), Box<dyn std::error::Error>> {
    let documents: Vec<String> = hits.iter().map(lore_core::rerank::document).collect();
    let scores = server.rerank(query, &documents)?;
    lore_core::rerank::reorder(hits, &scores);
    hits.truncate(limit);
    Ok(())
}

fn mode_label(hybrid: bool, reranked: bool) -> &'static str {
    match (hybrid, reranked) {
        (true, true) => "hybrid + rerank",
        (true, false) => "hybrid",
        (false, true) => "keyword + rerank",
        (false, false) => "keyword",
    }
}

/// Ask for a searchable description, not a summary of the whole page.
fn caption_prompt(book: &Book, figure: &FigureRow) -> String {
    let grade = book
        .grade
        .map(|grade| format!("Grade {grade}. "))
        .unwrap_or_default();

    format!(
        "Describe this figure from a school textbook so a search index can find it.\n\
         Book: {title}. Subject: {subject}. {grade}Page {page}. Language code: {language}.\n\
         Describe only what is visible: what the figure shows, its important labels or values, \
         and what a teacher would use it for. Write 2-3 sentences. Do not invent details, do not \
         repeat the book title, and answer in the language of the book.",
        title = book.title,
        subject = book.subject,
        page = figure.page,
        language = book.language,
    )
}

fn summary_row(source: &SummarySource, text: String, model: &str) -> SummaryRow {
    SummaryRow {
        id: source.id.clone(),
        level: source.level.to_string(),
        parent: None,
        title: source.title.clone(),
        pages: source.pages.clone(),
        text,
        ai_generated: true,
        model: Some(model.to_string()),
    }
}

fn summarize_source(
    server: &LlamaServer,
    book: &Book,
    source: &SummarySource,
) -> Result<String, Box<dyn std::error::Error>> {
    let parts = split_text(&source.text, 12_000);

    if parts.len() == 1 {
        return Ok(server.chat(&summary_prompt(book, source, &parts[0]), 320)?);
    }

    let mut partials = Vec::new();
    for (index, part) in parts.iter().enumerate() {
        let prompt = format!(
            "{} (part {} of {})",
            summary_prompt(book, source, part),
            index + 1,
            parts.len()
        );
        partials.push(server.chat(&prompt, 220)?);
    }

    Ok(server.chat(&combine_prompt(book, source, &partials.join("\n")), 320)?)
}

fn summary_prompt(book: &Book, source: &SummarySource, text: &str) -> String {
    let language = language_name(&book.language);
    let grade = book
        .grade
        .map(|grade| format!("Grade {grade}. "))
        .unwrap_or_default();

    format!(
        "Summarize this {level} from a school textbook for a teacher's planning notes.\n\
         Book: {title}. Subject: {subject}. {grade}Pages: {pages}. Write in {language}.\n\
         Use 3-5 sentences. Name the key concepts and what students should take away. \
         Do not invent facts, do not repeat the book title, and do not add a heading.\n\n\
         {heading}\n{text}",
        level = source.level,
        title = book.title,
        subject = book.subject,
        grade = grade,
        pages = source.pages,
        language = language,
        heading = source.title,
        text = text,
    )
}

fn combine_prompt(book: &Book, source: &SummarySource, joined: &str) -> String {
    let language = language_name(&book.language);
    format!(
        "These are partial summaries of one {level} (\"{title}\") from a school textbook.\n\
         Combine them into 3-5 sentences in {language}. Keep the key concepts and what students \
         should take away. Do not add facts and do not add a heading.\n\n{joined}",
        level = source.level,
        title = source.title,
        language = language,
    )
}

/// Split at paragraph boundaries so a long section can be summarized in parts.
fn split_text(text: &str, max_chars: usize) -> Vec<String> {
    if text.chars().count() <= max_chars {
        return vec![text.to_string()];
    }

    let mut parts = Vec::new();
    let mut current = String::new();

    for paragraph in text.split("\n\n") {
        let length = paragraph.chars().count();

        if length > max_chars {
            if !current.is_empty() {
                parts.push(std::mem::take(&mut current));
            }
            let chars: Vec<char> = paragraph.chars().collect();
            for slice in chars.chunks(max_chars) {
                parts.push(slice.iter().collect());
            }
            continue;
        }

        if !current.is_empty() && current.chars().count() + length + 2 > max_chars {
            parts.push(std::mem::take(&mut current));
        }
        if !current.is_empty() {
            current.push_str("\n\n");
        }
        current.push_str(paragraph);
    }

    if !current.is_empty() {
        parts.push(current);
    }

    parts
}

fn language_name(code: &str) -> &'static str {
    match code.split(['-', '_']).next().unwrap_or(code) {
        "de" => "German",
        "en" => "English",
        "fr" => "French",
        "es" => "Spanish",
        "it" => "Italian",
        "nl" => "Dutch",
        "pl" => "Polish",
        "tr" => "Turkish",
        _ => "the language of the book",
    }
}

fn report(event: PipelineEvent) {
    match event {
        PipelineEvent::StageStarted { stage, .. } => {
            eprintln!("→ {}", stage.label().to_lowercase())
        }
        PipelineEvent::StageFinished { message, .. } => eprintln!("  {message}"),
        PipelineEvent::Extract { event, .. } => match event {
            ExtractEvent::Start { pages, tool, .. } => {
                eprintln!("  {pages} pages · {}", tool.unwrap_or_default())
            }
            ExtractEvent::Progress { page, total } => {
                if page % 25 == 0 || page == total {
                    eprint!("\r  {page}/{total} pages");
                }
            }
            ExtractEvent::Warn { page, message, .. } => {
                eprintln!("\n  ! page {}: {message}", page.unwrap_or(0));
            }
            ExtractEvent::Done { .. } => eprintln!(),
            ExtractEvent::Error { message } => eprintln!("\n  error: {message}"),
        },
        PipelineEvent::Finished { .. } => {}
        PipelineEvent::Failed { message, .. } => eprintln!("  failed: {message}"),
    }
}
