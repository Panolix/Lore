//! Read-only MCP server over stdio.
//!
//! Tools return JSON strings so any MCP client can consume them. Nothing writes
//! to stdout except the protocol transport.

use std::sync::{Arc, Mutex};

use lore_core::{SearchFilters, Store, Vault};
use rmcp::{
    ErrorData, ServerHandler, ServiceExt, handler::server::wrapper::Parameters, schemars, tool,
    tool_handler, tool_router,
};
use serde::Deserialize;
use serde_json::json;

#[derive(Clone)]
pub struct LoreServer {
    vault: Vault,
    store: Arc<Mutex<Store>>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct SearchArgs {
    /// Words or a phrase to find. German compounds and umlauts work.
    pub query: String,
    /// Optional book slug (see `list_books`) to restrict the search.
    pub book: Option<String>,
    /// Optional content type: explanation, exercise, solution, summary, vocabulary, assessment, table.
    pub kind: Option<String>,
    /// Maximum number of passages, 1-50. Defaults to 8.
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ChunkArgs {
    /// Chunk id returned by `search` or `get_related`.
    pub chunk_id: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct FigureArgs {
    /// Figure id, for example `p0004-f01`.
    pub figure_id: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct SummariesArgs {
    /// Book slug from `list_books`.
    pub book: String,
}

fn store_error(error: impl std::fmt::Display) -> ErrorData {
    ErrorData::internal_error(error.to_string(), None)
}

fn not_found(message: impl Into<String>) -> String {
    json!({ "error": message.into() }).to_string()
}

#[tool_router]
impl LoreServer {
    #[tool(
        description = "List the books in the vault with subject, grade, pages, chunk and figure counts."
    )]
    fn list_books(&self) -> Result<String, ErrorData> {
        let store = self
            .store
            .lock()
            .map_err(|_| store_error("store lock poisoned"))?;
        let books = store.list_books().map_err(store_error)?;

        let payload = json!({
            "vault": self.vault.root().display().to_string(),
            "count": books.len(),
            "books": books.iter().map(|book| json!({
                "slug": book.slug,
                "title": book.title,
                "subject": book.subject,
                "grade": book.grade,
                "language": book.language,
                "material_type": book.material_type,
                "tags": book.tags,
                "pages": book.page_count,
                "chunks": book.chunk_count,
                "figures": book.figure_count,
                "status": book.status.as_str(),
            })).collect::<Vec<_>>()
        });

        Ok(serde_json::to_string_pretty(&payload).unwrap_or_else(|_| payload.to_string()))
    }

    #[tool(
        description = "Search the teaching-material vault. Returns ranked passages with book, section, pages, type and chunk_id. Follow up with get_chunk for the full text."
    )]
    fn search(&self, Parameters(args): Parameters<SearchArgs>) -> Result<String, ErrorData> {
        if args.query.trim().is_empty() {
            return Err(ErrorData::invalid_params("query must not be empty", None));
        }

        let store = self
            .store
            .lock()
            .map_err(|_| store_error("store lock poisoned"))?;

        let book_id = match args.book.as_deref() {
            Some(slug) => {
                let book = store
                    .find_by_slug(slug)
                    .map_err(store_error)?
                    .ok_or_else(|| ErrorData::invalid_params("unknown book slug", None))?;
                Some(book.id)
            }
            None => None,
        };

        let limit = args.limit.unwrap_or(8).clamp(1, 50);
        let hits = store
            .search(
                &args.query,
                &SearchFilters {
                    book_id,
                    kind: args.kind.clone(),
                },
                limit,
            )
            .map_err(store_error)?;

        let payload = json!({
            "query": args.query,
            "count": hits.len(),
            "results": hits.iter().map(|hit| json!({
                "chunk_id": hit.chunk_id,
                "book": hit.book_title,
                "book_slug": hit.book_slug,
                "chapter": hit.chapter,
                "section": hit.section,
                "pages": hit.pages,
                "kind": hit.kind,
                "score": hit.score,
                "snippet": hit.snippet,
            })).collect::<Vec<_>>(),
            "citation_rule": "Quote exercises verbatim and cite book, section and page."
        });

        Ok(serde_json::to_string_pretty(&payload).unwrap_or_else(|_| payload.to_string()))
    }

    #[tool(description = "Return the full text and citation of one chunk.")]
    fn get_chunk(&self, Parameters(args): Parameters<ChunkArgs>) -> Result<String, ErrorData> {
        let store = self
            .store
            .lock()
            .map_err(|_| store_error("store lock poisoned"))?;

        let Some(chunk) = store.chunk(&args.chunk_id).map_err(store_error)? else {
            return Ok(not_found(format!("no chunk {}", args.chunk_id)));
        };

        let payload = json!({
            "chunk_id": chunk.chunk_id,
            "chapter": chunk.chapter,
            "section": chunk.section,
            "pages": chunk.pages,
            "kind": chunk.kind,
            "tokens": chunk.tokens,
            "text": chunk.text,
            "verbatim": true,
            "citation": {
                "pages": chunk.pages,
                "chunk_id": chunk.chunk_id,
            }
        });

        Ok(serde_json::to_string_pretty(&payload).unwrap_or_else(|_| payload.to_string()))
    }

