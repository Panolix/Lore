use std::path::PathBuf;

use lore_core::models;
use lore_core::{AppConfig, SearchHit, Store, Vault, VaultConfig, default_vault_root};
use lore_extract::{ExtractEvent, PipelineEvent};
use lore_infer::{LlamaServer, Mode, Router, ServerOptions};

/// One router for every model. The preset lists the models currently on disk;
/// `--models-max 2` enforces the two-model count plan, while the resolved
/// memory budget (env > config/Settings override > hardware auto default)
/// drives LRU eviction.
pub(crate) fn start_router(vault: &Vault) -> Result<Router, Box<dyn std::error::Error>> {
    let models_dir = models::default_models_dir();
    let preset = models::write_presets(&models_dir)?;
    let binary = lore_infer::default_llama_server()
        .ok_or("llama-server not found. Run `lore runtime install` or set LORE_LLAMA_SERVER")?;
    let config = VaultConfig::load(&vault.config_path());
    let machine = lore_core::MachineProfile::load(&lore_core::machine_path(vault.root()));
    let budget =
        lore_core::active_router_memory_budget_mb(&machine, config.router_memory_budget_mb);
    Ok(Router::start(&binary, &models_dir, &preset, 2, budget)?)
}

pub(crate) fn select_rescue_model(
    config: &VaultConfig,
    models_dir: &std::path::Path,
) -> Result<&'static lore_core::ModelSpec, String> {
    if let Some(spec) = models::by_id(&config.ocr_model)
        && spec.installed(models_dir)
        && spec.mmproj_path(models_dir).is_some()
    {
        return Ok(spec);
    }
    let helper = models::by_id(&config.helper_model).ok_or_else(|| {
        format!(
            "selected helper model '{}' is not in the catalog. Run: lore models list",
            config.helper_model
        )
    })?;
    if !helper.installed(models_dir) {
        return Err(format!(
            "neither OCR model '{}' nor helper model '{}' is downloaded. Run: lore models pull {} (OCR) or lore models pull {} (fallback)",
            config.ocr_model, helper.id, config.ocr_model, helper.id
        ));
    }
    if helper.mmproj_path(models_dir).is_none() {
        return Err(format!("{} has no vision projector", helper.id));
    }
    Ok(helper)
}

pub(crate) fn server_options(
    spec: &lore_core::ModelSpec,
    mode: Mode,
    models_dir: &std::path::Path,
) -> ServerOptions {
    let mut options = ServerOptions::new(mode);
    options.ngl = spec.server.ngl;
    options.ctx = spec.server.ctx;
    options.kv = spec.server.kv.clone();
    options.batch = spec.server.batch;
    options.ubatch = spec.server.ubatch;
    options.cache_ram = spec.server.cache_ram;
    options.pooling = spec.server.pooling.clone();
    options.parallel = spec.server.parallel;
    options.jinja = spec.server.jinja || mode == Mode::Chat;
    options.spec_type = spec.server.spec_type.clone();
    options.spec_draft_n_max = spec.server.spec_draft_n_max;
    options.reasoning = spec.server.reasoning.clone();
    options.flash_attn = spec.server.flash_attn.clone();
    options.image_min_tokens = spec.server.image_min_tokens;
    options.image_max_tokens = spec.server.image_max_tokens;
    options.mmproj = spec.mmproj_path(models_dir);
    options
}

pub(crate) fn probability(value: &str) -> Result<f32, String> {
    let number = value.parse::<f32>().map_err(|error| error.to_string())?;
    if number.is_finite() && (0.0..=1.0).contains(&number) {
        Ok(number)
    } else {
        Err("must be a finite number between 0 and 1".into())
    }
}

pub(crate) fn read_vault(explicit: &Option<PathBuf>) -> Vault {
    Vault::location(
        explicit
            .clone()
            .or_else(|| AppConfig::load().vault)
            .unwrap_or_else(default_vault_root),
    )
}

pub(crate) fn existing_vault(
    explicit: &Option<PathBuf>,
) -> Result<Vault, Box<dyn std::error::Error>> {
    let vault = read_vault(explicit);
    if !vault.root().is_dir()
        || (!vault.root().join("vault.json").is_file() && !vault.books_dir().is_dir())
    {
        return Err(format!(
            "vault not found: {} (run `lore init` or pass --vault)",
            vault.root().display()
        )
        .into());
    }
    Ok(vault)
}

