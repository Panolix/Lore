pub use lore_core::UiLanguage;
use lore_core::{
    Book, BookStatus, Extractor, HealthIssue, SourceFormat, Stage, StageStatus, models::ModelRole,
};

/// Select between idiomatic German and English UI strings.
#[inline]
pub const fn t(lang: UiLanguage, de: &'static str, en: &'static str) -> &'static str {
    match lang {
        UiLanguage::De => de,
        UiLanguage::En => en,
    }
}

pub fn count_noun(
    lang: UiLanguage,
    count: usize,
    de_one: &str,
    de_many: &str,
    en_one: &str,
    en_many: &str,
) -> String {
    match lang {
        UiLanguage::De => {
            if count == 1 {
                format!("1 {de_one}")
            } else {
                format!("{count} {de_many}")
            }
        }
        UiLanguage::En => {
            if count == 1 {
                format!("1 {en_one}")
            } else {
                format!("{count} {en_many}")
            }
        }
    }
}

pub fn count_materials(lang: UiLanguage, count: usize) -> String {
    count_noun(
        lang,
        count,
        "Material",
        "Materialien",
        "material",
        "materials",
    )
}

pub fn count_passages(lang: UiLanguage, count: usize) -> String {
    count_noun(lang, count, "Passage", "Passagen", "passage", "passages")
}

pub fn correction_warning(lang: UiLanguage, report: &lore_core::ApplyReport) -> String {
    let conflicts = report.conflicts.len();
    let unknown = report.unknown_blocks.len();
    if conflicts == 0 && unknown == 0 {
        return String::new();
    }
    match lang {
        UiLanguage::De => format!(
            " · Korrekturen nicht angewendet (Konflikte: {conflicts}, unbekannte Blöcke: {unknown})"
        ),
        UiLanguage::En => {
            format!(" · Unapplied corrections (conflicts: {conflicts}, unknown blocks: {unknown})")
        }
    }
}

pub fn count_figures(lang: UiLanguage, count: usize) -> String {
    count_noun(lang, count, "Abbildung", "Abbildungen", "figure", "figures")
}

pub fn count_files(lang: UiLanguage, count: usize) -> String {
    count_noun(lang, count, "Datei", "Dateien", "file", "files")
}

pub fn count_chapters(lang: UiLanguage, count: usize) -> String {
    count_noun(lang, count, "Kapitel", "Kapitel", "chapter", "chapters")
}

pub fn count_references(lang: UiLanguage, count: usize) -> String {
    count_noun(
        lang,
        count,
        "Verweis",
        "Verweise",
        "reference",
        "references",
    )
}

pub fn count_units(lang: UiLanguage, count: usize) -> String {
    count_noun(lang, count, "Einheit", "Einheiten", "unit", "units")
}

pub fn grade_label(lang: UiLanguage, grade: u8) -> String {
    match lang {
        UiLanguage::De => format!("Klasse {grade}"),
        UiLanguage::En => format!("Grade {grade}"),
    }
}

pub fn grades_display(lang: UiLanguage, grades: &[u8]) -> String {
    match grades {
        [] => String::new(),
        [single] => grade_label(lang, *single),
        many => {
            let joined = lore_core::format_grades(many);
            match lang {
                UiLanguage::De => format!("Klassen {joined}"),
                UiLanguage::En => format!("Grades {joined}"),
            }
        }
    }
}

pub fn position_name(lang: UiLanguage, format: SourceFormat) -> &'static str {
    match (lang, format) {
        (UiLanguage::De, SourceFormat::Pdf) => "Seite",
        (UiLanguage::De, SourceFormat::Pptx) => "Folie",
        (UiLanguage::De, SourceFormat::Docx) => "Abschnitt",
        (UiLanguage::De, SourceFormat::Image) => "Bild",
        (UiLanguage::En, _) => format.position_name(),
    }
}

