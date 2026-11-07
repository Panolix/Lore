use std::path::PathBuf;

use clap::{Parser, Subcommand};
use lore_core::{
    AppConfig, Hardware, SearchFilters, Store, Vault, VaultConfig, default_vault_root,
};
use lore_extract::{ExtractEvent, IngestRequest, PipelineEvent, Sidecar, ingest, rechunk};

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

    /// Keyword search across chunks.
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
    },

    /// Rebuild chunks and figures for one book from its extraction output.
    Rechunk { slug: String },

    /// Rebuild chunks and the keyword index for every book.
    Reindex,

    /// Serve the vault to MCP clients over stdio (read-only).
    Serve,

    /// Show environment, sidecar and vault diagnostics.
    Doctor,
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
            VaultConfig::default().save(&vault.config_path())?;

            let mut config = AppConfig::load();
            config.remember_vault(vault.root());
            config.save()?;

            println!("vault created: {}", vault.root().display());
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
                "{:<28} {:>6} {:>7} {:>7}  {:<10} {}",
                "SLUG", "PAGES", "CHUNKS", "FIGURES", "STATUS", "TITLE"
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
            let hits = store.search(&query, &filters, limit)?;

            if hits.is_empty() {
                println!("No matches for '{query}'.");
                return Ok(());
            }

            println!("{} hit(s) for '{}'\n", hits.len(), query);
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

        Command::Serve => {
            let vault = open_vault(&cli.vault)?;
            let store = Store::open(vault.db_path())?;
            eprintln!(
                "lore mcp: serving {} over stdio (read-only)",
                vault.root().display()
            );
            mcp::serve(vault, store).await?;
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
                hardware.suggest_caption_model()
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
            println!();
            println!(
                "books        {} total · {} ready · {} working · {} failed",
                stats.total, stats.ready, stats.working, stats.failed
            );
            println!("chunks       {}", stats.chunks);
            println!("figures      {}", stats.figures);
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
    if let Some(path) = config.vault {
        if path.exists() {
            return Ok(Vault::open(path)?);
        }
    }
    Ok(Vault::open(default_vault_root())?)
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
