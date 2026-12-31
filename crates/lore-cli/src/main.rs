use clap::Parser;
use lore_core::models::{self, ModelRole};
use lore_core::{
    AppConfig, CatalogBook, CatalogChapter, CorrectionOp, ExportOptions, ExportTarget,
    MachineProfile, SearchFilters, Store, Vault, VaultConfig, apply_corrections, apply_overrides,
    build_catalog, carry_over_synthesis, chapters_from_chunks, default_vault_root,
    description_path, load_corrections, machine_path, new_correction, read_blocks, read_catalog,
    read_figures, read_media_descriptions, read_overrides, rescan, set_media_reviewed,
    upsert_correction, write_catalog, write_overrides,
};
use lore_extract::{IngestRequest, Sidecar, ingest, rechunk_with_report};
use lore_infer::{LlamaServer, Mode};

mod cli;
mod helpers;
mod mcp;

use cli::{
    AssistCommand, Cli, Command, CurriculumCommand, ModelsCommand, ProposalsCommand,
    RuntimeCommand, TagsCommand,
};
use helpers::{
    apply_rerank, ellipsis, existing_vault, mode_label, open_vault, read_only_store, read_vault,
    report, select_rescue_model, start_embedding, start_reranker, start_router,
};

type CliResult = Result<(), Box<dyn std::error::Error>>;

struct InitOutcome {
    created: bool,
    config: VaultConfig,
    chosen: Vec<&'static lore_core::ModelSpec>,
}

/// Create `lore.toml` for a fresh vault. Re-running `init` on an existing vault
/// is idempotent: its configuration bytes are preserved so customised
/// extraction, model, OCR and MCP settings are never reset.
fn initialize_vault_config(
    vault: &Vault,
    memory_mb: u64,
) -> Result<InitOutcome, Box<dyn std::error::Error>> {
    if vault.config_path().is_file() {
        return Ok(InitOutcome {
            created: false,
            config: VaultConfig::load(&vault.config_path()),
            chosen: Vec::new(),
        });
    }
    let mut config = VaultConfig::default();
    let chosen = models::apply_recommendations(&mut config, memory_mb);
    config.save(&vault.config_path())?;
    Ok(InitOutcome {
        created: true,
        config,
        chosen,
    })
}

fn print_correction_details(report: &lore_core::ApplyReport) {
    for conflict in &report.conflicts {
        println!(
            "  conflict {}: source text changed (expected {}, actual {})",
            conflict.block_id,
            &conflict.expected[..8.min(conflict.expected.len())],
            &conflict.actual[..8.min(conflict.actual.len())]
        );
    }
    for block in &report.unknown_blocks {
        println!("  unknown block: {block}");
    }
}

/// Print the effective correction report from the shared loader (which applies
/// low-confidence OCR filtering and vision rescues before corrections).
fn print_correction_summary(report: &lore_core::ApplyReport, prefix: &str) {
    if report.conflicts.is_empty() && report.unknown_blocks.is_empty() {
        return;
    }
    println!(
        "{prefix}applied {} · conflicts {} · unknown {}",
        report.applied,
        report.conflicts.len(),
        report.unknown_blocks.len()
    );
    print_correction_details(report);
}

fn include_formula_loss_candidates(formula_loss: bool, no_formula_loss: bool) -> bool {
    formula_loss || !no_formula_loss
}

fn main() -> CliResult {
    // The command match is large enough to sit close to the default Windows
    // main-thread stack limit. Run it on a worker with a generous stack so a
    // new subcommand or option cannot turn `lore --version` into a stack
    // overflow.
    let worker = std::thread::Builder::new()
        .name("lore".to_string())
        .stack_size(32 * 1024 * 1024)
        .spawn(|| real_main().map_err(|error| error.to_string()))
        .map_err(|error| error.to_string())?;
    worker
        .join()
        .map_err(|_| "lore worker thread panicked".to_string())?
        .map_err(|error| -> Box<dyn std::error::Error> { error.into() })
}