pub fn position_plural(lang: UiLanguage, format: SourceFormat) -> &'static str {
    match (lang, format) {
        (UiLanguage::De, SourceFormat::Pdf) => "Seiten",
        (UiLanguage::De, SourceFormat::Pptx) => "Folien",
        (UiLanguage::De, SourceFormat::Docx) => "Abschnitte",
        (UiLanguage::De, SourceFormat::Image) => "Bilder",
        (UiLanguage::En, _) => format.position_plural(),
    }
}

pub fn reader_tab_label(lang: UiLanguage, format: SourceFormat) -> &'static str {
    match (lang, format) {
        (UiLanguage::De, SourceFormat::Docx) => "Abschnitte",
        (UiLanguage::De, SourceFormat::Pptx) => "Folien",
        (UiLanguage::De, SourceFormat::Image) => "Bild",
        (UiLanguage::De, SourceFormat::Pdf) => "Seiten",
        (UiLanguage::En, SourceFormat::Docx) => "Sections",
        (UiLanguage::En, SourceFormat::Pptx) => "Slides",
        (UiLanguage::En, SourceFormat::Image) => "Image",
        (UiLanguage::En, SourceFormat::Pdf) => "Pages",
    }
}

pub fn open_source_label(lang: UiLanguage, format: SourceFormat) -> &'static str {
    match (lang, format) {
        (UiLanguage::De, SourceFormat::Pdf) => "PDF öffnen",
        (UiLanguage::De, SourceFormat::Docx) => "DOCX öffnen",
        (UiLanguage::De, SourceFormat::Pptx) => "PPTX öffnen",
        (UiLanguage::De, SourceFormat::Image) => "Bild öffnen",
        (UiLanguage::En, SourceFormat::Pdf) => "Open PDF",
        (UiLanguage::En, SourceFormat::Docx) => "Open DOCX",
        (UiLanguage::En, SourceFormat::Pptx) => "Open PPTX",
        (UiLanguage::En, SourceFormat::Image) => "Open image",
    }
}

pub fn citation_label(
    lang: UiLanguage,
    format: SourceFormat,
    pages: &str,
    printed_pages: Option<&str>,
) -> String {
    match lang {
        UiLanguage::En => format.citation_label(pages, printed_pages),
        UiLanguage::De => {
            let pos = position_name(lang, format);
            let base = if pages.trim().is_empty() {
                format!("{pos} –")
            } else if format == SourceFormat::Pdf {
                format!("S. {pages}")
            } else {
                format!("{pos} {pages}")
            };
            match printed_pages.map(str::trim).filter(|p| !p.is_empty()) {
                Some(printed) if format == SourceFormat::Pdf && printed != pages.trim() => {
                    format!("{base} (Buch S. {printed})")
                }
                _ => base,
            }
        }
    }
}

pub fn status_label(lang: UiLanguage, status: BookStatus) -> &'static str {
    match (lang, status) {
        (UiLanguage::De, BookStatus::Pending) => "Wartend",
        (UiLanguage::De, BookStatus::Working) => "Läuft",
        (UiLanguage::De, BookStatus::Extracted) => "Extrahiert",
        (UiLanguage::De, BookStatus::Ready) => "Bereit",
        (UiLanguage::De, BookStatus::Failed) => "Fehler",
        (UiLanguage::En, _) => status.label(),
    }
}

pub fn stage_label(lang: UiLanguage, stage: Stage) -> &'static str {
    match (lang, stage) {
        (UiLanguage::De, Stage::Extract) => "Text",
        (UiLanguage::De, Stage::Figures) => "Abbildungen",
        (UiLanguage::De, Stage::Caption) => "Bildtexte",
        (UiLanguage::De, Stage::Chunk) => "Passagen",
        (UiLanguage::De, Stage::Summarize) => "Zusammenfassungen",
        (UiLanguage::De, Stage::Embed) => "Suchindex",
        (UiLanguage::En, _) => stage.label(),
    }
}

