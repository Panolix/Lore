use std::path::PathBuf;

use clap::{Parser, Subcommand};
use folio_core::{AppConfig, Hardware, Store, Vault, VaultConfig, default_vault_root};
use folio_extract::{ExtractEvent, IngestRequest, PipelineEvent, Sidecar, ingest};

type CliResult = Result<(), Box<dyn std::error::Error>>;

#[derive(Parser)]
#[command(
    name = "folio",
    version,
    about = "Folio — a local knowledge base for teaching materials"
)]
struct Cli {
    /// Vault folder. Defaults to the last opened vault, then ~/Documents/Folio.
    #[arg(long, global = true)]
    vault: Option<PathBuf>,

    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Create a vault and remember it.
    Init { path: Option<PathBuf> },

    /// Add a PDF to the vault and extract it.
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

    /// Show environment, sidecar and vault diagnostics.
    Doctor,
}

fn main() -> CliResult {
    let cli = Cli::parse();

    match cli.command {
        Command::Init { path } => {
            let root = path.unwrap_or_else(default_vault_root);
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
                    "warning: no working Python interpreter found. Set FOLIO_PYTHON or create sidecar/.venv"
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

            println!();
            println!("{}", book.title);
            println!("  slug    {}", book.slug);
            println!("  status  {}", book.status);
            println!("  pages   {}", book.page_count);
            println!("  chars   {}", book.char_count);
            println!("  folder  {}", vault.book_dir(&book.slug).display());
        }

        Command::List => {
            let vault = open_vault(&cli.vault)?;
            let store = Store::open(vault.db_path())?;
            let books = store.list_books()?;

            if books.is_empty() {
                println!("No books yet. Try: folio add <file.pdf>");
                return Ok(());
            }

            println!(
                "{:<28} {:>6} {:>10}  {:<10} {}",
                "SLUG", "PAGES", "CHARS", "STATUS", "TITLE"
            );
            for book in books {
                let slug: String = book.slug.chars().take(28).collect();
                println!(
                    "{:<28} {:>6} {:>10}  {:<10} {}",
                    slug,
                    book.page_count,
                    book.char_count,
                    book.status.as_str(),
                    book.title
                );
            }
        }

        Command::Doctor => {
            let vault = open_vault(&cli.vault)?;
            let store = Store::open(vault.db_path())?;
            let sidecar = Sidecar::discover();
            let hardware = Hardware::detect();

            println!("folio {}", env!("CARGO_PKG_VERSION"));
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
        return Ok(Vault::open(path)?);
    }
    Ok(Vault::open(default_vault_root())?)
}

fn report(event: PipelineEvent) {
    match event {
        PipelineEvent::StageStarted { .. } => eprintln!("→ extracting"),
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
            ExtractEvent::Done {
                pages,
                chars,
                needs_ocr,
                ..
            } => {
                eprintln!("\n  done: {pages} pages, {chars} chars, {needs_ocr} need OCR");
            }
            ExtractEvent::Error { message } => eprintln!("\n  error: {message}"),
        },
        PipelineEvent::Finished { .. } => {}
        PipelineEvent::Failed { message, .. } => eprintln!("  failed: {message}"),
    }
}