#[tokio::main]
async fn real_main() -> CliResult {
    let cli = Cli::parse();

    match cli.command {
        Command::Init { path } => {
            let root = path
                .or(cli.vault.clone())
                .unwrap_or_else(default_vault_root);
            let vault = Vault::open(&root)?;
            let machine = MachineProfile::load_or_create(&machine_path(vault.root()));
            let outcome = initialize_vault_config(&vault, machine.memory_mb())?;

            let mut config = AppConfig::load();
            config.remember_vault(vault.root());
            config.save()?;

            if outcome.created {
                println!("vault created: {}", vault.root().display());
            } else {
                println!(
                    "vault already initialised (existing settings preserved): {}",
                    vault.root().display()
                );
            }
            println!(
                "machine     {} · {} MiB budget · {}",
                machine.gpu, machine.vram_budget_mb, machine.llama_cpp_build
            );
            if outcome.created {
                for spec in outcome.chosen {
                    println!("  {:<18} {}", spec.role.label().to_lowercase(), spec.id);
                }
                println!("download them with: lore models pull --recommended");
            } else {
                for role in ModelRole::ALL {
                    println!(
                        "  {:<18} {}",
                        role.label().to_lowercase(),
                        models::selected(&outcome.config, role)
                    );
                }
            }
        }

        Command::Add {
            pdf,
            title,
            subject,
            grade,
            language,
            material_type,
            no_embed,
            no_ocr_confidence,
            extractor,
            device,
            ocr_engine,
            ocr_language,
            first_page,
            last_page,
            force,
        } => {
            let vault = open_vault(&cli.vault)?;
            let store = Store::open(vault.db_path())?;
            let vault_config = VaultConfig::load(&vault.config_path());
            let sidecar = Sidecar::discover();

            if !sidecar.available() {
                eprintln!(
                    "warning: no Python 3.11+ interpreter with PyMuPDF found. On macOS run scripts/setup-macos.sh, or set LORE_PYTHON / create sidecar/.venv"
                );
            }

            let mut request = IngestRequest::new(&pdf);
            request.title = title;
            request.subject = subject.unwrap_or_default();
            request.grade = grade;
            request.grades = grade.into_iter().collect();
            // "auto" keeps an existing book's language on a forced re-add and
            // detects it for a new book. Passing the vault default here used to
            // relabel an English textbook as German.
            request.language = language.unwrap_or_else(|| "auto".to_string());
            request.material_type = material_type.unwrap_or_default();
            request.dpi = vault_config.dpi;
            request.ocr_dpi = vault_config.ocr_dpi;
            request.ocr_confidence = !no_ocr_confidence;
            request.extractor = extractor;
            request.docling_device = device.unwrap_or_else(|| vault_config.docling_device.clone());
            request.docling_ocr = ocr_engine.unwrap_or_else(|| vault_config.docling_ocr.clone());
            request.ocr_language = ocr_language;
            request.first_page = first_page;
            request.last_page = last_page;
            request.page_images =
                vault_config.page_images && std::env::var_os("LORE_SKIP_PAGE_IMAGES").is_none();
            request.figures =
                vault_config.figures && std::env::var_os("LORE_SKIP_FIGURES").is_none();
            request.force = force;

            println!("vault   {}", vault.root().display());
            println!("adding  {}", pdf.display());

            let id = ingest(&vault, &store, &sidecar, &request, &mut report)?;

            if !no_embed {
                let models_dir = models::default_models_dir();
                match models::by_id(&vault_config.embedding_model)
                    .filter(|spec| spec.installed(&models_dir))
                {
                    Some(spec) => match lore_infer::default_llama_server() {
                        Some(binary) => {
                            eprintln!("embedding with {}…", spec.label);
                            let options =
                                crate::helpers::server_options(spec, Mode::Embedding, &models_dir);
                            match LlamaServer::start_with_options(
                                &binary,
                                &spec.path(&models_dir),
                                &options,
                            ) {
                                Ok(server) => {
                                    let book =
                                        store.get_book(id)?.ok_or("book vanished after ingest")?;
                                    let embedding_client = lore_extract::LlamaServerEmbedding {
                                        server: &server,
                                        document_prefix: &spec.server.document_prefix,
                                    };
                                    match lore_extract::embed_book(
                                        &embedding_client,
                                        &store,
                                        &vault,
                                        &book,
                                        &spec.id,
                                        &mut |_, message| eprint!("\r  {message}"),
                                    ) {
                                        Ok(outcome) => {
                                            eprintln!();
                                            println!(
                                                "  vectors {} · {} dims · {}",
                                                outcome.chunks, outcome.dim, spec.label
                                            );
                                        }
                                        Err(error) => {
                                            eprintln!();
                                            eprintln!("  vectors skipped: {error}");
                                        }
                                    }
                                }
                                Err(error) => eprintln!("  vectors skipped: {error}"),
                            }
                        }
                        None => eprintln!(
                            "  vectors skipped: llama-server not found (run `lore runtime install`)"
                        ),
                    },
                    None => eprintln!(
                        "  vectors skipped: {} is not downloaded (lore models pull {})",
                        vault_config.embedding_model, vault_config.embedding_model
                    ),
                }
            }

            let book = store.get_book(id)?.ok_or("book vanished after ingest")?;
            let chunks = store.chunk_count(id)?;
            let figures = store.figure_count(id)?;

            println!();
            println!("{}", book.title);
            println!("  type    {}", book.material_type);
            println!("  tags    {}", book.tags.join(", "));
            println!("  slug    {}", book.slug);
            println!("  status  {}", book.status);
            let format =
                lore_core::SourceFormat::from_path(std::path::Path::new(&book.source_file))?;
            println!("  {:<7} {}", format.position_plural(), book.page_count);
            println!("  chunks  {chunks}");
            println!("  figures {figures}");
            println!("  folder  {}", vault.book_dir(&book.slug).display());
            println!();
            println!("try: lore search \"your term\"");
        }

        Command::List { json } => {
            let vault = existing_vault(&cli.vault)?;
            let store = read_only_store(&vault)?;
            let books = store.list_books()?;

            if json {
                println!("{}", serde_json::to_string_pretty(&books)?);
                return Ok(());
            }
            if books.is_empty() {
                println!("No books yet. Try: lore add <file.pdf>");
                return Ok(());
            }

            println!(
                "{:<28} {:>6} {:>7} {:>7}  {:<10} TITLE",
                "SLUG", "POS", "CHUNKS", "FIGURES", "STATUS"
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
            subject,
            grade,
            material_type,
            curriculum,
            curriculum_node,
            kind,
            limit,
            hybrid,
            no_rerank,
            json,
        } => {
            let vault = read_vault(&cli.vault);
            let store = Store::open_read_only(vault.db_path())?;
            let raw_query = query.clone();
            let fields = lore_core::query_fields::parse_query_fields(&query)?;
            if !fields.has_any() {
                return Err("query must not be empty".into());
            }
            let query = fields.text.clone();
            let kind = match (kind, fields.kind.clone()) {
                (Some(cli_kind), Some(query_kind))
                    if !cli_kind.eq_ignore_ascii_case(&query_kind) =>
                {
                    return Err(
                        "conflicting --kind filter and kind: query field; keep only one".into(),
                    );
                }
                (Some(cli_kind), _) => Some(cli_kind),
                (None, Some(query_kind)) => Some(query_kind),
                (None, None) => None,
            };
            let search_intent = lore_core::query_fields::query_intent_with_role(
                &query,
                kind.as_deref(),
                fields.role,
            );

            let book_id = match &book {
                Some(slug) => Some(
                    store
                        .find_by_slug(slug)?
                        .ok_or_else(|| format!("no book with slug '{slug}'"))?
                        .id,
                ),
                None => None,
            };

            let metadata_filter = subject.is_some() || grade.is_some() || material_type.is_some();
            let mut allowed: Option<std::collections::HashSet<i64>> = if metadata_filter {
                Some(
                    store
                        .list_books()?
                        .into_iter()
                        .filter(|book| {
                            subject
                                .as_deref()
                                .is_none_or(|value| book.subject.eq_ignore_ascii_case(value))
                                && grade.is_none_or(|value| book.matches_grade(value))
                                && material_type.as_deref().is_none_or(|value| {
                                    book.material_type.eq_ignore_ascii_case(value)
                                })
                        })
                        .map(|book| book.id)
                        .collect(),
                )
            } else {
                None
            };
            let curriculum_ids = curriculum
                .map(|curriculum_id| {
                    lore_core::taxonomy::approved_book_ids(
                        &vault,
                        &store,
                        &lore_core::taxonomy::CurriculumSelection {
                            curriculum_id,
                            node_id: curriculum_node,
                        },
                    )
                })
                .transpose()?;
            if let Some(ids) = curriculum_ids {
                let ids: std::collections::HashSet<i64> = ids.into_iter().collect();
                allowed = Some(match allowed {
                    Some(metadata_books) => metadata_books.intersection(&ids).copied().collect(),
                    None => ids,
                });
            }
            let filters = SearchFilters {
                book_id,
                kind,
                include_non_content: fields
                    .role
                    .is_some_and(lore_core::structure::SectionRole::is_non_content),
                book_ids: allowed.map(|ids| ids.into_iter().collect()),
            };
            let config = VaultConfig::load(&vault.config_path());
            let want_rerank = !no_rerank && !query.trim().is_empty();
            let has_post_filters = fields.role.is_some() || fields.page.is_some();
            let mut candidates = if want_rerank {
                limit.max(lore_core::rerank::CANDIDATES)
            } else {
                limit
            };
            if has_post_filters {
                candidates = candidates.saturating_mul(6).min(300);
            }

            let embedding = if hybrid && !query.trim().is_empty() {
                Some(start_embedding(&config)?)
            } else {
                None
            };

            let mut hits = if query.trim().is_empty() {
                store.browse_chunks(&filters, candidates)?
            } else if let Some((server, model)) = &embedding {
                let prefix = models::by_id(model)
                    .map(|spec| spec.server.query_prefix_for(search_intent))
                    .unwrap_or("");
                let vectors =
                    server.embed_queries_with_prefix(std::slice::from_ref(&query), prefix)?;
                let vector = vectors.first().ok_or("model returned no query embedding")?;
                store.search_hybrid(&query, &filters, candidates, model, Some(vector))?
            } else {
                store.search(&query, &filters, candidates)?
            };
            hits.retain(|hit| lore_core::query_fields::hit_matches_query_fields(hit, &fields));
            if hits.len() > candidates {
                hits.truncate(candidates);
            }

            let mut reranked = false;
            if want_rerank
                && !hits.is_empty()
                && let Some(server) = start_reranker(&config)
            {
                match apply_rerank(&server, &query, search_intent, &mut hits, limit) {
                    Ok(()) => reranked = true,
                    Err(error) => eprintln!("rerank failed, keeping fused order: {error}"),
                }
            }
            if !reranked {
                lore_core::rerank::diversify_by_book(&mut hits);
            }
            hits.truncate(limit);

            if json {
                let spreads = lore_core::ranking::group_spread_hits(&hits);
                let mut brief_cache = lore_core::media::UnitBriefCache::default();
                let mut results = Vec::with_capacity(hits.len());
                for hit in &hits {
                    let mut value = serde_json::to_value(hit)?;
                    // Keep alias keys aligned with the MCP search payload.
                    value["book"] = serde_json::json!(hit.book_title);
                    value["dense_score"] = serde_json::json!(hit.dense_score);
                    brief_cache.attach(&vault, &store, hit.book_id, &hit.chunk_id, &mut value)?;
                    results.push(value);
                }
                let media_hits = if query.trim().is_empty() {
                    Vec::new()
                } else {
                    store.search_media(&query, &filters, limit.min(5))?
                };
                let mut payload = serde_json::json!({
                    "query": raw_query,
                    "query_text": query,
                    "mode": mode_label(hybrid, reranked),
                    "count": results.len(),
                    "results": results,
                    "spreads": spreads,
                    "citation_rule": lore_core::lookup::SEARCH_CITATION_RULE,
                });
                if !media_hits.is_empty() {
                    payload["media_hits"] = serde_json::json!(media_hits);
                }
                let hit_book_ids: Vec<i64> = hits.iter().map(|hit| hit.book_id).collect();
                let related =
                    lore_core::relations::related_materials_for_books(&store, &hit_book_ids)?;
                if !related.is_empty() {
                    payload["related_materials"] = serde_json::json!(related);
                }
                println!("{}", serde_json::to_string_pretty(&payload)?);
                return Ok(());
            }
            let media_hits = if query.trim().is_empty() {
                Vec::new()
            } else {
                store.search_media(&query, &filters, limit.min(5))?
            };
            if hits.is_empty() && media_hits.is_empty() {
                println!("No matches for '{raw_query}'.");
                return Ok(());
            }

            if !hits.is_empty() {
                println!(
                    "{} hit(s) for '{}' [{}]\n",
                    hits.len(),
                    raw_query,
                    mode_label(hybrid, reranked)
                );
                for (index, hit) in hits.iter().enumerate() {
                    let location = hit
                        .section
                        .as_deref()
                        .or(hit.chapter.as_deref())
                        .unwrap_or("(untitled section)");
                    let page_label = hit
                        .source_location
                        .format
                        .citation_label(&hit.pages, hit.printed_pages.as_deref());
                    println!(
                        "{:>2}. {:.2}  {} · {} · {}{}",
                        index + 1,
                        hit.score,
                        hit.book_title,
                        page_label,
                        hit.kind,
                        hit.exercise_label
                            .as_ref()
                            .map(|label| format!(" · {label}"))
                            .unwrap_or_default()
                    );
                    println!("    id   {}", hit.chunk_id);
                    println!("    {location}");
                    println!("    {}", hit.snippet.replace('\n', " "));
                    println!();
                }
            }
            if !media_hits.is_empty() {
                println!("{} figure/media hit(s)\n", media_hits.len());
                for (index, media) in media_hits.iter().enumerate() {
                    let page_label = media
                        .source_location
                        .format
                        .citation_label(&media.position.to_string(), None);
                    println!(
                        "{:>2}. {:.2}  {} · {} · {} [{}]",
                        index + 1,
                        media.score,
                        media.book_title,
                        page_label,
                        media.kind,
                        media.match_source
                    );
                    println!("    id   {}", media.media_id);
                    println!("    {}", media.snippet.replace('\n', " "));
                    if !media.extracted_labels.is_empty() {
                        let labels: Vec<&str> = media
                            .extracted_labels
                            .iter()
                            .take(8)
                            .map(String::as_str)
                            .collect();
                        println!("    labels {}", labels.join(" · "));
                    }
                    println!();
                }
            }
        }

        Command::Unit { chunk_id, json } => {
            let vault = read_vault(&cli.vault);
            let store = Store::open_read_only(vault.db_path())?;
            let Some(chunk) = store.chunk(&chunk_id)? else {
                return Err(format!("no unit '{chunk_id}'").into());
            };
            if json {
                let payload = lore_core::unit_payload(&vault, &store, &chunk_id, 60_000)?
                    .ok_or("unit no longer exists")?;
                println!("{}", serde_json::to_string_pretty(&payload)?);
            } else {
                let location = match store
                    .chunk_book_id(&chunk_id)?
                    .and_then(|id| store.get_book(id).ok().flatten())
                {
                    Some(book) => {
                        lore_core::SourceFormat::from_path(std::path::Path::new(&book.source_file))?
                            .citation_label(&chunk.pages, chunk.printed_pages.as_deref())
                    }
                    None => chunk.pages.clone(),
                };
                println!("{} · {} · {}", chunk.chunk_id, location, chunk.kind);
                println!("{}", chunk.text);
            }
        }

        Command::Page {
            book,
            page,
            printed,
            json,
        } => {
            let vault = read_vault(&cli.vault);
            let store = Store::open_read_only(vault.db_path())?;
            let material = store
                .find_by_slug(&book)?
                .ok_or_else(|| format!("no book with slug '{book}'"))?;
            if page == 0 {
                return Err("source positions start at 1".into());
            }
            if printed
                && lore_core::SourceFormat::from_path(std::path::Path::new(&material.source_file))?
                    != lore_core::SourceFormat::Pdf
            {
                return Err("printed numbering is only available for PDFs".into());
            }
            let scan_page = if printed {
                lore_core::printed_to_scan(&vault, &book, &page.to_string())
                    .ok_or_else(|| format!("no page with printed number {page}"))?
            } else {
                page
            };
            let payload = match lore_core::page_payload(&vault, &book, scan_page)? {
                Some(payload) => payload,
                None => {
                    let hint = lore_core::source_position_range(&vault, &book, material.page_count)
                        .map(|(first, last)| format!("; valid source positions are {first}–{last}"))
                        .unwrap_or_default();
                    return Err(format!("no source position {scan_page}{hint}").into());
                }
            };
            if json {
                println!("{}", serde_json::to_string_pretty(&payload)?);
            } else {
                println!(
                    "{} · {} {} · printed {}",
                    book,
                    payload["source_location"]["kind"]
                        .as_str()
                        .unwrap_or("position"),
                    scan_page,
                    payload
                        .get("printed_page")
                        .and_then(|value| value.as_str())
                        .unwrap_or("?")
                );
                println!(
                    "{}",
                    payload
                        .get("text")
                        .and_then(|value| value.as_str())
                        .unwrap_or_default()
                );
            }
        }

        Command::Outline { book, json } => {
            let vault = read_vault(&cli.vault);
            let store = Store::open_read_only(vault.db_path())?;
            let payload = lore_core::outline_payload(&vault, &store, &book)?
                .ok_or_else(|| format!("no book with slug '{book}'"))?;
            if json {
                println!("{}", serde_json::to_string_pretty(&payload)?);
            } else {
                for item in payload
                    .get("outline")
                    .and_then(|value| value.as_array())
                    .into_iter()
                    .flatten()
                {
                    let title = item
                        .get("title")
                        .and_then(|value| value.as_str())
                        .unwrap_or_default();
                    let pages = item
                        .get("pages")
                        .and_then(|value| value.as_str())
                        .map(str::to_string)
                        .or_else(|| {
                            item.get("page")
                                .and_then(|value| value.as_u64())
                                .map(|page| page.to_string())
                        })
                        .unwrap_or_default();
                    let level = item
                        .get("level")
                        .and_then(|value| value.as_u64())
                        .unwrap_or(1);
                    println!(
                        "{}{}  {}",
                        "  ".repeat(level.saturating_sub(1) as usize),
                        title,
                        pages
                    );
                }
            }
        }

        Command::Exercise { book, label, json } => {
            let vault = read_vault(&cli.vault);
            let store = Store::open_read_only(vault.db_path())?;
            let payload = lore_core::exercise_payload(&vault, &store, &book, &label)?
                .ok_or_else(|| format!("no exercise {label} in {book}"))?;
            if json {
                println!("{}", serde_json::to_string_pretty(&payload)?);
            } else {
                println!(
                    "{}",
                    payload
                        .get("exercise")
                        .and_then(|value| value.get("text"))
                        .and_then(|value| value.as_str())
                        .unwrap_or_default()
                );
            }
        }

        Command::Media {
            book,
            id,
            position,
            offset,
            limit,
            json,
        } => {
            let vault = read_vault(&cli.vault);
            let store = Store::open_read_only(vault.db_path())?;
            let book = store.find_by_slug(&book)?.ok_or("unknown material slug")?;
            let payload = match id {
                Some(id) => {
                    serde_json::to_value(lore_core::media::get_payload(&vault, &book, &id)?)?
                }
                None => lore_core::media::list_payload(&vault, &book, position, offset, limit)?,
            };
            if json {
                println!("{}", serde_json::to_string_pretty(&payload)?);
            } else if let Some(items) = payload["items"].as_array() {
                for item in items {
                    println!(
                        "{} · {} · {} {} · {}",
                        item["media_id"].as_str().unwrap_or_default(),
                        item["kind"].as_str().unwrap_or_default(),
                        item["source_location"]["kind"].as_str().unwrap_or_default(),
                        item["position"],
                        if item["available"] == true {
                            "available"
                        } else {
                            "unavailable"
                        }
                    );
                }
                if !payload["next_offset"].is_null() {
                    println!("More media: --offset {}", payload["next_offset"]);
                }
            } else {
                println!("{}", serde_json::to_string_pretty(&payload)?);
            }
        }

        Command::Topics {
            json,
            curriculum,
            node,
        } => {
            let vault = existing_vault(&cli.vault)?;
            if let Some(id) = curriculum {
                let payload = lore_core::taxonomy::topics_payload(&vault, &id, node.as_deref())?;
                if json {
                    println!("{}", serde_json::to_string_pretty(&payload)?);
                } else {
                    for topic in payload
                        .get("topics")
                        .and_then(|value| value.as_array())
                        .into_iter()
                        .flatten()
                    {
                        println!(
                            "{}{}  {}",
                            "  ".repeat(topic["depth"].as_u64().unwrap_or(0) as usize),
                            topic["id"].as_str().unwrap_or(""),
                            topic["label"].as_str().unwrap_or("")
                        );
                    }
                }
                return Ok(());
            }
            let payload =
                lore_core::topics_payload(&vault)?.ok_or("no catalog yet; run `lore catalog`")?;
            if json {
                println!("{}", serde_json::to_string_pretty(&payload)?);
            } else {
                for topic in payload
                    .get("topics")
                    .and_then(|value| value.as_array())
                    .into_iter()
                    .flatten()
                {
                    println!(
                        "{} · {} chapter(s)",
                        topic
                            .get("name")
                            .and_then(|value| value.as_str())
                            .unwrap_or_default(),
                        topic
                            .get("books")
                            .and_then(|value| value.as_u64())
                            .unwrap_or(0)
                    );
                }
            }
        }

        Command::Rechunk { slug } => {
            let vault = open_vault(&cli.vault)?;
            let store = Store::open(vault.db_path())?;
            let book = store
                .find_by_slug(&slug)?
                .ok_or_else(|| format!("no book with slug '{slug}'"))?;

            let outcome = rechunk_with_report(&vault, &store, book.id)?;
            print_correction_summary(&outcome.report, "corrections: ");
            println!("{}: {} chunks", book.title, outcome.chunks);
        }

        Command::Reindex => {
            let vault = open_vault(&cli.vault)?;
            let store = Store::open(vault.db_path())?;
            let books = store.list_books()?;

            if books.is_empty() {
                println!("No books to index.");
                return Ok(());
            }

            let mut failed = 0usize;
            for book in books {
                match rechunk_with_report(&vault, &store, book.id) {
                    Ok(outcome) => {
                        println!("{:<28} {:>5} chunks", book.slug, outcome.chunks);
                        print_correction_summary(
                            &outcome.report,
                            &format!("{:<28} corrections: ", book.slug),
                        );
                    }
                    Err(error) => {
                        failed += 1;
                        println!("{:<28} failed: {error}", book.slug);
                    }
                }
            }

            let indexed = store.rebuild_fts()?;
            println!("\nkeyword index: {indexed} chunks");
            if failed > 0 {
                return Err(format!("{failed} material(s) failed to reindex").into());
            }
        }

        Command::Rescan => {
            let vault = open_vault(&cli.vault)?;
            let store = Store::open(vault.db_path())?;
            let report = rescan(&vault, &store)?;
            println!(
                "rescan: {} book(s), {} chunk(s), {} figure(s), {} removed",
                report.books, report.chunks, report.figures, report.removed
            );
            print_correction_summary(&report.corrections, "corrections: ");
        }

        Command::Health { book, json } => {
            let vault = open_vault(&cli.vault)?;
            let store = Store::open(vault.db_path())?;
            let reports = if let Some(slug) = book {
                vec![lore_core::check_book(&vault, &store, &slug)?]
            } else {
                lore_core::check_all(&vault, &store)?
            };
            for report in &reports {
                let _ = lore_core::write_health(&vault, report);
            }
            if json {
                println!("{}", serde_json::to_string_pretty(&reports)?);
                return Ok(());
            }
            for report in &reports {
                println!(
                    "{} · {} page(s) · {} unit(s) · {} issue(s)",
                    report.title,
                    report.metrics.pages,
                    report.metrics.chunks,
                    report.issues.len()
                );
                if report.issues.is_empty() {
                    println!("  no issues");
                }
                for issue in &report.issues {
                    println!(
                        "  [{}] {} × {} · {}",
                        issue.severity, issue.code, issue.count, issue.message
                    );
                }
            }
        }

        Command::Export {
            out,
            book,
            subject,
            grade,
            exclude_ai,
            include_images,
            include_embeddings,
            include_source,
            target,
        } => {
            let vault = open_vault(&cli.vault)?;
            let store = Store::open(vault.db_path())?;
            let target =
                match target.to_ascii_lowercase().as_str() {
                    "opencode" => ExportTarget::Opencode,
                    "claude-desktop" | "claude" => ExportTarget::ClaudeDesktop,
                    "generic" => ExportTarget::Generic,
                    other => return Err(format!(
                        "unknown export target '{other}'; use generic, opencode or claude-desktop"
                    )
                    .into()),
                };
            let mut options = ExportOptions::new(&out);
            options.book = book;
            options.subject = subject;
            options.grade = grade;
            options.exclude_ai = exclude_ai;
            options.include_images = include_images;
            options.include_embeddings = include_embeddings;
            options.include_source = include_source;
            options.target = target;
            let report = lore_core::export(&vault, &store, &options)?;
            println!(
                "exported {} book(s), {} unit(s), {} figure(s), {} summary row(s)",
                report.books, report.units, report.figures, report.summaries
            );
            println!(
                "bundle  {}",
                report.manifest.parent().unwrap_or(&out).display()
            );
        }

        Command::Import { bundle, force } => {
            let vault = open_vault(&cli.vault)?;
            let store = Store::open(vault.db_path())?;
            let report = lore_core::import(&bundle, &vault, &store, force)?;
            println!(
                "imported {} book(s), {} unit(s) into {}",
                report.books,
                report.units,
                vault.root().display()
            );
        }

        Command::Backup { out, force } => {
            let vault = existing_vault(&cli.vault)?;
            let store = if vault.db_path().is_file() {
                Store::open_read_only(vault.db_path())?
            } else {
                Store::open_in_memory()?
            };
            let _guard = (!force).then(|| vault.lock_vault_operation()).transpose()?;
            if !force && store.has_running_work()? {
                return Err("a job or stage is still running; wait for it or pass --force".into());
            }
            let destination = match out {
                Some(path) => path,
                None => {
                    let parent = vault.root().join("backups");
                    std::fs::create_dir_all(&parent)?;
                    parent.join(lore_core::backup_folder_name())
                }
            };
            let report = lore_core::backup_vault(&vault, &destination)?;
            println!(
                "backup  {} file(s) · {} · {}",
                report.files,
                lore_core::models::human_bytes(report.bytes),
                report.out.display()
            );
            println!("manifest {}", report.manifest.display());
        }

        Command::ImportRecover {
            staging,
            restore,
            keep,
            json,
        } => {
            let vault = open_vault(&cli.vault)?;
            let store = Store::open(vault.db_path())?;
            let Some(staging) = staging else {
                let found = lore_core::scan_import_recovery(&vault)?;
                if json {
                    let rows: Vec<_> = found
                        .iter()
                        .map(|item| {
                            serde_json::json!({
                                "staging": item.staging,
                                "phase": item.phase,
                                "entries": item.entries,
                            })
                        })
                        .collect();
                    println!("{}", serde_json::to_string_pretty(&rows)?);
                } else if found.is_empty() {
                    println!("No interrupted imports.");
                } else {
                    for item in found {
                        println!(
                            "{}  {}  {} entr{}",
                            item.staging.display(),
                            item.phase,
                            item.entries,
                            if item.entries == 1 { "y" } else { "ies" }
                        );
                    }
                    println!("Recover with: lore import-recover <folder> --restore|--keep");
                }
                return Ok(());
            };
            if !restore && !keep {
                return Err("choose --restore or --keep".into());
            }
            let action = if restore {
                lore_core::ImportRecoveryAction::Restore
            } else {
                lore_core::ImportRecoveryAction::Keep
            };
            println!(
                "{}",
                lore_core::recover_import(&vault, &store, &staging, action)?
            );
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
            // Report from the effective loader (after low-confidence OCR
            // filtering, vision rescues and corrections), not from the raw
            // blocks: a correction can match raw text that never reaches the
            // index, or fail to match the text that does.
            let outcome =
                lore_extract::pipeline::edit_and_rechunk(&vault, &store, book.id, |dir| {
                    upsert_correction(&dir.join("corrections.jsonl"), correction)
                })?;
            println!(
                "block {block} · applied {} · conflicts {} · unknown {}",
                outcome.report.applied,
                outcome.report.conflicts.len(),
                outcome.report.unknown_blocks.len()
            );
            print_correction_details(&outcome.report);
            println!("{}: {} chunks", book.title, outcome.chunks);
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
            if !load_corrections(&path)?.iter().any(|c| c.block_id == block) {
                println!("No correction for block {block}.");
                return Ok(());
            }

            let outcome =
                lore_extract::pipeline::edit_and_rechunk(&vault, &store, book.id, |_| {
                    let mut corrections = load_corrections(&path)?;
                    corrections.retain(|c| c.block_id != block);
                    lore_core::write_corrections(&path, &corrections)
                })?;
            print_correction_summary(&outcome.report, "corrections: ");
            println!(
                "restored {block} · {}: {} chunks",
                book.title, outcome.chunks
            );
        }

        Command::Eval {
            file,
            json,
            min_recall,
            min_negative_accuracy,
            hybrid,
            no_rerank,
            dense_floor,
        } => {
            let vault = existing_vault(&cli.vault)?;
            let store = read_only_store(&vault)?;
            let path = file.unwrap_or_else(|| vault.root().join("eval").join("questions.jsonl"));

            if !path.is_file() {
                if min_recall.is_some() || min_negative_accuracy.is_some() {
                    return Err(format!(
                        "evaluation set not found at {}; cannot evaluate the requested gate",
                        path.display()
                    )
                    .into());
                }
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
            if min_negative_accuracy.is_some() && !questions.iter().any(|q| q.expect_none) {
                return Err(
                    "--min-negative-accuracy requires negative questions (expect_none)".into(),
                );
            }
            if min_recall.is_some() && questions.iter().all(|q| q.expect_none) {
                return Err("--min-recall requires positive questions".into());
            }
            if dense_floor.is_some() && !hybrid {
                return Err("--dense-floor requires --hybrid".into());
            }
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
            if let Some((server, embedding_id)) = &embedding {
                let spec = models::by_id(embedding_id);
                let mut unique: Vec<(String, Option<String>)> = Vec::new();
                for question in &questions {
                    if !unique
                        .iter()
                        .any(|(query, kind)| query == &question.query && kind == &question.kind)
                    {
                        unique.push((question.query.clone(), question.kind.clone()));
                    }
                }

                for intent in [
                    lore_core::query_fields::QueryIntent::General,
                    lore_core::query_fields::QueryIntent::Exercise,
                    lore_core::query_fields::QueryIntent::Solution,
                ] {
                    let prefix = spec
                        .map(|spec| spec.server.query_prefix_for(intent))
                        .unwrap_or("");
                    let selected: Vec<String> = unique
                        .iter()
                        .filter(|(query, kind)| {
                            lore_core::query_fields::query_intent(query, kind.as_deref()) == intent
                        })
                        .map(|(query, _)| query.clone())
                        .collect();
                    for batch in selected.chunks(8) {
                        let embeddings = server.embed_queries_with_prefix(batch, prefix)?;
                        for (query, vector) in batch.iter().zip(embeddings) {
                            vectors.insert(query.clone(), vector);
                        }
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
                        Some(model) => match dense_floor {
                            Some(floor) => store.search_hybrid_with_floor(
                                query,
                                filters,
                                candidates,
                                model,
                                vectors.get(query).map(Vec::as_slice),
                                floor,
                            )?,
                            None => store.search_hybrid(
                                query,
                                filters,
                                candidates,
                                model,
                                vectors.get(query).map(Vec::as_slice),
                            )?,
                        },
                        None => store.search(query, filters, candidates)?,
                    };

                    if !hits.is_empty()
                        && let Some(server) = &reranker
                    {
                        let documents: Vec<String> =
                            hits.iter().map(lore_core::rerank::document).collect();
                        let scores = server
                            .rerank(query, &documents)
                            .map_err(|error| lore_core::CoreError::msg(error.to_string()))?;
                        lore_core::rerank::reorder_with_query_intent(
                            query,
                            &mut hits,
                            &scores,
                            lore_core::query_fields::query_intent(query, filters.kind.as_deref()),
                        );
                        lore_core::rerank::retain_relevant(
                            &mut hits,
                            lore_core::rerank::MIN_RERANK_SCORE,
                        );
                    }
                    lore_core::rerank::diversify_by_book(&mut hits);
                    hits.truncate(limit);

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
                if let Some(accuracy) = report.negative_accuracy {
                    println!(
                        "Negatives · {}/{} returned no candidates · accuracy {:.2}",
                        report.negative_correct, report.negative_total, accuracy
                    );
                }
                println!();

                for (index, result) in report.results.iter().enumerate() {
                    let status = if result.expect_none {
                        if result.passed {
                            "NONE".to_string()
                        } else {
                            "FALSE+".to_string()
                        }
                    } else {
                        match result.rank {
                            Some(1) => "1st".to_string(),
                            Some(rank) => format!("#{rank}"),
                            None => "MISS".to_string(),
                        }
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

            let recall_failed = min_recall.is_some_and(|minimum| report.recall_at_5 < minimum);
            let negatives_failed = min_negative_accuracy.is_some_and(|minimum| {
                report
                    .negative_accuracy
                    .is_none_or(|accuracy| accuracy < minimum)
            });
            // Exit gates must not bypass cleanup of our own model processes.
            drop(reranker);
            drop(embedding);
            if recall_failed {
                eprintln!(
                    "recall@5 {:.2} is below the required {:.2}",
                    report.recall_at_5,
                    min_recall.unwrap()
                );
            }
            if negatives_failed {
                eprintln!(
                    "negative accuracy {:?} is below the required {:.2}",
                    report.negative_accuracy,
                    min_negative_accuracy.unwrap()
                );
            }
            if recall_failed || negatives_failed {
                std::process::exit(2);
            }
        }

        Command::Serve => {
            let vault = read_vault(&cli.vault);
            let config = VaultConfig::load(&vault.config_path());
            if !config.mcp_enabled {
                return Err(
                    "MCP access is disabled for this vault. Enable it in Lore under Settings → MCP (lore.toml: mcp_enabled = true)."
                        .into(),
                );
            }
            let store = Store::open_read_only(vault.db_path()).map_err(|error| {
                format!(
                    "cannot open {} read-only: {error}. Run `lore rescan` first.",
                    vault.db_path().display()
                )
            })?;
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

            let router = start_router(&vault)?;
            let embedding = lore_extract::RouterEmbedding {
                router: &router,
                spec,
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

            let started = std::time::Instant::now();
            let mut total = 0usize;

            for book in books {
                let chunks = store.chunks(book.id)?;
                if chunks.is_empty() {
                    println!("{}: no chunks", book.title);
                    continue;
                }

                let outcome = lore_extract::embed_book(
                    &embedding,
                    &store,
                    &vault,
                    &book,
                    &spec.id,
                    &mut |_, message| eprint!("\r{}: {message}", book.title),
                )?;
                eprintln!();

                println!(
                    "{}: {} vectors · {} dims",
                    book.title, outcome.chunks, outcome.dim
                );
                total += outcome.chunks;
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
            let spec = models::by_id(&config.helper_model).ok_or_else(|| {
                format!(
                    "selected helper model '{}' is not in the catalog. Run: lore models list",
                    config.helper_model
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
            if spec.mmproj_path(&models_dir).is_none() {
                return Err(format!("{} has no vision projector", spec.id).into());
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
                    work.push(book);
                }
            }

            if work.is_empty() {
                println!("Every figure already has a caption. Use --force to replace them.");
                return Ok(());
            }

            let router = start_router(&vault)?;
            let helper = lore_extract::RouterHelper {
                router: &router,
                spec,
            };

            let started = std::time::Instant::now();
            let mut total = 0usize;

            for book in work {
                let outcome = lore_extract::enrich::caption_book(
                    &helper,
                    &vault,
                    &store,
                    &book,
                    &spec.id,
                    force,
                    &mut |_, message| eprintln!("  {message}"),
                )?;
                total += outcome.written;
                println!("{}: {} caption(s)", book.title, outcome.written);
            }

            println!(
                "captioned {total} figure(s) in {:.1}s with {}",
                started.elapsed().as_secs_f32(),
                spec.label
            );
        }

        Command::MediaDescribe {
            book,
            id,
            position,
            force,
        } => {
            let vault = open_vault(&cli.vault)?;
            let store = Store::open(vault.db_path())?;
            let config = VaultConfig::load(&vault.config_path());
            let spec = models::by_id(&config.helper_model).ok_or_else(|| {
                format!(
                    "selected helper model '{}' is not in the catalog. Run: lore models list",
                    config.helper_model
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
            if spec.mmproj_path(&models_dir).is_none() {
                return Err(format!("{} has no vision projector", spec.id).into());
            }
            let book = store
                .find_by_slug(&book)?
                .ok_or_else(|| format!("no book with slug '{book}'"))?;
            let router = start_router(&vault)?;
            let helper = lore_extract::RouterHelper {
                router: &router,
                spec,
            };
            let started = std::time::Instant::now();
            let ids: Vec<String> = id.into_iter().collect();
            let outcome = lore_extract::enrich::describe_media_book(
                &helper,
                &vault,
                &store,
                &book,
                &spec.id,
                &lore_extract::enrich::MediaDescriptionRequest {
                    ids,
                    position,
                    force,
                },
                &mut |_, message| eprintln!("  {message}"),
            )?;
            println!(
                "{}: {} description(s) written, {} skipped in {:.1}s with {}",
                book.title,
                outcome.written,
                outcome.skipped,
                started.elapsed().as_secs_f32(),
                spec.label
            );
        }

        Command::Rescue {
            book,
            page,
            threshold,
            force,
            dry_run,
            formula_loss,
            no_formula_loss,
        } => {
            let include_formula_loss =
                include_formula_loss_candidates(formula_loss, no_formula_loss);
            let vault = open_vault(&cli.vault)?;
            let store = Store::open(vault.db_path())?;
            let books = if let Some(slug) = book {
                vec![
                    store
                        .find_by_slug(&slug)?
                        .ok_or_else(|| format!("no book with slug '{slug}'"))?,
                ]
            } else {
                store
                    .list_books()?
                    .into_iter()
                    .filter(|book| book.status == lore_core::BookStatus::Ready)
                    .collect()
            };
            if books.is_empty() {
                println!("No ready materials to rescue.");
                return Ok(());
            }
            if dry_run {
                for book in &books {
                    let report = lore_core::rescue_candidate_report_with_options(
                        &vault.book_dir(&book.slug),
                        threshold,
                        include_formula_loss,
                    )?;
                    let report: Vec<_> = report
                        .into_iter()
                        .filter(|candidate| page.is_none_or(|only| candidate.page == only))
                        .collect();
                    println!(
                        "{} ({}) · {} candidate page(s)",
                        book.title,
                        book.slug,
                        report.len()
                    );
                    if report.is_empty() {
                        println!("  no candidates");
                    }
                    for candidate in report {
                        println!(
                            "  page {}: {}",
                            candidate.page,
                            candidate.reasons.join(", ")
                        );
                    }
                }
                return Ok(());
            }
            let config = VaultConfig::load(&vault.config_path());
            let models_dir = models::default_models_dir();
            let spec = select_rescue_model(&config, &models_dir)
                .map_err(|message| -> Box<dyn std::error::Error> { message.into() })?;
            // Stop the warm Docling extraction daemon before loading the
            // vision rescue model so both do not stay resident together.
            lore_extract::Sidecar::discover().shutdown_docling_daemon();
            let router = start_router(&vault)?;
            let helper = lore_extract::RouterHelper {
                router: &router,
                spec,
            };
            // Fast specialist OCR can miss margin/caption blocks that the
            // helper vision model captures. Retry pages it produced nothing
            // usable for (or that the content-coverage gate rejected) with the
            // helper so a fast OCR model never leaves a flagged page unimproved.
            let fallback_spec = models::by_id(&config.helper_model).filter(|fallback| {
                fallback.id != spec.id
                    && fallback.installed(&models_dir)
                    && fallback.mmproj_path(&models_dir).is_some()
            });
            let only_page = page.map(|page| vec![page]);
            for book in books {
                let started = std::time::Instant::now();
                let mut outcome = lore_extract::rescue_book_pages_with_options(
                    &helper,
                    &vault,
                    &store,
                    &book,
                    &spec.id,
                    threshold,
                    force,
                    only_page.as_deref(),
                    include_formula_loss,
                    &mut |done, total, message| {
                        eprintln!("  {message} ({}/{total})", done + 1);
                    },
                )?;
                let mut model_label = spec.label.to_string();
                if !outcome.rejected.is_empty()
                    && let Some(fallback_spec) = fallback_spec
                {
                    let retry_pages = outcome.rejected.clone();
                    eprintln!(
                        "  retrying {} rejected page(s) with {}",
                        retry_pages.len(),
                        fallback_spec.label
                    );
                    // The router's memory budget evicts the fast OCR VLM
                    // automatically when the larger helper VLM does not fit
                    // (e.g. 8500 MB on a 16 GB Mac), while machines with more
                    // VRAM/RAM keep it warm without a forced cold reload.
                    let fallback = lore_extract::RouterHelper {
                        router: &router,
                        spec: fallback_spec,
                    };
                    let retry = lore_extract::rescue_book_pages_with_options(
                        &fallback,
                        &vault,
                        &store,
                        &book,
                        &fallback_spec.id,
                        threshold,
                        force,
                        Some(&retry_pages),
                        include_formula_loss,
                        &mut |done, total, message| {
                            eprintln!("  {message} ({}/{total})", done + 1);
                        },
                    )?;
                    outcome.written += retry.written;
                    outcome.skipped = outcome.skipped.saturating_sub(retry.written);
                    outcome.rejected = retry.rejected;
                    if retry.written > 0 {
                        model_label = format!("{} + {} fallback", spec.label, fallback_spec.label);
                    }
                }
                println!(
                    "{}: {} candidate page(s), {} rescued, {} skipped in {:.1}s with {}",
                    book.title,
                    outcome.candidates,
                    outcome.written,
                    outcome.skipped,
                    started.elapsed().as_secs_f32(),
                    model_label
                );
                if outcome.written > 0 {
                    let rebuilt = rechunk_with_report(&vault, &store, book.id)?;
                    print_correction_summary(&rebuilt.report, "corrections: ");
                    let chunks = rebuilt.chunks;
                    println!(
                        "  rechunked {chunks} units; run `lore embed --book {}` to refresh vectors",
                        book.slug
                    );
                }
            }
        }

        Command::MediaReview {
            book,
            id,
            text,
            ai,
            approve,
            reject,
            json,
        } => {
            let vault = open_vault(&cli.vault)?;
            let store = Store::open(vault.db_path())?;
            let book = store
                .find_by_slug(&book)?
                .ok_or_else(|| format!("no book with slug '{book}'"))?;
            let _guard = (text.is_some() || approve || reject)
                .then(|| vault.lock_material_write(&book.slug))
                .transpose()?;
            let path = description_path(&vault.book_dir(&book.slug));
            if let Some(text) = text {
                let id = id.ok_or("--text requires --id")?;
                let mut rows = read_media_descriptions(&path)?;
                lore_core::upsert_media_description(
                    &mut rows,
                    lore_core::MediaDescription {
                        media_id: id.clone(),
                        text,
                        ai_generated: ai,
                        reviewed: true,
                        model: ai.then(|| "external".to_string()),
                        ..Default::default()
                    },
                )?;
                lore_core::write_media_descriptions(&path, &rows)?;
                store.sync_media_fts(book.id, &rows)?;
                println!("{id} · reviewed");
                return Ok(());
            }
            if let Some(id) = id {
                if !approve && !reject {
                    return Err("choose --approve or --reject with --id".into());
                }
                if !set_media_reviewed(&path, &id, approve)? {
                    return Err(format!("no media description for {id}").into());
                }
                let rows = read_media_descriptions(&path)?;
                store.sync_media_fts(book.id, &rows)?;
                println!("{} · {}", id, if approve { "reviewed" } else { "draft" });
                return Ok(());
            }
            if approve || reject {
                return Err("--approve/--reject require --id".into());
            }
            let rows = read_media_descriptions(&path)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&rows)?);
            } else if rows.is_empty() {
                println!("No media descriptions yet.");
            } else {
                for row in rows {
                    println!(
                        "{}  {}  {}  {}",
                        row.media_id,
                        if row.reviewed { "reviewed" } else { "draft" },
                        row.model.unwrap_or_else(|| "manual".into()),
                        row.text
                            .chars()
                            .take(140)
                            .collect::<String>()
                            .replace('\n', " ")
                    );
                }
            }
        }

        Command::Summarize { book, force } => {
            let vault = open_vault(&cli.vault)?;
            let store = Store::open(vault.db_path())?;
            let config = VaultConfig::load(&vault.config_path());
            let spec = models::by_id(&config.helper_model).ok_or_else(|| {
                format!(
                    "selected helper model '{}' is not in the catalog. Run: lore models list",
                    config.helper_model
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
                work.push(book);
            }

            if work.is_empty() {
                println!("Every book already has summaries. Use --force to replace them.");
                return Ok(());
            }

            let router = start_router(&vault)?;
            let helper = lore_extract::RouterHelper {
                router: &router,
                spec,
            };

            let started = std::time::Instant::now();
            let mut total = 0usize;

            for book in work {
                let outcome = lore_extract::enrich::summarize_book(
                    &helper,
                    &vault,
                    &store,
                    &book,
                    &spec.id,
                    force,
                    &mut |_, message| eprintln!("  {message}"),
                )?;
                if outcome.skipped {
                    continue;
                }
                total += outcome.chapters + outcome.sections;
                println!(
                    "{}: {} chapter(s) · {} section(s)",
                    book.title, outcome.chapters, outcome.sections
                );
            }

            println!(
                "wrote {total} summaries in {:.1}s with {}",
                started.elapsed().as_secs_f32(),
                spec.label
            );
        }

        Command::Catalog {
            json,
            synthesize,
            force,
            merge,
            unmerge,
        } => {
            if json && (synthesize || !merge.is_empty() || !unmerge.is_empty()) {
                return Err(
                    "--json cannot be combined with --merge, --unmerge or --synthesize (they write files)"
                        .into(),
                );
            }
            let vault = open_vault(&cli.vault)?;
            let store = Store::open(vault.db_path())?;
            let books = store.list_books()?;
            let dir = vault.root().join("catalog");
            let _catalog_guard = lore_core::catalog_write_guard(&vault)?;

            let mut overrides = read_overrides(&dir)?;
            for pair in &merge {
                let (keep, other) = pair
                    .split_once('=')
                    .ok_or_else(|| format!("expected KEEP=OTHER, got '{pair}'"))?;
                overrides.add_merge(keep, other);
            }
            for name in &unmerge {
                overrides.remove_name(name);
            }
            if !merge.is_empty() || !unmerge.is_empty() {
                for group in &overrides.merges {
                    eprintln!("merge: {}", group.join(" = "));
                }
            }
            let previous = read_catalog(&dir.join("catalog.json"))?;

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

                let grades = book.effective_grades();
                catalog_books.push(CatalogBook {
                    slug: book.slug,
                    title: book.title,
                    subject: book.subject,
                    grade: book.grade,
                    grades,
                    language: book.language,
                    chapters,
                });
            }

            let mut catalog = build_catalog(catalog_books);
            apply_overrides(&mut catalog, &overrides);
            if let Some(previous) = previous {
                carry_over_synthesis(&mut catalog, &previous);
            }

            if synthesize {
                let config = VaultConfig::load(&vault.config_path());
                let spec = models::by_id(&config.helper_model).ok_or_else(|| {
                    format!(
                        "selected helper model '{}' is not in the catalog. Run: lore models list",
                        config.helper_model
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
                let router = start_router(&vault)?;
                let helper = lore_extract::RouterHelper {
                    router: &router,
                    spec,
                };
                let written = lore_extract::enrich::synthesize_topics(
                    &helper,
                    &mut catalog,
                    force,
                    &mut |_, message| eprintln!("  {message}"),
                )?;
                println!("wrote {written} topic overview(s) with {}", spec.label);
            }

            if json {
                println!("{}", serde_json::to_string_pretty(&catalog)?);
                return Ok(());
            }

            if !merge.is_empty() || !unmerge.is_empty() {
                write_overrides(&dir, &overrides)?;
            }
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

        Command::Assist { command } => {
            let vault = open_vault(&cli.vault)?;
            let store = Store::open(vault.db_path())?;
            match command {
                AssistCommand::Run {
                    task,
                    book,
                    dry_run,
                } => {
                    if task != "infer-metadata" {
                        return Err(format!("unknown assistant task '{task}'").into());
                    }
                    let book_record = store
                        .find_by_slug(&book)?
                        .ok_or_else(|| format!("no book with slug '{book}'"))?;
                    let sample = std::fs::read_to_string(vault.book_markdown(&book))
                        .unwrap_or_default()
                        .chars()
                        .take(8_000)
                        .collect::<String>();
                    let prompt = lore_core::metadata_prompt(&book_record, &sample);
                    if dry_run {
                        println!("{prompt}");
                        return Ok(());
                    }

                    let config = VaultConfig::load(&vault.config_path());
                    let spec = models::by_id(&config.helper_model).ok_or_else(|| {
                        format!(
                            "selected helper model '{}' is not in the catalog",
                            config.helper_model
                        )
                    })?;
                    if !spec.installed(&models::default_models_dir()) {
                        return Err(format!(
                            "{} is not downloaded. Run: lore models pull {}",
                            spec.id, spec.id
                        )
                        .into());
                    }
                    let router = start_router(&vault)?;
                    let reply = router
                        .chat(&spec.id, &prompt, 500, 0.0)
                        .map_err(|error| error.to_string())?;
                    let after = lore_core::parse_json_reply(&reply)?;
                    let before = serde_json::json!({
                        "title": book_record.title,
                        "subject": book_record.subject,
                        "grade": book_record.grade,
                        "grades": book_record.effective_grades(),
                        "language": book_record.language,
                        "material_type": book_record.material_type,
                        "tags": book_record.tags,
                    });
                    let proposal = lore_core::new_metadata_proposal(
                        &book,
                        Some(before),
                        after,
                        Some(spec.id.clone()),
                    );
                    let id = proposal.id.clone();
                    lore_core::append_proposal(&vault, &proposal)?;
                    println!(
                        "proposal {id} written to {}",
                        lore_core::proposals_path(&vault).display()
                    );
                    println!("review it with: lore proposals list");
                }
            }
        }

        Command::Proposals { command } => {
            let vault = open_vault(&cli.vault)?;
            let store = Store::open(vault.db_path())?;
            match command {
                ProposalsCommand::List => {
                    let proposals = lore_core::read_proposals(&vault)?;
                    if proposals.is_empty() {
                        println!("No proposals yet. Run: lore assist run --book <slug>");
                    }
                    for proposal in proposals {
                        println!(
                            "{:<8} {:<16} {:<24} {}",
                            proposal.status, proposal.task, proposal.target, proposal.id
                        );
                        if let Some(model) = proposal.model {
                            println!("         model {model}");
                        }
                        println!("         {}", proposal.after);
                    }
                }
                ProposalsCommand::Approve { id } => {
                    let proposals = lore_core::read_proposals(&vault)?;
                    let proposal = proposals
                        .iter()
                        .find(|proposal| proposal.id == id)
                        .ok_or_else(|| format!("no proposal '{id}'"))?;
                    let message = lore_core::assist::approve(&vault, &store, &proposal.id)?;
                    println!("{message}");
                }
                ProposalsCommand::Reject { id } => {
                    if lore_core::mark_proposal(&vault, &id, "rejected")? {
                        println!("rejected {id}");
                    } else {
                        return Err(format!("no proposal '{id}'").into());
                    }
                }
                ProposalsCommand::Recover { id, retry, dismiss } => {
                    if !retry && !dismiss {
                        return Err("choose --retry or --dismiss".into());
                    }
                    let action = if retry {
                        lore_core::ProposalRecovery::Retry
                    } else {
                        lore_core::ProposalRecovery::Dismiss
                    };
                    let message = lore_core::recover_proposal(&vault, &store, &id, action)?;
                    println!("{message}");
                }
            }
        }

        Command::Curriculum { command } => {
            let vault = open_vault(&cli.vault)?;
            let dir = lore_core::curriculum_dir(&vault);
            std::fs::create_dir_all(&dir)?;
            match command {
                CurriculumCommand::Import { file } => {
                    let curriculum = lore_core::load_curriculum(&file)?;
                    lore_core::taxonomy::validate(&curriculum)?;
                    let target = dir.join(format!("{}.yaml", curriculum.id.trim()));
                    lore_core::save_curriculum(&target, &curriculum)?;
                    println!("imported {}", lore_core::curriculum::summary(&curriculum));
                    println!("written  {}", target.display());
                }
                CurriculumCommand::List => {
                    let files = lore_core::list_curricula(&vault)?;
                    if files.is_empty() {
                        println!(
                            "No curricula yet. Import one with: lore curriculum import <file.yaml>"
                        );
                    }
                    for path in files {
                        match lore_core::load_curriculum(&path) {
                            Ok(curriculum) => {
                                println!("{}", lore_core::curriculum::summary(&curriculum));
                            }
                            Err(error) => println!("{}: {error}", path.display()),
                        }
                    }
                }
                CurriculumCommand::Show { id } => {
                    let files = lore_core::list_curricula(&vault)?;
                    let path = files
                        .into_iter()
                        .find(|path| {
                            path.file_stem()
                                .and_then(|stem| stem.to_str())
                                .is_some_and(|stem| stem.eq_ignore_ascii_case(&id))
                        })
                        .ok_or_else(|| format!("no curriculum with id '{id}'"))?;
                    let curriculum = lore_core::load_curriculum(&path)?;
                    println!("{}", lore_core::curriculum::summary(&curriculum));
                    for (depth, node) in lore_core::flatten_curriculum(&curriculum) {
                        println!("{}{}  {}", "  ".repeat(depth), node.id, node.label);
                    }
                }
            }
        }

        Command::Tags { command } => {
            let vault = open_vault(&cli.vault)?;
            let store = Store::open(vault.db_path())?;
            match command {
                TagsCommand::Suggest {
                    book,
                    curriculum,
                    semantic,
                    minimum_similarity,
                } => {
                    let book = store
                        .find_by_slug(&book)?
                        .ok_or_else(|| format!("no book with slug '{book}'"))?
                        .slug;
                    let files = lore_core::list_curricula(&vault)?;
                    if files.is_empty() {
                        return Err("no curriculum stored; run `lore curriculum import`".into());
                    }
                    let path = if let Some(id) = curriculum {
                        files
                            .into_iter()
                            .find(|path| {
                                path.file_stem()
                                    .and_then(|stem| stem.to_str())
                                    .is_some_and(|stem| stem.eq_ignore_ascii_case(&id))
                            })
                            .ok_or_else(|| format!("no curriculum with id '{id}'"))?
                    } else if files.len() == 1 {
                        files[0].clone()
                    } else {
                        let record = store
                            .find_by_slug(&book)?
                            .ok_or_else(|| format!("no book with slug '{book}'"))?;
                        let matches: Vec<_> = files
                            .into_iter()
                            .filter(|path| {
                                lore_core::load_curriculum(path)
                                    .map(|curriculum| {
                                        curriculum.subject.eq_ignore_ascii_case(&record.subject)
                                            && (record.effective_grades().is_empty()
                                                || record.matches_grade(curriculum.grade))
                                    })
                                    .unwrap_or(false)
                            })
                            .collect();
                        match matches.len() {
                            0 => {
                                return Err(format!(
                                    "no stored curriculum matches {} (subject/grade); pass --curriculum <id>",
                                    record.title
                                )
                                .into());
                            }
                            1 => matches.into_iter().next().expect("exactly one match"),
                            _ => {
                                return Err("several curricula match; pass --curriculum <id>"
                                    .to_string()
                                    .into());
                            }
                        }
                    };
                    let curriculum = lore_core::load_curriculum(&path)?;
                    let file = if semantic {
                        let book = store
                            .find_by_slug(&book)?
                            .ok_or_else(|| format!("No book '{book}'"))?;
                        let config = VaultConfig::load(&vault.config_path());
                        let spec = models::by_id(&config.embedding_model)
                            .filter(|spec| {
                                spec.role == models::ModelRole::Embedding
                                    && spec.installed(&models::default_models_dir())
                            })
                            .ok_or(
                                "Select/install an embedding model before requesting semantic tags",
                            )?;
                        let router = start_router(&vault)?;
                        let client = lore_extract::semantic_tags::RouterTagEmbedding {
                            router: &router,
                            spec,
                        };
                        let request = lore_extract::semantic_tags::SemanticTagRequest {
                            vault: &vault,
                            store: &store,
                            book: &book,
                            curriculum: &curriculum,
                            curriculum_path: &path,
                            model_id: &spec.id,
                            minimum_similarity: minimum_similarity.unwrap_or(0.0),
                        };
                        lore_extract::semantic_tags::suggest_semantic_tags(
                            &client,
                            &request,
                            &mut |_, message| eprint!("\r{message}"),
                        )?
                    } else {
                        lore_core::suggest_for_book(&vault, &store, &curriculum, &book)?
                    };
                    println!(
                        "{} suggestion(s) from {}",
                        file.suggestions.len(),
                        curriculum.id
                    );
                    for suggestion in file.suggestions.iter().take(40) {
                        let scope = if suggestion.book_level {
                            format!(
                                "book-wide · {} section(s) · {} unit(s)",
                                suggestion.section_count.max(1),
                                suggestion.unit_count.max(1)
                            )
                        } else {
                            format!("{} unit(s)", suggestion.unit_count.max(1))
                        };
                        println!(
                            "  {:.2}  {:<22} {:<38} {} · {}",
                            suggestion.score,
                            suggestion.node_id,
                            scope,
                            suggestion.label,
                            suggestion.section_key.replace('\u{1f}', " / ")
                        );
                    }
                }
                TagsCommand::List { book } => {
                    let book = store
                        .find_by_slug(&book)?
                        .ok_or_else(|| format!("no book with slug '{book}'"))?
                        .slug;
                    let file = lore_core::curriculum::read_tags(&vault, &book)?;
                    if file.suggestions.is_empty() {
                        println!("No suggestions yet. Run: lore tags suggest --book {book}");
                    }
                    for suggestion in file.suggestions {
                        let scope = if suggestion.book_level {
                            format!(
                                "book-wide · {} section(s) · {} unit(s)",
                                suggestion.section_count.max(1),
                                suggestion.unit_count.max(1)
                            )
                        } else {
                            format!("{} unit(s)", suggestion.unit_count.max(1))
                        };
                        println!(
                            "{:<8} {:.2}  {:<22} {:<38} {:<28} {}",
                            suggestion.status,
                            suggestion.score,
                            suggestion.node_id,
                            scope,
                            suggestion.section_key.replace('\u{1f}', " / "),
                            suggestion.label
                        );
                    }
                }
                TagsCommand::Approve { book, unit, node } => {
                    let book = store
                        .find_by_slug(&book)?
                        .ok_or_else(|| format!("no book with slug '{book}'"))?
                        .slug;
                    let found = lore_core::approve_tag(&vault, &store, &book, &unit, &node)?;
                    println!(
                        "{}",
                        if found {
                            "approved and added to book tags"
                        } else {
                            "no matching suggestion"
                        }
                    );
                }
                TagsCommand::Reject { book, unit, node } => {
                    let book = store
                        .find_by_slug(&book)?
                        .ok_or_else(|| format!("no book with slug '{book}'"))?
                        .slug;
                    let found = lore_core::decide_tag(&vault, &book, &unit, &node, "rejected")?;
                    println!(
                        "{}",
                        if found {
                            "rejected"
                        } else {
                            "no matching suggestion"
                        }
                    );
                }
            }
        }

        Command::Models { command } => {
            let vault = read_vault(&cli.vault);
            let models_dir = models::default_models_dir();
            let machine = MachineProfile::load(&machine_path(vault.root()));

            match command {
                ModelsCommand::List => {
                    let config = VaultConfig::load(&vault.config_path());
                    let recommended = models::recommended_set(machine.memory_mb());

                    println!("models       {}", models_dir.display());
                    println!(
                        "disk         {}",
                        models::human_bytes(models::directory_bytes(&models_dir))
                    );
                    println!(
                        "machine      {} · {} MiB budget · {}",
                        machine.gpu, machine.vram_budget_mb, machine.llama_cpp_build
                    );
                    println!(
                        "recommended  {}",
                        recommended
                            .iter()
                            .map(|spec| spec.id.as_str())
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
                        models::recommended_set(machine.memory_mb())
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
                            models::select(&mut config, spec.role, &spec.id);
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
                    models::select(&mut config, spec.role, &spec.id);
                    config.save(&vault.config_path())?;

                    if machine.memory_mb() > 0 && spec.min_memory_mb() > machine.memory_mb() {
                        eprintln!(
                            "warning: {} typically needs {} MiB; the machine budget is {} MiB",
                            spec.label,
                            spec.min_memory_mb(),
                            machine.memory_mb()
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

                ModelsCommand::Verify { id } => {
                    let spec =
                        models::by_id(&id).ok_or_else(|| format!("unknown model id '{id}'"))?;
                    if !spec.path(&models_dir).is_file() {
                        return Err(format!("{} is not downloaded", spec.id).into());
                    }
                    let hash = lore_core::sha256_file(&spec.path(&models_dir))?;
                    println!("{}  {}", spec.id, hash);
                    if let Some(expected) = &spec.sha256 {
                        if !hash.eq_ignore_ascii_case(expected) {
                            return Err(format!("mismatch: models.json pins {expected}").into());
                        }
                        println!("matches models.json");
                    } else {
                        println!(
                            "models.json has no pinned hash yet; paste this value into `sha256`"
                        );
                    }
                    if let Some(mmproj) = spec.mmproj_path(&models_dir) {
                        println!("{}  {}", mmproj.display(), lore_core::sha256_file(&mmproj)?);
                    }
                }

                ModelsCommand::Dir => {
                    println!("{}", models_dir.display());
                }
            }
        }

        Command::Runtime { command } => {
            let vault = read_vault(&cli.vault);
            let machine = MachineProfile::load(&machine_path(vault.root()));
            let root = lore_core::runtime::runtime_root();
            if !lore_core::runtime::supported() {
                if matches!(&command, RuntimeCommand::List) {
                    println!(
                        "llama.cpp runtimes are not available for this platform; set LORE_LLAMA_SERVER"
                    );
                    return Ok(());
                }
                return Err(
                    "llama.cpp runtime installation is not available for this platform; set LORE_LLAMA_SERVER"
                        .into(),
                );
            }

            match command {
                RuntimeCommand::List => {
                    let active = lore_core::runtime::active_id();
                    let recommended = lore_core::runtime::recommended(&machine).id.clone();
                    println!("runtimes     {}", root.display());
                    println!("machine      {} · {}", machine.gpu, machine.llama_cpp_build);
                    println!("active       {}", active.as_deref().unwrap_or("none"));
                    for spec in lore_core::runtime::catalog() {
                        let installed = lore_core::runtime::is_installed(spec);
                        let mark = if active.as_deref() == Some(spec.id.as_str()) {
                            "*"
                        } else {
                            " "
                        };
                        let note = if spec.id == recommended {
                            "recommended"
                        } else {
                            ""
                        };
                        println!(
                            "{mark} {:<22} {:<8} {:<13} {}",
                            spec.id,
                            spec.backend.label(),
                            if installed {
                                format!(
                                    "{} on disk",
                                    models::human_bytes(lore_core::runtime::disk_bytes(spec))
                                )
                            } else {
                                format!("{} to download", models::human_bytes(spec.total_bytes()))
                            },
                            note
                        );
                    }
                }

                RuntimeCommand::Install { id } => {
                    let spec = match id {
                        Some(id) => lore_core::runtime::by_id(&id).ok_or_else(|| {
                            format!("unknown runtime '{id}'; run: lore runtime list")
                        })?,
                        None => lore_core::runtime::recommended(&machine),
                    };
                    eprintln!(
                        "downloading {} · {}",
                        spec.label,
                        models::human_bytes(spec.total_bytes())
                    );
                    let mut last = 0u64;
                    let path = lore_core::runtime::install_with_cancel(
                        spec,
                        &mut |received, total| {
                            if received == total
                                || received.saturating_sub(last) >= 32 * 1024 * 1024
                            {
                                eprintln!(
                                    "  {:>5.1}%  {:.0} / {:.0} MB",
                                    received as f64 * 100.0 / total.max(1) as f64,
                                    received as f64 / 1e6,
                                    total as f64 / 1e6
                                );
                                last = received;
                            }
                        },
                        &std::sync::atomic::AtomicBool::new(false),
                    )?;
                    lore_core::runtime::activate(spec)?;
                    println!("installed    {}", path.display());
                    println!("active       {}", spec.id);
                }

                RuntimeCommand::Use { id } => {
                    let spec = lore_core::runtime::by_id(&id)
                        .ok_or_else(|| format!("unknown runtime '{id}'; run: lore runtime list"))?;
                    lore_core::runtime::activate(spec)?;
                    println!("active       {}", spec.id);
                }

                RuntimeCommand::Remove { id } => {
                    let spec = lore_core::runtime::by_id(&id)
                        .ok_or_else(|| format!("unknown runtime '{id}'; run: lore runtime list"))?;
                    lore_core::runtime::remove(spec)?;
                    println!("removed      {}", spec.id);
                }
            }
        }

        Command::Gc { dry_run } => {
            let vault = if dry_run {
                existing_vault(&cli.vault)?
            } else {
                open_vault(&cli.vault)?
            };
            let store = if dry_run {
                read_only_store(&vault)?
            } else {
                Store::open(vault.db_path())?
            };
            let models_dir = models::default_models_dir();
            let db_path = vault.db_path();
            let before = std::fs::metadata(&db_path)
                .map(|meta| meta.len())
                .unwrap_or(0);

            let orphans = store.orphan_embedding_count()?;
            let partials: Vec<_> = std::fs::read_dir(&models_dir)
                .into_iter()
                .flatten()
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("part"))
                .filter(|path| {
                    // Leave files that an active download might still be writing.
                    std::fs::metadata(path)
                        .and_then(|meta| meta.modified())
                        .ok()
                        .and_then(|modified| modified.elapsed().ok())
                        .map(|age| age.as_secs() > 60)
                        .unwrap_or(true)
                })
                .collect();
            let partial_bytes: u64 = partials
                .iter()
                .filter_map(|path| std::fs::metadata(path).ok())
                .map(|meta| meta.len())
                .sum();

            let checkpoints_dir = vault.cache_dir().join("checkpoints");
            let checkpoints: Vec<_> = std::fs::read_dir(&checkpoints_dir)
                .into_iter()
                .flatten()
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| path.is_file())
                .filter(|path| {
                    // Leave checkpoints that an active extraction might still be updating.
                    std::fs::metadata(path)
                        .and_then(|meta| meta.modified())
                        .ok()
                        .and_then(|modified| modified.elapsed().ok())
                        .map(|age| age.as_secs() > 24 * 60 * 60)
                        .unwrap_or(true)
                })
                .collect();
            let checkpoint_bytes: u64 = checkpoints
                .iter()
                .filter_map(|path| std::fs::metadata(path).ok())
                .map(|meta| meta.len())
                .sum();

            println!(
                "database     {} · {orphans} orphaned embedding(s)",
                models::human_bytes(before)
            );
            println!(
                "downloads    {} partial file(s) · {}",
                partials.len(),
                models::human_bytes(partial_bytes)
            );
            println!(
                "checkpoints  {} stale file(s) · {}",
                checkpoints.len(),
                models::human_bytes(checkpoint_bytes)
            );

            if dry_run {
                println!("dry run · nothing removed");
                return Ok(());
            }

            let removed = store.prune_embeddings()?;
            store.vacuum()?;
            let after = std::fs::metadata(&db_path)
                .map(|meta| meta.len())
                .unwrap_or(0);

            for path in &partials {
                let _ = std::fs::remove_file(path);
            }
            for path in &checkpoints {
                let _ = std::fs::remove_file(path);
            }

            println!(
                "removed      {removed} embedding(s) · {} partial file(s) · {} checkpoint(s)",
                partials.len(),
                checkpoints.len()
            );
            println!(
                "database     {} -> {}",
                models::human_bytes(before),
                models::human_bytes(after)
            );
        }

        Command::Doctor => {
            let vault = existing_vault(&cli.vault)?;
            let store = if vault.db_path().is_file() {
                Store::open_read_only(vault.db_path())?
            } else {
                Store::open_in_memory()?
            };
            let sidecar = Sidecar::discover();
            let machine = MachineProfile::load(&machine_path(vault.root()));

            println!("lore {}", env!("CARGO_PKG_VERSION"));
            println!("vault        {}", vault.root().display());
            println!("machine      {}", machine_path(vault.root()).display());
            let incomplete = lore_core::incomplete_proposals(&vault)?;
            if !incomplete.is_empty() {
                println!(
                    "recovery     {} proposal(s) left applying; run lore proposals recover <id> --retry|--dismiss",
                    incomplete.len()
                );
            }
            let imports = lore_core::scan_import_recovery(&vault)?;
            if !imports.is_empty() {
                println!(
                    "recovery     {} interrupted import(s); run lore import-recover",
                    imports.len()
                );
            }
            println!(
                "gpu          {} · {} MiB · budget {} MiB",
                machine.gpu, machine.gpu_vram_mb, machine.vram_budget_mb
            );
            println!("cpu          {} threads", machine.cpu_threads);
            println!("llama.cpp    {}", machine.llama_cpp_build);
            if let Some(binary) = lore_infer::default_llama_server() {
                println!("llama-server {}", binary.display());
                if let Ok(output) = std::process::Command::new(&binary)
                    .arg("--version")
                    .output()
                {
                    let text = String::from_utf8_lossy(&output.stdout);
                    if let Some(line) = text.lines().next() {
                        println!("             {}", line.trim());
                    }
                }
                if let Ok(output) = std::process::Command::new(&binary)
                    .arg("--list-devices")
                    .output()
                {
                    let text = String::from_utf8_lossy(&output.stdout);
                    for line in text.lines().filter(|line| !line.trim().is_empty()).take(4) {
                        println!("device       {}", line.trim());
                    }
                }
            } else {
                println!("llama-server not found (run `lore runtime install`)");
            }
            println!();
            println!("sidecar      {}", sidecar.dir().display());
            println!("python       {}", sidecar.python().display());
            println!("available    {}", sidecar.available());
            let config = VaultConfig::load(&vault.config_path());
            println!(
                "extraction   {} · OCR {} · device {}",
                config.extractor, config.docling_ocr, config.docling_device
            );
            match sidecar.probe() {
                Ok(probe) => {
                    println!("python ver   {}", probe.python);
                    println!(
                        "pymupdf      {}",
                        probe.pymupdf.unwrap_or_else(|| "missing".into())
                    );
                    println!(
                        "ocr          {}",
                        if probe.ocr {
                            "Tesseract available"
                        } else {
                            "Tesseract not installed"
                        }
                    );
                    if probe.ocr {
                        println!(
                            "ocr langs    {}",
                            if probe.ocr_languages.is_empty() {
                                "unknown".to_string()
                            } else {
                                probe.ocr_languages.join(", ")
                            }
                        );
                        if !probe.ocr_languages.iter().any(|lang| lang == "deu") {
                            println!(
                                "warning      German OCR pack missing; run scripts/fetch-tessdata.ps1"
                            );
                        }
                        if let Some(path) = &probe.ocr_tessdata {
                            println!("ocr data     {path}");
                        }
                    }
                    if probe.docling {
                        println!(
                            "docling      {} ({} default)",
                            probe.docling_version.as_deref().unwrap_or("installed"),
                            probe.extractor.as_deref().unwrap_or("auto")
                        );
                    } else {
                        println!("docling      not installed; using PyMuPDF + Tesseract");
                    }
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
                let recommendation = models::recommended(role, machine.memory_mb());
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

#[cfg(test)]
#[path = "main_tests.rs"]
mod tests;