pub fn stage_status_label(lang: UiLanguage, status: StageStatus) -> &'static str {
    match (lang, status) {
        (UiLanguage::De, StageStatus::Pending) => "Ausstehend",
        (UiLanguage::De, StageStatus::Running) => "Läuft",
        (UiLanguage::De, StageStatus::Done) => "Fertig",
        (UiLanguage::De, StageStatus::Failed) => "Fehlgeschlagen",
        (UiLanguage::De, StageStatus::Skipped) => "Übersprungen",
        (UiLanguage::En, StageStatus::Pending) => "Pending",
        (UiLanguage::En, StageStatus::Running) => "Running",
        (UiLanguage::En, StageStatus::Done) => "Done",
        (UiLanguage::En, StageStatus::Failed) => "Failed",
        (UiLanguage::En, StageStatus::Skipped) => "Skipped",
    }
}

pub fn stage_desc(lang: UiLanguage, stage: Stage) -> &'static str {
    match (lang, stage) {
        (UiLanguage::De, Stage::Extract) => ": Text und Seitenstruktur aus der Quelldatei",
        (UiLanguage::De, Stage::Figures) => ": aus dem Dokument ausgeschnittene Abbildungen",
        (UiLanguage::De, Stage::Caption) => {
            ": optionale KI-Bildbeschreibungen für Suche und Prüfung"
        }
        (UiLanguage::De, Stage::Chunk) => ": durchsuchbare Passagen aus dem extrahierten Text",
        (UiLanguage::De, Stage::Summarize) => {
            ": optionale Kapitel- und Abschnittszusammenfassungen"
        }
        (UiLanguage::De, Stage::Embed) => ": optionale Vektoren für die semantische Suche",
        (UiLanguage::En, Stage::Extract) => ": text and page structure from the source file",
        (UiLanguage::En, Stage::Figures) => ": image crops found inside the source",
        (UiLanguage::En, Stage::Caption) => {
            ": optional AI descriptions of figures, used by search and review"
        }
        (UiLanguage::En, Stage::Chunk) => ": searchable passages built from the extracted text",
        (UiLanguage::En, Stage::Summarize) => ": optional chapter and section summaries",
        (UiLanguage::En, Stage::Embed) => ": optional semantic search vectors",
    }
}

pub fn extractor_choice_label(lang: UiLanguage, extractor: Extractor) -> &'static str {
    match (lang, extractor) {
        (UiLanguage::De, Extractor::Auto) => "Auto (Docling falls installiert)",
        (UiLanguage::De, Extractor::Pymupdf) => "PyMuPDF + Tesseract",
        (UiLanguage::De, Extractor::Docling) => "Docling",
        (UiLanguage::En, _) => extractor.label(),
    }
}

pub fn vault_extractor_label(lang: UiLanguage, value: &str) -> &'static str {
    match (lang, value) {
        (UiLanguage::De, "docling") => "Docling (Layoutanalyse)",
        (UiLanguage::De, "pymupdf") => "PyMuPDF + Tesseract",
        (UiLanguage::De, _) => "Automatisch",
        (UiLanguage::En, "docling") => "Docling (layout)",
        (UiLanguage::En, "pymupdf") => "PyMuPDF + Tesseract",
        (UiLanguage::En, _) => "Auto",
    }
}

pub fn docling_ocr_label(lang: UiLanguage, value: &str) -> &'static str {
    match (lang, value) {
        (UiLanguage::De, "rapidocr") => "RapidOCR (ONNX)",
        (UiLanguage::De, "rapidocr-torch") => "RapidOCR (CUDA Torch)",
        (UiLanguage::De, "tesseract") => "Tesseract",
        (UiLanguage::De, _) => "Auto (Docling-Standard)",
        (UiLanguage::En, "rapidocr") => "RapidOCR (ONNX)",
        (UiLanguage::En, "rapidocr-torch") => "RapidOCR (CUDA Torch)",
        (UiLanguage::En, "tesseract") => "Tesseract",
        (UiLanguage::En, _) => "Auto (Docling default)",
    }
}