pub(crate) fn read_only_store(vault: &Vault) -> Result<Store, Box<dyn std::error::Error>> {
    if !vault.db_path().is_file() {
        return Err(format!(
            "vault cache not found at {}; run `lore rescan` first",
            vault.db_path().display()
        )
        .into());
    }
    Ok(Store::open_read_only(vault.db_path())?)
}

pub(crate) fn open_vault(explicit: &Option<PathBuf>) -> Result<Vault, Box<dyn std::error::Error>> {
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

pub(crate) fn ellipsis(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_string()
    } else {
        let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

/// Start the selected embedding model, or explain why it cannot start.
pub(crate) fn start_embedding(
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
        .ok_or("llama-server not found. Run `lore runtime install` or set LORE_LLAMA_SERVER")?;
    let options = server_options(spec, Mode::Embedding, &models_dir);
    let server = LlamaServer::start_with_options(&server_bin, &spec.path(&models_dir), &options)?;
    Ok((server, spec.id.clone()))
}

/// Start the selected reranker when it is installed. A missing reranker is not
/// an error: search still returns the fused order.
pub(crate) fn start_reranker(config: &VaultConfig) -> Option<LlamaServer> {
    let spec = models::by_id(&config.reranker_model)?;
    let models_dir = models::default_models_dir();
    if !spec.installed(&models_dir) {
        return None;
    }

    let server_bin = lore_infer::default_llama_server()?;
    let options = server_options(spec, Mode::Rerank, &models_dir);
    match LlamaServer::start_with_options(&server_bin, &spec.path(&models_dir), &options) {
        Ok(server) => Some(server),
        Err(error) => {
            eprintln!("reranker unavailable, keeping fused order: {error}");
            None
        }
    }
}

/// Score the candidates, reorder them in place and cut to `limit`.
pub(crate) fn apply_rerank(
    server: &LlamaServer,
    query: &str,
    intent: lore_core::query_fields::QueryIntent,
    hits: &mut Vec<SearchHit>,
    limit: usize,
) -> Result<(), Box<dyn std::error::Error>> {
    let documents: Vec<String> = hits.iter().map(lore_core::rerank::document).collect();
    let scores = server.rerank(query, &documents)?;
    lore_core::rerank::reorder_with_query_intent(query, hits, &scores, intent);
    lore_core::rerank::retain_relevant(hits, lore_core::rerank::MIN_RERANK_SCORE);
    lore_core::rerank::diversify_by_book(hits);
    hits.truncate(limit);
    Ok(())
}

pub(crate) fn mode_label(hybrid: bool, reranked: bool) -> &'static str {
    match (hybrid, reranked) {
        (true, true) => "hybrid + rerank",
        (true, false) => "hybrid",
        (false, true) => "keyword + rerank",
        (false, false) => "keyword",
    }
}

pub(crate) fn report(event: PipelineEvent) {
    match event {
        PipelineEvent::StageStarted { stage, .. } => {
            eprintln!("→ {}", stage.label().to_lowercase())
        }
        PipelineEvent::StageFinished { message, .. } => eprintln!("  {message}"),
        PipelineEvent::Extract { event, .. } => match event {
            ExtractEvent::Start { pages, tool, .. } => {
                eprintln!("  {pages} source positions · {}", tool.unwrap_or_default())
            }
            ExtractEvent::Progress { page, total } => {
                if page % 25 == 0 || page == total {
                    eprint!("\r  {page}/{total} source positions");
                }
            }
            ExtractEvent::Warn { page, message, .. } => {
                let prefix = page
                    .map(|page| format!("page {page}: "))
                    .unwrap_or_default();
                eprintln!("\n  ! {prefix}{message}");
            }
            ExtractEvent::Heartbeat => {}
            ExtractEvent::Done { .. } => eprintln!(),
            ExtractEvent::Error { message } => eprintln!("\n  error: {message}"),
        },
        PipelineEvent::Finished { .. } => {}
        PipelineEvent::AlreadyPresent { title, .. } => {
            eprintln!("  already in vault: {title} (no re-extraction)")
        }
        PipelineEvent::Failed { message, .. } => eprintln!("  failed: {message}"),
    }
}