    #[tool(
        description = "Return the neighbouring chunks of a passage (previous and next in reading order), useful for expanding context."
    )]
    fn get_related(&self, Parameters(args): Parameters<ChunkArgs>) -> Result<String, ErrorData> {
        let store = self
            .store
            .lock()
            .map_err(|_| store_error("store lock poisoned"))?;

        let Some(book_id) = store.chunk_book_id(&args.chunk_id).map_err(store_error)? else {
            return Ok(not_found(format!("no chunk {}", args.chunk_id)));
        };

        let chunks = store.chunks(book_id).map_err(store_error)?;
        let Some(index) = chunks
            .iter()
            .position(|chunk| chunk.chunk_id == args.chunk_id)
        else {
            return Ok(not_found(format!("no chunk {}", args.chunk_id)));
        };

        let start = index.saturating_sub(2);
        let end = (index + 3).min(chunks.len());

        let payload = json!({
            "chunk_id": args.chunk_id,
            "related": chunks[start..end].iter().filter(|chunk| chunk.chunk_id != args.chunk_id).map(|chunk| json!({
                "chunk_id": chunk.chunk_id,
                "section": chunk.section,
                "pages": chunk.pages,
                "kind": chunk.kind,
                "text": chunk.text,
            })).collect::<Vec<_>>()
        });

        Ok(serde_json::to_string_pretty(&payload).unwrap_or_else(|_| payload.to_string()))
    }

    #[tool(
        description = "Return the file path, page and description of a figure crop. When ai_generated is true the text was written by the local vision model; verify it against the image."
    )]
    fn get_figure(&self, Parameters(args): Parameters<FigureArgs>) -> Result<String, ErrorData> {
        let store = self
            .store
            .lock()
            .map_err(|_| store_error("store lock poisoned"))?;

        let Some((figure, slug)) = store.find_figure(&args.figure_id).map_err(store_error)? else {
            return Ok(not_found(format!("no figure {}", args.figure_id)));
        };

        let path = self.vault.book_dir(&slug).join(&figure.path);
        let exists = path.is_file();
        let path = path
            .display()
            .to_string()
            .replace('/', std::path::MAIN_SEPARATOR_STR);

        let note = if figure.ai_generated {
            "AI-generated description from the local vision model. Verify it against the image before quoting."
        } else if figure.caption.is_some() {
            "Caption from the source PDF."
        } else {
            "No description yet. Run `lore caption` or read the image from disk."
        };

        let payload = json!({
            "figure_id": figure.figure_id,
            "book_slug": slug,
            "page": figure.page,
            "width": figure.width,
            "height": figure.height,
            "caption": figure.caption,
            "ai_generated": figure.ai_generated,
            "reviewed": figure.reviewed,
            "path": path,
            "exists": exists,
            "note": note
        });

        Ok(serde_json::to_string_pretty(&payload).unwrap_or_else(|_| payload.to_string()))
    }

    #[tool(
        description = "Return the chapter and section summaries for one book. AI-generated summaries carry ai_generated=true; verify them before quoting."
    )]
    fn get_summaries(
        &self,
        Parameters(args): Parameters<SummariesArgs>,
    ) -> Result<String, ErrorData> {
        let store = self
            .store
            .lock()
            .map_err(|_| store_error("store lock poisoned"))?;

        let Some(book) = store.find_by_slug(&args.book).map_err(store_error)? else {
            return Ok(not_found(format!("no book with slug {}", args.book)));
        };

        let summaries =
            lore_core::read_summaries(&self.vault.book_dir(&book.slug).join("summaries.json"))
                .map_err(store_error)?;

        let payload = json!({
            "book_slug": book.slug,
            "title": book.title,
            "count": summaries.len(),
            "summaries": summaries,
            "note": if summaries.is_empty() {
                "No summaries yet. Run `lore summarize`."
            } else {
                "AI-generated summaries; verify before quoting."
            }
        });

        Ok(serde_json::to_string_pretty(&payload).unwrap_or_else(|_| payload.to_string()))
    }

    #[tool(
        description = "Return the cross-book catalog: books, their chapters and the topic index. Run `lore catalog` first."
    )]
    fn get_catalog(&self) -> Result<String, ErrorData> {
        let path = self.vault.root().join("catalog").join("catalog.json");
        match lore_core::read_catalog(&path).map_err(store_error)? {
            Some(catalog) => {
                Ok(serde_json::to_string_pretty(&catalog).unwrap_or_else(|_| "{}".to_string()))
            }
            None => Ok(not_found(
                "no catalog yet; run `lore catalog` or build it in the app",
            )),
        }
    }
}

#[tool_handler(
    name = "lore",
    version = "0.1.0",
    instructions = "Read-only knowledge base of teaching books. Search the vault, read the full passage, and cite book, section and page. Quote exercises verbatim."
)]
impl ServerHandler for LoreServer {}

pub async fn serve(vault: Vault, store: Store) -> Result<(), Box<dyn std::error::Error>> {
    let server = LoreServer {
        vault,
        store: Arc::new(Mutex::new(store)),
    };

    let service = server.serve(rmcp::transport::stdio()).await?;
    service.waiting().await?;
    Ok(())
}
