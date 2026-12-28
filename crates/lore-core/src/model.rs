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
    "answer-key",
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
    /// Primary/first grade, kept for older readers and API payloads.
    pub grade: Option<u8>,
    /// Every grade the material covers, for example `[9, 10]` for `9/10`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub grades: Vec<u8>,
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
            grades: Vec::new(),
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

    /// Set every grade at ingest time; the first becomes the primary grade.
    pub fn with_grades(mut self, grades: Vec<u8>) -> Self {
        self.grades = normalize_grades(&grades);
        if let Some(first) = self.grades.first() {
            self.grade = Some(*first);
        }
        self
    }

    /// All grades this material covers, falling back to the legacy `grade`.
    pub fn effective_grades(&self) -> Vec<u8> {
        if self.grades.is_empty() {
            self.grade.into_iter().collect()
        } else {
            normalize_grades(&self.grades)
        }
    }

    /// True when the material belongs to `grade`, including multi-grade books.
    pub fn matches_grade(&self, grade: u8) -> bool {
        self.grade == Some(grade) || self.grades.contains(&grade)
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
        let grades = self.effective_grades();
        if !grades.is_empty() {
            parts.push(format_grades_label(&grades));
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

/// Normalize a human language entry to a short code. Empty/auto means detect
/// from the extracted text; German and English spellings are accepted.
pub fn normalize_language(value: &str) -> String {
    let text = value.trim().to_lowercase();
    match text.as_str() {
        "" | "auto" | "automatic" | "detect" | "unknown" => String::new(),
        "de" | "deu" | "ger" | "german" | "deutsch" => "de".to_string(),
        "en" | "eng" | "english" | "englisch" => "en".to_string(),
        _ => value.trim().to_string(),
    }
}

/// Normalize one auto tag and reject OCR noise. Tags are lower-cased, spaces
/// collapse, underscores become spaces, and one-letter soup or quote fragments
/// are dropped instead of being shown as if they were topics.
pub fn sanitize_tag(tag: &str) -> Option<String> {
    let tag = tag
        .replace('_', " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let words: Vec<&str> = tag.split_whitespace().collect();
    let letters = tag.chars().filter(|ch| ch.is_alphabetic()).count();
    if tag.len() < 2
        || tag.len() > 48
        || words.len() > 8
        || letters < 2
        || tag
            .chars()
            .any(|ch| matches!(ch, '\'' | '"' | '`' | '´' | '’' | '‘'))
        || words
            .iter()
            .filter(|word| word.chars().filter(|ch| ch.is_alphabetic()).count() <= 1)
            .count()
            > 1
        || words.iter().any(|word| {
            word.chars().filter(|ch| ch.is_alphabetic()).count() >= 3
                && !word.chars().any(|ch| {
                    matches!(
                        ch.to_lowercase().next().unwrap_or(ch),
                        'a' | 'e' | 'i' | 'o' | 'u' | 'ä' | 'ö' | 'ü' | 'y'
                    )
                })
        })
    {
        None
    } else {
        Some(tag)
    }
}

/// Clean a stored tag list, removing noise and duplicates while preserving order.
pub fn sanitize_tags(tags: &[String]) -> Vec<String> {
    let mut clean: Vec<String> = Vec::new();
    for tag in tags {
        let Some(tag) = sanitize_tag(tag) else {
            continue;
        };
        if !clean
            .iter()
            .any(|existing| existing.eq_ignore_ascii_case(&tag))
        {
            clean.push(tag);
        }
    }
    clean
}

/// Like [`infer_grades_from_title`], but also accepts a category-style
/// `Subject 9` folder name. Volume/edition/year words are refused so
/// `Mathematik Band 2` does not become grade 2.
pub fn infer_grades_from_category(text: &str) -> Vec<u8> {
    let explicit = infer_grades_from_title(text);
    if !explicit.is_empty() {
        return explicit;
    }
    let lower = text.to_lowercase().replace(['–', '—', '−'], "-");
    let tokens: Vec<&str> = lower.split_whitespace().collect();
    if tokens.len() < 2 || tokens.len() > 5 {
        return Vec::new();
    }
    if tokens.iter().any(|token| {
        matches!(
            *token,
            "band" | "volume" | "auflage" | "edition" | "jahr" | "year" | "seite" | "page"
        )
    }) {
        return Vec::new();
    }
    let Some(last) = tokens.last() else {
        return Vec::new();
    };
    let Ok(grade) = last
        .trim_matches(|ch: char| !ch.is_ascii_digit())
        .parse::<u8>()
    else {
        return Vec::new();
    };
    if !(1..=13).contains(&grade) {
        return Vec::new();
    }
    let prefix = tokens[..tokens.len() - 1].join(" ");
    if infer_subject(&prefix).is_some() {
        vec![grade]
    } else {
        Vec::new()
    }
}

/// Guess a material type from a file name or title. Returns a value from
/// `MATERIAL_TYPE_SUGGESTIONS`; unknown titles fall back to `book` at ingest.
pub fn infer_material_type(text: &str) -> Option<String> {
    let lower = text.to_lowercase().replace(['_', '-'], " ");
    let groups: &[(&str, &[&str])] = &[
        ("curriculum", &["curriculum", "lehrplan", "rahmenplan"]),
        (
            "lesson plan",
            &["lesson plan", "unterrichtsplan", "stundenplan"],
        ),
        (
            "answer-key",
            &[
                "answer key",
                "answer-key",
                "answerkey",
                "solutions",
                "loesungsblatt",
                "lösungsblatt",
                "musterlösung",
                "musterloesung",
                "loesungen",
                "lösungen",
            ],
        ),
        (
            "worksheet",
            &[
                "worksheet",
                "arbeitsblatt",
                "arbeitsblätter",
                "arbeitsblaetter",
            ],
        ),
        ("workbook", &["workbook", "arbeitsheft", "arbeitsbuch"]),
        (
            "exam",
            &["exam", "klausur", "prüfung", "pruefung", "abitur", "test"],
        ),
        ("handout", &["handout", "merkblatt", "infoblatt"]),
        (
            "presentation",
            &[
                "presentation",
                "präsentation",
                "praesentation",
                "slides",
                "folien",
            ],
        ),
        ("map", &["map", "karte", "atlas"]),
        ("guide", &["guide", "leitfaden"]),
        (
            "administration",
            &["administration", "verwaltung", "formular"],
        ),
        ("textbook", &["textbook", "lehrbuch", "schulbuch"]),
        ("book", &["book", "buch"]),
    ];
    for (material_type, terms) in groups {
        if terms.iter().any(|term| contains_term(&lower, term)) {
            return Some((*material_type).to_string());
        }
    }
    None
}

/// Guess a school subject from a title or file name. Only unambiguous subject
/// words count; unknown material keeps an empty subject instead of inventing one.
pub fn infer_subject(text: &str) -> Option<String> {
    const TERMS: &[&[&str]] = &[
        &["geschichte", "history"],
        &["biologie", "biology"],
        &["mathematik", "mathe", "mathematics", "math"],
        &["deutsch", "german"],
        &["englisch", "english"],
        &["physik", "physics"],
        &["chemie", "chemistry"],
        &["erdkunde", "geografie", "geographie", "geography"],
        &["politik", "politics", "political"],
        &["gemeinschaftskunde", "sozialkunde", "grw"],
        &["französisch", "franzoesisch", "french"],
        &["spanisch", "spanish"],
        &["latein", "latin"],
        &["religion"],
        &["ethik", "ethics"],
        &["kunst", "art"],
        &["musik", "music"],
        &["informatik", "informatics", "computer science"],
        &["sport", "physical education"],
        &["wirtschaft", "economics"],
    ];
    let lower = text.to_lowercase();
    for group in TERMS {
        for term in *group {
            if contains_term(&lower, term) {
                if *term == "grw" {
                    return Some("GRW".to_string());
                }
                return Some(
                    term.split_whitespace()
                        .map(|word| {
                            let mut chars = word.chars();
                            chars
                                .next()
                                .map(|first| {
                                    first.to_uppercase().collect::<String>() + chars.as_str()
                                })
                                .unwrap_or_default()
                        })
                        .collect::<Vec<_>>()
                        .join(" "),
                );
            }
        }
    }
    None
}

fn contains_term(text: &str, term: &str) -> bool {
    text.match_indices(term).any(|(index, _)| {
        let before = text[..index].chars().next_back();
        let after = text[index + term.len()..].chars().next();
        before.is_none_or(|ch| !ch.is_alphanumeric())
            && after.is_none_or(|ch| !ch.is_alphanumeric())
    })
}

/// Sorted, de-duplicated and bounded grades.
pub fn normalize_grades(grades: &[u8]) -> Vec<u8> {
    let mut grades: Vec<u8> = grades
        .iter()
        .copied()
        .filter(|grade| (1..=13).contains(grade))
        .collect();
    grades.sort_unstable();
    grades.dedup();
    grades
}

/// Parse a human grade selection: `9`, `9/10`, `9-10`, `9–10`, `9, 10`,
/// `9 & 10`, `9 und 10`, `5-7`, `Grade 9/10` or `Klasse 9/10`.
pub fn parse_grades(value: &str) -> std::result::Result<Vec<u8>, String> {
    let mut text = value.trim().to_lowercase().replace(['–', '—', '−'], "-");
    for prefix in [
        "grades",
        "grade",
        "klassen",
        "klasse",
        "jahrgangsstufe",
        "jahrgang",
        "jgst.",
        "jgst",
        "stufe",
    ] {
        if let Some(rest) = text.strip_prefix(prefix) {
            text = rest.trim().to_string();
            break;
        }
    }
    if text.is_empty() {
        return Ok(Vec::new());
    }

    // Treat lists and words as separate tokens, but keep `5-7` intact.
    for separator in [',', ';', '/', '\\', '&', '+'] {
        text = text.replace(separator, " ");
    }
    for word in [" und ", " and "] {
        text = text.replace(word, " ");
    }

    let mut grades = Vec::new();
    for token in text.split_whitespace() {
        let (first, last) = match token.split_once('-') {
            Some((first, last)) => (first, last),
            None => (token, token),
        };
        let first = parse_grade_number(first)?;
        let last = parse_grade_number(last)?;
        if last < first {
            return Err("Grade ranges must count upwards, for example 5-7".to_string());
        }
        if last - first > 12 {
            return Err("Grade ranges cannot span more than 13 grades".to_string());
        }
        grades.extend(first..=last);
    }
    Ok(normalize_grades(&grades))
}

fn parse_grade_number(value: &str) -> std::result::Result<u8, String> {
    let grade = value
        .trim()
        .parse::<u8>()
        .map_err(|_| "Grade must look like 6, 9/10 or 5-7".to_string())?;
    if !(1..=13).contains(&grade) {
        return Err("Grade must be between 1 and 13".to_string());
    }
    Ok(grade)
}

/// Render grades compactly, for example `9/10`.
pub fn format_grades(grades: &[u8]) -> String {
    normalize_grades(grades)
        .iter()
        .map(|grade| grade.to_string())
        .collect::<Vec<_>>()
        .join("/")
}

/// Render a label for UI and exports: `Grade 9`, `Grades 9/10` or `All grades`.
pub fn format_grades_label(grades: &[u8]) -> String {
    let grades = normalize_grades(grades);
    match grades.as_slice() {
        [] => "All grades".to_string(),
        [grade] => format!("Grade {grade}"),
        _ => format!("Grades {}", format_grades(&grades)),
    }
}

/// Infer grades from a textbook title. Explicit `Klasse`/`Grade` prefixes and
/// adjacent pairs win; a lone trailing number is not enough because titles
/// often end in editions, volumes or years.
pub fn infer_grades_from_title(title: &str) -> Vec<u8> {
    let normalized = title.to_lowercase().replace(['–', '—', '−'], "-");
    let tokens: Vec<&str> = normalized
        .split_whitespace()
        .map(|token| token.trim_matches(|c: char| c == '(' || c == ')' || c == ','))
        .filter(|token| !token.is_empty())
        .collect();

    let prefixes = [
        "grade", "grades", "klasse", "klassen", "jgst.", "jgst", "jahrgang", "stufe",
    ];
    for (index, token) in tokens.iter().enumerate() {
        let token = token.trim_end_matches('.');
        if !prefixes.contains(&token) {
            continue;
        }
        let Some(candidate) = tokens.get(index + 1) else {
            continue;
        };
        if let Ok(grades) = parse_grades(candidate.split_whitespace().next().unwrap_or(candidate))
            && !grades.is_empty()
        {
            return grades;
        }
    }

    for token in &tokens {
        if (token.contains('/') || token.contains('-'))
            && let Ok(grades) = parse_grades(token)
            && grades.len() >= 2
        {
            return grades;
        }
    }

    // `Entdecken und Verstehen 9 10`: two close trailing numbers.
    if tokens.len() >= 2
        && let (Ok(first), Ok(last)) = (
            tokens[tokens.len() - 2].parse::<u8>(),
            tokens[tokens.len() - 1].parse::<u8>(),
        )
        && (1..=13).contains(&first)
        && (1..=13).contains(&last)
        && last >= first
        && last - first <= 2
    {
        return normalize_grades(&(first..=last).collect::<Vec<_>>());
    }

    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_single_multi_and_range_grades() {
        assert_eq!(parse_grades("9").unwrap(), vec![9]);
        assert_eq!(parse_grades("9/10").unwrap(), vec![9, 10]);
        assert_eq!(parse_grades("9–10").unwrap(), vec![9, 10]);
        assert_eq!(parse_grades("9, 10").unwrap(), vec![9, 10]);
        assert_eq!(parse_grades("9 & 10").unwrap(), vec![9, 10]);
        assert_eq!(parse_grades("9 und 10").unwrap(), vec![9, 10]);
        assert_eq!(parse_grades("5-7").unwrap(), vec![5, 6, 7]);
        assert_eq!(parse_grades("Klasse 9/10").unwrap(), vec![9, 10]);
        assert_eq!(parse_grades("Grades 9-10").unwrap(), vec![9, 10]);
        assert_eq!(parse_grades("").unwrap(), Vec::<u8>::new());
    }

    #[test]
    fn rejects_invalid_grades() {
        assert!(parse_grades("0").is_err());
        assert!(parse_grades("14").is_err());
        assert!(parse_grades("10-9").is_err());
        assert!(parse_grades("abc").is_err());
    }

    #[test]
    fn category_grade_inference_avoids_volumes_and_years() {
        assert_eq!(infer_grades_from_category("Geschichte 9"), vec![9]);
        assert_eq!(infer_grades_from_category("English G Access 5"), vec![5]);
        assert!(infer_grades_from_category("Mathematik Band 2").is_empty());
        assert!(infer_grades_from_category("Geschichte 1945").is_empty());
        assert_eq!(infer_grades_from_category("Entdecken 9/10"), vec![9, 10]);
    }

    #[test]
    fn infers_material_types_from_names() {
        assert_eq!(
            infer_material_type("Geschichte_Arbeitsblatt_9.pdf").as_deref(),
            Some("worksheet")
        );
        assert_eq!(
            infer_material_type("Englisch Klausur 10").as_deref(),
            Some("exam")
        );
        assert_eq!(
            infer_material_type("Lehrplan Geschichte").as_deref(),
            Some("curriculum")
        );
        assert_eq!(
            infer_material_type("Mathematik Arbeitsheft 6").as_deref(),
            Some("workbook")
        );
        assert_eq!(
            infer_material_type("Passive Voice - Answer Key").as_deref(),
            Some("answer-key")
        );
        assert_eq!(
            infer_material_type("Loesungsblatt_Mathe_7").as_deref(),
            Some("answer-key")
        );
        assert_eq!(
            infer_material_type("Entdecken und Verstehen").as_deref(),
            None
        );
    }

    #[test]
    fn infers_subjects_without_matching_inside_words() {
        assert_eq!(
            infer_subject("Geschichte 9/10").as_deref(),
            Some("Geschichte")
        );
        assert_eq!(
            infer_subject("English G Access 5").as_deref(),
            Some("English")
        );
        assert_eq!(infer_subject("Mathe 7").as_deref(), Some("Mathe"));
        assert_eq!(
            infer_subject("Computer Science Basics").as_deref(),
            Some("Computer Science")
        );
        assert_eq!(infer_subject("Entdecken und Verstehen 9/10"), None);
    }

    #[test]
    fn normalizes_language_aliases() {
        assert_eq!(normalize_language("Deutsch"), "de");
        assert_eq!(normalize_language("GER"), "de");
        assert_eq!(normalize_language("English"), "en");
        assert_eq!(normalize_language("auto"), "");
        assert_eq!(normalize_language("fr"), "fr");
    }

    #[test]
    fn sanitizes_auto_tags_and_drops_ocr_noise() {
        assert_eq!(
            sanitize_tag("Unit 2 _ Vocabulary").as_deref(),
            Some("Unit 2 Vocabulary")
        );
        assert_eq!(sanitize_tag("drrl sar jocus dr - j dnr 'i"), None);
        assert_eq!(sanitize_tag("x"), None);
        assert_eq!(
            sanitize_tags(&[
                "Biology".into(),
                "grade 6".into(),
                "biology".into(),
                "drrl sar jocus dr - j dnr 'i".into(),
            ]),
            vec!["Biology".to_string(), "grade 6".to_string()]
        );
    }

    #[test]
    fn formats_grade_labels() {
        assert_eq!(format_grades(&[10, 9, 9]), "9/10");
        assert_eq!(format_grades_label(&[9]), "Grade 9");
        assert_eq!(format_grades_label(&[10, 9]), "Grades 9/10");
        assert_eq!(format_grades_label(&[]), "All grades");
    }

    #[test]
    fn infers_multi_grade_titles_without_matching_years() {
        assert_eq!(
            infer_grades_from_title("Entdecken und Verstehen 9/10"),
            vec![9, 10]
        );
        assert_eq!(
            infer_grades_from_title("Entdecken und Verstehen 9 10"),
            vec![9, 10]
        );
        assert_eq!(infer_grades_from_title("Deutsch Klasse 5-7"), vec![5, 6, 7]);
        assert_eq!(infer_grades_from_title("Geschichte 1945"), Vec::<u8>::new());
        assert_eq!(infer_grades_from_title("Geschichte 9"), Vec::<u8>::new());
        assert_eq!(
            infer_grades_from_title("Mathematik Band 12"),
            Vec::<u8>::new()
        );
    }

    #[test]
    fn books_fall_back_to_the_primary_grade() {
        let mut book = Book::new("g", "G", None, "", Some(7), "de", "sha");
        assert_eq!(book.effective_grades(), vec![7]);
        assert!(book.matches_grade(7));
        assert!(!book.matches_grade(8));

        book = book.with_grades(vec![10, 9]);
        assert_eq!(book.grades, vec![9, 10]);
        assert_eq!(book.grade, Some(9));
        assert!(book.matches_grade(9));
        assert!(book.matches_grade(10));
        assert_eq!(book.meta_line(), "Grades 9/10");
    }
}
