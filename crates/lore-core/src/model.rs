use std::fmt;
use std::str::FromStr;

/// RFC 3339 timestamp, second precision, UTC.
pub fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

/// A pipeline stage. Order matters: this is the execution order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Extract,
    Figures,
    Caption,
    Chunk,
    Summarize,
    Embed,
}

impl Stage {
    pub const ALL: [Stage; 6] = [
        Stage::Extract,
        Stage::Figures,
        Stage::Caption,
        Stage::Chunk,
        Stage::Summarize,
        Stage::Embed,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Stage::Extract => "extract",
            Stage::Figures => "figures",
            Stage::Caption => "caption",
            Stage::Chunk => "chunk",
            Stage::Summarize => "summarize",
            Stage::Embed => "embed",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Stage::Extract => "Text",
            Stage::Figures => "Figures",
            Stage::Caption => "Captions",
            Stage::Chunk => "Passages",
            Stage::Summarize => "Summaries",
            Stage::Embed => "Search index",
        }
    }
}

impl fmt::Display for Stage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Stage {
    type Err = String;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s {
            "extract" => Ok(Stage::Extract),
            "figures" => Ok(Stage::Figures),
            "caption" => Ok(Stage::Caption),
            "chunk" => Ok(Stage::Chunk),
            "summarize" => Ok(Stage::Summarize),
            "embed" => Ok(Stage::Embed),
            other => Err(format!("unknown stage: {other}")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StageStatus {
    #[default]
    Pending,
    Running,
    Done,
    Failed,
    Skipped,
}

impl StageStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            StageStatus::Pending => "pending",
            StageStatus::Running => "running",
            StageStatus::Done => "done",
            StageStatus::Failed => "failed",
            StageStatus::Skipped => "skipped",
        }
    }
}

impl fmt::Display for StageStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for StageStatus {
    type Err = String;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s {
            "pending" => Ok(StageStatus::Pending),
            "running" => Ok(StageStatus::Running),
            "done" => Ok(StageStatus::Done),
            "failed" => Ok(StageStatus::Failed),
            "skipped" => Ok(StageStatus::Skipped),
            other => Err(format!("unknown stage status: {other}")),
        }
    }
}

/// Coarse status of a book, derived from the stages but stored for cheap listing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BookStatus {
    /// Added, nothing done yet.
    #[default]
    Pending,
    /// A stage is currently running.
    Working,
    /// Text extracted, not yet indexed.
    Extracted,
    /// Fully processed and retrievable.
    Ready,
    /// Last stage failed.
    Failed,
}

impl BookStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            BookStatus::Pending => "pending",
            BookStatus::Working => "working",
            BookStatus::Extracted => "extracted",
            BookStatus::Ready => "ready",
            BookStatus::Failed => "failed",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            BookStatus::Pending => "Queued",
            BookStatus::Working => "Working",
            BookStatus::Extracted => "Extracted",
            BookStatus::Ready => "Ready",
            BookStatus::Failed => "Failed",
        }
    }
}

impl fmt::Display for BookStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for BookStatus {
    type Err = String;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s {
            "pending" => Ok(BookStatus::Pending),
            "working" => Ok(BookStatus::Working),
            "extracted" => Ok(BookStatus::Extracted),
            "ready" => Ok(BookStatus::Ready),
            "failed" => Ok(BookStatus::Failed),
            other => Err(format!("unknown book status: {other}")),
        }
    }
}

/// Suggested material types for upload forms and filters. The stored value is
/// deliberately a free-form string, so a vault can add "poster" or "atlas"
/// without a migration.
pub const MATERIAL_TYPE_SUGGESTIONS: &[&str] = &[
    "book",
    "textbook",
    "workbook",
    "worksheet",
    "handout",
    "exam",
    "lesson plan",
    "curriculum",
    "guide",
    "administration",
    "map",
    "atlas",
    "presentation",
    "poster",
    "other",
];

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Book {
    pub id: i64,
    pub slug: String,
    pub title: String,
    pub author: Option<String>,
    pub subject: String,
    pub grade: Option<u8>,
    pub language: String,
    #[serde(default)]
    pub material_type: String,
    #[serde(default)]
    pub tags: Vec<String>,
    /// Saved per-book override; absent means use the vault's extractor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extractor: Option<crate::config::Extractor>,
    pub source_sha256: String,
    #[serde(default = "default_source_file")]
    pub source_file: String,
    pub page_count: u32,
    pub char_count: u64,
    pub status: BookStatus,
    pub added_at: String,
    pub updated_at: String,
    /// Derived counts, filled by list/get queries (not stored on `books`).
    pub chunk_count: usize,
    pub figure_count: usize,
}

impl Book {
    /// A not-yet-persisted book. `Store::upsert_book` assigns the id.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        slug: impl Into<String>,
        title: impl Into<String>,
        author: Option<String>,
        subject: impl Into<String>,
        grade: Option<u8>,
        language: impl Into<String>,
        source_sha256: impl Into<String>,
    ) -> Self {
        let stamp = now();
        Self {
            id: 0,
            slug: slug.into(),
            title: title.into(),
            author,
            subject: subject.into(),
            grade,
            language: language.into(),
            material_type: "book".to_string(),
            tags: Vec::new(),
            extractor: None,
            source_sha256: source_sha256.into(),
            source_file: default_source_file(),
            page_count: 0,
            char_count: 0,
            status: BookStatus::Pending,
            added_at: stamp.clone(),
            updated_at: stamp,
            chunk_count: 0,
            figure_count: 0,
        }
    }

    /// Set the material type at ingest time.
    pub fn with_material_type(mut self, material_type: impl Into<String>) -> Self {
        self.material_type = material_type.into();
        self
    }

    /// Set auto-generated tags at ingest time.
    pub fn with_tags(mut self, tags: Vec<String>) -> Self {
        self.tags = tags;
        self
    }

    /// "Mathematics · Grade 6 · 312 pages", skipping empty fields.
    pub fn meta_line(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        if !self.material_type.trim().is_empty() && self.material_type != "book" {
            parts.push(self.material_type.clone());
        }
        if !self.subject.is_empty() {
            parts.push(self.subject.clone());
        }
        if let Some(grade) = self.grade {
            parts.push(format!("Grade {grade}"));
        }
        if self.page_count > 0 {
            let format = crate::SourceFormat::from_path(std::path::Path::new(&self.source_file))
                .unwrap_or_default();
            parts.push(format!(
                "{} {}",
                self.page_count,
                if self.page_count == 1 {
                    format.position_name()
                } else {
                    format.position_plural()
                }
            ));
        }
        if parts.is_empty() {
            self.language.to_uppercase()
        } else {
            parts.join("  ·  ")
        }
    }
}

fn default_source_file() -> String {
    "source.pdf".into()
}