pub fn ocr_language_label(lang: UiLanguage, value: &str) -> &'static str {
    match (lang, value) {
        (UiLanguage::De, "deu+eng") => "Zweisprachig (Deutsch + Englisch)",
        (UiLanguage::De, "deu") => "Deutsch (deu)",
        (UiLanguage::De, "eng") => "Englisch (eng)",
        (UiLanguage::De, _) => "Automatisch (nach Materialsprache)",
        (UiLanguage::En, "deu+eng") => "Bilingual (German + English)",
        (UiLanguage::En, "deu") => "German (deu)",
        (UiLanguage::En, "eng") => "English (eng)",
        (UiLanguage::En, _) => "Auto (match material language)",
    }
}

pub fn model_role_label(lang: UiLanguage, role: ModelRole) -> &'static str {
    match (lang, role) {
        (UiLanguage::De, ModelRole::Embedding) => "Suche & Embeddings",
        (UiLanguage::De, ModelRole::Reranker) => "Such-Reranker",
        (UiLanguage::De, ModelRole::HelperVision) => "Hilfs- & Vision-Modell",
        (UiLanguage::De, ModelRole::Ocr) => "Dokumenten-OCR",
        (UiLanguage::En, _) => role.label(),
    }
}

pub fn model_role_desc(lang: UiLanguage, role: ModelRole) -> &'static str {
    match (lang, role) {
        (UiLanguage::De, ModelRole::Embedding) => {
            "Wandelt Passagen und Suchanfragen in Vektoren für die hybride Suche um."
        }
        (UiLanguage::De, ModelRole::Reranker) => {
            "Sortiert die Top-Suchtreffer nach inhaltlicher Relevanz neu."
        }
        (UiLanguage::De, ModelRole::HelperVision) => {
            "Assistentenaufgaben, Zusammenfassungen, Bildbeschreibungen, Strukturkarten und Seitenreparatur per Vision."
        }
        (UiLanguage::De, ModelRole::Ocr) => {
            "Für ein künftiges OCR-Backend reserviert. Die Extraktion nutzt aktuell das unter Einstellungen → Extraktion gewählte Verfahren."
        }
        (UiLanguage::En, _) => role.description(),
    }
}

pub fn kind_badge_label(lang: UiLanguage, kind: &str) -> String {
    match (lang, kind) {
        (UiLanguage::De, "explanation") => "Erklärung".into(),
        (UiLanguage::De, "exercise") => "Aufgabe".into(),
        (UiLanguage::De, "solution") => "Lösung".into(),
        (UiLanguage::De, "summary") => "Zusammenfassung".into(),
        (UiLanguage::De, "vocabulary") => "Wortschatz".into(),
        (UiLanguage::De, "assessment") => "Test / Klausur".into(),
        (UiLanguage::De, "table") => "Tabelle".into(),
        (UiLanguage::De, "figure") => "Abbildung".into(),
        (UiLanguage::De, "chapter") => "Kapitel".into(),
        (UiLanguage::De, "section") => "Abschnitt".into(),
        (UiLanguage::De, "chapter summary") => "Kapitelzusammenfassung".into(),
        (UiLanguage::De, "section summary") => "Abschnittszusammenfassung".into(),
        (UiLanguage::De, "media description") => "Medienbeschreibung".into(),
        (UiLanguage::En, other) => {
            let mut chars = other.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                None => String::new(),
            }
        }
        (_, other) => other.to_string(),
    }
}

pub fn material_type_label(lang: UiLanguage, material_type: &str) -> String {
    match (lang, material_type.trim().to_ascii_lowercase().as_str()) {
        (UiLanguage::De, "book") => "Buch".into(),
        (UiLanguage::De, "textbook") => "Lehrbuch".into(),
        (UiLanguage::De, "worksheet") => "Arbeitsblatt".into(),
        (UiLanguage::De, "guide") => "Leitfaden".into(),
        (UiLanguage::De, "curriculum") => "Lehrplan".into(),
        (UiLanguage::De, "slides") => "Folien".into(),
        (UiLanguage::De, _) if !material_type.is_empty() => material_type.to_string(),
        _ => material_type.to_string(),
    }
}

pub fn book_meta_line(lang: UiLanguage, book: &Book) -> String {
    let mut parts: Vec<String> = Vec::new();
    if !book.material_type.is_empty() && book.material_type != "book" {
        let label = material_type_label(lang, &book.material_type);
        let mut chars = label.chars();
        if let Some(first) = chars.next() {
            parts.push(format!("{}{}", first.to_uppercase(), chars.as_str()));
        }
    }
    if !book.subject.is_empty() {
        let mut chars = book.subject.chars();
        if let Some(first) = chars.next() {
            parts.push(format!("{}{}", first.to_uppercase(), chars.as_str()));
        }
    }
    let grades = book.effective_grades();
    if !grades.is_empty() {
        parts.push(grades_display(lang, &grades));
    }
    if parts.is_empty() {
        parts.push(book.language.to_uppercase());
    }
    parts.join(" · ")
}

pub fn health_severity_label(lang: UiLanguage, severity: &str) -> &'static str {
    match (lang, severity) {
        (UiLanguage::De, "high") => "hoch",
        (UiLanguage::De, "medium") => "mittel",
        (UiLanguage::De, "low") => "niedrig",
        (UiLanguage::En, "high") => "high",
        (UiLanguage::En, "medium") => "medium",
        (UiLanguage::En, "low") => "low",
        _ => "info",
    }
}

pub fn health_issue_copy(lang: UiLanguage, issue: &HealthIssue) -> (String, Option<String>) {
    if lang == UiLanguage::En {
        return (issue.message.clone(), issue.fix.clone());
    }
    match issue.code.as_str() {
        "extraction_in_progress" => (
            "Extraktion läuft noch".into(),
            Some("Warte, bis der laufende Auftrag abgeschlossen ist, und prüfe dann erneut.".into()),
        ),
        "extraction_incomplete" => (
            "Extraktion wurde noch nicht abgeschlossen".into(),
            Some("Starte die Extraktion für dieses Material neu oder warte auf den Auftrag.".into()),
        ),
        "possible_spreads" => (
            format!("{} Querformat-Seite(n) könnten Doppelseiten sein; Zuschnitt prüfen", issue.count),
            Some("Teile Doppelseiten vor der OCR oder bestätige, dass es einzelne Querformatseiten sind.".into()),
        ),
        "needs_ocr" => (
            format!("{} Position(en) haben kaum Text; eventuell Grafiken, Fotos oder Leerseiten", issue.count),
            Some("Prüfe den Scan und die OCR-Sprache unter Bibliothek → Seiten; bei Foto- und Leerseiten ist wenig Text normal.".into()),
        ),
        "source_text_sparse" => (
            format!("{} Position(en) haben kaum Text; eventuell Grafiken, Fotos oder Leerseiten", issue.count),
            Some("Prüfe die Originaldatei und eingebettete Grafiken; wenig Text kann beabsichtigt sein.".into()),
        ),
        "ocr_low_confidence" => (
            format!("{} OCR-Seite(n) liegen unter 75 % mittlerer Konfidenz", issue.count),
            Some("Öffne die Seite unter Bibliothek → Seiten und nutze „Seite per Vision reparieren“ oder extrahiere mit 300 DPI und passendem Sprachpaket neu. Seiten unter 50 % Konfidenz bleiben vom Suchindex ausgeschlossen.".into()),
        ),
        "printed_pages_incomplete" => (
            "Gedruckte Seitenzahlen wurden nicht auf allen Seiten erkannt; Verweise nutzen Scan-Seiten".into(),
            Some("Prüfe ggf. den Seitennummern-Versatz oder die Rand-OCR.".into()),
        ),
        "printed_page_gaps" => (
            format!("Gedruckte Seitenzahlen springen an {} Stelle(n); Versatz oder Seite prüfen", issue.count),
            Some("Prüfe Seitennummern-Versatz und fehlende Seiten.".into()),
        ),
        "duplicate_printed_pages" => (
            format!("{} gedruckte Seitenzahl(en) kommen mehrfach vor", issue.count),
            Some("Prüfe, ob der Scan Doppelseiten oder wiederholte Seiten enthält.".into()),
        ),
        "exercise_gaps" => (
            format!("{} Lücke(n) in der Aufgabennummerierung gefunden", issue.count),
            Some("Prüfe die Aufgabenerkennung und die Quellseiten rund um die Lücke.".into()),
        ),
        "duplicate_exercise_labels" => (
            format!("{} Aufgabennummer(n) kommen mehrfach vor; Lösungslinks nehmen den ersten Treffer", issue.count),
            Some("Bei Büchern mit mehreren Kapiteln ist das meist normal; sonst Nummern in Struktur präzisieren.".into()),
        ),
        "tiny_units" => (
            format!("{} Einheit(en) sind kürzer als 15 Wörter/Tokens", issue.count),
            Some("Bei Bildunterschriften normal; andernfalls in Struktur mit dem nächsten Abschnitt zusammenführen.".into()),
        ),
        "oversized_units" => (
            format!("{} Einheit(en) überschreiten 1.500 Tokens", issue.count),
            Some("Füge in Struktur eindeutige Kapitelgrenzen hinzu.".into()),
        ),
        "units_end_mid_sentence" => (
            format!("{} Einheit(en) enden möglicherweise abgeschnitten", issue.count),
            Some("Prüfe den Seitenübergang und korrigiere ggf. den Blockumbruch.".into()),
        ),
        "language_missing" => (
            "Das Material hat noch keinen Sprachcode".into(),
            Some("Setze die Sprache in den Materialdetails.".into()),
        ),
        "ocr_language_missing" => (
            "OCR lief ohne deutsches Sprachpaket; Umlaute und ß können falsch sein".into(),
            Some("Führe scripts/fetch-tessdata.ps1 (Windows) bzw. scripts/fetch-tessdata.sh (macOS/Linux) aus und füge das Material mit --force erneut hinzu.".into()),
        ),
        "duplicate_unit_ids" => (
            format!("{} doppelte Einheiten-ID(s) in chunks.jsonl", issue.count),
            Some("Erzeuge die Einheiten neu; IDs sind inhaltsadressiert und müssen eindeutig sein.".into()),
        ),
        "layout_fragmented" => (
            format!(
                "{} Seite(n) mit fragmentierten oder überlappenden Layout-Blöcken (z. B. schräge Karten)",
                issue.count
            ),
            Some(
                "Nutze unter Bibliothek → Seiten „Seite per Vision reparieren“ (oder `lore rescue`), um eine saubere Lesereihenfolge wiederherzustellen."
                    .into(),
            ),
        ),
        "answer_key_label_mismatch" => (
            format!(
                "{} Aufgabennummer(n) weichen von der verknüpften Lösung ab",
                issue.count
            ),
            Some(
                "Vergleiche Arbeitsblatt und Lösung bei den aufgeführten Nummern und prüfe die Aufgabentrennung."
                    .into(),
            ),
        ),
        "reading_order" => (
            format!(
                "{} Seite(n) hatten spaltenweise verschränkte Extraktionsreihenfolge; der Chunker ordnet sie geometrisch neu",
                issue.count
            ),
            Some(
                "Der Text wird beim Chunking geometrisch neu geordnet. Nutze bei weiterhin unleserlichem Layout unter Bibliothek → Seiten „Seite per Vision reparieren“ (oder `lore rescue`)."
                    .into(),
            ),
        ),
        _ => (issue.message.clone(), issue.fix.clone()),
    }
}

/// Format a router memory budget in GB (or "Unlimited" for 0).
pub fn format_memory_budget_mb(mb: u64) -> String {
    if mb == 0 {
        return "∞".to_string();
    }
    let gb = mb as f64 / 1000.0;
    if (gb - gb.round()).abs() < 0.05 {
        format!("{:.0} GB", gb.round())
    } else {
        format!("{:.1} GB", gb)
    }
}

pub fn router_memory_title(lang: UiLanguage) -> &'static str {
    t(
        lang,
        "Arbeitsspeicher-Budget des Modell-Routers",
        "Model router memory budget",
    )
}

pub fn router_memory_description(lang: UiLanguage) -> &'static str {
    t(
        lang,
        "Der Router hält Embedding-, Reranker- und Hilfsmodelle im Speicher und entlädt die am längsten ungenutzten Modelle, bevor ein neues Modell das Budget überschreitet. Auto berechnet den sicheren Wert aus dem erkannten Arbeitsspeicher bzw. VRAM.",
        "The router keeps embedding, reranker and helper models warm and unloads the least recently used ones before a new model exceeds this budget. Auto derives a safe value from the detected RAM or VRAM.",
    )
}

pub fn router_memory_auto_label(lang: UiLanguage, auto_mb: u64) -> String {
    let value = format_memory_budget_mb(auto_mb);
    match lang {
        UiLanguage::De => format!("Automatisch ({value}) · Empfohlen"),
        UiLanguage::En => format!("Auto ({value}) · Recommended"),
    }
}

pub fn router_memory_custom_label(lang: UiLanguage) -> &'static str {
    t(lang, "Benutzerdefiniert", "Custom")
}

pub fn router_memory_unlimited_label(lang: UiLanguage) -> &'static str {
    t(lang, "Unbegrenzt", "Unlimited")
}

pub fn router_memory_effective_label(lang: UiLanguage, effective_mb: u64) -> String {
    let value = if effective_mb == 0 {
        router_memory_unlimited_label(lang).to_string()
    } else {
        format!(
            "{} ({} MB)",
            format_memory_budget_mb(effective_mb),
            effective_mb
        )
    };
    match lang {
        UiLanguage::De => format!("Wirksam: {value}"),
        UiLanguage::En => format!("Effective: {value}"),
    }
}

pub fn router_memory_env_override_note(lang: UiLanguage, env_mb: u64) -> String {
    let value = if env_mb == 0 {
        router_memory_unlimited_label(lang).to_string()
    } else {
        format_memory_budget_mb(env_mb)
    };
    match lang {
        UiLanguage::De => format!(
            "Die Umgebungsvariable LORE_ROUTER_MEMORY_BUDGET_MB überschreibt die Einstellung ({value})."
        ),
        UiLanguage::En => format!(
            "The LORE_ROUTER_MEMORY_BUDGET_MB environment variable overrides this setting ({value})."
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn correction_warnings_only_appear_for_unapplied_edits() {
        let mut report = lore_core::ApplyReport {
            applied: 2,
            ..Default::default()
        };
        assert!(correction_warning(UiLanguage::De, &report).is_empty());
        report.unknown_blocks.push("b1".into());
        report.conflicts.push(lore_core::CorrectionConflict {
            block_id: "b2".into(),
            expected: "a".into(),
            actual: "b".into(),
        });
        assert!(
            correction_warning(UiLanguage::De, &report)
                .contains("Konflikte: 1, unbekannte Blöcke: 1")
        );
        assert!(
            correction_warning(UiLanguage::En, &report).contains("conflicts: 1, unknown blocks: 1")
        );
    }

    #[test]
    fn default_ui_language_is_german() {
        assert_eq!(lore_core::AppConfig::default().ui_language, UiLanguage::De);
    }

    #[test]
    fn localized_plurals_and_health_strings_cover_both_languages() {
        assert_eq!(count_materials(UiLanguage::De, 1), "1 Material");
        assert_eq!(count_materials(UiLanguage::De, 3), "3 Materialien");
        assert_eq!(count_materials(UiLanguage::En, 1), "1 material");
        assert_eq!(count_materials(UiLanguage::En, 3), "3 materials");
        assert_eq!(grade_label(UiLanguage::De, 9), "Klasse 9");
        assert_eq!(grade_label(UiLanguage::En, 9), "Grade 9");
        assert_eq!(grades_display(UiLanguage::De, &[9, 10]), "Klassen 9/10");
        let issue = HealthIssue {
            code: "ocr_low_confidence".into(),
            severity: "medium".into(),
            message: "orig".into(),
            count: 3,
            pages: vec![],
            units: vec![],
            fix: Some("orig fix".into()),
        };
        let (de_msg, de_fix) = health_issue_copy(UiLanguage::De, &issue);
        assert!(de_msg.contains("75 %"));
        assert!(de_fix.unwrap().contains("Vision reparieren"));
        let (en_msg, _) = health_issue_copy(UiLanguage::En, &issue);
        assert_eq!(en_msg, "orig");

        for code in [
            "units_end_mid_sentence",
            "language_missing",
            "ocr_language_missing",
            "duplicate_unit_ids",
        ] {
            let issue = HealthIssue {
                code: code.into(),
                severity: "low".into(),
                message: "orig".into(),
                count: 2,
                pages: vec![],
                units: vec![],
                fix: Some("orig fix".into()),
            };
            let (de_msg, de_fix) = health_issue_copy(UiLanguage::De, &issue);
            assert_ne!(de_msg, "orig", "{code} needs German message copy");
            assert_ne!(
                de_fix.as_deref(),
                Some("orig fix"),
                "{code} needs German fix copy"
            );
            let (en_msg, en_fix) = health_issue_copy(UiLanguage::En, &issue);
            assert_eq!(en_msg, "orig");
            assert_eq!(en_fix.as_deref(), Some("orig fix"));
        }
    }

    #[test]
    fn router_memory_budget_labels_cover_both_languages() {
        assert_eq!(format_memory_budget_mb(8500), "8.5 GB");
        assert_eq!(format_memory_budget_mb(16_000), "16 GB");
        assert_eq!(format_memory_budget_mb(0), "∞");
        assert_eq!(
            router_memory_auto_label(UiLanguage::En, 8500),
            "Auto (8.5 GB) · Recommended"
        );
        assert_eq!(
            router_memory_auto_label(UiLanguage::De, 8500),
            "Automatisch (8.5 GB) · Empfohlen"
        );
        assert_eq!(router_memory_custom_label(UiLanguage::En), "Custom");
        assert_eq!(
            router_memory_custom_label(UiLanguage::De),
            "Benutzerdefiniert"
        );
        assert_eq!(router_memory_unlimited_label(UiLanguage::En), "Unlimited");
        assert_eq!(router_memory_unlimited_label(UiLanguage::De), "Unbegrenzt");
        assert_eq!(
            router_memory_effective_label(UiLanguage::En, 0),
            "Effective: Unlimited"
        );
        assert_eq!(
            router_memory_effective_label(UiLanguage::De, 8500),
            "Wirksam: 8.5 GB (8500 MB)"
        );
        assert!(
            router_memory_env_override_note(UiLanguage::En, 12_000)
                .contains("LORE_ROUTER_MEMORY_BUDGET_MB")
        );
        assert!(router_memory_env_override_note(UiLanguage::De, 0).contains("Unbegrenzt"));
        assert!(!router_memory_title(UiLanguage::En).is_empty());
        assert!(!router_memory_description(UiLanguage::De).is_empty());
    }
}
